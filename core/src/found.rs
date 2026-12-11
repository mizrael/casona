use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::{Notify, mpsc, watch};
use utoipa::ToSchema;

use crate::model::now_ms;
use crate::plugins::Plugins;
use crate::state::Hub;

pub const TOPIC: &str = "hub/discovery/found";
pub const MAX_PAYLOAD: usize = 1024;
const MAX_TEXT: usize = 64;
const MAX_NEW: i64 = 64;
const STALE_MS: i64 = 24 * 3600 * 1000;
const TOUCH_MS: i64 = 3600 * 1000;
const BURST: f64 = 50.0;
const PER_SECOND: f64 = 5.0;
const RECOUNT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    source: String,
    address: String,
    name: String,
    id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    vendor: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sighting {
    pub plugin: &'static str,
    pub ident: String,
    pub address: String,
    pub name: String,
    pub model: Option<String>,
    pub merge_by_address: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct FoundItem {
    pub id: i64,
    pub plugin: String,
    pub address: String,
    pub name: String,
    pub model: Option<String>,
    #[sqlx(skip)]
    pub prefill: BTreeMap<String, String>,
    #[serde(skip)]
    pub ident: String,
}

pub fn local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn text(value: &str) -> Option<String> {
    let value = value.trim();
    let ok = !value.is_empty() && value.chars().count() <= MAX_TEXT && !value.chars().any(char::is_control);
    ok.then(|| value.to_owned())
}

fn optional(value: Option<String>) -> Option<Option<String>> {
    match value {
        None => Some(None),
        Some(v) => text(&v).map(Some),
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_TEXT
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'_' | b'.'))
}

fn mac(id: &str) -> Option<String> {
    let hex: String = id
        .chars()
        .filter(|c| !matches!(c, ':' | '-'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (hex.len() == 12 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

fn tapo_marker(values: &[Option<&str>]) -> bool {
    values.iter().flatten().any(|v| {
        let v = v.to_ascii_lowercase();
        v.contains("tapo") || v.contains("tp-link")
    })
}

pub fn parse(payload: &[u8]) -> Option<Sighting> {
    if payload.len() > MAX_PAYLOAD {
        return None;
    }
    let c: Candidate = serde_json::from_slice(payload).ok()?;
    let address: IpAddr = c.address.parse().ok()?;
    if !local(address) || !valid_id(&c.id) {
        return None;
    }
    let name = text(&c.name)?;
    let model = optional(c.model)?;
    let vendor = optional(c.vendor)?;
    let (plugin, ident, merge_by_address) = match c.source.as_str() {
        "esphome" => ("esphome", mac(&c.id)?, false),
        "tplink" => ("tapo", mac(&c.id)?, false),
        "onvif" if tapo_marker(&[Some(&name), model.as_deref(), vendor.as_deref()]) => {
            ("tapo", format!("onvif-{}", c.id), true)
        }
        _ => return None,
    };
    Some(Sighting {
        plugin,
        ident,
        address: address.to_string(),
        name,
        model,
        merge_by_address,
    })
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn new() -> Self {
        Bucket {
            tokens: BURST,
            at: Instant::now(),
        }
    }

    fn take(&mut self, now: Instant) -> bool {
        self.tokens = (self.tokens + now.duration_since(self.at).as_secs_f64() * PER_SECOND).min(BURST);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

pub async fn store(pool: &SqlitePool, s: &Sighting, now: i64) -> sqlx::Result<bool> {
    if s.merge_by_address {
        let other: Option<i64> =
            sqlx::query_scalar("SELECT id FROM found WHERE plugin = ? AND address = ? AND ident <> ? LIMIT 1")
                .bind(s.plugin)
                .bind(&s.address)
                .bind(&s.ident)
                .fetch_optional(pool)
                .await?;
        if let Some(id) = other {
            sqlx::query("UPDATE found SET last_seen = ? WHERE id = ? AND state = 'new' AND last_seen < ?")
                .bind(now)
                .bind(id)
                .bind(now - TOUCH_MS)
                .execute(pool)
                .await?;
            return Ok(false);
        }
    } else {
        sqlx::query("UPDATE OR IGNORE found SET ident = ? WHERE plugin = ? AND address = ? AND ident LIKE 'onvif-%'")
            .bind(&s.ident)
            .bind(s.plugin)
            .bind(&s.address)
            .execute(pool)
            .await?;
        sqlx::query("DELETE FROM found WHERE plugin = ? AND address = ? AND ident LIKE 'onvif-%' AND state = 'new'")
            .bind(s.plugin)
            .bind(&s.address)
            .execute(pool)
            .await?;
    }
    let inserted = sqlx::query(
        "INSERT INTO found (plugin, ident, address, name, model, last_seen) VALUES (?, ?, ?, ?, ?, ?) \
         ON CONFLICT (plugin, ident) DO NOTHING",
    )
    .bind(s.plugin)
    .bind(&s.ident)
    .bind(&s.address)
    .bind(&s.name)
    .bind(&s.model)
    .bind(now)
    .execute(pool)
    .await?
    .rows_affected()
        == 1;
    if inserted {
        sqlx::query(
            "DELETE FROM found WHERE state = 'new' AND (last_seen < ? OR id NOT IN \
             (SELECT id FROM found WHERE state = 'new' ORDER BY last_seen DESC, id DESC LIMIT ?))",
        )
        .bind(now - STALE_MS)
        .bind(MAX_NEW)
        .execute(pool)
        .await?;
        return Ok(true);
    }
    let changed = sqlx::query(
        "UPDATE found SET address = ?, name = ?, model = ?, last_seen = ? WHERE plugin = ? AND ident = ? \
         AND state = 'new' AND (address <> ? OR name <> ? OR model IS NOT ?)",
    )
    .bind(&s.address)
    .bind(&s.name)
    .bind(&s.model)
    .bind(now)
    .bind(s.plugin)
    .bind(&s.ident)
    .bind(&s.address)
    .bind(&s.name)
    .bind(&s.model)
    .execute(pool)
    .await?
    .rows_affected()
        > 0;
    if !changed {
        sqlx::query(
            "UPDATE found SET last_seen = ? WHERE plugin = ? AND ident = ? AND state = 'new' AND last_seen < ?",
        )
        .bind(now)
        .bind(s.plugin)
        .bind(&s.ident)
        .bind(now - TOUCH_MS)
        .execute(pool)
        .await?;
    }
    Ok(changed)
}

pub fn shown(rows: Vec<FoundItem>, online: &[String], configured: &HashSet<(String, String)>) -> Vec<FoundItem> {
    rows.into_iter()
        .filter(|r| online.contains(&r.plugin) && !configured.contains(&(r.plugin.clone(), r.ident.clone())))
        .collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Count {
    pub count: usize,
    pub revision: u64,
}

#[derive(Clone)]
pub struct Found {
    pool: SqlitePool,
    hub: Hub,
    plugins: Plugins,
    changed: Arc<Notify>,
    count: watch::Receiver<Count>,
}

impl Found {
    pub fn spawn(pool: SqlitePool, hub: Hub, plugins: Plugins, rx: mpsc::Receiver<Vec<u8>>) -> Found {
        let (tx, count) = watch::channel(Count::default());
        let found = Found {
            pool,
            hub,
            plugins,
            changed: Arc::new(Notify::new()),
            count,
        };
        tokio::spawn(ingest(found.clone(), rx));
        tokio::spawn(recount(found.clone(), tx));
        found
    }

    pub fn count(&self) -> watch::Receiver<Count> {
        self.count.clone()
    }

    pub async fn visible(&self) -> sqlx::Result<Vec<FoundItem>> {
        let online = self.plugins.online().await;
        if online.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<FoundItem> = sqlx::query_as(
            "SELECT id, plugin, ident, address, name, model FROM found \
             WHERE state = 'new' AND last_seen >= ? ORDER BY id",
        )
        .bind(now_ms() - STALE_MS)
        .fetch_all(&self.pool)
        .await?;
        if rows.is_empty() {
            return Ok(rows);
        }
        let wanted: HashSet<(&str, &str)> = rows.iter().map(|r| (r.plugin.as_str(), r.ident.as_str())).collect();
        let configured: HashSet<(String, String)> = self.hub.read(|s| {
            s.devices
                .values()
                .filter(|d| wanted.contains(&(d.plugin.as_str(), d.key.as_str())))
                .map(|d| (d.plugin.clone(), d.key.clone()))
                .collect()
        });
        let mut items = shown(rows, &online, &configured);
        for item in &mut items {
            item.prefill = BTreeMap::from([("host".to_owned(), item.address.clone())]);
        }
        Ok(items)
    }

    pub async fn get(&self, id: i64, plugin: &str) -> sqlx::Result<Option<FoundItem>> {
        Ok(self
            .visible()
            .await?
            .into_iter()
            .find(|f| f.id == id && f.plugin == plugin))
    }

    pub async fn ignore(&self, id: i64) -> sqlx::Result<bool> {
        self.set_state(id, "new", "ignored").await
    }

    pub async fn added(&self, id: i64) -> sqlx::Result<bool> {
        self.set_state(id, "new", "added").await
    }

    pub async fn reopen(&self, id: i64) -> sqlx::Result<bool> {
        self.set_state(id, "added", "new").await
    }

    async fn set_state(&self, id: i64, from: &str, to: &str) -> sqlx::Result<bool> {
        let done = sqlx::query("UPDATE found SET state = ? WHERE id = ? AND state = ?")
            .bind(to)
            .bind(id)
            .bind(from)
            .execute(&self.pool)
            .await?
            .rows_affected()
            == 1;
        if done {
            self.changed.notify_one();
        }
        Ok(done)
    }
}

fn log_drop(counter: &mut u64, what: &str) {
    *counter += 1;
    if counter.is_power_of_two() {
        tracing::warn!(dropped = *counter, "discovery: dropped {what} announcements");
    }
}

async fn ingest(found: Found, mut rx: mpsc::Receiver<Vec<u8>>) {
    let mut bucket = Bucket::new();
    let (mut limited, mut invalid) = (0u64, 0u64);
    while let Some(payload) = rx.recv().await {
        if !bucket.take(Instant::now()) {
            log_drop(&mut limited, "rate-limited");
            continue;
        }
        let Some(sighting) = parse(&payload) else {
            log_drop(&mut invalid, "invalid");
            continue;
        };
        match store(&found.pool, &sighting, now_ms()).await {
            Ok(true) => found.changed.notify_one(),
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "discovery: storing a sighting failed"),
        }
    }
}

async fn recount(found: Found, tx: watch::Sender<Count>) {
    let mut tick = tokio::time::interval(RECOUNT);
    let mut last = 0u64;
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = found.changed.notified() => {}
        }
        match found.visible().await {
            Ok(items) => {
                let mut hasher = DefaultHasher::new();
                for i in &items {
                    (i.id, &i.address, &i.name, &i.model).hash(&mut hasher);
                }
                let signature = hasher.finish();
                if signature != last {
                    last = signature;
                    tx.send_modify(|c| {
                        c.count = items.len();
                        c.revision += 1;
                    });
                }
            }
            Err(e) => tracing::warn!(error = %e, "discovery: counting found items failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sighting(payload: serde_json::Value) -> Option<Sighting> {
        parse(payload.to_string().as_bytes())
    }

    fn esphome(name: &str, mac: &str, address: &str) -> serde_json::Value {
        json!({"source": "esphome", "address": address, "name": name, "id": mac})
    }

    #[test]
    fn esphome_maps_to_its_plugin_keyed_by_mac() {
        let s = sighting(esphome("Kitchen", "00:00:5E:00:53:79", "192.168.1.20")).unwrap();
        assert_eq!(
            (s.plugin, s.ident.as_str(), s.address.as_str()),
            ("esphome", "00005e005379", "192.168.1.20")
        );
    }

    #[test]
    fn untrusted_fields_are_validated() {
        assert!(sighting(esphome("ok", "00:00:5e:00:53:79", "8.8.8.8")).is_none());
        assert!(sighting(esphome("ok", "00:00:5e:00:53:79", "127.0.0.1")).is_none());
        assert!(sighting(esphome("ok", "00:00:5e:00:53:79", "kitchen.local")).is_none());
        assert!(sighting(esphome("ok", "not-a-mac", "10.0.0.2")).is_none());
        assert!(sighting(esphome("a\u{1b}[31m", "00:00:5e:00:53:79", "10.0.0.2")).is_none());
        assert!(sighting(esphome(&"x".repeat(65), "00:00:5e:00:53:79", "10.0.0.2")).is_none());
        assert!(sighting(esphome("  ", "00:00:5e:00:53:79", "10.0.0.2")).is_none());
        let mut extra = esphome("ok", "00:00:5e:00:53:79", "10.0.0.2");
        extra["html"] = json!("<b>");
        assert!(sighting(extra).is_none());
        assert!(parse(&vec![b' '; MAX_PAYLOAD + 1]).is_none());
        assert!(sighting(esphome("ok", "00:00:5e:00:53:79", "fd00::5")).is_some());
        assert!(sighting(json!({"source": "upnp", "address": "10.0.0.2", "name": "x", "id": "x"})).is_none());
    }

    #[test]
    fn cameras_map_to_tapo_only_with_a_tapo_marker() {
        let onvif = |vendor: &str| json!({"source": "onvif", "address": "10.0.0.9", "name": "C200", "id": "urn:uuid:1-2", "vendor": vendor});
        assert_eq!(sighting(onvif("TP-Link")).unwrap().plugin, "tapo");
        assert!(sighting(onvif("Acme")).is_none());
        let tplink = json!({"source": "tplink", "address": "10.0.0.9", "name": "C200", "id": "AA-BB-CC-DD-EE-FF"});
        assert_eq!(sighting(tplink).unwrap().ident, "aabbccddeeff");
    }

    #[test]
    fn the_bucket_limits_bursts_and_refills() {
        let mut b = Bucket::new();
        let now = b.at;
        assert_eq!((0..100).filter(|_| b.take(now)).count(), BURST as usize);
        assert!(b.take(now + Duration::from_secs(1)));
    }

    async fn pool() -> (SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (crate::db::open(&dir.path().join("t.db")).await.unwrap(), dir)
    }

    async fn rows(pool: &SqlitePool) -> Vec<(String, String, String)> {
        sqlx::query_as("SELECT ident, address, state FROM found ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn store_upserts_caps_and_merges_cameras_by_address() {
        let (pool, _dir) = pool().await;
        let s = |mac: &str, ip: &str| sighting(esphome("n", mac, ip)).unwrap();
        assert!(store(&pool, &s("000000000001", "10.0.0.1"), 1).await.unwrap());
        assert!(!store(&pool, &s("000000000001", "10.0.0.1"), 2).await.unwrap());
        assert!(store(&pool, &s("000000000001", "10.0.0.2"), 3).await.unwrap());
        assert_eq!(rows(&pool).await[0].1, "10.0.0.2");

        sqlx::query("UPDATE found SET state = 'ignored'")
            .execute(&pool)
            .await
            .unwrap();
        for i in 2..=(MAX_NEW + 5) {
            store(&pool, &s(&format!("{i:012x}"), "10.0.0.3"), 10 + i)
                .await
                .unwrap();
        }
        let all = rows(&pool).await;
        assert_eq!(all.iter().filter(|r| r.2 == "new").count(), MAX_NEW as usize);
        assert_eq!(all[0].2, "ignored");

        let tplink = json!({"source": "tplink", "address": "10.0.0.9", "name": "C", "id": "aabbccddeeff"});
        store(&pool, &sighting(tplink).unwrap(), 500).await.unwrap();
        let onvif = json!({"source": "onvif", "address": "10.0.0.9", "name": "Tapo C", "id": "u1"});
        assert!(!store(&pool, &sighting(onvif).unwrap(), 501).await.unwrap());
        assert!(!rows(&pool).await.iter().any(|r| r.0.starts_with("onvif-")));

        let onvif = json!({"source": "onvif", "address": "10.0.0.8", "name": "Tapo C", "id": "u2"});
        store(&pool, &sighting(onvif).unwrap(), 600).await.unwrap();
        let tplink = json!({"source": "tplink", "address": "10.0.0.8", "name": "C", "id": "aabbccddee08"});
        store(&pool, &sighting(tplink).unwrap(), 601).await.unwrap();
        let at: Vec<_> = rows(&pool).await.into_iter().filter(|r| r.1 == "10.0.0.8").collect();
        assert_eq!(at.len(), 1);
        assert_eq!(at[0].0, "aabbccddee08");
    }

    #[test]
    fn shown_needs_an_online_plugin_and_no_configured_device() {
        let item = |id: i64, plugin: &str, ident: &str| FoundItem {
            id,
            plugin: plugin.into(),
            address: "10.0.0.1".into(),
            name: "n".into(),
            model: None,
            prefill: BTreeMap::new(),
            ident: ident.into(),
        };
        let device = crate::model::Device {
            id: "d".into(),
            plugin: "esphome".into(),
            entry: "e".into(),
            key: "aa".into(),
            name: "n".into(),
            room: None,
            model: None,
            manufacturer: None,
            available: true,
        };
        let rows = vec![
            item(1, "esphome", "aa"),
            item(2, "esphome", "bb"),
            item(3, "tapo", "cc"),
        ];
        let configured = HashSet::from([(device.plugin.clone(), device.key.clone())]);
        let ids: Vec<i64> = shown(rows, &["esphome".to_owned()], &configured)
            .iter()
            .map(|f| f.id)
            .collect();
        assert_eq!(ids, vec![2]);
    }
}
