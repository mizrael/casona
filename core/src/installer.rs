use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::http::header::{ETAG, HOST, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, LOCATION, USER_AGENT};
use axum::http::{Request, StatusCode};
use http_body_util::{BodyExt, Empty, Limited};
use hyper_rustls::{ConfigBuilderExt, FixedServerNameResolver, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use utoipa::ToSchema;

pub const MAX_FILE: usize = 64 * 1024;
const MAX_URL: usize = 2048;
const MAX_REPLY: u64 = 16 * 1024;
const MAX_REDIRECTS: usize = 3;
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_COUNT: u32 = 100_000;
const CODES: [&str; 20] = [
    "invalid_file",
    "not_pinned",
    "not_allowed",
    "reserved",
    "exists",
    "not_installed",
    "source_changed",
    "image_volumes",
    "not_prepared",
    "no_space",
    "pull_failed",
    "policy_failed",
    "busy",
    "limit",
    "internal",
    "not_release",
    "bad_signature",
    "not_newer",
    "throttled",
    "start_failed",
];
const REASONS: [&str; 7] = [
    "db_stale",
    "db_missing",
    "too_big",
    "timeout",
    "failed",
    "unavailable",
    "no_space",
];
const AUTHOR_HOSTS: [&str; 4] = ["github.com", "raw.githubusercontent.com", "gitlab.com", "codeberg.org"];

#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    Code(String),
    Unavailable,
    Timeout,
}

impl CallError {
    pub fn code(self) -> String {
        match self {
            CallError::Code(code) => code,
            CallError::Unavailable => "installer_unavailable".into(),
            CallError::Timeout => "timeout".into(),
        }
    }
}

pub struct Installer {
    socket: PathBuf,
    pub flows: Mutex<HashMap<String, crate::api::installs::Flow>>,
    pub notices: Mutex<HashMap<String, crate::notifications::Notice>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checked {
    pub id: String,
    pub image: String,
    pub digest: String,
    pub installed: bool,
    pub current_digest: Option<String>,
    pub compose: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepared {
    pub receipt: String,
    pub id: String,
    pub digest: String,
    pub scan: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Committed {
    pub id: String,
    pub digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    pub id: String,
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawState {
    installed: Vec<Installed>,
    scanner: String,
    #[serde(default)]
    updates: bool,
    built_in: Option<Vec<String>>,
    #[serde(default)]
    removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct InstallerState {
    pub installed: Vec<Installed>,
    pub scanner: Option<Database>,
    pub updates: bool,
    pub built_in: Option<Vec<String>>,
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Download,
    Scan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub stage: Stage,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseState {
    Fresh,
    Stale,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Database {
    pub built: Option<String>,
    pub state: DatabaseState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Finding {
    pub id: String,
    pub url: Option<String>,
    pub severity: Severity,
    pub package: String,
    pub version: String,
    pub fixed_in: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Scan {
    Scanned {
        db: Option<Database>,
        critical: u32,
        high: u32,
        medium: u32,
        low: u32,
        fixable: u32,
        top: Vec<Finding>,
    },
    NotScanned {
        reason: String,
        db: Option<Database>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDb {
    built: Option<String>,
    checked: Option<String>,
    state: DatabaseState,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFinding {
    id: String,
    url: Option<String>,
    severity: Severity,
    package: String,
    version: String,
    fixed_in: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScan {
    v: u8,
    result: String,
    reason: Option<String>,
    db: Option<RawDb>,
    critical: Option<u32>,
    high: Option<u32>,
    medium: Option<u32>,
    low: Option<u32>,
    fixable: Option<u32>,
    top: Option<Vec<RawFinding>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStatus {
    v: u8,
    db: RawDb,
}

impl Scan {
    pub fn clean(&self) -> bool {
        matches!(
            self,
            Scan::Scanned {
                critical: 0,
                high: 0,
                medium: 0,
                low: 0,
                ..
            }
        )
    }

    pub fn parse(text: &str) -> Scan {
        let failed = Scan::NotScanned {
            reason: "failed".into(),
            db: None,
        };
        let Ok(raw) = serde_json::from_str::<RawScan>(text) else {
            return failed;
        };
        if raw.v != 1 {
            return failed;
        }
        let db = raw.db.map(database);
        match raw.result.as_str() {
            "scanned" => {
                let (Some(critical), Some(high), Some(medium), Some(low), Some(fixable), Some(top)) =
                    (raw.critical, raw.high, raw.medium, raw.low, raw.fixable, raw.top)
                else {
                    return failed;
                };
                if [critical, high, medium, low, fixable].iter().any(|n| *n > MAX_COUNT) || top.len() > 5 {
                    return failed;
                }
                let top = top
                    .into_iter()
                    .map(|f| Finding {
                        id: token(f.id),
                        url: f.url.filter(|u| advisory_url(u)),
                        severity: f.severity,
                        package: token(f.package),
                        version: token(f.version),
                        fixed_in: f.fixed_in.map(token),
                    })
                    .collect();
                Scan::Scanned {
                    db,
                    critical,
                    high,
                    medium,
                    low,
                    fixable,
                    top,
                }
            }
            "not_scanned" => Scan::NotScanned {
                reason: raw
                    .reason
                    .filter(|r| REASONS.contains(&r.as_str()))
                    .unwrap_or_else(|| "failed".into()),
                db,
            },
            _ => failed,
        }
    }
}

fn database(raw: RawDb) -> Database {
    let _ = raw.checked;
    Database {
        built: raw
            .built
            .filter(|b| b.len() <= 40 && b.parse::<jiff::Timestamp>().is_ok()),
        state: raw.state,
    }
}

fn token(value: String) -> String {
    let ok = (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+:~@/-".contains(&b));
    if ok { value } else { "?".into() }
}

pub fn advisory_url(value: &str) -> bool {
    value.len() <= 256
        && url::Url::parse(value).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some_and(|h| !h.is_empty())
                && u.username().is_empty()
                && u.password().is_none()
        })
}

pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn valid_digest(digest: &str) -> bool {
    digest
        .strip_prefix("sha256:")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn valid_repository(image: &str) -> bool {
    (1..=255).contains(&image.len())
        && image.as_bytes()[0].is_ascii_alphanumeric()
        && image
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/:-".contains(&b))
}

fn valid_receipt(receipt: &str) -> bool {
    receipt.len() == 32
        && receipt
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Installer {
    pub fn new(socket: PathBuf) -> Self {
        Installer {
            socket,
            flows: Mutex::default(),
            notices: Mutex::default(),
        }
    }

    async fn call(&self, op: &str, arg: &str, body: &[u8], limit: Duration) -> Result<Value, CallError> {
        let exchange = async {
            let mut stream = tokio::net::UnixStream::connect(&self.socket)
                .await
                .map_err(|_| CallError::Unavailable)?;
            let mut request = format!("{op} {arg} {}\n", body.len()).into_bytes();
            request.extend_from_slice(body);
            stream.write_all(&request).await.map_err(|_| CallError::Unavailable)?;
            let mut line = Vec::new();
            let mut reader = BufReader::new(tokio::io::AsyncReadExt::take(stream, MAX_REPLY));
            reader
                .read_until(b'\n', &mut line)
                .await
                .map_err(|_| CallError::Unavailable)?;
            Ok::<_, CallError>(line)
        };
        let line = tokio::time::timeout(limit, exchange)
            .await
            .map_err(|_| CallError::Timeout)??;
        let mut reply: serde_json::Map<String, Value> =
            serde_json::from_slice(&line).map_err(|_| CallError::Code("internal".into()))?;
        match reply.remove("ok") {
            Some(Value::Bool(true)) => Ok(Value::Object(reply)),
            Some(Value::Bool(false)) => {
                let code = reply
                    .get("code")
                    .and_then(Value::as_str)
                    .filter(|c| CODES.contains(c))
                    .unwrap_or("internal");
                Err(CallError::Code(code.into()))
            }
            _ => Err(CallError::Code("internal".into())),
        }
    }

    fn typed<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, CallError> {
        serde_json::from_value(value).map_err(|_| CallError::Code("internal".into()))
    }

    pub async fn check(&self, file: &[u8]) -> Result<Checked, CallError> {
        let c: Checked = Self::typed(self.call("check", "-", file, Duration::from_secs(15)).await?)?;
        let current = c.current_digest.as_deref().is_none_or(valid_digest);
        let compose = c.compose.get("services").and_then(|s| s.get(&c.id)).is_some();
        if !valid_id(&c.id) || !valid_repository(&c.image) || !valid_digest(&c.digest) || !current || !compose {
            return Err(CallError::Code("internal".into()));
        }
        Ok(c)
    }

    pub async fn prepare(&self, update: bool, id: &str, file: &[u8]) -> Result<Prepared, CallError> {
        if !valid_id(id) {
            return Err(CallError::Code("internal".into()));
        }
        let op = if update { "upgrade" } else { "add" };
        let arg = format!("{op}:{id}");
        let p: Prepared = Self::typed(self.call("prepare", &arg, file, Duration::from_secs(660)).await?)?;
        if !valid_receipt(&p.receipt) || p.id != id || !valid_digest(&p.digest) {
            return Err(CallError::Code("internal".into()));
        }
        Ok(p)
    }

    pub async fn commit(&self, update: bool, receipt: &str, file: &[u8]) -> Result<Committed, CallError> {
        if !valid_receipt(receipt) {
            return Err(CallError::Code("not_prepared".into()));
        }
        let op = if update { "upgrade" } else { "add" };
        let c: Committed = Self::typed(self.call(op, receipt, file, Duration::from_secs(300)).await?)?;
        if !valid_id(&c.id) || !valid_digest(&c.digest) {
            return Err(CallError::Code("internal".into()));
        }
        Ok(c)
    }

    pub async fn discard(&self, receipt: &str) -> Result<(), CallError> {
        if !valid_receipt(receipt) {
            return Ok(());
        }
        self.call("discard", receipt, &[], Duration::from_secs(60))
            .await
            .map(|_| ())
    }

    pub async fn rollback(&self, id: &str) -> Result<(), CallError> {
        self.call("rollback", id, &[], Duration::from_secs(300))
            .await
            .map(|_| ())
    }

    pub async fn remove(&self, id: &str) -> Result<(), CallError> {
        self.by_id("remove", id).await
    }

    pub async fn reinstall(&self, id: &str) -> Result<(), CallError> {
        self.by_id("reinstall", id).await
    }

    async fn by_id(&self, op: &str, id: &str) -> Result<(), CallError> {
        if !valid_id(id) {
            return Err(CallError::Code("not_installed".into()));
        }
        self.call(op, id, &[], Duration::from_secs(300)).await.map(|_| ())
    }

    pub fn progress(&self, id: &str) -> Option<Progress> {
        if !valid_id(id) {
            return None;
        }
        let path = self.socket.parent()?.join("progress").join(format!("{id}.json"));
        let mut text = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(std::fs::File::open(path).ok()?, 256),
            &mut text,
        )
        .ok()?;
        serde_json::from_slice::<Progress>(&text)
            .ok()
            .filter(|p| p.percent.is_none_or(|n| n <= 100))
    }

    pub async fn state(&self) -> Result<InstallerState, CallError> {
        let raw: RawState = Self::typed(self.call("state", "-", &[], Duration::from_secs(15)).await?)?;
        let installed = raw
            .installed
            .into_iter()
            .filter(|i| valid_id(&i.id) && valid_digest(&i.digest))
            .map(|i| Installed {
                source: None,
                publisher: None,
                repository: None,
                installed_at: None,
                ..i
            })
            .collect();
        Ok(InstallerState {
            installed,
            scanner: scanner_status(&raw.scanner),
            updates: raw.updates,
            built_in: raw
                .built_in
                .map(|ids| ids.into_iter().filter(|id| valid_id(id)).collect()),
            removed: raw.removed.into_iter().filter(|id| valid_id(id)).collect(),
        })
    }

    pub async fn update(
        &self,
        version: crate::update::Version,
        signature: &[u8],
        bundle: &[u8],
    ) -> Result<(), CallError> {
        if ![256, 384, 512].contains(&signature.len()) {
            return Err(CallError::Code("bad_signature".into()));
        }
        let arg = format!("{}:v{version}", signature.len());
        self.call("update", &arg, &[signature, bundle].concat(), Duration::from_secs(3600))
            .await
            .map(|_| ())
    }

    pub fn update_status_path(&self) -> Option<PathBuf> {
        Some(self.socket.parent()?.join("update.json"))
    }
}

fn scanner_status(text: &str) -> Option<Database> {
    serde_json::from_str::<RawStatus>(text)
        .ok()
        .filter(|s| s.v == 1)
        .map(|s| database(s.db))
}

pub fn spawn_watch(installer: std::sync::Arc<Installer>, logs: crate::logs::Logs) {
    tokio::spawn(async move {
        let mut warned: Option<Instant> = None;
        tokio::time::sleep(Duration::from_secs(300)).await;
        loop {
            if let Ok(state) = installer.state().await {
                let message = match &state.scanner {
                    None => Some("Image scanner unavailable".to_owned()),
                    Some(Database {
                        state: DatabaseState::Fresh,
                        ..
                    }) => None,
                    Some(db) => Some(
                        match db.built.as_deref().and_then(|b| b.parse::<jiff::Timestamp>().ok()) {
                            Some(built) => format!(
                                "Vulnerability database is {} days old",
                                (jiff::Timestamp::now().as_second() - built.as_second()).max(0) / 86_400
                            ),
                            None => "Vulnerability database is missing".to_owned(),
                        },
                    ),
                };
                if let Some(message) = message
                    && warned.is_none_or(|at| at.elapsed() >= Duration::from_secs(86_400))
                {
                    logs.write(crate::logs::Log::new(
                        crate::logs::CORE,
                        crate::contract::LogLevel::Warning,
                        message,
                    ));
                    warned = Some(Instant::now());
                }
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}

pub fn author(source: &url::Url) -> String {
    let host = source.host_str().unwrap_or_default().to_ascii_lowercase();
    if AUTHOR_HOSTS.contains(&host.as_str())
        && let Some(first) = source.path_segments().and_then(|mut s| s.next())
        && (1..=100).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return first.to_owned();
    }
    host
}

pub fn publisher(repository: &str) -> String {
    let (registry, rest) = match repository.split_once('/') {
        Some((first, rest)) if first.contains(['.', ':']) || first == "localhost" => (first, rest),
        _ => ("docker.io", repository),
    };
    let owner = rest.split_once('/').map_or("library", |(owner, _)| owner);
    match registry {
        "docker.io" if owner == "library" => "docker.io".into(),
        "ghcr.io" | "docker.io" | "quay.io" | "registry.gitlab.com" | "codeberg.org" => owner.into(),
        _ => format!("{registry}/{owner}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    InvalidUrl,
    Blocked,
    Failed,
    TooLarge,
}

impl FetchError {
    pub fn code(self) -> &'static str {
        match self {
            FetchError::InvalidUrl => "invalid_url",
            FetchError::Blocked => "blocked_address",
            FetchError::Failed => "fetch_failed",
            FetchError::TooLarge => "too_large",
        }
    }
}

pub struct Fetched {
    pub source: url::Url,
    pub body: Option<Vec<u8>>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub fn check_url(value: &str) -> Result<url::Url, FetchError> {
    if value.len() > MAX_URL {
        return Err(FetchError::InvalidUrl);
    }
    let url = url::Url::parse(value).map_err(|_| FetchError::InvalidUrl)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.host().is_none()
    {
        return Err(FetchError::InvalidUrl);
    }
    Ok(url)
}

pub fn allowed(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast())
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

pub fn public(ip: IpAddr) -> bool {
    if !allowed(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private() || (a == 100 && (64..128).contains(&b)) || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(
            || (v6.segments()[0] & 0xfe00) != 0xfc00 && v6.segments()[..2] != [0x2001, 0x0db8],
            |v4| public(IpAddr::V4(v4)),
        ),
    }
}

pub struct Policy {
    pub hosts: &'static [&'static str],
    pub max_body: usize,
    pub timeout: Duration,
}

const ANY_HOST: Policy = Policy {
    hosts: &[],
    max_body: MAX_FILE,
    timeout: FETCH_TIMEOUT,
};

impl Policy {
    fn permits(&self, url: &url::Url) -> bool {
        self.hosts.is_empty() || (url.port().is_none() && url.host_str().is_some_and(|h| self.hosts.contains(&h)))
    }

    fn address(&self, ip: IpAddr) -> bool {
        if self.hosts.is_empty() { allowed(ip) } else { public(ip) }
    }
}

async fn resolve(url: &url::Url, policy: &Policy) -> Result<SocketAddr, FetchError> {
    let port = url.port_or_known_default().ok_or(FetchError::InvalidUrl)?;
    let addresses: Vec<SocketAddr> = match url.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        Some(url::Host::Domain(name)) => tokio::net::lookup_host((name, port))
            .await
            .map_err(|_| FetchError::Failed)?
            .collect(),
        None => return Err(FetchError::InvalidUrl),
    };
    addresses
        .into_iter()
        .find(|a| policy.address(a.ip()))
        .ok_or(FetchError::Blocked)
}

type Https = hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>;

async fn hop(
    url: &url::Url,
    conditional: Option<(&Option<String>, &Option<String>)>,
    policy: &Policy,
) -> Result<(Client<Https, Empty<Bytes>>, Request<Empty<Bytes>>), FetchError> {
    if !policy.permits(url) {
        return Err(FetchError::Blocked);
    }
    let address = resolve(url, policy).await?;
    let host = url.host_str().ok_or(FetchError::InvalidUrl)?;
    let name = ServerName::try_from(host.trim_start_matches('[').trim_end_matches(']').to_owned())
        .map_err(|_| FetchError::InvalidUrl)?;
    let tls = ClientConfig::builder_with_provider(crate::tls::provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| FetchError::Failed)?
        .try_with_platform_verifier()
        .map_err(|_| FetchError::Failed)?
        .with_no_client_auth();
    let https = HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_only()
        .with_server_name_resolver(FixedServerNameResolver::new(name))
        .enable_http1()
        .build();
    let client: Client<_, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build(https);
    let path = match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_owned(),
    };
    let authority = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let mut request = Request::get(format!("https://{address}{path}"))
        .header(HOST, authority)
        .header(USER_AGENT, "casona");
    if let Some((etag, modified)) = conditional {
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        if let Some(modified) = modified {
            request = request.header(IF_MODIFIED_SINCE, modified);
        }
    }
    let request = request.body(Empty::new()).map_err(|_| FetchError::InvalidUrl)?;
    Ok((client, request))
}

fn header(headers: &axum::http::HeaderMap, name: axum::http::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() <= 256)
        .map(str::to_owned)
}

pub async fn fetch(url: &str, conditional: Option<(&Option<String>, &Option<String>)>) -> Result<Fetched, FetchError> {
    fetch_with(url, conditional, &ANY_HOST).await
}

pub async fn fetch_with(
    url: &str,
    conditional: Option<(&Option<String>, &Option<String>)>,
    policy: &Policy,
) -> Result<Fetched, FetchError> {
    let mut current = check_url(url)?;
    let run = async {
        for _ in 0..=MAX_REDIRECTS {
            let (client, request) = hop(&current, conditional, policy).await?;
            let response = client.request(request).await.map_err(|_| FetchError::Failed)?;
            let status = response.status();
            if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .filter(|v| v.len() <= MAX_URL)
                    .ok_or(FetchError::Failed)?;
                let next = current.join(location).map_err(|_| FetchError::InvalidUrl)?;
                current = check_url(next.as_str())?;
                continue;
            }
            let etag = header(response.headers(), ETAG);
            let last_modified = header(response.headers(), LAST_MODIFIED);
            if status == StatusCode::NOT_MODIFIED && conditional.is_some() {
                return Ok(Fetched {
                    source: current.clone(),
                    body: None,
                    etag,
                    last_modified,
                });
            }
            if status != StatusCode::OK {
                return Err(FetchError::Failed);
            }
            let body = Limited::new(response.into_body(), policy.max_body)
                .collect()
                .await
                .map_err(|e| {
                    if e.is::<http_body_util::LengthLimitError>() {
                        FetchError::TooLarge
                    } else {
                        FetchError::Failed
                    }
                })?
                .to_bytes();
            return Ok(Fetched {
                source: current.clone(),
                body: Some(body.to_vec()),
                etag,
                last_modified,
            });
        }
        Err(FetchError::Failed)
    };
    tokio::time::timeout(policy.timeout, run)
        .await
        .map_err(|_| FetchError::Failed)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_keeps_only_safe_values() {
        let text = r#"{"v":1,"result":"scanned","db":{"built":"2026-12-16T00:00:00Z","checked":"2026-12-16T01:00:00Z","state":"fresh"},
            "critical":1,"high":0,"medium":0,"low":0,"fixable":1,
            "top":[{"id":"CVE-2024-5535","url":"https://nvd.nist.gov/vuln/detail/CVE-2024-5535","severity":"critical","package":"openssl","version":"3.0.2","fixed_in":"3.0.15"},
                   {"id":"<script>","url":"javascript:alert(1)","severity":"low","package":"a b","version":"1","fixed_in":null},
                   {"id":"GHSA-1","url":"https://user:pw@example.com/x","severity":"low","package":"p","version":"1","fixed_in":null}]}"#;
        let Scan::Scanned { top, critical, db, .. } = Scan::parse(text) else {
            panic!("expected scanned");
        };
        assert_eq!(critical, 1);
        assert_eq!(db.unwrap().state, DatabaseState::Fresh);
        assert_eq!(
            top[0].url.as_deref(),
            Some("https://nvd.nist.gov/vuln/detail/CVE-2024-5535")
        );
        assert_eq!(
            (top[1].id.as_str(), top[1].url.as_deref(), top[1].package.as_str()),
            ("?", None, "?")
        );
        assert_eq!(top[2].url, None);
    }

    #[test]
    fn anything_unexpected_is_not_scanned() {
        for text in [
            "",
            r#"{"v":2,"result":"scanned"}"#,
            r#"{"v":1,"result":"scanned","critical":1}"#,
            r#"{"v":1,"result":"scanned","critical":100001,"high":0,"medium":0,"low":0,"fixable":0,"top":[]}"#,
            r#"{"v":1,"result":"scanned","critical":0,"high":0,"medium":0,"low":0,"fixable":0,"top":[],"extra":1}"#,
            r#"{"v":1,"result":"not_scanned","reason":"<b>"}"#,
        ] {
            assert_eq!(
                Scan::parse(text),
                Scan::NotScanned {
                    reason: "failed".into(),
                    db: None
                },
                "{text}"
            );
        }
        let clean = r#"{"v":1,"result":"scanned","critical":0,"high":0,"medium":0,"low":0,"fixable":0,"top":[]}"#;
        assert!(Scan::parse(clean).clean());
        let low = r#"{"v":1,"result":"scanned","critical":0,"high":0,"medium":0,"low":1,"fixable":0,"top":[]}"#;
        assert!(!Scan::parse(low).clean());
    }

    #[test]
    fn urls_must_be_plain_https() {
        assert!(check_url("https://example.com/hello/compose.yml").is_ok());
        for bad in [
            "http://example.com/a.yml",
            "https://user@example.com/a.yml",
            "https://example.com/a.yml#x",
            "file:///etc/passwd",
            "https://exa mple.com/a.yml",
        ] {
            assert_eq!(check_url(bad).err(), Some(FetchError::InvalidUrl), "{bad}");
        }
        assert!(check_url(&format!("https://example.com/{}", "a".repeat(2100))).is_err());
    }

    #[test]
    fn local_and_special_addresses_are_refused() {
        for ip in [
            "127.0.0.1",
            "169.254.169.254",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::",
        ] {
            assert!(!allowed(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["192.0.2.10", "10.0.0.2", "2001:db8::1", "fd00::1"] {
            assert!(allowed(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn update_downloads_need_public_addresses_and_listed_hosts() {
        for ip in [
            "10.0.0.2",
            "192.168.1.1",
            "172.16.0.1",
            "100.64.0.1",
            "198.18.0.1",
            "fd00::1",
            "2001:db8::1",
            "127.0.0.1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["140.82.112.3", "2606:50c0:8000::153"] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
        let policy = Policy {
            hosts: &["github.com"],
            max_body: 1,
            timeout: Duration::from_secs(1),
        };
        let permits = |u: &str| policy.permits(&url::Url::parse(u).unwrap());
        assert!(permits("https://github.com/a"));
        assert!(permits("https://GitHub.com:443/a"));
        assert!(!permits("https://github.com:8443/a"));
        assert!(!permits("https://evil.github.com/a"));
        assert!(!permits("https://example.com/a"));
    }

    #[test]
    fn progress_is_read_strictly_from_the_installer_volume() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("progress")).unwrap();
        let installer = Installer::new(dir.path().join("sock"));
        let write = |text: &str| std::fs::write(dir.path().join("progress/demo.json"), text).unwrap();
        write(r#"{"stage":"download","percent":43}"#);
        assert_eq!(
            installer.progress("demo"),
            Some(Progress {
                stage: Stage::Download,
                percent: Some(43)
            })
        );
        write(r#"{"stage":"scan","percent":null}"#);
        assert_eq!(installer.progress("demo").map(|p| p.stage), Some(Stage::Scan));
        for bad in [
            r#"{"stage":"download","percent":101}"#,
            r#"{"stage":"x"}"#,
            r#"{"stage":"scan","percent":null,"x":1}"#,
        ] {
            write(bad);
            assert_eq!(installer.progress("demo"), None, "{bad}");
        }
        assert_eq!(installer.progress("../demo"), None);
    }

    #[test]
    fn publisher_is_the_image_owner_with_its_registry_when_not_well_known() {
        assert_eq!(publisher("ghcr.io/acme/weather"), "acme");
        assert_eq!(publisher("acme/weather"), "acme");
        assert_eq!(publisher("docker.io/library/alpine"), "docker.io");
        assert_eq!(publisher("alpine"), "docker.io");
        assert_eq!(
            publisher("registry.example.com:5000/acme/weather"),
            "registry.example.com:5000/acme"
        );
    }

    #[test]
    fn author_is_the_owner_on_code_hosts_else_the_host() {
        let author = |u: &str| author(&url::Url::parse(u).unwrap());
        assert_eq!(
            author("https://raw.githubusercontent.com/acme/hello/main/compose.yml"),
            "acme"
        );
        assert_eq!(author("https://GitHub.com/acme/hello"), "acme");
        assert_eq!(author("https://codeberg.org/"), "codeberg.org");
        assert_eq!(author("https://example.com/acme/compose.yml"), "example.com");
    }
}
