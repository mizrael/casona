use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, Sqlite, SqlitePool, Transaction};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use crate::error::{ApiError, ApiResult};
use crate::metrics::{MetricsSnapshot, ResourceSample};
use crate::model::now_ms;

const TICK: i64 = 30_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const TIERS: [(i64, i64, i64); 3] = [
    (TICK, HOUR, 300_000),
    (300_000, DAY, 1_800_000),
    (1_800_000, 7 * DAY, HOUR),
];

#[derive(Serialize, ToSchema)]
pub struct MetricStorage {
    pub days: u32,
    pub allocated_bytes: i64,
    pub reusable_bytes: i64,
    pub wal_bytes: u64,
    pub oldest: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct MetricHistory {
    pub start: i64,
    pub end: i64,
    pub step_ms: i64,
    pub days: u32,
    pub oldest: Option<i64>,
    pub series: Vec<MetricSeries>,
}

#[derive(Serialize, ToSchema)]
pub struct MetricSeries {
    pub source: String,
    pub key: String,
    pub points: Vec<MetricBar>,
}

#[derive(Serialize, ToSchema)]
pub struct MetricBar {
    pub index: u32,
    pub value: f64,
    pub peak: f64,
    pub covered_ms: i64,
}

struct Batch {
    at: i64,
    epoch: u64,
    snapshot: MetricsSnapshot,
}

#[derive(Clone)]
pub struct MetricStore {
    pool: SqlitePool,
    wal: PathBuf,
    tx: mpsc::Sender<Batch>,
    epoch: Arc<AtomicU64>,
}

impl MetricStore {
    pub async fn open(data: &Path) -> anyhow::Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(data.join("metrics.db"))
            .create_if_missing(true)
            .pragma("page_size", "4096")
            .pragma("max_page_count", "65536")
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal);
        let pool = SqlitePoolOptions::new()
            .max_connections(3)
            .connect_with(options)
            .await?;
        let bytes: i64 = sqlx::query_scalar("PRAGMA page_size").fetch_one(&pool).await?;
        anyhow::ensure!(bytes == 4096, "unsupported metrics page size");
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS retention (id INTEGER PRIMARY KEY CHECK(id=1), days INTEGER NOT NULL CHECK(days IN (1,7,30)));
             INSERT OR IGNORE INTO retention VALUES(1,30);
             CREATE TABLE IF NOT EXISTS samples (
               step INTEGER NOT NULL, at INTEGER NOT NULL, source TEXT NOT NULL, key TEXT NOT NULL,
               ms INTEGER NOT NULL, total REAL NOT NULL, peak REAL NOT NULL,
               events INTEGER, event_peak INTEGER, commands INTEGER, command_peak INTEGER,
               PRIMARY KEY (step,at,source,key)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS series ON samples(source,at);
             CREATE VIEW IF NOT EXISTS oldest_sample AS
               WITH tiers(n) AS (VALUES (30000),(300000),(1800000),(3600000))
               SELECT MIN((SELECT MIN(at) FROM samples WHERE step=n)) AS oldest FROM tiers;"
        ).execute(&pool).await?;
        let epoch = Arc::new(AtomicU64::new(0));
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        compact(&mut tx, now_ms()).await?;
        tx.commit().await?;
        let (tx, mut rx) = mpsc::channel(2);
        let writer = pool.clone();
        let generation = epoch.clone();
        tokio::spawn(async move {
            while let Some(batch) = rx.recv().await {
                if let Err(error) = persist(&writer, &generation, batch).await {
                    tracing::warn!(%error, "metrics interval not saved");
                }
            }
        });
        Ok(Self {
            pool,
            wal: data.join("metrics.db-wal"),
            tx,
            epoch,
        })
    }

    pub fn record(&self, snapshot: MetricsSnapshot) {
        let batch = Batch {
            epoch: self.epoch.load(Ordering::Acquire),
            at: now_ms() / TICK * TICK - TICK,
            snapshot,
        };
        if self.tx.try_send(batch).is_err() {
            tracing::warn!("metrics writer busy; interval skipped");
        }
    }

    pub async fn storage(&self) -> anyhow::Result<MetricStorage> {
        let (days, oldest) = bounds(&self.pool).await?;
        let (allocated_bytes, reusable_bytes) = sqlx::query_as(
            "SELECT page_count*page_size, freelist_count*page_size FROM pragma_page_count, pragma_freelist_count, pragma_page_size"
        ).fetch_one(&self.pool).await?;
        let wal_bytes = match std::fs::metadata(&self.wal) {
            Ok(file) => file.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e.into()),
        };
        Ok(MetricStorage {
            days,
            allocated_bytes,
            reusable_bytes,
            wal_bytes,
            oldest,
        })
    }

    pub async fn set_days(&self, days: u32, confirm: bool) -> ApiResult<()> {
        if !matches!(days, 1 | 7 | 30) {
            return Err(ApiError::BadRequest("expected 1, 7 or 30 days".into()));
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current: i64 = sqlx::query_scalar("SELECT days FROM retention")
            .fetch_one(&mut *tx)
            .await?;
        if i64::from(days) < current && !confirm {
            return Err(ApiError::BadRequest("confirm shorter retention".into()));
        }
        sqlx::query("UPDATE retention SET days=?")
            .bind(i64::from(days))
            .execute(&mut *tx)
            .await?;
        expire(&mut tx, now_ms()).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn purge(&self) -> sqlx::Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM samples").execute(&mut *tx).await?;
        self.epoch.fetch_add(1, Ordering::AcqRel);
        tx.commit().await
    }

    pub async fn history(
        &self,
        start: i64,
        end: i64,
        sources: &[String],
        overview: bool,
    ) -> anyhow::Result<MetricHistory> {
        let (days, oldest) = bounds(&self.pool).await?;
        let now = now_ms() / TICK * TICK;
        let resolution = TIERS
            .iter()
            .rev()
            .find(|(_, age, _)| now - start > *age)
            .map_or(TICK, |(_, _, step)| *step);
        let start = start / resolution * resolution;
        let end = ((end + resolution - 1) / resolution * resolution).min(now);
        let step_ms = ((end - start + 120 * resolution - 1) / (120 * resolution)).max(1) * resolution;
        let rows = sqlx::query(
            "SELECT source,key,(at-?1)/?2 AS idx,SUM(ms) AS coverage,SUM(total) AS value,MAX(peak) AS high,
               SUM(events) AS events,MAX(event_peak) AS event_peak,SUM(commands) AS commands,MAX(command_peak) AS command_peak
             FROM samples WHERE at>=?1 AND at<?3 AND source IN (SELECT value FROM json_each(?4))
               AND (?5=0 OR key IN ('cpu_cores','memory_bytes','cpu_percent','used_bytes') OR (source='core' AND key='dropped'))
             GROUP BY source,key,idx ORDER BY idx"
        ).bind(start).bind(step_ms).bind(end).bind(serde_json::to_string(sources)?).bind(overview)
            .fetch_all(&self.pool).await?;
        let mut series = BTreeMap::<(String, String), Vec<MetricBar>>::new();
        for row in rows {
            let source: String = row.try_get("source")?;
            let key: String = row.try_get("key")?;
            let index = row.try_get::<i64, _>("idx")? as u32;
            let covered_ms: i64 = row.try_get("coverage")?;
            let peak: f64 = row.try_get("high")?;
            let total: f64 = row.try_get("value")?;
            let value = match key.as_str() {
                "cpu_percent" | "used_bytes" | "cpu_cores" | "memory_bytes" => total / covered_ms as f64,
                "peak" => peak,
                _ => total,
            };
            if key == "states" {
                for (name, value, high) in [
                    ("events", "events", "event_peak"),
                    ("commands", "commands", "command_peak"),
                ] {
                    series
                        .entry((source.clone(), name.into()))
                        .or_default()
                        .push(MetricBar {
                            index,
                            value: row.try_get::<i64, _>(value)? as f64,
                            peak: row.try_get::<i64, _>(high)? as f64,
                            covered_ms,
                        });
                }
            }
            series.entry((source, key)).or_default().push(MetricBar {
                index,
                value,
                peak,
                covered_ms,
            });
        }
        let series = series
            .into_iter()
            .map(|((source, key), points)| MetricSeries { source, key, points })
            .collect();
        Ok(MetricHistory {
            start,
            end,
            step_ms,
            days,
            oldest,
            series,
        })
    }
}

async fn bounds(pool: &SqlitePool) -> sqlx::Result<(u32, Option<i64>)> {
    sqlx::query_as("SELECT days,oldest FROM retention,oldest_sample")
        .fetch_one(pool)
        .await
}

async fn expire(tx: &mut Transaction<'_, Sqlite>, now: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM samples WHERE step IN (30000,300000,1800000,3600000) AND at < ? - (SELECT days FROM retention)*86400000")
        .bind(now)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn compact(tx: &mut Transaction<'_, Sqlite>, now: i64) -> sqlx::Result<()> {
    expire(tx, now).await?;
    for (step, age, next) in TIERS {
        let cutoff = (now - age) / next * next;
        sqlx::query(
            "INSERT INTO samples
             SELECT ?1,at/?1*?1,source,key,SUM(ms),SUM(total),MAX(peak),SUM(events),MAX(event_peak),SUM(commands),MAX(command_peak)
             FROM samples WHERE step=?2 AND at<?3 GROUP BY at/?1,source,key"
        ).bind(next).bind(step).bind(cutoff).execute(&mut **tx).await?;
        sqlx::query("DELETE FROM samples WHERE step=? AND at<?")
            .bind(step)
            .bind(cutoff)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

#[derive(Serialize)]
struct Record<'a>(&'a str, &'static str, u64, f64, f64, Option<u32>, Option<u32>);

fn resources<'a>(rows: &mut Vec<Record<'a>>, id: &'a str, sample: ResourceSample) {
    let ms = sample.interval_ms;
    for (key, value) in [
        ("cpu_cores", sample.cpu_cores),
        ("memory_bytes", sample.memory_bytes.map(|n| n as f64)),
    ] {
        if let Some(v) = value {
            rows.push(Record(id, key, ms, v * ms as f64, v, None, None));
        }
    }
    for (key, value) in [
        ("sent_bytes", sample.sent_bytes),
        ("suppressed", sample.suppressed),
        ("peak", sample.peak.map(u64::from)),
    ] {
        if let Some(v) = value {
            rows.push(Record(id, key, ms, v as f64, v as f64, None, None));
        }
    }
}

fn records(snapshot: &MetricsSnapshot) -> anyhow::Result<String> {
    let mut rows = Vec::with_capacity(snapshot.devices.len() + 6 * snapshot.services.len() + 5);
    let ms = snapshot.core.interval_ms;
    resources(&mut rows, "core", snapshot.core);
    for (key, value) in [
        ("cpu_percent", snapshot.cpu_percent),
        ("used_bytes", snapshot.used_bytes.map(|n| n as f64)),
    ] {
        if let Some(v) = value {
            rows.push(Record("linux", key, ms, v * ms as f64, v, None, None));
        }
    }
    let mut total = Some(0_u64);
    for service in &snapshot.services {
        if let Some(sample) = service.sample {
            resources(&mut rows, &service.plugin, sample);
        }
        total = total.zip(service.dropped).map(|(a, b)| a + b);
        if let Some(n) = service.dropped {
            rows.push(Record(&service.plugin, "dropped", ms, n as f64, n as f64, None, None));
        }
    }
    if let Some(n) = total
        && !snapshot.truncated
    {
        rows.push(Record("core", "dropped", ms, n as f64, n as f64, None, None));
    }
    for d in &snapshot.devices {
        if let Some(c) = d.counts {
            rows.push(Record(
                &d.id,
                "states",
                ms,
                c.states as f64,
                c.states as f64,
                Some(c.events),
                Some(c.commands),
            ));
        }
    }
    Ok(serde_json::to_string(&rows)?)
}

async fn persist(pool: &SqlitePool, epoch: &AtomicU64, batch: Batch) -> anyhow::Result<()> {
    let data = records(&batch.snapshot)?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if batch.epoch != epoch.load(Ordering::Acquire) {
        return Ok(());
    }
    let now = batch.at + TICK;
    compact(&mut tx, now).await?;
    let used: i64 = sqlx::query_scalar("SELECT page_count-freelist_count FROM pragma_page_count,pragma_freelist_count")
        .fetch_one(&mut *tx)
        .await?;
    if used > 60_000 {
        sqlx::query("DELETE FROM samples WHERE step IN (30000,300000,1800000,3600000) AND at < (SELECT oldest FROM oldest_sample) + 3600000")
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT OR IGNORE INTO samples
         SELECT 30000,?1,CASE WHEN value->>1='states' THEN 'device:' || (value->>0) ELSE value->>0 END,
           value->>1,value->>2,value->>3,value->>4,value->>5,value->>5,value->>6,value->>6
         FROM json_each(?2)",
    )
    .bind(batch.at)
    .bind(data)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{Activity, DeviceActivity, Metrics, ServiceMetrics};

    fn fixture(at: i64, ms: u64, cores: f64, reports: u32) -> Batch {
        let mut snapshot = Metrics::default().snapshot(&[]);
        snapshot.core.interval_ms = ms;
        snapshot.services.push(ServiceMetrics {
            plugin: "demo".into(),
            online: true,
            age_ms: Some(0),
            dropped: Some(2),
            sample: Some(ResourceSample {
                cpu_cores: Some(cores),
                interval_ms: ms,
                peak: Some(reports),
                sent_bytes: Some(123),
                ..Default::default()
            }),
        });
        snapshot.devices.push(DeviceActivity {
            id: "d".into(),
            counts: Some(Activity {
                states: reports,
                events: 1,
                commands: 0,
            }),
        });
        Batch { at, epoch: 0, snapshot }
    }

    #[tokio::test]
    async fn rollups_preserve_weight_peaks_totals_and_missing_intervals() {
        let dir = tempfile::tempdir().unwrap();
        let store = MetricStore::open(dir.path()).await.unwrap();
        let start = now_ms() / HOUR * HOUR - 8 * DAY;
        persist(&store.pool, &store.epoch, fixture(start, 10_000, 1.0, 3))
            .await
            .unwrap();
        persist(&store.pool, &store.epoch, fixture(start + TICK, 30_000, 0.0, 2))
            .await
            .unwrap();
        let mut tx = store.pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        for (age, expected) in [(2 * HOUR, 300_000), (2 * DAY, 1_800_000), (8 * DAY, HOUR)] {
            compact(&mut tx, start + age).await.unwrap();
            let step: i64 = sqlx::query_scalar("SELECT DISTINCT step FROM samples")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
            assert_eq!(step, expected);
        }
        tx.commit().await.unwrap();
        let history = store
            .history(start, start + 2 * HOUR, &["demo".into(), "device:d".into()], false)
            .await
            .unwrap();
        let bar = |key: &str| {
            let s = history.series.iter().find(|s| s.key == key).unwrap();
            assert_eq!(s.points.len(), 1);
            &s.points[0]
        };
        assert_eq!((bar("cpu_cores").value, bar("cpu_cores").peak), (0.25, 1.0));
        assert_eq!(bar("cpu_cores").covered_ms, 40_000);
        assert_eq!(bar("peak").value, 3.0);
        assert_eq!(bar("sent_bytes").value, 246.0);
        assert_eq!(
            (bar("states").value, bar("events").value, bar("commands").value),
            (5.0, 2.0, 0.0)
        );
        assert_eq!(bar("states").peak, 3.0);
        store.set_days(7, true).await.unwrap();
        assert_eq!(store.storage().await.unwrap().oldest, None);
    }

    #[tokio::test]
    async fn restart_preserves_history_and_purge_excludes_queued_samples() {
        let dir = tempfile::tempdir().unwrap();
        let store = MetricStore::open(dir.path()).await.unwrap();
        let at = now_ms() / TICK * TICK - TICK;
        persist(&store.pool, &store.epoch, fixture(at, 30_000, 0.2, 1))
            .await
            .unwrap();
        store.set_days(7, true).await.unwrap();
        store.pool.close().await;
        let store = MetricStore::open(dir.path()).await.unwrap();
        let storage = store.storage().await.unwrap();
        assert_eq!((storage.days, storage.oldest), (7, Some(at)));
        let max: i64 = sqlx::query_scalar("PRAGMA max_page_count")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(max * 4096, 256 * 1024 * 1024);
        let history = store
            .history(at - 30 * DAY, at + TICK, &["demo".into()], false)
            .await
            .unwrap();
        assert!(history.end - history.start <= 120 * history.step_ms);
        store.purge().await.unwrap();
        persist(&store.pool, &store.epoch, fixture(at, 30_000, 0.2, 1))
            .await
            .unwrap();
        let storage = store.storage().await.unwrap();
        assert_eq!((storage.days, storage.oldest), (7, None));
    }
}
