use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};
use tokio::sync::mpsc;
use utoipa::IntoParams;

use crate::model::{Event, now_ms};
use crate::state::{Envelope, Subscriber};

const BATCH: usize = 256;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

pub fn spawn_writer(pool: SqlitePool) -> (Subscriber, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(4096);
    (tx, tokio::spawn(write_loop(pool, rx)))
}

async fn write_loop(pool: SqlitePool, mut rx: mpsc::Receiver<Arc<Envelope>>) {
    let mut batch = Vec::with_capacity(BATCH);
    while rx.recv_many(&mut batch, BATCH).await > 0 {
        let mut backoff = Duration::from_millis(100);
        while let Err(e) = write(&pool, &batch).await {
            tracing::error!(error = %e, count = batch.len(), "history write failed, retrying");
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
        batch.clear();
    }
}

async fn write(pool: &SqlitePool, batch: &[Arc<Envelope>]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for envelope in batch {
        let e = &envelope.event;
        sqlx::query(
            "INSERT OR IGNORE INTO events (id, type, source, time, entity, data, cause, depth) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&e.id)
        .bind(&e.kind)
        .bind(&e.source)
        .bind(e.time)
        .bind(envelope.entity())
        .bind(e.data.to_string())
        .bind(&e.cause)
        .bind(e.depth as i64)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

pub fn spawn_retention(pool: SqlitePool, days: u32) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            match purge(&pool, now_ms() - days as i64 * DAY_MS).await {
                Ok(n) if n > 0 => tracing::info!(removed = n, "history purged"),
                Ok(_) => {}
                Err(e) => tracing::error!(error = %e, "history purge failed"),
            }
        }
    });
}

pub async fn purge(pool: &SqlitePool, before: i64) -> sqlx::Result<u64> {
    Ok(sqlx::query("DELETE FROM events WHERE time < ?")
        .bind(before)
        .execute(pool)
        .await?
        .rows_affected())
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Query {
    #[serde(rename = "type")]
    #[param(rename = "type")]
    pub kind: Option<String>,
    pub entity: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub limit: Option<u32>,
}

const COLUMNS: &str = "SELECT id, type, source, time, data, cause, depth FROM events WHERE 1 = 1";

fn select(sql: &mut QueryBuilder<Sqlite>, q: &Query, entity: Option<&str>, limit: i64) {
    sql.push(COLUMNS);
    if let Some(kind) = &q.kind {
        sql.push(" AND type = ").push_bind(kind.clone());
    }
    if let Some(entity) = entity {
        sql.push(" AND entity = ").push_bind(entity.to_owned());
    }
    if let Some(since) = q.since {
        sql.push(" AND time >= ").push_bind(since);
    }
    if let Some(until) = q.until {
        sql.push(" AND time < ").push_bind(until);
    }
    sql.push(" ORDER BY time DESC, id DESC LIMIT ").push_bind(limit);
}

pub async fn query(pool: &SqlitePool, q: &Query) -> sqlx::Result<Vec<Event>> {
    let limit = i64::from(q.limit.unwrap_or(100).clamp(1, 1000));
    let entities: Vec<&str> = q.entity.as_deref().map(|e| e.split(',').collect()).unwrap_or_default();
    let mut sql: QueryBuilder<Sqlite> = QueryBuilder::new("");
    if entities.len() > 1 {
        for (i, entity) in entities.iter().enumerate() {
            if i > 0 {
                sql.push(" UNION ALL ");
            }
            sql.push("SELECT * FROM (");
            select(&mut sql, q, Some(entity), limit);
            sql.push(")");
        }
        sql.push(" ORDER BY time DESC, id DESC");
    } else {
        select(&mut sql, q, entities.first().copied(), limit);
    }
    let rows = sql.build().fetch_all(pool).await?;
    rows.into_iter()
        .map(|r| {
            Ok(Event {
                id: r.try_get("id")?,
                kind: r.try_get("type")?,
                source: r.try_get("source")?,
                time: r.try_get("time")?,
                data: serde_json::from_str(r.try_get("data")?).unwrap_or_default(),
                cause: r.try_get("cause")?,
                depth: r.try_get::<i64, _>("depth")? as u32,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::new_event;
    use serde_json::json;

    #[tokio::test]
    async fn writes_queries_and_purges() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("h.db")).await.unwrap();
        let mut old = new_event("state.changed", "plugin:p".into(), json!({"entity": "d.t"}), None, 0);
        old.time -= 11 * DAY_MS;
        let fresh = new_event("user.ring", "user:1".into(), json!({"x": 1}), None, 0);
        let batch = vec![
            Arc::new(Envelope {
                revision: 1,
                event: old,
            }),
            Arc::new(Envelope {
                revision: 1,
                event: fresh.clone(),
            }),
        ];
        write(&pool, &batch).await.unwrap();

        let by_entity = query(
            &pool,
            &Query {
                entity: Some("d.t".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(by_entity.len(), 1);
        let by_type = query(
            &pool,
            &Query {
                kind: Some("user.ring".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(by_type, vec![fresh]);

        assert_eq!(purge(&pool, now_ms() - 10 * DAY_MS).await.unwrap(), 1);
        assert_eq!(query(&pool, &Query::default()).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn several_entities_each_get_their_own_limit() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("h.db")).await.unwrap();
        let mut batch = Vec::new();
        for (entity, count) in [("d.a", 5), ("d.b", 2), ("d.c", 1)] {
            for i in 0..count {
                let mut e = new_event("state.changed", "plugin:p".into(), json!({"entity": entity}), None, 0);
                e.time += i;
                batch.push(Arc::new(Envelope { revision: 1, event: e }));
            }
        }
        write(&pool, &batch).await.unwrap();
        let got = query(
            &pool,
            &Query {
                entity: Some("d.a,d.b,d.c".into()),
                limit: Some(2),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let entities: Vec<&str> = got.iter().map(|e| e.data["entity"].as_str().unwrap()).collect();
        assert_eq!(got.len(), 5);
        assert_eq!(entities.iter().filter(|e| **e == "d.a").count(), 2);
        assert!(got.windows(2).all(|w| w[0].time >= w[1].time));
    }
}
