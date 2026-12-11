use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::{QueryBuilder, Sqlite, SqlitePool};
use tokio::sync::{mpsc, watch};
use utoipa::{IntoParams, ToSchema};

use crate::bucket::Bucket;
use crate::contract::LogLevel;
use crate::model::{DEVICE_CHANGED, Device, now_ms};
use crate::state::{Envelope, Subscriber};

pub const CORE: &str = "core";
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
const MAX_WORD: usize = 32;

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn sensitive(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    let token = word.len() >= MAX_WORD
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-' | '.'));
    token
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
    pub entry: Option<String>,
    pub source: LogSource,
    pub level: LogLevel,
    pub message: String,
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

type Row = (i64, i64, String, Option<String>, String, i64, String);

struct Record {
    time: i64,
    plugin: String,
    entry: Option<String>,
    source: LogSource,
    level: LogLevel,
    message: String,
}

#[derive(Clone)]
pub struct Logs {
    pool: SqlitePool,
    tx: mpsc::Sender<Record>,
    revision: watch::Receiver<u64>,
    dropped: Arc<AtomicU64>,
    limits: Arc<Mutex<HashMap<String, (Bucket, u64)>>>,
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
        }
    }

    pub fn write(&self, plugin: &str, entry: Option<&str>, level: LogLevel, message: &str) {
        self.push(plugin, entry, LogSource::Core, level, message);
    }

    pub fn write_plugin(&self, plugin: &str, entry: Option<&str>, level: LogLevel, message: &str) {
        self.push(plugin, entry, LogSource::Plugin, level, message);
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

    fn push(&self, plugin: &str, entry: Option<&str>, source: LogSource, level: LogLevel, message: &str) {
        let Some(dropped) = self.allowed(plugin) else {
            return;
        };
        if dropped > 0 {
            self.enqueue(Record {
                time: now_ms(),
                plugin: plugin.to_owned(),
                entry: None,
                source: LogSource::Core,
                level: LogLevel::Warning,
                message: format!("{dropped} log entries dropped (rate limit)"),
            });
        }
        self.enqueue(Record {
            time: now_ms(),
            plugin: plugin.to_owned(),
            entry: entry.map(str::to_owned),
            source,
            level,
            message: clean(message).unwrap_or_else(|| WITHHELD.to_owned()),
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
        let mut q: QueryBuilder<Sqlite> =
            QueryBuilder::new("SELECT id, time, plugin, entry, source, level, message FROM logs WHERE level >= ");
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
        Ok(rows
            .into_iter()
            .map(|(id, time, plugin, entry, source, l, message)| LogEntry {
                id,
                time,
                plugin,
                entry,
                source: if source == "plugin" {
                    LogSource::Plugin
                } else {
                    LogSource::Core
                },
                level: level(l),
                message,
            })
            .collect())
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
    let mut tx = pool.begin().await?;
    for r in batch {
        sqlx::query("INSERT INTO logs (time, plugin, entry, source, level, message) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(r.time)
            .bind(&r.plugin)
            .bind(&r.entry)
            .bind(r.source.as_str())
            .bind(rank(r.level))
            .bind(&r.message)
            .execute(&mut *tx)
            .await?;
    }
    let plugins: HashSet<&str> = batch.iter().map(|r| r.plugin.as_str()).collect();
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
                    &new.plugin,
                    Some(&new.entry),
                    LogLevel::Warning,
                    &format!("{} unavailable", new.name),
                );
            }
            (Some(old), Some(new)) if !old.available && new.available && down.remove(&new.id) => {
                logs.write(
                    &new.plugin,
                    Some(&new.entry),
                    LogLevel::Info,
                    &format!("{} available again", new.name),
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
        Record {
            time: now_ms(),
            plugin: plugin.into(),
            entry: None,
            source: LogSource::Core,
            level,
            message: message.into(),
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
        logs.write_plugin("tapo", None, LogLevel::Warning, "token user@host");
        for i in 0..30 {
            logs.write("esp", None, LogLevel::Info, &format!("m{i}"));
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
            model: None,
            manufacturer: None,
            available: true,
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
}
