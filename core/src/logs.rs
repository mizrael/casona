use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};
use tokio::sync::{mpsc, watch};
use utoipa::{IntoParams, ToSchema};

use crate::bucket::Bucket;
use crate::contract::{LogLevel, Reason};
use crate::details::{hidden, mask, sanitize, token_like};
use crate::model::{DEVICE_CHANGED, Device, now_ms};
use crate::state::{Envelope, Subscriber};

pub const CORE: &str = "core";
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_MESSAGE: usize = 256;
pub const MAX_LIST: u32 = 200;
pub const WITHHELD: &str = "Message withheld";
const KEEP_PER_PLUGIN: i64 = 500;
const KEEP_MS: i64 = 7 * 24 * 3600 * 1000;
const QUEUE: usize = 1024;
const BATCH: usize = 64;
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
const BURST: f64 = 20.0;
const PER_SECOND: f64 = 0.2;
const MAX_RELATED: i64 = 5;
const RELATED_MS: i64 = 2 * 60 * 1000;
const MAX_NAME: usize = 128;

fn sensitive(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    token_like(word)
        || word
            .split_once('@')
            .is_some_and(|(before, after)| !before.is_empty() && !after.is_empty())
}

pub fn clean(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty()
        || text.chars().count() > MAX_MESSAGE
        || text.chars().any(hidden)
        || text.to_ascii_lowercase().contains("rtsp")
        || text.split_whitespace().any(sensitive)
    {
        return None;
    }
    Some(text.to_owned())
}

fn name(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && !text.chars().any(hidden)).then(|| mask(text).chars().take(MAX_NAME).collect())
}

fn rank(level: LogLevel) -> i64 {
    match level {
        LogLevel::Info => 0,
        LogLevel::Warning => 1,
        LogLevel::Error => 2,
    }
}

fn level(rank: i64) -> LogLevel {
    match rank {
        0 => LogLevel::Info,
        1 => LogLevel::Warning,
        _ => LogLevel::Error,
    }
}

fn reason_str(reason: Reason) -> String {
    serde_json::to_value(reason)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogSource {
    Core,
    Plugin,
}

impl LogSource {
    fn as_str(self) -> &'static str {
        match self {
            LogSource::Core => "core",
            LogSource::Plugin => "plugin",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct LogEntry {
    pub id: i64,
    pub time: i64,
    pub plugin: String,
    pub version: Option<String>,
    pub entry: Option<String>,
    pub entry_name: Option<String>,
    pub device: Option<String>,
    pub device_name: Option<String>,
    pub source: LogSource,
    pub level: LogLevel,
    pub message: String,
    pub reason: Option<Reason>,
    pub code: Option<String>,
    pub correlation: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct LogDetail {
    #[serde(flatten)]
    pub entry: LogEntry,
    pub related: Vec<LogEntry>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    time: i64,
    plugin: String,
    version: Option<String>,
    entry: Option<String>,
    entry_name: Option<String>,
    device: Option<String>,
    device_name: Option<String>,
    source: String,
    level: i64,
    message: String,
    reason: Option<String>,
    code: Option<String>,
    correlation: Option<String>,
    details: Option<String>,
}

macro_rules! select {
    ($details:literal, $($rest:literal),+) => {
        concat!(
            "SELECT id, time, plugin, version, entry, entry_name, device, device_name, source, level, message, ",
            "reason, code, correlation, ",
            $details,
            " AS details FROM logs WHERE ",
            $($rest),+
        )
    };
}

macro_rules! near {
    ($scope:literal) => {
        select!(
            "NULL",
            $scope,
            " AND time BETWEEN ? AND ? AND id != ? ORDER BY abs(time - ?) LIMIT ?"
        )
    };
}

impl From<Row> for LogEntry {
    fn from(r: Row) -> LogEntry {
        LogEntry {
            id: r.id,
            time: r.time,
            plugin: r.plugin,
            version: r.version,
            entry: r.entry,
            entry_name: r.entry_name,
            device: r.device,
            device_name: r.device_name,
            source: if r.source == "plugin" {
                LogSource::Plugin
            } else {
                LogSource::Core
            },
            level: level(r.level),
            message: r.message,
            reason: r.reason.and_then(|s| serde_json::from_value(Value::String(s)).ok()),
            code: r.code,
            correlation: r.correlation,
            details: r.details.and_then(|d| serde_json::from_str(&d).ok()),
        }
    }
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Filter {
    pub plugin: Option<String>,
    pub entry: Option<String>,
    #[param(inline)]
    pub level: Option<LogLevel>,
    pub since: Option<i64>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Log {
    plugin: String,
    level: LogLevel,
    message: String,
    source: LogSource,
    entry: Option<String>,
    device: Option<(String, String)>,
    reason: Option<Reason>,
    code: Option<String>,
    correlation: Option<String>,
    details: Option<Value>,
}

impl Log {
    pub fn new(plugin: &str, level: LogLevel, message: impl Into<String>) -> Log {
        Log {
            plugin: plugin.to_owned(),
            level,
            message: message.into(),
            source: LogSource::Core,
            entry: None,
            device: None,
            reason: None,
            code: None,
            correlation: None,
            details: None,
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn by_plugin(mut self) -> Log {
        self.source = LogSource::Plugin;
        self
    }

    pub fn entry(mut self, entry: Option<&str>) -> Log {
        self.entry = entry.map(str::to_owned);
        self
    }

    pub fn device(mut self, id: &str, name: &str) -> Log {
        self.device = Some((id.to_owned(), name.to_owned()));
        self
    }

    pub fn reason(mut self, reason: Option<Reason>) -> Log {
        self.reason = reason;
        self
    }

    pub fn code(mut self, code: Option<&str>) -> Log {
        self.code = code.and_then(crate::details::code);
        self
    }

    pub fn correlation(mut self, correlation: &str) -> Log {
        self.correlation = Some(correlation.to_owned());
        self
    }

    pub fn details(mut self, details: Option<Value>) -> Log {
        self.details = details;
        self
    }
}

struct Record {
    time: i64,
    version: Option<String>,
    log: Log,
}

fn add(rows: Vec<Row>, found: &mut Vec<LogEntry>) {
    for row in rows {
        if found.len() < MAX_RELATED as usize && !found.iter().any(|f| f.id == row.id) {
            found.push(row.into());
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginStatus {
    pub status: String,
    pub run: String,
    pub since: i64,
}

#[derive(Clone)]
pub struct Logs {
    pool: SqlitePool,
    tx: mpsc::Sender<Record>,
    revision: watch::Receiver<u64>,
    dropped: Arc<AtomicU64>,
    limits: Arc<Mutex<HashMap<String, (Bucket, u64)>>>,
    versions: Arc<Mutex<HashMap<String, String>>>,
}

impl Logs {
    pub fn spawn(pool: SqlitePool) -> Logs {
        let (tx, rx) = mpsc::channel(QUEUE);
        let (revision_tx, revision) = watch::channel(0);
        tokio::spawn(write_loop(pool.clone(), rx, revision_tx));
        tokio::spawn(retention(pool.clone()));
        Logs {
            pool,
            tx,
            revision,
            dropped: Arc::default(),
            limits: Arc::default(),
            versions: Arc::default(),
        }
    }

    pub fn set_version(&self, plugin: &str, version: Option<&str>) {
        let mut versions = self.versions.lock().unwrap_or_else(|e| e.into_inner());
        match version.and_then(name) {
            Some(v) => versions.insert(plugin.to_owned(), v),
            None => versions.remove(plugin),
        };
    }

    fn version(&self, plugin: &str) -> Option<String> {
        if plugin == CORE {
            return Some(CORE_VERSION.to_owned());
        }
        let versions = self.versions.lock().unwrap_or_else(|e| e.into_inner());
        versions.get(plugin).cloned()
    }

    fn allowed(&self, plugin: &str) -> Option<u64> {
        let mut limits = self.limits.lock().unwrap_or_else(|e| e.into_inner());
        let (bucket, dropped) = limits
            .entry(plugin.to_owned())
            .or_insert_with(|| (Bucket::new(BURST, PER_SECOND), 0));
        if bucket.take(Instant::now()) {
            Some(std::mem::take(dropped))
        } else {
            *dropped += 1;
            if dropped.is_power_of_two() {
                tracing::warn!(plugin, dropped = *dropped, "log entries rate-limited");
            }
            None
        }
    }

    pub fn write(&self, mut log: Log) {
        let Some(dropped) = self.allowed(&log.plugin) else {
            return;
        };
        let version = self.version(&log.plugin);
        if dropped > 0 {
            self.enqueue(Record {
                time: now_ms(),
                version: version.clone(),
                log: Log::new(
                    &log.plugin,
                    LogLevel::Warning,
                    format!("{dropped} log entries dropped (rate limit)"),
                ),
            });
        }
        log.message = clean(&log.message).unwrap_or_else(|| WITHHELD.to_owned());
        log.device = log
            .device
            .and_then(|(id, n)| name(&id).map(|id| (id, name(&n).unwrap_or_default())));
        log.details = log.details.and_then(sanitize);
        self.enqueue(Record {
            time: now_ms(),
            version,
            log,
        });
    }

    fn enqueue(&self, record: Record) {
        if self.tx.try_send(record).is_err() {
            let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped.is_power_of_two() {
                tracing::warn!(dropped, "log queue full, entries dropped");
            }
        }
    }

    pub fn revision(&self) -> watch::Receiver<u64> {
        self.revision.clone()
    }

    pub async fn list(&self, filter: &Filter) -> sqlx::Result<Vec<LogEntry>> {
        let mut q: QueryBuilder<Sqlite> = QueryBuilder::new(select!("NULL", "level >= "));
        q.push_bind(filter.level.map_or(0, rank));
        if let Some(plugin) = &filter.plugin {
            q.push(" AND plugin = ").push_bind(plugin);
        }
        if let Some(entry) = &filter.entry {
            q.push(" AND entry = ").push_bind(entry);
        }
        if let Some(since) = filter.since {
            q.push(" AND time >= ").push_bind(since);
        }
        q.push(" ORDER BY id DESC LIMIT ")
            .push_bind(i64::from(filter.limit.unwrap_or(MAX_LIST).clamp(1, MAX_LIST)));
        let rows: Vec<Row> = q.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(LogEntry::from).collect())
    }

    pub async fn get(&self, id: i64) -> sqlx::Result<Option<LogDetail>> {
        let row: Option<Row> = sqlx::query_as(select!("details", "id = ?"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        let Some(entry) = row.map(LogEntry::from) else {
            return Ok(None);
        };
        let related = self.related(&entry).await?;
        Ok(Some(LogDetail { entry, related }))
    }

    async fn related(&self, of: &LogEntry) -> sqlx::Result<Vec<LogEntry>> {
        let mut found: Vec<LogEntry> = Vec::new();
        if let Some(correlation) = &of.correlation {
            let rows = sqlx::query_as(select!("NULL", "correlation = ? AND id != ? ORDER BY id LIMIT ?"))
                .bind(correlation)
                .bind(of.id)
                .bind(MAX_RELATED)
                .fetch_all(&self.pool)
                .await?;
            add(rows, &mut found);
        }
        let mut scopes: Vec<(&'static str, &str)> = Vec::new();
        if let Some(device) = &of.device {
            scopes.push((near!("device = ?"), device.as_str()));
        }
        if let Some(entry) = &of.entry {
            scopes.push((near!("entry = ?"), entry.as_str()));
        }
        if scopes.is_empty() {
            scopes.push((near!("plugin = ? AND entry IS NULL"), of.plugin.as_str()));
        }
        for (scope, value) in scopes {
            if found.len() >= MAX_RELATED as usize {
                break;
            }
            let rows = sqlx::query_as(scope)
                .bind(value)
                .bind(of.time - RELATED_MS)
                .bind(of.time + RELATED_MS)
                .bind(of.id)
                .bind(of.time)
                .bind(MAX_RELATED)
                .fetch_all(&self.pool)
                .await?;
            add(rows, &mut found);
        }
        found.sort_by_key(|l| (l.time, l.id));
        Ok(found)
    }

    pub async fn plugin_statuses(&self) -> sqlx::Result<HashMap<String, PluginStatus>> {
        let rows: Vec<(String, String, String, i64)> =
            sqlx::query_as("SELECT plugin, status, run, since FROM plugin_status")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(plugin, status, run, since)| (plugin, PluginStatus { status, run, since }))
            .collect())
    }

    pub async fn save_plugin_status(&self, plugin: &str, status: &PluginStatus) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO plugin_status (plugin, status, run, since) VALUES (?, ?, ?, ?) \
             ON CONFLICT (plugin) DO UPDATE SET status = excluded.status, run = excluded.run, since = excluded.since",
        )
        .bind(plugin)
        .bind(&status.status)
        .bind(&status.run)
        .bind(status.since)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub fn devices(&self) -> Subscriber {
        let (tx, rx) = mpsc::channel(256);
        tokio::spawn(watch_devices(self.clone(), rx));
        tx
    }
}

async fn write_loop(pool: SqlitePool, mut rx: mpsc::Receiver<Record>, revision: watch::Sender<u64>) {
    let mut batch = Vec::with_capacity(BATCH);
    while rx.recv_many(&mut batch, BATCH).await > 0 {
        match insert(&pool, &batch).await {
            Ok(()) => revision.send_modify(|r| *r += 1),
            Err(e) => tracing::warn!(error = %e, dropped = batch.len(), "writing log entries failed"),
        }
        batch.clear();
    }
}

async fn insert(pool: &SqlitePool, batch: &[Record]) -> sqlx::Result<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    for r in batch {
        let log = &r.log;
        let (device, device_name) = log.device.clone().unzip();
        let entry_name = match &log.entry {
            Some(entry) => sqlx::query_scalar::<_, String>("SELECT title FROM entries WHERE id = ?")
                .bind(entry)
                .fetch_optional(&mut *tx)
                .await?
                .and_then(|t| name(&t)),
            None => None,
        };
        sqlx::query(
            "INSERT INTO logs (time, plugin, version, entry, entry_name, device, device_name, source, level, message, \
             reason, code, correlation, details) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(r.time)
        .bind(&log.plugin)
        .bind(&r.version)
        .bind(&log.entry)
        .bind(entry_name)
        .bind(device)
        .bind(device_name.filter(|n| !n.is_empty()))
        .bind(log.source.as_str())
        .bind(rank(log.level))
        .bind(&log.message)
        .bind(log.reason.map(reason_str))
        .bind(&log.code)
        .bind(&log.correlation)
        .bind(log.details.as_ref().map(Value::to_string))
        .execute(&mut *tx)
        .await?;
    }
    let plugins: HashSet<&str> = batch.iter().map(|r| r.log.plugin.as_str()).collect();
    for plugin in plugins {
        sqlx::query(
            "DELETE FROM logs WHERE plugin = ? AND id <= \
             (SELECT id FROM logs WHERE plugin = ? ORDER BY id DESC LIMIT 1 OFFSET ?)",
        )
        .bind(plugin)
        .bind(plugin)
        .bind(KEEP_PER_PLUGIN)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

async fn retention(pool: SqlitePool) {
    let mut tick = tokio::time::interval(PRUNE_EVERY);
    loop {
        tick.tick().await;
        if let Err(e) = sqlx::query("DELETE FROM logs WHERE time < ?")
            .bind(now_ms() - KEEP_MS)
            .execute(&pool)
            .await
        {
            tracing::warn!(error = %e, "log retention failed");
        }
    }
}

fn device(value: Option<&serde_json::Value>) -> Option<Device> {
    value.and_then(|v| Device::deserialize(v).ok())
}

async fn watch_devices(logs: Logs, mut rx: mpsc::Receiver<Arc<Envelope>>) {
    let mut down: HashSet<String> = HashSet::new();
    while let Some(envelope) = rx.recv().await {
        if envelope.event.kind != DEVICE_CHANGED {
            continue;
        }
        let data = &envelope.event.data;
        match (device(data.get("old")), device(data.get("new"))) {
            (Some(old), Some(new)) if old.available && !new.available => {
                down.insert(new.id.clone());
                logs.write(
                    Log::new(&new.plugin, LogLevel::Warning, format!("{} unavailable", new.name))
                        .entry(Some(&new.entry))
                        .device(&new.id, &new.name),
                );
            }
            (Some(old), Some(new)) if !old.available && new.available && down.remove(&new.id) => {
                logs.write(
                    Log::new(&new.plugin, LogLevel::Info, format!("{} available again", new.name))
                        .entry(Some(&new.entry))
                        .device(&new.id, &new.name),
                );
            }
            (Some(old), None) => {
                down.remove(&old.id);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::new_event;

    #[test]
    fn clean_rejects_secrets_and_hidden_text() {
        assert_eq!(clean("  Cannot reach Mysa "), Some("Cannot reach Mysa".into()));
        assert_eq!(name(" guido@example.com "), Some("g•••@•••".into()));
        assert_eq!(clean(&("ab ".repeat(85) + "a")).map(|s| s.len()), Some(256));
        for bad in [
            "",
            &("ab ".repeat(85) + "ab"),
            "line\nbreak",
            "bell\u{7}",
            "rtl \u{202e}txet",
            "stream RTSP://cam/1 failed",
            "rtsps://cam:322/stream1",
            "token eyJhbGciOiJIUzI1NiJ9abcdefghijklmnop.qrs",
            "login https://user:pw@example.com failed",
            "signed in as alice@example.com",
        ] {
            assert_eq!(clean(bad), None, "{bad:?}");
        }
    }

    async fn logs() -> (Logs, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("t.db")).await.unwrap();
        (Logs::spawn(pool), dir)
    }

    async fn settle(logs: &Logs, revision: u64) {
        let mut rx = logs.revision();
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|r| *r >= revision))
            .await
            .unwrap()
            .unwrap();
    }

    fn record(plugin: &str, level: LogLevel, message: &str) -> Record {
        at(now_ms(), Log::new(plugin, level, message))
    }

    fn at(time: i64, log: Log) -> Record {
        Record {
            time,
            version: None,
            log,
        }
    }

    #[tokio::test]
    async fn keeps_the_newest_per_plugin_and_filters() {
        let (logs, _dir) = logs().await;
        let batch: Vec<Record> = (0..(KEEP_PER_PLUGIN + 20))
            .map(|i| record("mysa", LogLevel::Info, &format!("m{i}")))
            .collect();
        for chunk in batch.chunks(BATCH) {
            insert(&logs.pool, chunk).await.unwrap();
        }
        insert(
            &logs.pool,
            &[
                record("tapo", LogLevel::Error, "Cannot reach the camera"),
                record("tapo", LogLevel::Warning, "Retrying"),
            ],
        )
        .await
        .unwrap();

        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM logs WHERE plugin = 'mysa'")
            .fetch_one(&logs.pool)
            .await
            .unwrap();
        assert_eq!(n, KEEP_PER_PLUGIN);
        let newest = logs
            .list(&Filter {
                plugin: Some("mysa".into()),
                limit: Some(1),
                ..Filter::default()
            })
            .await
            .unwrap();
        assert_eq!(newest[0].message, format!("m{}", KEEP_PER_PLUGIN + 19));

        let warnings = logs
            .list(&Filter {
                level: Some(LogLevel::Warning),
                ..Filter::default()
            })
            .await
            .unwrap();
        let texts: Vec<&str> = warnings.iter().map(|l| l.message.as_str()).collect();
        assert_eq!(texts, ["Retrying", "Cannot reach the camera"]);
    }

    #[tokio::test]
    async fn writes_are_cleaned_and_rate_limited_per_plugin() {
        let (logs, _dir) = logs().await;
        logs.write(Log::new("tapo", LogLevel::Warning, "token user@host").by_plugin());
        for i in 0..30 {
            logs.write(Log::new("esp", LogLevel::Info, format!("m{i}")));
        }
        let mut rows = Vec::new();
        for _ in 0..100 {
            rows = logs.list(&Filter::default()).await.unwrap();
            if rows.len() == 1 + BURST as usize {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(rows.len(), 1 + BURST as usize);
        let tapo = rows.iter().find(|r| r.plugin == "tapo").unwrap();
        assert_eq!((tapo.message.as_str(), tapo.source), (WITHHELD, LogSource::Plugin));
        assert_eq!(logs.allowed("esp"), None);
    }

    fn changed(old: Option<&Device>, new: Option<&Device>) -> Arc<Envelope> {
        let id = new.or(old).unwrap().id.clone();
        Arc::new(Envelope {
            revision: 1,
            event: new_event(
                DEVICE_CHANGED,
                "plugin:esphome".into(),
                serde_json::json!({ "device": id, "old": old, "new": new }),
                None,
                0,
            ),
        })
    }

    #[tokio::test]
    async fn device_availability_changes_are_logged_once() {
        let (logs, _dir) = logs().await;
        let tx = logs.devices();
        let up = Device {
            id: "d1".into(),
            plugin: "esphome".into(),
            entry: "e1".into(),
            key: "k".into(),
            name: "Kitchen".into(),
            room: None,
            display_type: None,
            icon: None,
            model: None,
            manufacturer: None,
            parent: None,
            available: true,
            enabled: true,
            always_on: false,
            snapshot_minutes: None,
        };
        let down = Device {
            available: false,
            ..up.clone()
        };
        tx.send(changed(Some(&down), Some(&up))).await.unwrap();
        tx.send(changed(Some(&up), Some(&down))).await.unwrap();
        tx.send(changed(Some(&down), Some(&up))).await.unwrap();
        settle(&logs, 1).await;
        let mut rows = Vec::new();
        for _ in 0..50 {
            rows = logs.list(&Filter::default()).await.unwrap();
            if rows.len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let texts: Vec<(&str, LogLevel)> = rows.iter().map(|l| (l.message.as_str(), l.level)).collect();
        assert_eq!(
            texts,
            [
                ("Kitchen available again", LogLevel::Info),
                ("Kitchen unavailable", LogLevel::Warning)
            ]
        );
        assert_eq!(rows[0].entry.as_deref(), Some("e1"));
    }

    async fn wait_for(logs: &Logs, n: usize) -> Vec<LogEntry> {
        let mut rows = Vec::new();
        for _ in 0..100 {
            rows = logs.list(&Filter::default()).await.unwrap();
            if rows.len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        rows
    }

    #[tokio::test]
    async fn details_are_sanitized_on_write_with_version_and_names() {
        let (logs, _dir) = logs().await;
        sqlx::query(
            "INSERT INTO entries (id, plugin, title, data, created_at) VALUES ('e1', 'mysa', 'Demo Home', x'00', 0)",
        )
        .execute(&logs.pool)
        .await
        .unwrap();
        logs.set_version("mysa", Some("0.1.0"));
        logs.write(
            Log::new("mysa", LogLevel::Error, "Sign-in refused: wrong email or password")
                .by_plugin()
                .entry(Some("e1"))
                .device("e1.d", "Basement")
                .reason(Some(Reason::WrongCredentials))
                .code(Some("NotAuthorizedException"))
                .correlation("c1")
                .details(Some(serde_json::json!({
                    "username": "fake.user@example.com",
                    "password": "hunter2-secret",
                    "status": 400
                }))),
        );
        logs.write(
            Log::new("mysa", LogLevel::Info, "x")
                .code(Some("bad code"))
                .details(Some(serde_json::json!([1]))),
        );
        logs.write(Log::new(CORE, LogLevel::Info, "Core started"));
        let rows = wait_for(&logs, 3).await;
        let id = rows.iter().find(|r| r.correlation.is_some()).unwrap().id;
        let detail = logs.get(id).await.unwrap().unwrap().entry;
        assert_eq!(detail.version.as_deref(), Some("0.1.0"));
        assert_eq!(detail.entry_name.as_deref(), Some("Demo Home"));
        assert_eq!(
            (detail.device.as_deref(), detail.device_name.as_deref()),
            (Some("e1.d"), Some("Basement"))
        );
        assert_eq!(detail.reason, Some(Reason::WrongCredentials));
        assert_eq!(detail.code.as_deref(), Some("NotAuthorizedException"));
        assert_eq!(
            detail.details,
            Some(serde_json::json!({"username": "f•••@•••", "status": 400}))
        );
        let (raw,): (String,) = sqlx::query_as("SELECT group_concat(coalesce(details, ''), '|') FROM logs")
            .fetch_one(&logs.pool)
            .await
            .unwrap();
        assert!(!raw.contains("hunter2") && !raw.contains("example.com"));
        let plain = rows.iter().find(|r| r.message == "x").unwrap();
        assert_eq!(
            (
                plain.code.as_ref(),
                logs.get(plain.id).await.unwrap().unwrap().entry.details
            ),
            (None, None)
        );
        assert_eq!(
            rows.iter().find(|r| r.plugin == CORE).unwrap().version.as_deref(),
            Some(CORE_VERSION)
        );
    }

    async fn id_of(logs: &Logs, message: &str) -> i64 {
        let (id,): (i64,) = sqlx::query_as("SELECT id FROM logs WHERE message = ?")
            .bind(message)
            .fetch_one(&logs.pool)
            .await
            .unwrap();
        id
    }

    #[tokio::test]
    async fn related_prefers_correlation_then_device_entry_or_plugin_nearby() {
        let (logs, _dir) = logs().await;
        let t = now_ms();
        let min = 60_000;
        insert(
            &logs.pool,
            &[
                at(
                    t - 10 * min,
                    Log::new("mysa", LogLevel::Info, "far, same command").correlation("cmd"),
                ),
                at(
                    t - 3 * min,
                    Log::new("mysa", LogLevel::Info, "too early").entry(Some("e1")),
                ),
                at(
                    t - min,
                    Log::new("mysa", LogLevel::Info, "same device")
                        .entry(Some("e1"))
                        .device("d1", "D"),
                ),
                at(
                    t,
                    Log::new("mysa", LogLevel::Error, "failed")
                        .entry(Some("e1"))
                        .device("d1", "D")
                        .correlation("cmd"),
                ),
                at(
                    t + min,
                    Log::new("mysa", LogLevel::Info, "same entry").entry(Some("e1")),
                ),
                at(
                    t + min,
                    Log::new("mysa", LogLevel::Info, "other entry").entry(Some("e2")),
                ),
                at(t + min, Log::new("tapo", LogLevel::Info, "other plugin")),
                at(
                    t + 2 * min,
                    Log::new("tapo", LogLevel::Warning, "Plugin stopped unexpectedly"),
                ),
                at(t + 3 * min, Log::new("tapo", LogLevel::Info, "Plugin started")),
                at(
                    t + 2 * min,
                    Log::new("tapo", LogLevel::Info, "tapo entry").entry(Some("e3")),
                ),
            ],
        )
        .await
        .unwrap();
        let texts = |d: LogDetail| d.related.into_iter().map(|l| l.message).collect::<Vec<_>>();
        let failed = logs.get(id_of(&logs, "failed").await).await.unwrap().unwrap();
        assert_eq!(texts(failed), ["far, same command", "same device", "same entry"]);
        let stopped = logs
            .get(id_of(&logs, "Plugin stopped unexpectedly").await)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(texts(stopped), ["other plugin", "Plugin started"]);
        assert_eq!(logs.get(i64::MAX).await.unwrap(), None);

        let plan: Vec<(i64, i64, i64, String)> =
            sqlx::query_as("EXPLAIN QUERY PLAN SELECT id FROM logs WHERE device = ? AND time BETWEEN ? AND ?")
                .bind("d1")
                .bind(0)
                .bind(1)
                .fetch_all(&logs.pool)
                .await
                .unwrap();
        assert!(plan.iter().any(|p| p.3.contains("logs_device_time")), "{plan:?}");
    }
}
