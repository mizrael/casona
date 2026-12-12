pub mod engine;
pub mod model;

use std::collections::BTreeMap;
use std::sync::Arc;

use sqlx::SqlitePool;
use tokio::sync::{Mutex, watch};

use engine::Index;
use model::{Automation, AutomationBody};

use crate::model::now_ms;

pub const MAX_AUTOMATIONS: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("at most {MAX_AUTOMATIONS} automations")]
    Full,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

type Entries = BTreeMap<String, (AutomationBody, Arc<Automation>)>;

#[derive(Clone)]
pub struct Automations {
    pool: SqlitePool,
    entries: Arc<Mutex<Entries>>,
    index: Arc<watch::Sender<Arc<Index>>>,
}

impl Automations {
    pub async fn load(pool: SqlitePool) -> anyhow::Result<Automations> {
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, body FROM automations ORDER BY id")
            .fetch_all(&pool)
            .await?;
        let mut entries = Entries::new();
        for (id, body) in rows {
            let parsed = serde_json::from_str::<AutomationBody>(&body)
                .map_err(|e| e.to_string())
                .and_then(|b| b.compile(&id).map(|a| (b, a)));
            match parsed {
                Ok((body, automation)) => {
                    entries.insert(id, (body, Arc::new(automation)));
                }
                Err(error) => tracing::error!(automation = %id, error, "invalid automation skipped"),
            }
        }
        let index = Index::build(entries.values().filter(|(b, _)| b.enabled).map(|(_, a)| a));
        tracing::info!(count = entries.len(), "automations loaded");
        Ok(Automations {
            pool,
            entries: Arc::new(Mutex::new(entries)),
            index: Arc::new(watch::channel(Arc::new(index)).0),
        })
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Index>> {
        self.index.subscribe()
    }

    pub async fn list(&self) -> Vec<(String, AutomationBody)> {
        let entries = self.entries.lock().await;
        entries.iter().map(|(id, (b, _))| (id.clone(), b.clone())).collect()
    }

    pub async fn get(&self, id: &str) -> Option<AutomationBody> {
        self.entries.lock().await.get(id).map(|(b, _)| b.clone())
    }

    pub async fn put(&self, body: AutomationBody, automation: Automation) -> Result<bool, StoreError> {
        let mut entries = self.entries.lock().await;
        let created = !entries.contains_key(&automation.id);
        if created && entries.len() >= MAX_AUTOMATIONS {
            return Err(StoreError::Full);
        }
        let json = serde_json::to_string(&body).map_err(|e| sqlx::Error::Encode(e.into()))?;
        sqlx::query(
            "INSERT INTO automations (id, body, updated_at) VALUES (?, ?, ?) \
             ON CONFLICT (id) DO UPDATE SET body = excluded.body, updated_at = excluded.updated_at",
        )
        .bind(&automation.id)
        .bind(json)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        entries.insert(automation.id.clone(), (body, Arc::new(automation)));
        self.publish(&entries);
        Ok(created)
    }

    pub async fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let mut entries = self.entries.lock().await;
        let done = sqlx::query("DELETE FROM automations WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        let removed = entries.remove(id).is_some();
        if removed {
            self.publish(&entries);
        }
        Ok(removed || done.rows_affected() > 0)
    }

    pub fn suspend(&self) {
        self.index.send_replace(Arc::new(Index::build(std::iter::empty())));
    }

    pub async fn resume(&self) {
        self.publish(&*self.entries.lock().await);
    }

    pub async fn replace(&self, all: Vec<(String, AutomationBody, Arc<Automation>)>) {
        let mut entries = self.entries.lock().await;
        *entries = all.into_iter().map(|(id, b, a)| (id, (b, a))).collect();
        self.publish(&entries);
    }

    fn publish(&self, entries: &Entries) {
        self.index.send_replace(Arc::new(Index::build(
            entries.values().filter(|(b, _)| b.enabled).map(|(_, a)| a),
        )));
    }
}
