use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use utoipa::ToSchema;

use crate::about::{self, About};
use crate::cameras::{Cameras, valid_stream};
use crate::contract::{
    CommandRequest, DevicesMessage, EntryUpdateRequest, EventMessage, LogLevel, LogMessage, MAX_TEXT, Manifest, Reason,
    Reply, SetupRequest, StartRequest, StateMessage, StopRequest, valid_modes, valid_sources, valid_state,
};
use crate::entries::{Entries, Entry};
use crate::logs::{Log, Logs, PluginStatus, WITHHELD, clean};
use crate::model::{Device, Entity, Kind, device_id, entity_id, new_event, now_ms, valid_key};
use crate::state::{Hub, Update};

pub const COMMAND_SENT: &str = "command.sent";
const START_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_AFTER: Duration = Duration::from_secs(30);
const COMMAND_MEMORY: Duration = Duration::from_secs(60);
const MAX_EVENT_DATA: usize = 16 * 1024;
const MAX_ENTRY_DATA: usize = 64 * 1024;
const MAX_BUFFERED: usize = 4096;
const MAX_PENDING: usize = 1024;
const MAX_PLUGIN_PENDING: usize = 256;
const MAX_DEVICES: usize = 1024;
const MAX_ENTITIES: usize = 256;
const MAX_LOG_PAYLOAD: usize = 6 * 1024;
const RESERVED_PLUGINS: [&str; 8] = [
    "core",
    "state",
    "device",
    "command",
    "plugin",
    "user",
    "discovery",
    "assistant",
];

pub fn valid_plugin_id(id: &str) -> bool {
    valid_key(id) && !RESERVED_PLUGINS.contains(&id)
}

fn valid_request_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub topic: String,
    pub payload: Vec<u8>,
    pub correlation: Option<String>,
    pub response_topic: Option<String>,
    pub expiry: Option<u32>,
    pub retain: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RequestError {
    NotReady(String),
    Invalid(String),
    Disabled,
    Timeout,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PluginInfo {
    pub id: String,
    pub online: bool,
    pub version: Option<String>,
    #[schema(value_type = Object)]
    pub setup: Option<Value>,
    pub events: Vec<String>,
    pub oauth_portal: Option<String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub logo: bool,
}

pub struct SetupInput {
    pub plugin: String,
    pub data: Value,
    pub context: Value,
    pub first: bool,
    pub callback: String,
}

pub fn https_url(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|u| u.scheme() == "https" && u.host().is_some())
}

type ReplyTx = oneshot::Sender<Result<Reply, RequestError>>;
type UpdateTx = oneshot::Sender<Result<(), UpdateError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    NotFound,
    Off,
    NotReady,
    Busy,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryStatus {
    Starting,
    Ready,
    Down,
    Off,
}

pub enum Input {
    Connected,
    Disconnected,
    Overloaded(String, tokio::sync::OwnedSemaphorePermit),
    Inbound {
        topic: String,
        payload: Vec<u8>,
        permit: tokio::sync::OwnedSemaphorePermit,
    },
    Message {
        topic: String,
        payload: Vec<u8>,
    },
    Command {
        entity: String,
        name: String,
        data: Value,
        voice_confirmed: Option<bool>,
        source: String,
        cause: Option<String>,
        depth: u32,
        reply: ReplyTx,
    },
    Setup(SetupInput, ReplyTx),
    EntryAdded(Entry),
    EntryRemoved(String),
    Update {
        plugin: String,
        entry: String,
        data: Value,
        reply: UpdateTx,
    },
    StopAll(oneshot::Sender<bool>),
    SetEnabled {
        plugin: String,
        enabled: bool,
        reply: oneshot::Sender<Option<anyhow::Result<bool>>>,
    },
    Refresh(String),
    ReplaceDisabled(HashSet<String>, oneshot::Sender<()>),
    List(oneshot::Sender<Vec<PluginInfo>>),
    Logo(String, oneshot::Sender<Option<Arc<[u8]>>>),
    Statuses(oneshot::Sender<HashMap<String, EntryStatus>>),
    Online(oneshot::Sender<Vec<String>>),
    Expired(String),
    Retry(String),
    Forget(String),
    Shutdown,
}

#[derive(Clone)]
pub struct Plugins {
    tx: mpsc::Sender<Input>,
}

impl Plugins {
    pub async fn spawn(
        hub: Hub,
        entries: Entries,
        out: mpsc::Sender<Outgoing>,
        tx: mpsc::Sender<Input>,
        rx: mpsc::Receiver<Input>,
        cameras: Option<Cameras>,
        logs: Logs,
    ) -> anyhow::Result<Plugins> {
        let known: HashMap<_, _> = entries
            .list()
            .await?
            .into_iter()
            .map(|e| {
                (
                    e.id,
                    EntryState {
                        plugin: e.plugin,
                        phase: Phase::Idle,
                        host: None,
                        error: None,
                    },
                )
            })
            .collect();
        let statuses = logs.plugin_statuses().await?;
        let disabled = entries.disabled_plugins().await?;
        hub.send(Update::DisabledPlugins(disabled.clone())).await?;
        for entry in known.values() {
            hub.metrics.status(&entry.plugin, false);
        }
        let actor = Actor {
            hub,
            store: entries,
            out,
            inputs: tx.clone(),
            connected: false,
            plugins: BTreeMap::new(),
            entries: known,
            pending: HashMap::new(),
            commands: HashMap::new(),
            chains: HashMap::new(),
            kinds: HashMap::new(),
            cameras,
            stopping: HashSet::new(),
            statuses,
            logs,
            barrier: None,
            disabled,
        };
        tokio::spawn(actor.run(rx));
        Ok(Plugins { tx })
    }

    pub fn sender(&self) -> mpsc::Sender<Input> {
        self.tx.clone()
    }

    async fn ask(&self, make: impl FnOnce(ReplyTx) -> Input) -> Result<Reply, RequestError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(make(reply))
            .await
            .map_err(|_| RequestError::NotReady("plugins stopped".into()))?;
        rx.await.unwrap_or(Err(RequestError::Timeout))
    }

    pub async fn command(
        &self,
        entity: String,
        name: String,
        data: Value,
        source: String,
        cause: Option<String>,
        depth: u32,
    ) -> Result<Reply, RequestError> {
        self.ask(|reply| Input::Command {
            entity,
            name,
            data,
            voice_confirmed: None,
            source,
            cause,
            depth,
            reply,
        })
        .await
    }

    pub(crate) async fn voice_command(
        &self,
        action: &crate::assistant::VoiceAction,
        source: String,
        confirmed: bool,
    ) -> Result<Reply, RequestError> {
        self.ask(|reply| Input::Command {
            entity: action.entity.clone(),
            name: action.command.clone(),
            data: action.data.clone(),
            voice_confirmed: Some(confirmed),
            source,
            cause: None,
            depth: 0,
            reply,
        })
        .await
    }

    pub async fn setup(&self, request: SetupInput) -> Result<Reply, RequestError> {
        self.ask(|reply| Input::Setup(request, reply)).await
    }

    pub async fn shutdown(&self) {
        let _ = self.tx.send(Input::Shutdown).await;
    }

    pub async fn entry_added(&self, entry: Entry) {
        let _ = self.tx.send(Input::EntryAdded(entry)).await;
    }

    pub async fn entry_removed(&self, id: String) {
        let _ = self.tx.send(Input::EntryRemoved(id)).await;
    }

    pub async fn forget(&self, plugin: String) {
        let _ = self.tx.send(Input::Forget(plugin)).await;
    }

    pub async fn update(&self, plugin: String, entry: String, data: Value) -> Result<(), UpdateError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Input::Update {
                plugin,
                entry,
                data,
                reply,
            })
            .await
            .map_err(|_| UpdateError::NotReady)?;
        rx.await.unwrap_or(Err(UpdateError::Failed))
    }

    pub async fn stop_all(&self) -> bool {
        let (done, rx) = oneshot::channel();
        if self.tx.send(Input::StopAll(done)).await.is_err() {
            return false;
        }
        tokio::time::timeout(STOP_TIMEOUT + Duration::from_secs(5), rx)
            .await
            .is_ok_and(|r| r.unwrap_or(false))
    }

    pub async fn set_enabled(&self, plugin: String, enabled: bool) -> Option<anyhow::Result<bool>> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Input::SetEnabled { plugin, enabled, reply }).await.ok()?;
        rx.await.ok()?
    }

    pub async fn refresh(&self, entry: String) {
        let _ = self.tx.send(Input::Refresh(entry)).await;
    }

    pub async fn replace_disabled(&self, plugins: HashSet<String>) {
        let (done, rx) = oneshot::channel();
        if self.tx.send(Input::ReplaceDisabled(plugins, done)).await.is_ok() {
            let _ = rx.await;
        }
    }

    pub async fn list(&self) -> Vec<PluginInfo> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Input::List(reply)).await.is_err() {
            return Vec::new();
        }
        rx.await.unwrap_or_default()
    }

    pub async fn logo(&self, plugin: &str) -> Option<Arc<[u8]>> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(Input::Logo(plugin.to_owned(), reply)).await.ok()?;
        rx.await.ok().flatten()
    }

    pub async fn statuses(&self) -> HashMap<String, EntryStatus> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Input::Statuses(reply)).await.is_err() {
            return HashMap::new();
        }
        rx.await.unwrap_or_default()
    }

    pub async fn online(&self) -> Vec<String> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Input::Online(reply)).await.is_err() {
            return Vec::new();
        }
        rx.await.unwrap_or_default()
    }
}

#[derive(Default)]
struct Plugin {
    manifest: Option<Manifest>,
    about: About,
    setup: Option<jsonschema::Validator>,
    events: HashMap<String, jsonschema::Validator>,
    online: bool,
}

enum Phase {
    Idle,
    Starting { request: String, buffer: Vec<Buffered> },
    Ready,
    Updating { data: Value, reply: UpdateTx },
}

enum Buffered {
    Devices(DevicesMessage),
    State(StateMessage),
}

struct EntryState {
    plugin: String,
    phase: Phase,
    host: Option<IpAddr>,
    error: Option<String>,
}

enum Waiter {
    Start(String),
    Stop(String),
    Reply(ReplyTx),
    Command {
        reply: ReplyTx,
        entry: String,
        name: String,
        device: (String, String),
        details: Value,
    },
}

struct Pending {
    plugin: String,
    waiter: Waiter,
}

struct Barrier {
    waiting: HashSet<(String, String)>,
    ok: bool,
    done: oneshot::Sender<bool>,
}

struct Actor {
    hub: Hub,
    store: Entries,
    out: mpsc::Sender<Outgoing>,
    inputs: mpsc::Sender<Input>,
    connected: bool,
    plugins: BTreeMap<String, Plugin>,
    entries: HashMap<String, EntryState>,
    pending: HashMap<String, Pending>,
    commands: HashMap<String, (u32, Instant)>,
    chains: HashMap<String, (String, u32, Instant)>,
    kinds: HashMap<String, HashMap<String, Kind>>,
    cameras: Option<Cameras>,
    stopping: HashSet<(String, String)>,
    statuses: HashMap<String, PluginStatus>,
    logs: Logs,
    barrier: Option<Barrier>,
    disabled: HashSet<String>,
}

pub fn compile(schema: &Value) -> Result<jsonschema::Validator, String> {
    jsonschema::options()
        .with_pattern_options(jsonschema::PatternOptions::regex())
        .build(schema)
        .map_err(|e| e.to_string())
}

pub type ParsedManifest = (Manifest, jsonschema::Validator, HashMap<String, jsonschema::Validator>);

pub fn parse_manifest(payload: &[u8]) -> Result<ParsedManifest, String> {
    let m = serde_json::from_slice::<Manifest>(payload).map_err(|e| e.to_string())?;
    if m.oauth.as_ref().is_some_and(|o| !https_url(&o.portal)) {
        return Err("oauth portal must be an https URL".into());
    }
    let setup = compile(&m.setup).map_err(|e| format!("setup: {e}"))?;
    let mut events = HashMap::new();
    for (name, schema) in &m.events {
        if !valid_key(name) {
            return Err(format!("invalid event name {name}"));
        }
        events.insert(name.clone(), compile(schema).map_err(|e| format!("event {name}: {e}"))?);
    }
    Ok((m, setup, events))
}

fn request_id() -> String {
    uuid::Uuid::now_v7().simple().to_string()
}

fn after(input: Input, delay: Duration, tx: mpsc::Sender<Input>) {
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        let _ = tx.send(input).await;
    });
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::Receiver<Input>) {
        while let Some(input) = rx.recv().await {
            if matches!(input, Input::Shutdown) {
                return;
            }
            self.handle(input).await;
        }
    }

    async fn handle(&mut self, input: Input) {
        match input {
            Input::Connected => self.connected = true,
            Input::Disconnected => self.disconnected().await,
            Input::Overloaded(plugin, _permit) => {
                let ids: Vec<_> = self
                    .entries
                    .iter()
                    .filter(|(_, e)| e.plugin == plugin && !matches!(e.phase, Phase::Idle))
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in ids {
                    self.entry_down(&id).await;
                    after(Input::Retry(id), RETRY_AFTER, self.inputs.clone());
                }
            }
            Input::Inbound {
                topic,
                payload,
                permit: _permit,
            } => self.message(&topic, &payload).await,
            Input::Message { topic, payload } => self.message(&topic, &payload).await,
            Input::Command {
                entity,
                name,
                data,
                voice_confirmed,
                source,
                cause,
                depth,
                reply,
            } => {
                self.command(entity, name, data, source, cause, depth, voice_confirmed, reply)
                    .await
            }
            Input::Setup(input, reply) => self.setup(input, reply),
            Input::EntryAdded(entry) => {
                let plugin = entry.plugin.clone();
                self.entries.insert(
                    entry.id.clone(),
                    EntryState {
                        plugin: plugin.clone(),
                        phase: Phase::Idle,
                        host: None,
                        error: None,
                    },
                );
                if self.plugin_up(&plugin) {
                    self.start(&entry.id).await;
                }
            }
            Input::EntryRemoved(id) => self.entry_removed(id).await,
            Input::Update {
                plugin,
                entry,
                data,
                reply,
            } => self.update(plugin, entry, data, reply).await,
            Input::StopAll(done) => self.stop_all(done).await,
            Input::SetEnabled { plugin, enabled, reply } => {
                let _ = reply.send(self.set_enabled(plugin, enabled).await);
            }
            Input::Refresh(entry) => {
                let refresh = self.entries.get(&entry).is_some_and(|e| {
                    matches!(e.phase, Phase::Ready) && self.plugin_up(&e.plugin) && !self.disabled.contains(&e.plugin)
                });
                if refresh {
                    self.start(&entry).await;
                }
            }
            Input::ReplaceDisabled(plugins, done) => {
                self.disabled = plugins;
                let _ = self.hub.send(Update::DisabledPlugins(self.disabled.clone())).await;
                let _ = done.send(());
            }
            Input::Logo(plugin, reply) => {
                let _ = reply.send(self.plugins.get(&plugin).and_then(|p| p.about.logo.clone()));
            }
            Input::List(reply) => {
                let _ = reply.send(self.list());
            }
            Input::Statuses(reply) => {
                let statuses = self
                    .entries
                    .iter()
                    .map(|(id, e)| {
                        let status = match e.phase {
                            _ if self.disabled.contains(&e.plugin) => EntryStatus::Off,
                            Phase::Ready => EntryStatus::Ready,
                            Phase::Starting { .. } if e.error.is_none() => EntryStatus::Starting,
                            Phase::Updating { .. } => EntryStatus::Starting,
                            _ => EntryStatus::Down,
                        };
                        (id.clone(), status)
                    })
                    .collect();
                let _ = reply.send(statuses);
            }
            Input::Online(reply) => {
                let online = self
                    .plugins
                    .keys()
                    .filter(|p| self.plugin_up(p) && !self.disabled.contains(*p))
                    .cloned()
                    .collect();
                let _ = reply.send(online);
            }
            Input::Expired(id) => self.expired(id).await,
            Input::Forget(plugin) => self.forget(&plugin).await,
            Input::Retry(entry) => {
                let retry = self
                    .entries
                    .get(&entry)
                    .is_some_and(|e| matches!(e.phase, Phase::Idle) && self.plugin_up(&e.plugin));
                if retry {
                    self.start(&entry).await;
                }
            }
            Input::Shutdown => {}
        }
    }

    fn plugin_up(&self, plugin: &str) -> bool {
        self.connected && self.plugins.get(plugin).is_some_and(|p| p.online)
    }

    fn list(&self) -> Vec<PluginInfo> {
        let mut ids: Vec<&String> = self.plugins.keys().collect();
        for e in self.entries.values() {
            if !self.plugins.contains_key(&e.plugin) {
                ids.push(&e.plugin);
            }
        }
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .map(|id| {
                let p = self.plugins.get(id);
                let manifest = p.and_then(|p| p.manifest.as_ref());
                let about = p.map(|p| p.about.clone()).unwrap_or_default();
                PluginInfo {
                    id: id.clone(),
                    online: self.plugin_up(id),
                    version: about.version,
                    setup: manifest.map(|m| m.setup.clone()),
                    events: manifest.map(|m| m.events.keys().cloned().collect()).unwrap_or_default(),
                    oauth_portal: manifest.and_then(|m| m.oauth.as_ref()).map(|o| o.portal.clone()),
                    enabled: !self.disabled.contains(id),
                    author: about.author,
                    license: about.license,
                    homepage: about.homepage,
                    logo: about.logo.is_some(),
                }
            })
            .collect()
    }

    fn publish(&self, topic: String, body: &impl Serialize, correlation: Option<String>) {
        if self.out.capacity() <= 128
            || self
                .out
                .try_send(Outgoing {
                    topic,
                    payload: serde_json::to_vec(body).unwrap_or_default(),
                    correlation,
                    response_topic: None,
                    expiry: None,
                    retain: false,
                })
                .is_err()
        {
            tracing::warn!("plugin reply queue full");
        }
    }

    fn busy(&self, plugin: &str) -> bool {
        self.out.is_closed()
            || self.out.capacity() == 0
            || self.pending.len() >= MAX_PENDING
            || self.pending.values().filter(|p| p.plugin == plugin).count() >= MAX_PLUGIN_PENDING
    }

    fn request(
        &mut self,
        plugin: &str,
        topic: &str,
        id: String,
        body: &impl Serialize,
        timeout: Duration,
        waiter: Waiter,
    ) -> bool {
        if self.busy(plugin)
            || self
                .out
                .try_send(Outgoing {
                    topic: format!("hub/plugins/{plugin}/{topic}"),
                    payload: serde_json::to_vec(body).unwrap_or_default(),
                    correlation: Some(id.clone()),
                    response_topic: Some(format!("hub/plugins/{plugin}/reply/{id}")),
                    expiry: Some(timeout.as_secs() as u32),
                    retain: false,
                })
                .is_err()
        {
            tracing::warn!(plugin, topic, "plugin request queue full");
            match waiter {
                Waiter::Reply(tx) | Waiter::Command { reply: tx, .. } => {
                    let _ = tx.send(Err(RequestError::NotReady("Plugin busy".into())));
                }
                Waiter::Stop(entry) => self.stopped(plugin, &entry, false),
                Waiter::Start(_) => {}
            }
            return false;
        }
        self.pending.insert(
            id.clone(),
            Pending {
                plugin: plugin.to_owned(),
                waiter,
            },
        );
        after(Input::Expired(id), timeout, self.inputs.clone());
        true
    }

    async fn set_enabled(&mut self, plugin: String, enabled: bool) -> Option<anyhow::Result<bool>> {
        let known = self.plugins.contains_key(&plugin) || self.entries.values().any(|e| e.plugin == plugin);
        if !known {
            return None;
        }
        if enabled != self.disabled.contains(&plugin) {
            return Some(Ok(false));
        }
        if let Err(e) = self.store.set_plugin_enabled(&plugin, enabled).await {
            return Some(Err(e));
        }
        if enabled {
            self.disabled.remove(&plugin);
        } else {
            self.disabled.insert(plugin.clone());
        }
        let _ = self.hub.send(Update::DisabledPlugins(self.disabled.clone())).await;
        let ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.plugin == plugin)
            .map(|(id, _)| id.clone())
            .collect();
        let up = self.plugin_up(&plugin);
        for id in ids {
            if enabled {
                if up {
                    self.start(&id).await;
                }
            } else {
                if up {
                    self.stop(&plugin, &id);
                }
                self.entry_down(&id).await;
            }
        }
        Some(Ok(true))
    }

    async fn start(&mut self, entry: &str) {
        let Some(state) = self.entries.get(entry) else {
            return;
        };
        if self.disabled.contains(&state.plugin) || matches!(state.phase, Phase::Updating { .. }) {
            return;
        }
        let plugin = state.plugin.clone();
        let data = match self.store.data(entry).await {
            Ok(data) => data,
            Err(e) => {
                tracing::error!(entry, error = %e, "cannot read entry");
                after(Input::Retry(entry.to_owned()), RETRY_AFTER, self.inputs.clone());
                return;
            }
        };
        let id = request_id();
        if let Some(state) = self.entries.get_mut(entry) {
            state.host = data.get("host").and_then(Value::as_str).and_then(|h| h.parse().ok());
            state.phase = Phase::Starting {
                request: id.clone(),
                buffer: Vec::new(),
            };
        }
        let body = StartRequest {
            id: id.clone(),
            expires: now_ms() + START_TIMEOUT.as_millis() as i64,
            entry: entry.to_owned(),
            data,
        };
        if !self.request(
            &plugin,
            "start",
            id.clone(),
            &body,
            START_TIMEOUT,
            Waiter::Start(entry.to_owned()),
        ) {
            self.start_failed(entry, &id).await;
        }
    }

    async fn entry_down(&mut self, entry: &str) {
        if let Some(state) = self.entries.get_mut(entry) {
            state.phase = Phase::Idle;
        }
        let _ = self
            .hub
            .send(Update::EntryDown {
                entry: entry.to_owned(),
            })
            .await;
    }

    async fn disconnected(&mut self) {
        self.connected = false;
        self.hub.metrics.disconnected();
        for p in self.plugins.values_mut() {
            p.online = false;
        }
        for (_, pending) in std::mem::take(&mut self.pending) {
            match pending.waiter {
                Waiter::Reply(tx) | Waiter::Command { reply: tx, .. } => {
                    let _ = tx.send(Err(RequestError::Timeout));
                }
                Waiter::Stop(entry) => self.stopped(&pending.plugin, &entry, false),
                Waiter::Start(_) => {}
            }
        }
        let ids: Vec<String> = self.entries.keys().cloned().collect();
        for id in ids {
            self.entry_down(&id).await;
        }
    }

    fn stopped(&mut self, plugin: &str, entry: &str, ok: bool) {
        let key = (plugin.to_owned(), entry.to_owned());
        self.stopping.remove(&key);
        if !ok
            && let Some(state) = self.entries.get_mut(entry)
            && matches!(state.phase, Phase::Updating { .. })
        {
            state.phase = Phase::Idle;
            after(Input::Retry(entry.to_owned()), Duration::ZERO, self.inputs.clone());
        }
        if let Some(barrier) = &mut self.barrier
            && barrier.waiting.remove(&key)
        {
            barrier.ok &= ok;
            if barrier.waiting.is_empty() {
                self.finish_barrier();
            }
        }
    }

    fn finish_barrier(&mut self) {
        if let Some(barrier) = self.barrier.take() {
            let _ = barrier.done.send(barrier.ok);
        }
    }

    async fn stop_all(&mut self, done: oneshot::Sender<bool>) {
        let ids: Vec<(String, String)> = self
            .entries
            .iter()
            .map(|(id, e)| (id.clone(), e.plugin.clone()))
            .collect();
        let waiting = ids
            .iter()
            .filter(|(_, plugin)| self.plugin_up(plugin))
            .map(|(id, plugin)| (plugin.clone(), id.clone()))
            .collect();
        self.barrier = Some(Barrier {
            waiting,
            ok: true,
            done,
        });
        for (id, _) in ids {
            self.entry_removed(id).await;
        }
        if self.barrier.as_ref().is_some_and(|b| b.waiting.is_empty()) {
            self.finish_barrier();
        }
    }

    async fn entry_removed(&mut self, id: String) {
        let Some(state) = self.entries.remove(&id) else {
            return;
        };
        if self.plugin_up(&state.plugin) {
            self.stop(&state.plugin, &id);
        }
        self.kinds.remove(&id);
        self.hub.metrics.inventory(&id, std::iter::empty());
        if let Some(cameras) = &self.cameras {
            cameras.replace(&id, "", Vec::new());
        }
        let _ = self
            .hub
            .send(Update::ReplaceEntry {
                entry: id,
                devices: Vec::new(),
            })
            .await;
    }

    async fn update(&mut self, plugin: String, entry: String, data: Value, reply: UpdateTx) {
        let error = match self.entries.get(&entry) {
            Some(state) if state.plugin == plugin => {
                if self.disabled.contains(&plugin) {
                    Some(UpdateError::Off)
                } else if !self.plugin_up(&plugin) {
                    Some(UpdateError::NotReady)
                } else if matches!(state.phase, Phase::Updating { .. })
                    || self.stopping.contains(&(plugin.clone(), entry.clone()))
                {
                    Some(UpdateError::Busy)
                } else if !self.stop(&plugin, &entry) {
                    Some(UpdateError::NotReady)
                } else {
                    None
                }
            }
            _ => Some(UpdateError::NotFound),
        };
        if let Some(error) = error {
            let _ = reply.send(Err(error));
            return;
        }
        if let Some(state) = self.entries.get_mut(&entry) {
            state.phase = Phase::Updating { data, reply };
        }
        let _ = self.hub.send(Update::EntryDown { entry }).await;
    }

    async fn finish_update(&mut self, plugin: &str, entry: &str) {
        let Some(state) = self.entries.get_mut(entry) else {
            return;
        };
        let Phase::Updating { data, reply } = std::mem::replace(&mut state.phase, Phase::Idle) else {
            return;
        };
        state.error = None;
        match self.store.replace(plugin, entry, &data).await {
            Ok(true) => {
                self.start(entry).await;
                let _ = reply.send(Ok(()));
            }
            Ok(false) => {
                let _ = reply.send(Err(UpdateError::NotFound));
            }
            Err(e) => {
                tracing::error!(plugin, entry, error = %e, "entry update failed");
                let _ = reply.send(Err(UpdateError::Failed));
                after(Input::Retry(entry.to_owned()), Duration::ZERO, self.inputs.clone());
            }
        }
    }

    fn stop(&mut self, plugin: &str, entry: &str) -> bool {
        if !self.stopping.insert((plugin.to_owned(), entry.to_owned())) {
            return false;
        }
        let rid = request_id();
        let body = StopRequest {
            id: rid.clone(),
            expires: now_ms() + STOP_TIMEOUT.as_millis() as i64,
            entry: entry.to_owned(),
        };
        self.request(plugin, "stop", rid, &body, STOP_TIMEOUT, Waiter::Stop(entry.to_owned()))
    }

    async fn expired(&mut self, id: String) {
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        match pending.waiter {
            Waiter::Reply(tx) => {
                let _ = tx.send(Err(RequestError::Timeout));
            }
            Waiter::Command {
                reply,
                entry,
                name,
                device,
                details,
            } => {
                self.logs.write(
                    Log::new(
                        &pending.plugin,
                        LogLevel::Warning,
                        format!("Command {name} failed on {}: no answer", device.1),
                    )
                    .entry(Some(&entry))
                    .device(&device.0, &device.1)
                    .reason(Some(Reason::Timeout))
                    .correlation(&id)
                    .details(Some(details)),
                );
                let _ = reply.send(Err(RequestError::Timeout));
            }
            Waiter::Start(entry) => {
                tracing::warn!(plugin = %pending.plugin, entry, "start timed out");
                let log = Log::new(&pending.plugin, LogLevel::Error, "Connection start failed: no answer")
                    .reason(Some(Reason::Timeout));
                self.start_error(&entry, &id, log);
                self.start_failed(&entry, &id).await;
            }
            Waiter::Stop(entry) => {
                tracing::warn!(plugin = %pending.plugin, entry, "stop timed out");
                self.stopped(&pending.plugin, &entry, false);
            }
        }
    }

    fn start_error(&mut self, entry: &str, request: &str, log: Log) {
        let Some(state) = self.entries.get_mut(entry) else {
            return;
        };
        let current = matches!(&state.phase, Phase::Starting { request: r, .. } if r == request);
        if current && state.error.as_deref() != Some(log.message()) {
            state.error = Some(log.message().to_owned());
            self.logs.write(log.entry(Some(entry)).correlation(request));
        }
    }

    async fn start_failed(&mut self, entry: &str, request: &str) {
        let current = self
            .entries
            .get(entry)
            .is_some_and(|state| matches!(&state.phase, Phase::Starting { request: r, .. } if r == request));
        if current {
            self.entry_down(entry).await;
            after(Input::Retry(entry.to_owned()), RETRY_AFTER, self.inputs.clone());
        }
    }

    async fn message(&mut self, topic: &str, payload: &[u8]) {
        let Some(rest) = topic.strip_prefix("hub/plugins/") else {
            return;
        };
        let Some((plugin, suffix)) = rest.split_once('/') else {
            return;
        };
        if !valid_plugin_id(plugin) {
            return;
        }
        let plugin = plugin.to_owned();
        if payload.is_empty() && matches!(suffix, "manifest" | "status") && !self.plugins.contains_key(&plugin) {
            return;
        }
        match suffix {
            "manifest" => self.manifest(&plugin, payload),
            "status" => self.status(&plugin, payload).await,
            "devices" => match serde_json::from_slice::<DevicesMessage>(payload) {
                Ok(msg) => self.route(&plugin, msg.entry.clone(), Buffered::Devices(msg)).await,
                Err(e) => tracing::warn!(plugin, error = %e, "invalid devices message"),
            },
            "state" => match serde_json::from_slice::<StateMessage>(payload) {
                Ok(msg) => self.route(&plugin, msg.entry.clone(), Buffered::State(msg)).await,
                Err(e) => tracing::warn!(plugin, error = %e, "invalid state message"),
            },
            "event" => self.event(&plugin, payload).await,
            "entry/update" => self.entry_update(&plugin, payload).await,
            "log" => self.log(&plugin, payload),
            _ => {
                if let Some(id) = suffix.strip_prefix("reply/").filter(|id| valid_request_id(id)) {
                    self.reply(&plugin, id, payload).await;
                }
            }
        }
    }

    async fn forget(&mut self, plugin: &str) {
        for topic in ["manifest", "status"] {
            let cleared = Outgoing {
                topic: format!("hub/plugins/{plugin}/{topic}"),
                payload: Vec::new(),
                correlation: None,
                response_topic: None,
                expiry: None,
                retain: true,
            };
            if self.out.try_send(cleared).is_err() {
                tracing::warn!(plugin, "clearing retained plugin topics failed");
            }
        }
        self.plugins.remove(plugin);
        self.statuses.remove(plugin);
        self.hub.metrics.status(plugin, false);
        self.logs.set_version(plugin, None);
        if self.disabled.remove(plugin) {
            let _ = self.hub.send(Update::DisabledPlugins(self.disabled.clone())).await;
        }
    }

    fn manifest(&mut self, plugin: &str, payload: &[u8]) {
        let entry = self.plugins.entry(plugin.to_owned()).or_default();
        if payload.is_empty() {
            entry.manifest = None;
            entry.about = About::default();
            entry.setup = None;
            entry.events.clear();
            self.logs.set_version(plugin, None);
            return;
        }
        let parsed = parse_manifest(payload);
        match parsed {
            Ok((mut m, setup, events)) => {
                let (about, dropped) = about::about(&m);
                (m.author, m.license, m.homepage, m.logo) = (None, None, None, None);
                tracing::info!(
                    plugin,
                    version = about.version.as_deref().unwrap_or("?"),
                    "plugin manifest"
                );
                if !dropped.is_empty() {
                    self.logs.write(Log::new(
                        plugin,
                        LogLevel::Warning,
                        format!("Manifest fields ignored: {}", dropped.join(", ")),
                    ));
                }
                self.logs.set_version(plugin, about.version.as_deref());
                entry.about = about;
                entry.manifest = Some(m);
                entry.setup = Some(setup);
                entry.events = events;
            }
            Err(e) => tracing::warn!(plugin, error = %e, "invalid manifest"),
        }
    }

    async fn status(&mut self, plugin: &str, payload: &[u8]) {
        let status = match payload {
            b"online" => "online",
            b"lost" => "lost",
            b"crashed" => "crashed",
            _ => "offline",
        };
        let online = status == "online";
        self.plugins.entry(plugin.to_owned()).or_default().online = online;
        self.hub.metrics.status(plugin, online && self.connected);
        tracing::info!(plugin, status, "plugin status");
        self.lifecycle(plugin, status).await;
        let ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.plugin == plugin)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if online && self.connected {
                self.start(&id).await;
            } else {
                self.entry_down(&id).await;
            }
        }
    }

    async fn lifecycle(&mut self, plugin: &str, status: &str) {
        let previous = self.statuses.get(plugin);
        if previous.is_some_and(|p| p.status == status) {
            return;
        }
        let was_online = previous.is_some_and(|p| p.status == "online");
        let now = now_ms();
        let next = PluginStatus {
            status: status.to_owned(),
            run: match previous {
                Some(p) if status != "online" => p.run.clone(),
                _ => request_id(),
            },
            since: now,
        };
        let has_entries = self.entries.values().any(|e| e.plugin == plugin);
        let log = match (was_online, status) {
            (false, "online") if has_entries => {
                let version = self.plugins.get(plugin).and_then(|p| p.about.version.as_ref());
                Some(Log::new(
                    plugin,
                    LogLevel::Info,
                    version.map_or_else(|| "Plugin started".to_owned(), |v| format!("Plugin started · v{v}")),
                ))
            }
            (true, "offline") if has_entries => {
                Some(Log::new(plugin, LogLevel::Info, "Plugin stopped").reason(Some(Reason::NormalStop)))
            }
            (true, "lost" | "crashed") => Some(
                Log::new(plugin, LogLevel::Warning, "Plugin stopped unexpectedly").reason(Some(if status == "lost" {
                    Reason::ConnectionLost
                } else {
                    Reason::Crash
                })),
            ),
            _ => None,
        };
        if let Some(log) = log {
            let uptime = previous.filter(|_| was_online).map(|p| (now - p.since) / 1000);
            self.logs.write(
                log.correlation(&next.run)
                    .details(uptime.map(|s| json!({ "uptime_s": s }))),
            );
        }
        if let Err(e) = self.logs.save_plugin_status(plugin, &next).await {
            tracing::warn!(plugin, error = %e, "saving plugin status failed");
        }
        self.statuses.insert(plugin.to_owned(), next);
    }

    fn owner_check(&mut self, plugin: &str, entry: &str) -> bool {
        match self.entries.get(entry) {
            Some(state) if state.plugin == plugin => true,
            Some(_) => {
                tracing::warn!(plugin, entry, "message for an entry the plugin does not own");
                false
            }
            None => {
                if self.plugin_up(plugin) {
                    self.stop(plugin, entry);
                }
                false
            }
        }
    }

    fn off(&mut self, plugin: &str, entry: &str) -> bool {
        if !self.disabled.contains(plugin) {
            return false;
        }
        if self.plugin_up(plugin) {
            self.stop(plugin, entry);
        }
        true
    }

    async fn route(&mut self, plugin: &str, entry: String, msg: Buffered) {
        if !self.owner_check(plugin, &entry) || self.off(plugin, &entry) {
            return;
        }
        let Some(state) = self.entries.get_mut(&entry) else {
            return;
        };
        let tag = match &msg {
            Buffered::Devices(m) => m.request.clone(),
            Buffered::State(m) => m.request.clone(),
        };
        let overflow = match &mut state.phase {
            Phase::Idle | Phase::Updating { .. } => return,
            Phase::Starting { request, buffer } => {
                if tag.as_ref() != Some(request) {
                    return;
                }
                if buffer.len() < MAX_BUFFERED {
                    buffer.push(msg);
                    return;
                }
                request.clone()
            }
            Phase::Ready => {
                self.apply(plugin, msg).await;
                return;
            }
        };
        tracing::warn!(plugin, entry, "start snapshot too large");
        self.pending.remove(&overflow);
        self.start_failed(&entry, &overflow).await;
    }

    async fn apply(&mut self, plugin: &str, msg: Buffered) {
        match msg {
            Buffered::Devices(msg) => self.apply_devices(plugin, msg).await,
            Buffered::State(msg) => self.apply_state(plugin, msg).await,
        }
    }

    async fn apply_devices(&mut self, plugin: &str, msg: DevicesMessage) {
        let mut devices = Vec::new();
        let mut streams = Vec::new();
        let host = self.entries.get(&msg.entry).and_then(|e| e.host);
        if msg.devices.len() > MAX_DEVICES {
            tracing::warn!(plugin, "too many devices, devices rejected");
            return;
        }
        let roots: HashSet<_> = msg
            .devices
            .iter()
            .filter(|d| d.parent.is_none())
            .map(|d| d.key.as_str())
            .collect();
        if msg
            .devices
            .iter()
            .filter_map(|d| d.parent.as_deref())
            .any(|key| !roots.contains(key))
        {
            tracing::warn!(plugin, "invalid device parent, devices rejected");
            return;
        }
        for info in msg.devices {
            let text_ok = info.name.len() <= MAX_TEXT
                && info.model.as_ref().is_none_or(|m| m.len() <= MAX_TEXT)
                && info.manufacturer.as_ref().is_none_or(|m| m.len() <= MAX_TEXT)
                && info.entities.len() <= MAX_ENTITIES
                && info.entities.iter().all(|e| {
                    e.name.len() <= MAX_TEXT
                        && e.unit.as_ref().is_none_or(|u| u.len() <= 32)
                        && valid_modes(e.kind, e.modes.as_deref())
                        && valid_sources(e.kind, e.sources.as_deref())
                });
            if info.key.is_empty() || info.key.len() > 128 || !text_ok {
                tracing::warn!(plugin, "invalid device, devices rejected");
                return;
            }
            let id = device_id(&msg.entry, &info.key);
            let foreign = self.hub.read(|s| {
                s.devices
                    .get(&id)
                    .is_some_and(|d| d.entry != msg.entry || d.plugin != plugin)
            });
            if foreign {
                tracing::warn!(plugin, device = %id, "device id collision, devices rejected");
                return;
            }
            let mut keys: Vec<&str> = info.entities.iter().map(|e| e.key.as_str()).collect();
            keys.sort();
            keys.dedup();
            if keys.len() != info.entities.len() || !keys.iter().all(|k| valid_key(k)) {
                tracing::warn!(plugin, device = %id, "invalid or duplicate entity keys, devices rejected");
                return;
            }
            if devices.iter().any(|(d, _): &(Device, Vec<Entity>)| d.id == id) {
                tracing::warn!(plugin, device = %id, "duplicate device, devices rejected");
                return;
            }
            let entities: Vec<Entity> = info
                .entities
                .into_iter()
                .map(|e| Entity {
                    id: entity_id(&id, &e.key),
                    device: id.clone(),
                    key: e.key,
                    kind: e.kind,
                    name: e.name,
                    state: Value::Null,
                    unit: e.unit,
                    modes: e.modes,
                    sources: e.sources,
                    risky: e.risky,
                    available: false,
                })
                .collect();
            if let Some(url) = info.secrets.as_ref().and_then(|s| s.get("stream")) {
                match (url.as_str(), host) {
                    (Some(url), Some(host)) if valid_stream(url, host) => streams.extend(
                        entities
                            .iter()
                            .filter(|e| e.kind == Kind::Camera)
                            .map(|e| (e.id.clone(), url.to_owned())),
                    ),
                    _ => tracing::warn!(plugin, device = %id, "camera stream rejected"),
                }
            }
            devices.push((
                Device {
                    id,
                    plugin: plugin.to_owned(),
                    entry: msg.entry.clone(),
                    key: info.key,
                    name: info.name,
                    room: None,
                    display_type: None,
                    icon: None,
                    model: info.model,
                    manufacturer: info.manufacturer,
                    parent: info.parent.map(|key| device_id(&msg.entry, &key)),
                    available: true,
                    enabled: true,
                    always_on: false,
                },
                entities,
            ));
        }
        let entry = msg.entry;
        let kinds = devices
            .iter()
            .flat_map(|(_, entities)| entities.iter().map(|e| (e.id.clone(), e.kind)))
            .collect();
        self.kinds.insert(entry.clone(), kinds);
        self.hub
            .metrics
            .inventory(&entry, devices.iter().map(|(d, _)| d.id.as_str()));
        if let Some(cameras) = &self.cameras {
            cameras.replace(&entry, plugin, streams);
        }
        let _ = self.hub.send(Update::ReplaceEntry { entry, devices }).await;
    }

    async fn apply_state(&mut self, plugin: &str, msg: StateMessage) {
        let device = device_id(&msg.entry, &msg.device);
        let id = entity_id(&device, &msg.entity);
        let Some(&kind) = self.kinds.get(&msg.entry).and_then(|k| k.get(&id)) else {
            tracing::warn!(plugin, entity = %id, "state for unknown entity");
            return;
        };
        if !valid_state(kind, &msg.state) {
            tracing::warn!(plugin, entity = %id, "state does not match its kind");
            return;
        }
        self.hub.metrics.count(&msg.entry, &device, |c| c.states += 1);
        let (cause, depth) = match msg.request.as_ref().and_then(|r| {
            self.commands
                .get(r)
                .filter(|c| c.1.elapsed() < COMMAND_MEMORY)
                .map(|c| (r, c.0))
        }) {
            Some((r, depth)) => (Some(r.clone()), depth),
            None => (None, 0),
        };
        let _ = self
            .hub
            .send(Update::SetState {
                entity: id,
                state: msg.state,
                available: msg.available,
                cause,
                depth,
            })
            .await;
    }

    async fn event(&mut self, plugin: &str, payload: &[u8]) {
        let msg = match serde_json::from_slice::<EventMessage>(payload) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!(plugin, error = %e, "invalid event message");
                return;
            }
        };
        if !self.owner_check(plugin, &msg.entry) || self.off(plugin, &msg.entry) {
            return;
        }
        if !self
            .entries
            .get(&msg.entry)
            .is_some_and(|e| matches!(e.phase, Phase::Ready))
        {
            return;
        }
        let declared = self.plugins.get(plugin).and_then(|p| p.events.get(&msg.name));
        let Some(validator) = declared else {
            tracing::warn!(plugin, name = %msg.name, "undeclared event rejected");
            return;
        };
        if payload.len() > MAX_EVENT_DATA || !validator.is_valid(&msg.data) {
            tracing::warn!(plugin, name = %msg.name, "invalid event data rejected");
            return;
        }
        let mut data = msg.data;
        let mut chain = (None, 0);
        if let Some(key) = &msg.device {
            let device = device_id(&msg.entry, key);
            if self.hub.read(|s| s.devices.get(&device).is_some_and(|d| !d.enabled)) {
                return;
            }
            let entity = msg.entity.as_ref().map(|e| entity_id(&device, e));
            let Value::Object(map) = &mut data else {
                tracing::warn!(plugin, name = %msg.name, "device events need object data");
                return;
            };
            if let Some((cause, depth, at)) = self.chains.get(&device)
                && at.elapsed() < COMMAND_TIMEOUT
            {
                chain = (Some(cause.clone()), *depth);
            }
            self.hub.metrics.count(&msg.entry, &device, |c| c.events += 1);
            map.insert("device".into(), Value::String(device));
            if let Some(entity) = entity {
                map.insert("entity".into(), Value::String(entity));
            }
        }
        let event = new_event(
            &format!("{plugin}.{}", msg.name),
            format!("plugin:{plugin}"),
            data,
            chain.0,
            chain.1,
        );
        let _ = self.hub.send(Update::Fire(event)).await;
    }

    async fn entry_update(&mut self, plugin: &str, payload: &[u8]) {
        let req = match serde_json::from_slice::<EntryUpdateRequest>(payload) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(plugin, error = %e, "invalid entry/update");
                return;
            }
        };
        let now = now_ms();
        if req.expires < now || req.expires > now + 3_600_000 || !valid_request_id(&req.id) {
            return;
        }
        let owned = self.entries.get(&req.entry).is_some_and(|e| e.plugin == plugin);
        let reply = if payload.len() > MAX_ENTRY_DATA {
            Reply::error("entry data too large")
        } else if !owned {
            Reply::error("unknown entry")
        } else if let Ok(old) = self.store.data(&req.entry).await
            && old.get("host") != req.data.get("host")
        {
            Reply::error("host cannot change")
        } else {
            match self.store.update(plugin, &req.id, &req.entry, &req.data).await {
                Ok(true) => Reply::Ok,
                Ok(false) => Reply::error("unknown entry"),
                Err(e) => {
                    tracing::error!(plugin, error = %e, "entry update failed");
                    Reply::error("storage failed")
                }
            }
        };
        if let Reply::Error { message, .. } = &reply
            && owned
        {
            self.logs.write(
                Log::new(
                    plugin,
                    LogLevel::Error,
                    format!("Saving connection data failed: {message}"),
                )
                .entry(Some(&req.entry))
                .correlation(&req.id),
            );
        }
        self.publish(format!("hub/plugins/{plugin}/reply/{}", req.id), &reply, Some(req.id));
    }

    fn log(&mut self, plugin: &str, payload: &[u8]) {
        let msg = match (payload.len() <= MAX_LOG_PAYLOAD).then(|| serde_json::from_slice::<LogMessage>(payload)) {
            Some(Ok(msg)) => msg,
            _ => {
                tracing::warn!(plugin, "invalid log message");
                return;
            }
        };
        if msg
            .entry
            .as_ref()
            .is_some_and(|e| !self.entries.get(e).is_some_and(|s| s.plugin == plugin))
        {
            tracing::warn!(plugin, "log message for an entry the plugin does not own");
            return;
        }
        let Some(text) = clean(&msg.message) else {
            tracing::warn!(plugin, "log message rejected");
            return;
        };
        let mut log = Log::new(plugin, msg.level, text)
            .by_plugin()
            .entry(msg.entry.as_deref())
            .reason(msg.reason)
            .code(msg.code.as_deref())
            .details(msg.details);
        if let (Some(entry), Some(key)) = (&msg.entry, &msg.device) {
            let id = device_id(entry, key);
            if let Some(name) = self.hub.read(|s| s.devices.get(&id).map(|d| d.name.clone())) {
                log = log.device(&id, &name);
            }
        }
        self.logs.write(log);
    }

    async fn reply(&mut self, plugin: &str, id: &str, payload: &[u8]) {
        if !self.pending.get(id).is_some_and(|p| p.plugin == plugin) {
            return;
        }
        let Some(pending) = self.pending.remove(id) else {
            return;
        };
        let reply = serde_json::from_slice::<Reply>(payload).unwrap_or_else(|_| Reply::error("invalid reply"));
        match pending.waiter {
            Waiter::Reply(tx) => {
                let _ = tx.send(Ok(reply));
            }
            Waiter::Command {
                reply: tx,
                entry,
                name,
                device,
                mut details,
            } => {
                let reply = match reply {
                    Reply::Error {
                        message,
                        reason,
                        code,
                        details: extra,
                    } => {
                        let message = clean(&message).unwrap_or_else(|| WITHHELD.to_owned());
                        if let (Some(Value::Object(extra)), Some(details)) = (extra, details.as_object_mut()) {
                            for (k, v) in extra {
                                details.entry(k).or_insert(v);
                            }
                        }
                        self.logs.write(
                            Log::new(
                                plugin,
                                LogLevel::Error,
                                format!("Command {name} failed on {}: {message}", device.1),
                            )
                            .by_plugin()
                            .entry(Some(&entry))
                            .device(&device.0, &device.1)
                            .reason(reason)
                            .code(code.as_deref())
                            .correlation(id)
                            .details(Some(details)),
                        );
                        Reply::Error {
                            message,
                            reason: reason.filter(|r| *r == Reason::Timeout),
                            code: None,
                            details: None,
                        }
                    }
                    other => other,
                };
                let _ = tx.send(Ok(reply));
            }
            Waiter::Stop(entry) => {
                let ok = reply == Reply::Ok;
                self.stopped(plugin, &entry, ok);
                if ok {
                    self.finish_update(plugin, &entry).await;
                }
            }
            Waiter::Start(entry) => {
                if reply != Reply::Ok {
                    tracing::warn!(plugin, entry, "start failed");
                    let log = match reply {
                        Reply::Error {
                            message,
                            reason,
                            code,
                            details,
                        } => Log::new(plugin, LogLevel::Error, message)
                            .by_plugin()
                            .reason(reason)
                            .code(code.as_deref())
                            .details(details),
                        _ => Log::new(plugin, LogLevel::Error, "Connection start failed"),
                    };
                    self.start_error(&entry, id, log);
                    self.start_failed(&entry, id).await;
                    return;
                }
                let Some(state) = self.entries.get_mut(&entry) else {
                    return;
                };
                let buffer = match std::mem::replace(&mut state.phase, Phase::Ready) {
                    Phase::Starting { request, buffer } if request == id => buffer,
                    other => {
                        state.phase = other;
                        return;
                    }
                };
                state.error = None;
                self.logs.write(
                    Log::new(plugin, LogLevel::Info, "Connection started")
                        .entry(Some(&entry))
                        .correlation(id),
                );
                tracing::info!(plugin, entry, "entry ready");
                for msg in buffer {
                    self.apply(plugin, msg).await;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn command(
        &mut self,
        entity: String,
        name: String,
        data: Value,
        source: String,
        cause: Option<String>,
        depth: u32,
        voice_confirmed: Option<bool>,
        reply: ReplyTx,
    ) {
        if reply.is_closed() {
            return;
        }
        let target = self.hub.read(|s| {
            let e = s.entities.get(&entity).ok_or("unknown entity")?;
            let device = s.devices.get(&e.device).ok_or("unknown device")?;
            if !device.enabled {
                return Ok(None);
            }
            e.check_command(&name, &data)?;
            if voice_confirmed.is_some_and(|confirmed| !e.available || (e.risky && !confirmed)) {
                return Err("voice action no longer permitted".to_owned());
            }
            Ok(Some((e.key.clone(), device.clone())))
        });
        let (key, device) = match target {
            Ok(Some(target)) => target,
            Ok(None) => {
                let _ = reply.send(Err(RequestError::Disabled));
                return;
            }
            Err(error) => {
                let _ = reply.send(Err(RequestError::Invalid(error)));
                return;
            }
        };
        let ready = self.plugin_up(&device.plugin)
            && self
                .entries
                .get(&device.entry)
                .is_some_and(|e| matches!(e.phase, Phase::Ready));
        if !ready {
            let _ = reply.send(Err(RequestError::NotReady(format!(
                "plugin {} not ready",
                device.plugin
            ))));
            return;
        }
        if self.busy(&device.plugin) {
            let _ = reply.send(Err(RequestError::NotReady("Plugin busy".into())));
            return;
        }
        let details = json!({ "command": name, "args": data, "source": source });
        let event = new_event(
            COMMAND_SENT,
            source,
            json!({ "entity": entity, "name": name, "data": data }),
            cause,
            depth,
        );
        let id = event.id.clone();
        let _ = self.hub.send(Update::Fire(event)).await;
        let now = Instant::now();
        self.commands
            .retain(|_, (_, at)| now.duration_since(*at) < COMMAND_MEMORY);
        self.commands.insert(id.clone(), (depth, now));
        self.chains
            .retain(|_, (_, _, at)| now.duration_since(*at) < COMMAND_TIMEOUT);
        if depth > 0 {
            self.chains.insert(device.id.clone(), (id.clone(), depth, now));
        }
        let body = CommandRequest {
            id: id.clone(),
            expires: now_ms() + COMMAND_TIMEOUT.as_millis() as i64,
            entry: device.entry.clone(),
            device: device.key.clone(),
            entity: key,
            name: name.clone(),
            data,
        };
        if self.request(
            &device.plugin,
            "command",
            id,
            &body,
            COMMAND_TIMEOUT,
            Waiter::Command {
                reply,
                entry: device.entry.clone(),
                name,
                device: (device.id.clone(), device.name.clone()),
                details,
            },
        ) {
            self.hub.metrics.count(&device.entry, &device.id, |c| c.commands += 1);
        }
    }

    fn setup(&mut self, input: SetupInput, reply: ReplyTx) {
        let SetupInput {
            plugin,
            data,
            context,
            first,
            callback,
        } = input;
        let Some(p) = self.plugins.get(&plugin).filter(|p| p.manifest.is_some()) else {
            let _ = reply.send(Err(RequestError::NotReady(format!("plugin {plugin} unknown"))));
            return;
        };
        if self.disabled.contains(&plugin) {
            let _ = reply.send(Err(RequestError::Disabled));
            return;
        }
        if first && !p.setup.as_ref().is_some_and(|v| v.is_valid(&data)) {
            let _ = reply.send(Err(RequestError::Invalid("data does not match the setup form".into())));
            return;
        }
        if !self.plugin_up(&plugin) {
            let _ = reply.send(Err(RequestError::NotReady(format!("plugin {plugin} offline"))));
            return;
        }
        let id = request_id();
        let body = SetupRequest {
            id: id.clone(),
            expires: now_ms() + SETUP_TIMEOUT.as_millis() as i64,
            data,
            context,
            callback,
        };
        self.request(&plugin, "setup", id, &body, SETUP_TIMEOUT, Waiter::Reply(reply));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::ThermostatMode;
    use crate::entries::MasterKey;

    struct Fixture {
        cameras: Cameras,
        logs: Logs,
        plugins: Plugins,
        hub: Hub,
        out: mpsc::Receiver<Outgoing>,
        entries: Entries,
        _dir: tempfile::TempDir,
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("t.db")).await.unwrap();
        let logs = Logs::spawn(pool.clone());
        let entries = Entries::new(pool, MasterKey::from_bytes(&[1; 32]).unwrap());
        let hub = Hub::spawn(vec![]);
        let (tx, out) = mpsc::channel(1024);
        let (itx, irx) = mpsc::channel(1024);
        let cameras = Cameras::spawn("http://127.0.0.1:9".into(), "pw", hub.clone());
        let plugins = Plugins::spawn(
            hub.clone(),
            entries.clone(),
            tx,
            itx,
            irx,
            Some(cameras.clone()),
            logs.clone(),
        )
        .await
        .unwrap();
        Fixture {
            cameras,
            logs,
            plugins,
            hub,
            out,
            entries,
            _dir: dir,
        }
    }

    impl Fixture {
        async fn send(&self, topic: &str, payload: Value) {
            let payload = match payload {
                Value::String(s) => s.into_bytes(),
                v => serde_json::to_vec(&v).unwrap(),
            };
            self.plugins
                .sender()
                .send(Input::Message {
                    topic: topic.into(),
                    payload,
                })
                .await
                .unwrap();
        }

        async fn next(&mut self) -> (Outgoing, Value) {
            let o = tokio::time::timeout(Duration::from_secs(2), self.out.recv())
                .await
                .unwrap()
                .unwrap();
            let v = serde_json::from_slice(&o.payload).unwrap();
            (o, v)
        }

        async fn settle(&self) {
            self.plugins.list().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        async fn online(&mut self) -> (Entry, String) {
            let entry = self
                .entries
                .create("esp", "Node", &json!({"host": "192.168.1.40"}))
                .await
                .unwrap();
            self.plugins.sender().send(Input::Connected).await.unwrap();
            self.send(
                "hub/plugins/esp/manifest",
                json!({"version": "1", "setup": {"type": "object"},
                       "events": {"pressed": {"type": "object", "required": ["n"]}}}),
            )
            .await;
            self.plugins.entry_added(entry.clone()).await;
            self.send("hub/plugins/esp/status", json!("online")).await;
            let (o, start) = self.next().await;
            assert_eq!(o.topic, "hub/plugins/esp/start");
            assert_eq!(start["data"], json!({"host": "192.168.1.40"}));
            (entry, start["id"].as_str().unwrap().to_owned())
        }

        async fn ready(&mut self) -> (Entry, String) {
            let (entry, start) = self.online().await;
            self.send(
                "hub/plugins/esp/devices",
                json!({"entry": entry.id, "request": start, "devices": [{"key": "aa", "name": "Node",
                    "secrets": {"url": "rtsp://x"},
                    "entities": [{"key": "relay", "kind": "switch", "name": "Relay"}]}]}),
            )
            .await;
            self.send(
                "hub/plugins/esp/state",
                json!({"entry": entry.id, "device": "aa", "entity": "relay", "state": false, "available": true, "request": start}),
            )
            .await;
            self.settle().await;
            assert!(self.hub.read(|s| s.entities.is_empty()));
            self.send(&format!("hub/plugins/esp/reply/{start}"), json!({"type": "ok"}))
                .await;
            self.settle().await;
            let relay = entity_id(&device_id(&entry.id, "aa"), "relay");
            (entry, relay)
        }
    }

    impl Fixture {
        async fn logged(&self, n: usize) -> Vec<(String, Option<String>, LogLevel, String)> {
            for _ in 0..100 {
                let rows = self.logs.list(&crate::logs::Filter::default()).await.unwrap();
                if rows.len() >= n {
                    return rows
                        .into_iter()
                        .rev()
                        .map(|l| (l.plugin, l.entry, l.level, l.message))
                        .collect();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            panic!("expected {n} log entries");
        }
    }

    #[tokio::test]
    async fn plugin_log_messages_are_checked_and_rate_limited() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        let other = f.entries.create("tapo", "Cam", &json!({})).await.unwrap();
        f.plugins.entry_added(other.clone()).await;
        let log = |entry: &str, message: &str| json!({"level": "warning", "entry": entry, "message": message});
        f.send("hub/plugins/esp/log", log(&entry.id, "Cannot reach the node"))
            .await;
        f.send("hub/plugins/esp/log", log(&other.id, "not my entry")).await;
        f.send("hub/plugins/esp/log", log(&entry.id, "rtsp://admin:pw@cam/1"))
            .await;
        f.send(
            "hub/plugins/esp/log",
            json!({"level": "info", "message": "x", "extra": 1}),
        )
        .await;
        for i in 0..20 {
            f.send(
                "hub/plugins/esp/log",
                json!({"level": "info", "message": format!("m{i}")}),
            )
            .await;
        }
        f.settle().await;
        let rows = f.logged(20).await;
        let texts: Vec<&str> = rows.iter().map(|r| r.3.as_str()).collect();
        assert_eq!(
            texts[..3],
            ["Plugin started · v1", "Connection started", "Cannot reach the node"]
        );
        assert_eq!(texts.len(), 20, "{texts:?}");
        assert!(rows.iter().all(|r| !r.3.contains("rtsp") && r.3 != "not my entry"));
    }

    #[tokio::test]
    async fn start_and_command_failures_are_logged_once() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        for _ in 0..2 {
            f.send("hub/plugins/esp/status", json!("online")).await;
            let (_, start) = f.next().await;
            let id = start["id"].as_str().unwrap().to_owned();
            f.send(
                &format!("hub/plugins/esp/reply/{id}"),
                json!({"type": "error", "message": "Cannot reach the node"}),
            )
            .await;
        }
        f.send("hub/plugins/esp/status", json!("online")).await;
        let (_, start) = f.next().await;
        let id = start["id"].as_str().unwrap().to_owned();
        f.send(&format!("hub/plugins/esp/reply/{id}"), json!({"type": "ok"}))
            .await;
        f.settle().await;
        assert_eq!(f.plugins.statuses().await[&entry.id], EntryStatus::Ready);

        let plugins = f.plugins.clone();
        let call = tokio::spawn(async move {
            plugins
                .command(relay, "turn_on".into(), json!({}), "user:1".into(), None, 0)
                .await
        });
        let (_, req) = f.next().await;
        let id = req["id"].as_str().unwrap().to_owned();
        f.send(
            &format!("hub/plugins/esp/reply/{id}"),
            json!({"type": "error", "message": "Relay stuck"}),
        )
        .await;
        call.await.unwrap().unwrap();
        let rows = f.logged(5).await;
        let texts: Vec<(&str, LogLevel)> = rows.iter().map(|r| (r.3.as_str(), r.2)).collect();
        assert_eq!(
            texts,
            [
                ("Plugin started · v1", LogLevel::Info),
                ("Connection started", LogLevel::Info),
                ("Cannot reach the node", LogLevel::Error),
                ("Connection started", LogLevel::Info),
                ("Command turn_on failed on Node: Relay stuck", LogLevel::Error),
            ]
        );
        assert!(rows[1..].iter().all(|r| r.1.as_deref() == Some(entry.id.as_str())));
    }

    async fn newest(f: &Fixture) -> crate::logs::LogEntry {
        let id = f.logs.list(&crate::logs::Filter::default()).await.unwrap()[0].id;
        f.logs.get(id).await.unwrap().unwrap().entry
    }

    #[tokio::test]
    async fn plugin_lifecycle_is_logged_only_on_real_changes() {
        let mut f = fixture().await;
        f.ready().await;
        f.send("hub/plugins/esp/status", json!("offline")).await;
        f.send("hub/plugins/esp/status", json!("online")).await;
        f.send("hub/plugins/esp/status", json!("lost")).await;
        f.send("hub/plugins/esp/status", json!("offline")).await;
        f.send("hub/plugins/esp/status", json!("online")).await;
        f.send("hub/plugins/tapo/status", json!("online")).await;
        f.send("hub/plugins/tapo/status", json!("offline")).await;
        f.send("hub/plugins/tapo/status", json!("online")).await;
        f.send("hub/plugins/tapo/status", json!("crashed")).await;
        f.settle().await;
        let rows = f.logged(7).await;
        let texts: Vec<(&str, &str, LogLevel)> = rows
            .iter()
            .filter(|r| !r.3.starts_with("Connection"))
            .map(|r| (r.0.as_str(), r.3.as_str(), r.2))
            .collect();
        assert_eq!(
            texts,
            [
                ("esp", "Plugin started · v1", LogLevel::Info),
                ("esp", "Plugin stopped", LogLevel::Info),
                ("esp", "Plugin started · v1", LogLevel::Info),
                ("esp", "Plugin stopped unexpectedly", LogLevel::Warning),
                ("esp", "Plugin started · v1", LogLevel::Info),
                ("tapo", "Plugin stopped unexpectedly", LogLevel::Warning),
            ]
        );
        let crash = newest(&f).await;
        assert_eq!(crash.reason, Some(Reason::Crash));
        assert!(crash.details.as_ref().is_some_and(|d| d["uptime_s"].is_i64()));
        let all = f.logs.list(&crate::logs::Filter::default()).await.unwrap();
        let lost = all.iter().find(|l| l.reason == Some(Reason::ConnectionLost)).unwrap();
        let started = all
            .iter()
            .filter(|l| l.message.starts_with("Plugin started"))
            .nth(1)
            .unwrap();
        assert_eq!(lost.correlation, started.correlation);
        assert_eq!(lost.version.as_deref(), Some("1"));

        let (tx, _out) = mpsc::channel(1024);
        let (itx, irx) = mpsc::channel(16);
        let again = Plugins::spawn(f.hub.clone(), f.entries.clone(), tx, itx, irx, None, f.logs.clone())
            .await
            .unwrap();
        again.sender().send(Input::Connected).await.unwrap();
        for (topic, status) in [("esp", "online"), ("tapo", "crashed")] {
            again
                .sender()
                .send(Input::Message {
                    topic: format!("hub/plugins/{topic}/status"),
                    payload: status.into(),
                })
                .await
                .unwrap();
        }
        again.list().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            f.logs.list(&crate::logs::Filter::default()).await.unwrap().len(),
            all.len()
        );
    }

    #[tokio::test]
    async fn plugin_details_reach_the_log_sanitized() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        f.send(
            "hub/plugins/esp/log",
            json!({"level": "warning", "entry": entry.id, "device": "aa", "message": "Cannot reach the node",
                   "reason": "connection_lost", "code": "ECONNREFUSED",
                   "details": {"address": "192.168.1.40", "password": "pw", "owner": "me@example.com"}}),
        )
        .await;
        f.settle().await;
        f.logged(3).await;
        let log = newest(&f).await;
        assert_eq!(log.device.as_deref(), Some(device_id(&entry.id, "aa").as_str()));
        assert_eq!(log.device_name.as_deref(), Some("Node"));
        assert_eq!(log.entry_name.as_deref(), Some("Node"));
        assert_eq!(log.reason, Some(Reason::ConnectionLost));
        assert_eq!(log.code.as_deref(), Some("ECONNREFUSED"));
        assert_eq!(
            log.details,
            Some(json!({"address": "192.168.1.40", "owner": "m•••@•••"}))
        );

        let plugins = f.plugins.clone();
        let call = tokio::spawn(async move {
            plugins
                .command(relay, "turn_on".into(), json!({}), "user:1".into(), None, 0)
                .await
        });
        let (_, req) = f.next().await;
        let id = req["id"].as_str().unwrap().to_owned();
        f.send(
            &format!("hub/plugins/esp/reply/{id}"),
            json!({"type": "error", "message": "Relay stuck", "reason": "unsupported", "code": "stuck",
                   "details": {"command": "spoofed", "supported": ["off"], "token": "t"}}),
        )
        .await;
        assert_eq!(call.await.unwrap().unwrap(), Reply::error("Relay stuck"));
        f.logged(4).await;
        let failed = newest(&f).await;
        assert_eq!(failed.message, "Command turn_on failed on Node: Relay stuck");
        assert_eq!(failed.correlation.as_deref(), Some(id.as_str()));
        assert_eq!(
            (failed.reason, failed.code.as_deref()),
            (Some(Reason::Unsupported), Some("stuck"))
        );
        assert_eq!(
            failed.details,
            Some(json!({"command": "turn_on", "args": {}, "source": "user:1", "supported": ["off"]}))
        );
    }

    #[tokio::test]
    async fn camera_streams_must_point_at_the_entry_host() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        let devices = |url: &str| {
            json!({"entry": entry.id, "devices": [{"key": "cam", "name": "Cam", "secrets": {"stream": url},
                "entities": [{"key": "camera", "kind": "camera", "name": "Camera"}]}]})
        };
        let camera = entity_id(&device_id(&entry.id, "cam"), "camera");
        f.send("hub/plugins/esp/devices", devices("rtsp://u:p@192.168.1.41/stream1"))
            .await;
        f.settle().await;
        assert!(f.hub.read(|s| s.entities.contains_key(&camera)));
        assert!(!f.cameras.has(&camera));
        f.send("hub/plugins/esp/devices", devices("rtsp://u:p@192.168.1.40/stream1"))
            .await;
        f.settle().await;
        assert!(f.cameras.has(&camera));
        f.plugins.entry_removed(entry.id.clone()).await;
        f.settle().await;
        assert!(!f.cameras.has(&camera));
    }

    #[tokio::test]
    async fn start_snapshot_applies_only_after_ok() {
        let mut f = fixture().await;
        let (_, relay) = f.ready().await;
        let e = f.hub.read(|s| s.entities[&relay].clone());
        assert_eq!((e.kind, e.state, e.available), (Kind::Switch, json!(false), true));
        let snapshot = serde_json::to_string(&f.hub.read(|s| s.devices.clone())).unwrap();
        assert!(!snapshot.contains("rtsp"));
    }

    #[tokio::test]
    async fn offline_marks_entities_unavailable_and_online_restarts() {
        let mut f = fixture().await;
        let (_, relay) = f.ready().await;
        f.send("hub/plugins/esp/status", json!("offline")).await;
        f.settle().await;
        assert!(!f.hub.read(|s| s.entities[&relay].available));
        f.send("hub/plugins/esp/status", json!("online")).await;
        assert_eq!(f.next().await.0.topic, "hub/plugins/esp/start");
    }

    #[tokio::test]
    async fn manifest_about_fields_are_checked_and_listed() {
        let f = fixture().await;
        f.plugins.sender().send(Input::Connected).await.unwrap();
        f.send(
            "hub/plugins/esp/manifest",
            json!({"version": " 2.0.0 ", "setup": {"type": "object"},
                   "author": "Ada Rivers", "license": "MIT", "homepage": "http://example.com"}),
        )
        .await;
        f.settle().await;
        let info = f.plugins.list().await.remove(0);
        assert_eq!(
            (
                info.version.as_deref(),
                info.author.as_deref(),
                info.license.as_deref(),
                info.homepage
            ),
            (Some("2.0.0"), Some("Ada Rivers"), Some("MIT"), None)
        );
        let logs = f.logged(1).await;
        assert_eq!(
            (logs[0].0.as_str(), logs[0].2, logs[0].3.as_str()),
            ("esp", LogLevel::Warning, "Manifest fields ignored: homepage")
        );
    }

    #[tokio::test]
    async fn manifest_logo_is_kept_as_png_bytes() {
        use base64::Engine;
        let f = fixture().await;
        f.plugins.sender().send(Input::Connected).await.unwrap();
        let png = about::test_png(64, 64, 0);
        let logo = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        f.send(
            "hub/plugins/esp/manifest",
            json!({"version": "1.0.0", "setup": {"type": "object"}, "logo": logo}),
        )
        .await;
        f.settle().await;
        assert!(f.plugins.list().await[0].logo);
        assert_eq!(f.plugins.logo("esp").await.as_deref(), Some(&png[..]));
        assert_eq!(f.plugins.logo("other").await, None);
    }

    #[tokio::test]
    async fn an_integration_turned_off_stays_stopped_until_turned_on() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        assert!(f.plugins.set_enabled("nope".into(), false).await.is_none());
        assert!(f.plugins.set_enabled("esp".into(), false).await.unwrap().unwrap());
        let (o, stop) = f.next().await;
        assert_eq!(
            (o.topic.as_str(), stop["entry"].as_str()),
            ("hub/plugins/esp/stop", Some(entry.id.as_str()))
        );
        assert_eq!(f.plugins.statuses().await[&entry.id], EntryStatus::Off);
        assert!(f.plugins.online().await.is_empty());
        assert!(!f.plugins.list().await[0].enabled);
        assert!(
            f.hub
                .read(|s| !s.entities[&relay].available && !s.devices[&s.entities[&relay].device].enabled)
        );
        let refused = f
            .plugins
            .command(relay.clone(), "turn_on".into(), json!({}), "user:1".into(), None, 0)
            .await;
        assert_eq!(refused, Err(RequestError::Disabled));
        f.send("hub/plugins/esp/status", json!("online")).await;
        f.settle().await;
        assert!(f.out.try_recv().is_err());
        assert!(!f.plugins.set_enabled("esp".into(), false).await.unwrap().unwrap());
        assert!(f.plugins.set_enabled("esp".into(), true).await.unwrap().unwrap());
        assert_eq!(f.next().await.0.topic, "hub/plugins/esp/start");
        assert!(f.entries.disabled_plugins().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_device_turned_off_drops_states_and_refuses_commands() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        let device = device_id(&entry.id, "aa");
        let off = crate::model::Label {
            enabled: false,
            ..Default::default()
        };
        f.hub
            .send(Update::Label {
                device: device.clone(),
                label: off,
            })
            .await
            .unwrap();
        f.hub.sync().await;
        f.send(
            "hub/plugins/esp/state",
            json!({"entry": entry.id, "device": "aa", "entity": "relay", "state": true, "available": true}),
        )
        .await;
        f.settle().await;
        assert_eq!(f.hub.read(|s| s.entities[&relay].state.clone()), Value::Null);
        let refused = f
            .plugins
            .command(relay, "turn_on".into(), json!({}), "user:1".into(), None, 0)
            .await;
        assert_eq!(refused, Err(RequestError::Disabled));
        f.hub
            .send(Update::Label {
                device,
                label: Default::default(),
            })
            .await
            .unwrap();
        f.plugins.refresh(entry.id.clone()).await;
        assert_eq!(f.next().await.0.topic, "hub/plugins/esp/start");
    }

    #[tokio::test]
    async fn other_plugins_cannot_touch_an_entry() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        f.send(
            "hub/plugins/evil/state",
            json!({"entry": entry.id, "device": "aa", "entity": "relay", "state": true, "available": true}),
        )
        .await;
        f.send("hub/plugins/evil/devices", json!({"entry": entry.id, "devices": []}))
            .await;
        f.settle().await;
        assert_eq!(f.hub.read(|s| s.entities[&relay].state.clone()), json!(false));
    }

    #[tokio::test]
    async fn command_round_trip_and_state_inherits_cause() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        let plugins = f.plugins.clone();
        let r = relay.clone();
        let call = tokio::spawn(async move {
            plugins
                .command(
                    r,
                    "turn_on".into(),
                    json!({}),
                    "automation:a".into(),
                    Some("e1".into()),
                    3,
                )
                .await
        });
        let (o, req) = f.next().await;
        assert_eq!(o.topic, "hub/plugins/esp/command");
        assert_eq!(
            (req["device"].as_str(), req["entity"].as_str()),
            (Some("aa"), Some("relay"))
        );
        let id = req["id"].as_str().unwrap().to_owned();
        assert_eq!(o.response_topic.unwrap(), format!("hub/plugins/esp/reply/{id}"));
        let (mut rx, _) = f.hub.subscribe();
        f.send(
            "hub/plugins/esp/state",
            json!({"entry": entry.id, "device": "aa", "entity": "relay", "state": true, "available": true, "request": id}),
        )
        .await;
        f.send(&format!("hub/plugins/esp/reply/{id}"), json!({"type": "ok"}))
            .await;
        assert_eq!(call.await.unwrap(), Ok(Reply::Ok));
        let changed = rx.recv().await.unwrap();
        assert_eq!(changed.event.cause.as_deref(), Some(id.as_str()));
        assert_eq!(changed.event.depth, 3);
        f.send(
            "hub/plugins/esp/event",
            json!({"entry": entry.id, "device": "aa", "name": "pressed", "data": {"n": 1}}),
        )
        .await;
        let pressed = loop {
            let e = rx.recv().await.unwrap();
            if e.event.kind == "esp.pressed" {
                break e;
            }
        };
        assert_eq!(
            (pressed.event.cause.as_deref(), pressed.event.depth),
            (Some(id.as_str()), 3)
        );

        let bad = f
            .plugins
            .command(relay, "press".into(), json!({}), "user:1".into(), None, 0)
            .await;
        assert!(matches!(bad, Err(RequestError::Invalid(_))));
    }

    #[tokio::test]
    async fn radio_commands_use_the_latest_saved_stations() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        let id = entity_id(&device_id(&entry.id, "aa"), "radio");
        for sources in [vec!["Jazz"], vec!["News"], vec![]] {
            f.send(
                "hub/plugins/esp/devices",
                json!({"entry": entry.id, "devices": [{"key":"aa","name":"Clock","entities":[
                    {"key":"radio","kind":"media_player","name":"Radio","sources":sources}]}]}),
            )
            .await;
            f.settle().await;
            assert_eq!(f.hub.read(|s| s.entities[&id].sources.clone().unwrap()), sources);
            let data = match sources.first() {
                Some(&"Jazz") => json!({"source":"Jazz FM"}),
                Some(_) => json!({"source":"Jazz"}),
                None => json!({}),
            };
            let refused = f
                .plugins
                .command(id.clone(), "play".into(), data, "user:1".into(), None, 0)
                .await;
            assert!(matches!(refused, Err(RequestError::Invalid(_))));
        }
    }

    #[tokio::test]
    async fn device_parents_must_be_roots_in_the_same_inventory() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        let child = device_id(&entry.id, "child");
        let root = device_id(&entry.id, "root");
        for parent in ["root", "missing", "child"] {
            f.send(
                "hub/plugins/esp/devices",
                json!({"entry": entry.id, "devices": [
                    {"key": "child", "name": "Child", "parent": parent, "entities": []},
                    {"key": "root", "name": "Hub", "entities": []}
                ]}),
            )
            .await;
            f.settle().await;
            assert!(f.hub.read(|s| s.devices[&child].parent.as_ref() == Some(&root)));
        }
    }

    #[tokio::test]
    async fn commands_outside_a_thermostats_modes_never_reach_the_plugin() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        f.send(
            "hub/plugins/esp/devices",
            json!({"entry": entry.id, "devices": [{"key": "aa", "name": "Node", "entities": [
                {"key": "relay", "kind": "switch", "name": "Relay"},
                {"key": "heat", "kind": "thermostat", "name": "Heat", "modes": ["off", "heat"]}]}]}),
        )
        .await;
        f.settle().await;
        let heat = entity_id(&device_id(&entry.id, "aa"), "heat");
        assert_eq!(
            f.hub.read(|s| s.entities.get(&heat).and_then(|e| e.modes.clone())),
            Some(vec![ThermostatMode::Off, ThermostatMode::Heat])
        );
        for (name, data) in [
            ("set_mode", json!({"mode": "cool"})),
            ("set_setpoints", json!({"cool": 24})),
        ] {
            let refused = f
                .plugins
                .command(heat.clone(), name.into(), data, "user:1".into(), None, 0)
                .await;
            assert!(matches!(refused, Err(RequestError::Invalid(_))), "{name}");
        }

        f.send(
            "hub/plugins/esp/devices",
            json!({"entry": entry.id, "devices": [{"key": "aa", "name": "Node", "entities": [
                {"key": "relay", "kind": "switch", "name": "Relay", "modes": ["heat"]}]}]}),
        )
        .await;
        f.settle().await;
        assert!(f.hub.read(|s| s.entities.contains_key(&heat)));
    }

    #[tokio::test]
    async fn events_must_be_declared_and_valid() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        let (mut rx, _) = f.hub.subscribe();
        let e = &entry.id;
        f.send(
            "hub/plugins/esp/event",
            json!({"entry": e, "name": "unknown", "data": {}}),
        )
        .await;
        f.send(
            "hub/plugins/esp/event",
            json!({"entry": e, "name": "pressed", "data": {}}),
        )
        .await;
        f.send(
            "hub/plugins/evil/event",
            json!({"entry": e, "name": "pressed", "data": {"n": 1}}),
        )
        .await;
        f.send(
            "hub/plugins/esp/event",
            json!({"entry": e, "device": "aa", "entity": "relay", "name": "pressed", "data": {"n": 1}}),
        )
        .await;
        let e = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(e.event.data["entity"], json!(relay));
        assert_eq!(e.event.kind, "esp.pressed");
        assert_eq!(e.event.source, "plugin:esp");
        f.settle().await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn entry_update_is_acked_after_commit() {
        let mut f = fixture().await;
        let (entry, _) = f.online().await;
        let moved =
            json!({"id": "u0", "expires": now_ms() + 5000, "entry": entry.id, "data": {"host": "192.168.1.41"}});
        f.send("hub/plugins/esp/entry/update", moved).await;
        assert_eq!(
            f.next().await.1,
            json!({"type": "error", "message": "host cannot change"})
        );
        let data = json!({"host": "192.168.1.40", "token": "new"});
        let req = json!({"id": "u1", "expires": now_ms() + 5000, "entry": entry.id, "data": data});
        f.send("hub/plugins/esp/entry/update", req.clone()).await;
        let (o, reply) = f.next().await;
        assert_eq!(o.topic, "hub/plugins/esp/reply/u1");
        assert_eq!(o.correlation.as_deref(), Some("u1"));
        assert_eq!(reply, json!({"type": "ok"}));
        assert_eq!(f.entries.data(&entry.id).await.unwrap(), data);

        let expired = json!({"id": "u2", "expires": 1, "entry": entry.id, "data": {}});
        f.send("hub/plugins/esp/entry/update", expired).await;
        let control = json!({"id": "u\u{0}", "expires": now_ms() + 5000, "entry": entry.id, "data": {}});
        f.send("hub/plugins/esp/entry/update", control).await;
        f.settle().await;
        assert!(f.out.try_recv().is_err());
    }

    #[tokio::test]
    async fn update_stops_first_then_writes_and_restarts_with_the_new_data() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        let new = json!({"host": "192.168.1.40", "password": "new"});
        let update = tokio::spawn({
            let plugins = f.plugins.clone();
            let (id, data) = (entry.id.clone(), new.clone());
            async move { plugins.update("esp".into(), id, data).await }
        });
        let (o, stop) = f.next().await;
        assert_eq!(o.topic, "hub/plugins/esp/stop");
        assert_eq!(
            f.plugins.update("esp".into(), entry.id.clone(), json!({})).await,
            Err(UpdateError::Busy)
        );
        f.send("hub/plugins/esp/status", json!("online")).await;
        f.settle().await;
        assert!(f.out.try_recv().is_err());

        let rotated = json!({"host": "192.168.1.40", "token": "rotated"});
        let save = json!({"id": "u1", "expires": now_ms() + 5000, "entry": entry.id, "data": rotated});
        f.send("hub/plugins/esp/entry/update", save).await;
        assert_eq!(f.next().await.1, json!({"type": "ok"}));
        assert_eq!(f.entries.data(&entry.id).await.unwrap(), rotated);

        let stop = stop["id"].as_str().unwrap();
        f.send(&format!("hub/plugins/esp/reply/{stop}"), json!({"type": "ok"}))
            .await;
        let (o, start) = f.next().await;
        assert_eq!(o.topic, "hub/plugins/esp/start");
        assert_eq!(start["data"], new);
        assert_eq!(update.await.unwrap(), Ok(()));
        assert_eq!(f.entries.data(&entry.id).await.unwrap(), new);
    }

    #[tokio::test]
    async fn failed_update_keeps_and_restarts_the_old_data() {
        let mut f = fixture().await;
        let (entry, _) = f.ready().await;
        let update = tokio::spawn({
            let plugins = f.plugins.clone();
            let id = entry.id.clone();
            async move {
                plugins
                    .update("esp".into(), id, json!({"host": "192.168.1.40", "k": 2}))
                    .await
            }
        });
        let (_, stop) = f.next().await;
        let stop = stop["id"].as_str().unwrap();
        f.send(
            &format!("hub/plugins/esp/reply/{stop}"),
            json!({"type": "error", "message": "busy"}),
        )
        .await;
        assert_eq!(update.await.unwrap(), Err(UpdateError::Failed));
        let (o, start) = f.next().await;
        assert_eq!(o.topic, "hub/plugins/esp/start");
        assert_eq!(start["data"], json!({"host": "192.168.1.40"}));
        assert_eq!(
            f.plugins.update("other".into(), entry.id.clone(), json!({})).await,
            Err(UpdateError::NotFound)
        );
    }

    #[tokio::test]
    async fn start_buffers_only_its_own_snapshot_and_failure_takes_entry_down() {
        let mut f = fixture().await;
        let (entry, relay) = f.ready().await;
        f.send("hub/plugins/esp/status", json!("online")).await;
        let (_, start) = f.next().await;
        let id = start["id"].as_str().unwrap().to_owned();
        f.send(
            "hub/plugins/esp/devices",
            json!({"entry": entry.id, "request": "stale", "devices": []}),
        )
        .await;
        f.send(&format!("hub/plugins/esp/reply/{id}"), json!({"type": "ok"}))
            .await;
        f.settle().await;
        assert!(f.hub.read(|s| s.entities.contains_key(&relay)));

        f.send("hub/plugins/esp/status", json!("online")).await;
        let (_, start) = f.next().await;
        let id = start["id"].as_str().unwrap().to_owned();
        f.send(
            &format!("hub/plugins/esp/reply/{id}"),
            json!({"type": "error", "message": "node unreachable"}),
        )
        .await;
        f.settle().await;
        assert!(!f.hub.read(|s| s.entities[&relay].available));
        assert!(!f.hub.read(|s| s.devices[&device_id(&entry.id, "aa")].available));
    }

    #[tokio::test]
    async fn messages_for_deleted_entries_get_a_stop() {
        let mut f = fixture().await;
        f.ready().await;
        let state = json!({"entry": "gone", "device": "aa", "entity": "relay", "state": true, "available": true});
        f.send("hub/plugins/esp/state", state.clone()).await;
        f.send("hub/plugins/esp/state", state).await;
        let (o, stop) = f.next().await;
        assert_eq!(o.topic, "hub/plugins/esp/stop");
        assert_eq!(stop["entry"], "gone");
        f.settle().await;
        assert!(f.out.try_recv().is_err());
    }

    #[tokio::test]
    async fn disconnect_takes_everything_down() {
        let mut f = fixture().await;
        let (_, relay) = f.ready().await;
        f.plugins.sender().send(Input::Disconnected).await.unwrap();
        f.settle().await;
        assert!(!f.hub.read(|s| s.entities[&relay].available));
        let r = f
            .plugins
            .command(relay, "turn_on".into(), json!({}), "user:1".into(), None, 0)
            .await;
        assert!(matches!(r, Err(RequestError::NotReady(_))));
    }
}
