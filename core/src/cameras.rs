use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::body::Bytes;
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::app::AppState;
use crate::auth::{self, AuthUser, Credential};
use crate::error::{ApiError, ApiResult};
use crate::found::local;
use crate::model::Kind;
use crate::state::{Hub, Snapshot};

const MAX_URL: usize = 1024;
const MAX_CODECS: usize = 256;
const MAX_MIME: usize = 256;
const MAX_VIEWERS: usize = 16;
const MAX_MEDIA_FRAME: usize = 8 * 1024 * 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const GO2RTC_TIMEOUT: Duration = Duration::from_secs(10);
const REVALIDATE: Duration = Duration::from_secs(30);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);
const REGISTER_RETRY_MAX: Duration = Duration::from_secs(300);
const RECONCILE: Duration = Duration::from_secs(60);
const MAX_JPEG: usize = 2 * 1024 * 1024;
const FRAME_TIMEOUT: Duration = Duration::from_secs(40);
const SCHEDULE: Duration = Duration::from_secs(60);
const VIEWER_SNAPSHOT_AGE: Duration = Duration::from_secs(60);
const MAX_CAPTURES: usize = 4;

fn hex(value: &str, lengths: &[usize], upper_only: bool) -> bool {
    lengths.contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'A'..=b'F') || (!upper_only && matches!(b, b'a'..=b'f')))
}

fn valid_tapo(authority: &str, tail: Option<&str>) -> bool {
    let user_ok = authority
        .rsplit_once('@')
        .and_then(|(user, _)| user.strip_prefix("admin:"))
        .is_some_and(|hash| hex(hash, &[32, 64], true));
    let tail_ok = match tail {
        None | Some("") => true,
        Some(tail) => tail
            .strip_prefix("?deviceId=")
            .is_some_and(|id| hex(id, &(1..=64).collect::<Vec<_>>(), false)),
    };
    user_ok && tail_ok
}

pub fn valid_stream(url: &str, host: IpAddr) -> bool {
    if url.len() > MAX_URL || !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains('#') {
        return false;
    }
    let (rest, tapo) = match (url.strip_prefix("rtsp://"), url.strip_prefix("tapo://")) {
        (Some(rest), _) => (rest, false),
        (_, Some(rest)) => (rest, true),
        _ => return false,
    };
    let (authority, tail) = match rest.split_once('/') {
        Some((authority, tail)) => (authority, Some(tail)),
        None => (rest, None),
    };
    if authority.contains('?') || (tapo && !valid_tapo(authority, tail)) {
        return false;
    }
    let hostport = authority.rsplit('@').next().unwrap_or_default();
    let (ip, port) = match hostport.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((ip, "")) => (ip, None),
            Some((ip, port)) => match port.strip_prefix(':') {
                Some(port) => (ip, Some(port)),
                None => return false,
            },
            None => return false,
        },
        None => match hostport.split_once(':') {
            Some((ip, port)) => (ip, Some(port)),
            None => (hostport, None),
        },
    };
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0));
    port_ok && local(host) && ip.parse::<IpAddr>().is_ok_and(|ip| ip == host)
}

pub fn always_on(s: &Snapshot, device: &str, plugin: &str) -> bool {
    s.labels.get(device).is_some_and(|l| l.always_on && l.enabled) && !s.disabled_plugins.contains(plugin)
}

pub fn stream_name(entity: &str) -> String {
    let digest = Sha256::digest(entity.as_bytes());
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("c{hex}")
}

fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn valid_codecs(codecs: &str) -> bool {
    codecs.len() <= MAX_CODECS
        && codecs
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b',')
}

fn valid_mime(mime: &str) -> bool {
    !mime.is_empty() && mime.len() <= MAX_MIME && mime.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
}

#[derive(Default)]
struct Streams {
    urls: HashMap<String, (String, String)>,
    owned: HashMap<String, Vec<String>>,
    dirty: HashSet<String>,
    applied: HashMap<String, Applied>,
}

#[derive(Clone, Default, PartialEq)]
struct Applied {
    url: Option<String>,
    preload: bool,
}

struct Shot {
    jpeg: Bytes,
    at: SystemTime,
    taken: Instant,
}

struct Inner {
    base: String,
    hub: Hub,
    shots: Mutex<HashMap<String, Shot>>,
    tried: Mutex<HashMap<String, Instant>>,
    capturing: Mutex<HashSet<String>>,
    captures: Arc<Semaphore>,
    put_lock: tokio::sync::Mutex<()>,
    auth: String,
    http: Client<HttpConnector, Empty<Bytes>>,
    streams: Mutex<Streams>,
    wake: Notify,
    kick: Notify,
    viewers: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct Cameras {
    inner: Arc<Inner>,
}

impl Cameras {
    pub fn spawn(base: String, password: &str, hub: Hub) -> Cameras {
        let cameras = Cameras::new(base, password, hub);
        tokio::spawn(cameras.clone().sync());
        tokio::spawn(cameras.clone().schedule());
        cameras
    }

    fn new(base: String, password: &str, hub: Hub) -> Cameras {
        use base64::Engine;
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!("core:{password}"));
        Cameras {
            inner: Arc::new(Inner {
                base: base.trim_end_matches('/').to_owned(),
                hub,
                shots: Mutex::default(),
                tried: Mutex::default(),
                capturing: Mutex::default(),
                captures: Arc::new(Semaphore::new(MAX_CAPTURES)),
                put_lock: tokio::sync::Mutex::new(()),
                auth: format!("Basic {credentials}"),
                http: Client::builder(TokioExecutor::new()).build_http(),
                streams: Mutex::default(),
                wake: Notify::new(),
                kick: Notify::new(),
                viewers: Arc::new(Semaphore::new(MAX_VIEWERS)),
            }),
        }
    }

    pub fn replace(&self, entry: &str, plugin: &str, streams: Vec<(String, String)>) {
        let mut s = self.inner.streams.lock().unwrap();
        let old = s.owned.remove(entry).unwrap_or_default();
        let new: HashSet<&str> = streams.iter().map(|(e, _)| e.as_str()).collect();
        for entity in old.iter().filter(|e| !new.contains(e.as_str())) {
            s.urls.remove(entity);
            s.dirty.insert(entity.clone());
            self.inner.shots.lock().unwrap().remove(entity);
            self.inner.tried.lock().unwrap().remove(entity);
        }
        let mut owned = Vec::with_capacity(streams.len());
        for (entity, url) in streams {
            let source = (url, plugin.to_owned());
            if s.urls.get(&entity) != Some(&source) {
                self.inner.shots.lock().unwrap().remove(&entity);
                s.dirty.insert(entity.clone());
                s.urls.insert(entity.clone(), source);
            }
            owned.push(entity);
        }
        if !owned.is_empty() {
            s.owned.insert(entry.to_owned(), owned);
        }
        let changed = !s.dirty.is_empty();
        drop(s);
        if changed {
            self.inner.wake.notify_one();
        }
    }

    pub fn kick(&self) {
        self.inner.kick.notify_waiters();
    }

    pub fn touch(&self) {
        let mut s = self.inner.streams.lock().unwrap();
        let all: Vec<String> = s.urls.keys().chain(s.applied.keys()).cloned().collect();
        let notify = !all.is_empty();
        s.dirty.extend(all);
        drop(s);
        if notify {
            self.inner.wake.notify_one();
        }
    }

    fn wants_preload(&self, entity: &str, plugin: &str) -> bool {
        let device = entity.split_once('.').map_or(entity, |(d, _)| d);
        self.inner.hub.read(|s| always_on(s, device, plugin))
    }

    fn applied(&self, entity: &str) -> Applied {
        self.inner
            .streams
            .lock()
            .unwrap()
            .applied
            .get(entity)
            .cloned()
            .unwrap_or_default()
    }

    fn set_applied(&self, entity: &str, applied: &Applied) {
        let mut s = self.inner.streams.lock().unwrap();
        if *applied == Applied::default() {
            s.applied.remove(entity);
        } else {
            s.applied.insert(entity.to_owned(), applied.clone());
        }
    }

    pub fn has(&self, entity: &str) -> bool {
        self.inner.streams.lock().unwrap().urls.contains_key(entity)
    }

    fn source(&self, entity: &str) -> Option<(String, String)> {
        self.inner.streams.lock().unwrap().urls.get(entity).cloned()
    }

    async fn call(&self, method: Method, api: &str, query: String) -> anyhow::Result<Bytes> {
        let uri = format!("{}/api/{api}?{query}", self.inner.base);
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(AUTHORIZATION, &self.inner.auth)
            .body(Empty::new())?;
        let res = tokio::time::timeout(GO2RTC_TIMEOUT, self.inner.http.request(req)).await??;
        let status = res.status();
        let body = tokio::time::timeout(GO2RTC_TIMEOUT, res.into_body().collect()).await??;
        if status != StatusCode::OK {
            anyhow::bail!("go2rtc answered {status}");
        }
        Ok(body.to_bytes())
    }

    pub async fn capture(&self, entity: &str) -> anyhow::Result<()> {
        let source = self.source(entity).ok_or_else(|| anyhow::anyhow!("no stream"))?;
        if !enabled(&self.inner.hub, entity) {
            anyhow::bail!("turned off");
        }
        if !self.inner.capturing.lock().unwrap().insert(entity.to_owned()) {
            return Ok(());
        }
        let result = match self.inner.captures.clone().try_acquire_owned() {
            Ok(_permit) => self.grab(entity, source).await,
            Err(_) => Err(anyhow::anyhow!("too many captures")),
        };
        self.inner.capturing.lock().unwrap().remove(entity);
        result
    }

    async fn grab(&self, entity: &str, source: (String, String)) -> anyhow::Result<()> {
        let uri = format!(
            "{}/api/frame.jpeg?src={}&timeout={}s",
            self.inner.base,
            stream_name(entity),
            FRAME_TIMEOUT.as_secs() - 5
        );
        let req = Request::builder()
            .uri(uri)
            .header(AUTHORIZATION, &self.inner.auth)
            .body(Empty::new())?;
        let jpeg = tokio::time::timeout(FRAME_TIMEOUT, async {
            let res = self.inner.http.request(req).await?;
            if res.status() != StatusCode::OK {
                anyhow::bail!("go2rtc answered {}", res.status());
            }
            Limited::new(res.into_body(), MAX_JPEG)
                .collect()
                .await
                .map(|b| b.to_bytes())
                .map_err(|e| anyhow::anyhow!(e))
        })
        .await??;
        if !jpeg.starts_with(&[0xFF, 0xD8, 0xFF]) {
            anyhow::bail!("not a JPEG");
        }
        let streams = self.inner.streams.lock().unwrap();
        if streams.urls.get(entity) == Some(&source) && enabled(&self.inner.hub, entity) {
            let shot = Shot {
                jpeg,
                at: SystemTime::now(),
                taken: Instant::now(),
            };
            self.inner.shots.lock().unwrap().insert(entity.to_owned(), shot);
            self.inner
                .tried
                .lock()
                .unwrap()
                .insert(entity.to_owned(), Instant::now());
        }
        drop(streams);
        Ok(())
    }

    fn snapshot(&self, entity: &str) -> Option<(Bytes, SystemTime)> {
        self.inner
            .shots
            .lock()
            .unwrap()
            .get(entity)
            .map(|s| (s.jpeg.clone(), s.at))
    }

    fn fresh(&self, entity: &str) -> bool {
        self.inner
            .shots
            .lock()
            .unwrap()
            .get(entity)
            .is_some_and(|s| s.taken.elapsed() < VIEWER_SNAPSHOT_AGE)
    }

    fn due(&self) -> Vec<String> {
        let entities: Vec<(String, String)> = {
            let s = self.inner.streams.lock().unwrap();
            s.urls.iter().map(|(e, (_, p))| (e.clone(), p.clone())).collect()
        };
        let intervals: Vec<(String, Duration)> = self.inner.hub.read(|s| {
            entities
                .into_iter()
                .filter_map(|(entity, plugin)| {
                    let device = entity.split_once('.').map_or(entity.as_str(), |(d, _)| d);
                    let label = s.labels.get(device)?;
                    let minutes = label
                        .snapshot_minutes
                        .filter(|_| label.enabled && !s.disabled_plugins.contains(&plugin))?;
                    Some((entity, Duration::from_secs(u64::from(minutes) * 60)))
                })
                .collect()
        });
        let tried = self.inner.tried.lock().unwrap();
        intervals
            .into_iter()
            .filter(|(e, every)| tried.get(e).is_none_or(|t| t.elapsed() >= *every))
            .map(|(e, _)| e)
            .collect()
    }

    async fn schedule(self) {
        let mut tick = tokio::time::interval(SCHEDULE);
        loop {
            tick.tick().await;
            for entity in self.due() {
                self.inner.tried.lock().unwrap().insert(entity.clone(), Instant::now());
                if let Err(e) = self.capture(&entity).await {
                    tracing::info!(entity, error = %e, "camera snapshot failed");
                }
            }
        }
    }

    async fn preloads(&self) -> anyhow::Result<HashSet<String>> {
        let body = self.call(Method::GET, "preload", String::new()).await?;
        let names: HashMap<String, serde_json::Value> = serde_json::from_slice(&body)?;
        Ok(names.into_keys().collect())
    }

    async fn unpreload(&self, name: &str) -> anyhow::Result<()> {
        match self.call(Method::DELETE, "preload", format!("src={name}")).await {
            Ok(_) => Ok(()),
            Err(_) if !self.preloads().await?.contains(name) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn put(&self, entity: &str, force: bool) -> anyhow::Result<()> {
        let _serial = self.inner.put_lock.lock().await;
        let name = stream_name(entity);
        let source = self.source(entity);
        let preload = source
            .as_ref()
            .is_some_and(|(_, plugin)| self.wants_preload(entity, plugin));
        let url = source.map(|(url, _)| url);
        let mut now = self.applied(entity);
        let restream = force || now.url != url;
        if now.preload && (restream || !preload) {
            self.unpreload(&name).await?;
            now.preload = false;
            self.set_applied(entity, &now);
        }
        if restream {
            match &url {
                Some(url) => {
                    self.call(Method::PUT, "streams", format!("name={name}&src={}", encode(url)))
                        .await?
                }
                None => self.call(Method::DELETE, "streams", format!("src={name}")).await?,
            };
            now.url = url;
            self.set_applied(entity, &now);
        }
        if preload && !now.preload {
            self.call(Method::PUT, "preload", format!("src={name}")).await?;
            now.preload = true;
            self.set_applied(entity, &now);
        }
        Ok(())
    }

    async fn clear(&self) -> anyhow::Result<()> {
        for api in ["preload", "streams"] {
            let body = self.call(Method::GET, api, String::new()).await?;
            let names: HashMap<String, serde_json::Value> = serde_json::from_slice(&body)?;
            for name in names.keys() {
                self.call(Method::DELETE, api, format!("src={}", encode(name))).await?;
            }
        }
        Ok(())
    }

    async fn reconcile(&self) -> anyhow::Result<()> {
        let preloaded: Vec<String> = {
            let s = self.inner.streams.lock().unwrap();
            s.applied
                .iter()
                .filter(|(_, a)| a.preload)
                .map(|(e, _)| e.clone())
                .collect()
        };
        if preloaded.is_empty() {
            return Ok(());
        }
        let live = self.preloads().await?;
        let mut s = self.inner.streams.lock().unwrap();
        for entity in preloaded.into_iter().filter(|e| !live.contains(&stream_name(e))) {
            s.applied.remove(&entity);
            s.dirty.insert(entity);
        }
        Ok(())
    }

    async fn sync(self) {
        let mut delay = RETRY_MIN;
        while let Err(e) = self.clear().await {
            tracing::warn!(error = %e, "go2rtc unreachable; retrying");
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(RETRY_MAX);
        }
        delay = RETRY_MIN;
        loop {
            let dirty: Vec<String> = std::mem::take(&mut self.inner.streams.lock().unwrap().dirty)
                .into_iter()
                .collect();
            if dirty.is_empty() {
                if tokio::time::timeout(RECONCILE, self.inner.wake.notified())
                    .await
                    .is_err()
                    && let Err(e) = self.reconcile().await
                {
                    tracing::warn!(error = %e, "go2rtc preload check failed");
                }
                continue;
            }
            let mut failed = Vec::new();
            for entity in dirty {
                if let Err(e) = self.put(&entity, false).await {
                    tracing::warn!(entity, error = %e, "go2rtc stream registration failed");
                    failed.push(entity);
                }
            }
            if failed.is_empty() {
                delay = RETRY_MIN;
                continue;
            }
            self.inner.streams.lock().unwrap().dirty.extend(failed);
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(REGISTER_RETRY_MAX);
        }
    }

    fn ws_url(&self, entity: &str) -> String {
        let base = self.inner.base.replacen("http://", "ws://", 1);
        format!("{base}/api/ws?src={}", encode(&stream_name(entity)))
    }
}

#[derive(Serialize, Deserialize)]
struct Mse {
    #[serde(rename = "type")]
    kind: String,
    value: String,
}

pub async fn upgrade(
    user: AuthUser,
    State(state): State<AppState>,
    Path(entity): Path<String>,
    headers: HeaderMap,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    if user.via_cookie() && !auth::same_origin(&headers, &uri) {
        return Err(ApiError::Forbidden);
    }
    let cameras = state.cameras.clone().ok_or(ApiError::NotFound)?;
    let camera = state
        .hub
        .read(|s| s.entities.get(&entity).is_some_and(|e| e.kind == Kind::Camera));
    if !camera || !enabled(&state.hub, &entity) || !cameras.has(&entity) {
        return Err(ApiError::NotFound);
    }
    let permit = cameras
        .inner
        .viewers
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::Unavailable("too many camera streams".into()))?;
    let pool = state.pool.clone();
    let hub = state.hub.clone();
    let epoch = state.epoch.subscribe();
    Ok(ws.max_message_size(4 * 1024).on_upgrade(move |socket| {
        crate::app::until_restore(
            epoch,
            relay(socket, cameras, hub, entity, pool, user.credential, permit),
        )
    }))
}

fn enabled(hub: &Hub, entity: &str) -> bool {
    hub.read(|s| {
        s.entities
            .get(entity)
            .and_then(|e| s.devices.get(&e.device))
            .is_some_and(|d| d.enabled)
    })
}

type Upstream = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(cameras: &Cameras, entity: &str, codecs: &str) -> anyhow::Result<(Upstream, String)> {
    let config = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_MEDIA_FRAME))
        .max_frame_size(Some(MAX_MEDIA_FRAME));
    let mut request = cameras.ws_url(entity).into_client_request()?;
    request
        .headers_mut()
        .insert(AUTHORIZATION, HeaderValue::from_str(&cameras.inner.auth)?);
    let (mut upstream, _) = tokio::time::timeout(
        GO2RTC_TIMEOUT,
        tokio_tungstenite::connect_async_with_config(request, Some(config), false),
    )
    .await??;
    let hello = serde_json::to_string(&Mse {
        kind: "mse".into(),
        value: codecs.into(),
    })?;
    upstream.send(tungstenite::Message::text(hello)).await?;
    let reply = tokio::time::timeout(GO2RTC_TIMEOUT, async {
        while let Some(msg) = upstream.next().await {
            if let tungstenite::Message::Text(text) = msg? {
                return Ok(serde_json::from_str::<Mse>(&text)?);
            }
        }
        anyhow::bail!("go2rtc closed")
    })
    .await??;
    if reply.kind != "mse" || !valid_mime(&reply.value) {
        anyhow::bail!("go2rtc refused the stream");
    }
    Ok((upstream, reply.value))
}

async fn hello(socket: &mut WebSocket) -> Option<String> {
    let msg = tokio::time::timeout(HELLO_TIMEOUT, async {
        loop {
            match socket.recv().await? {
                Ok(Message::Text(text)) => return Some(text),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => continue,
            }
        }
    })
    .await
    .ok()??;
    let mse: Mse = serde_json::from_str(&msg).ok()?;
    (mse.kind == "mse" && valid_codecs(&mse.value)).then_some(mse.value)
}

async fn relay(
    mut socket: WebSocket,
    cameras: Cameras,
    hub: Hub,
    entity: String,
    pool: sqlx::SqlitePool,
    credential: Credential,
    _permit: OwnedSemaphorePermit,
) {
    let mut kicked = std::pin::pin!(cameras.inner.kick.notified());
    let Some(codecs) = hello(&mut socket).await else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let opened = match open(&cameras, &entity, &codecs).await {
        Ok(opened) => Ok(opened),
        Err(_) => match cameras.put(&entity, true).await {
            Ok(()) => open(&cameras, &entity, &codecs).await,
            Err(e) => Err(e),
        },
    };
    let (mut upstream, mime) = match opened {
        Ok(opened) if enabled(&hub, &entity) => opened,
        Ok((mut upstream, _)) => {
            let _ = tokio::time::timeout(SEND_TIMEOUT, upstream.close(None)).await;
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
        Err(e) => {
            tracing::info!(entity, error = %e, "camera stream unavailable");
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
    };
    let reply = serde_json::to_string(&Mse {
        kind: "mse".into(),
        value: mime,
    })
    .unwrap_or_default();
    if socket.send(Message::Text(Utf8Bytes::from(reply))).await.is_err() {
        return;
    }
    if !cameras.fresh(&entity) {
        let (cameras, entity) = (cameras.clone(), entity.clone());
        tokio::spawn(async move {
            if let Err(e) = cameras.capture(&entity).await {
                tracing::info!(entity, error = %e, "camera snapshot failed");
            }
        });
    }
    let mut revalidate = tokio::time::interval(REVALIDATE);
    revalidate.tick().await;
    loop {
        tokio::select! {
            () = &mut kicked => {
                if !enabled(&hub, &entity) {
                    break;
                }
                kicked.set(cameras.inner.kick.notified());
            },
            media = upstream.next() => match media {
                Some(Ok(tungstenite::Message::Binary(data))) => {
                    if !matches!(tokio::time::timeout(SEND_TIMEOUT, socket.send(Message::Binary(data))).await, Ok(Ok(()))) {
                        break;
                    }
                }
                Some(Ok(tungstenite::Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = revalidate.tick() => {
                if !enabled(&hub, &entity) || !auth::still_valid(&pool, &credential).await {
                    break;
                }
            }
        }
    }
    let _ = tokio::time::timeout(SEND_TIMEOUT, upstream.close(None)).await;
    let _ = tokio::time::timeout(SEND_TIMEOUT, socket.send(Message::Close(None))).await;
}

pub async fn snapshot(_: AuthUser, State(state): State<AppState>, Path(entity): Path<String>) -> ApiResult<Response> {
    let cameras = state.cameras.clone().ok_or(ApiError::NotFound)?;
    let camera = state
        .hub
        .read(|s| s.entities.get(&entity).is_some_and(|e| e.kind == Kind::Camera));
    if !camera || !enabled(&state.hub, &entity) {
        return Err(ApiError::NotFound);
    }
    let (jpeg, at) = cameras.snapshot(&entity).ok_or(ApiError::NotFound)?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "image/jpeg".to_owned()),
            (axum::http::header::CACHE_CONTROL, "no-store".to_owned()),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            (axum::http::header::LAST_MODIFIED, httpdate(at)),
        ],
        jpeg,
    )
        .into_response())
}

fn httpdate(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at)
        .map(|t| t.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_urls_must_point_at_the_entry_host() {
        let host: IpAddr = "192.168.1.40".parse().unwrap();
        assert!(valid_stream("rtsp://u:p%40x@192.168.1.40:554/stream1", host));
        assert!(valid_stream("rtsp://192.168.1.40/stream1", host));
        let hash = "A".repeat(64);
        assert!(valid_stream(
            &format!("tapo://admin:{hash}@192.168.1.40/?deviceId=0a1B"),
            host
        ));
        assert!(valid_stream(
            &format!("tapo://admin:{}@192.168.1.40", "B".repeat(32)),
            host
        ));
        for bad in [
            format!("tapo://admin:{hash}@192.168.1.41/?deviceId=0A1B"),
            format!("tapo://admin:{hash}@192.168.1.40?deviceId=0A1B"),
            format!("tapo://admin:{hash}@192.168.1.40/?deviceId=0A1B&subtype=1"),
            format!("tapo://admin:{hash}@192.168.1.40/?deviceId=0A1B&channel=0]"),
            format!("tapo://admin:{hash}@192.168.1.40/x?deviceId=0A1B"),
            format!("tapo://admin:{hash}@192.168.1.40/?deviceId=0A1B#media=video"),
            format!("tapo://user:{hash}@192.168.1.40/?deviceId=0A1B"),
            format!("tapo://admin:{}@192.168.1.40/", "a".repeat(64)),
            "tapo://cloud-password@192.168.1.40/".into(),
        ] {
            assert!(!valid_stream(&bad, host), "{bad}");
        }
        for bad in [
            "http://192.168.1.40/stream1",
            "kasa://u:p@192.168.1.40:19443/https/stream/mixed",
            "rtsp://u:p@192.168.1.41:554/stream1",
            "rtsp://u:p@evil.example@192.168.1.41/x",
            "rtsp://192.168.1.40.evil.example/x",
            "rtsp://u:p@192.168.1.40:554/stream1#backchannel=1",
            "rtsp://u:p@192.168.1.40:0/stream1",
            "rtsp://u:p@192.168.1.40:554/str eam1",
            "rtsp://192.168.1.40?x/stream1",
            "exec:ffmpeg rtsp://192.168.1.40/x",
        ] {
            assert!(!valid_stream(bad, host), "{bad}");
        }
        let v6: IpAddr = "fd00::1".parse().unwrap();
        assert!(valid_stream("rtsp://u:p@[fd00::1]:554/s", v6));
        assert!(!valid_stream("rtsp://8.8.8.8/s", "8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn names_are_opaque_and_stable() {
        assert_eq!(stream_name("a.camera"), stream_name("a.camera"));
        assert_ne!(stream_name("a.camera"), stream_name("b.camera"));
        assert!(stream_name("a.camera").bytes().all(|b| b.is_ascii_alphanumeric()));
    }

    #[test]
    fn codecs_and_mime_are_restricted() {
        assert!(valid_codecs("avc1.640029,hvc1.1.6.L153.B0,mp4a.40.2,opus"));
        assert!(!valid_codecs("avc1\"}"));
        assert!(valid_mime("video/mp4; codecs=\"avc1.640029\""));
        assert!(!valid_mime("a\nb"));
    }

    #[test]
    fn always_on_needs_the_label_and_an_enabled_plugin() {
        let mut s = Snapshot::default();
        assert!(!always_on(&s, "d", "tapo"));
        s.labels.insert(
            "d".into(),
            crate::model::Label {
                always_on: true,
                ..Default::default()
            },
        );
        assert!(always_on(&s, "d", "tapo"));
        s.disabled_plugins.insert("tapo".into());
        assert!(!always_on(&s, "d", "tapo"));
        s.disabled_plugins.clear();
        s.labels.get_mut("d").unwrap().enabled = false;
        assert!(!always_on(&s, "d", "tapo"));
    }

    #[tokio::test]
    async fn replace_tracks_changes_per_entry() {
        let c = Cameras::new("http://go2rtc:1984".into(), "pw", Hub::spawn(vec![]));
        c.replace("e1", "tapo", vec![("d.camera".into(), "rtsp://a".into())]);
        assert!(c.has("d.camera"));
        assert_eq!(c.inner.streams.lock().unwrap().dirty.drain().count(), 1);
        c.replace("e1", "tapo", vec![("d.camera".into(), "rtsp://a".into())]);
        assert!(c.inner.streams.lock().unwrap().dirty.is_empty());
        c.touch();
        assert_eq!(c.inner.streams.lock().unwrap().dirty.drain().count(), 1);
        c.replace("e1", "tapo", Vec::new());
        assert!(!c.has("d.camera"));
        assert_eq!(c.inner.streams.lock().unwrap().dirty.len(), 1);
        assert_eq!(
            c.ws_url("d.camera"),
            format!("ws://go2rtc:1984/api/ws?src={}", stream_name("d.camera"))
        );
    }
}
