use std::collections::HashSet;
use std::path::Path;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Nonce, Payload};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use utoipa::ToSchema;

use crate::model::now_ms;

#[derive(Clone)]
pub struct MasterKey(Aes256Gcm);

impl MasterKey {
    pub fn from_bytes(key: &[u8]) -> anyhow::Result<Self> {
        anyhow::ensure!(key.len() == 32, "master key must be 32 bytes");
        Ok(MasterKey(
            Aes256Gcm::new_from_slice(key).map_err(|_| anyhow::anyhow!("bad master key"))?,
        ))
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text =
            std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("reading master key {}: {e}", path.display()))?;
        let bytes = STANDARD
            .decode(text.trim())
            .map_err(|_| anyhow::anyhow!("master key must be base64 (openssl rand -base64 32)"))?;
        Self::from_bytes(&bytes)
    }

    pub(crate) fn seal(&self, aad: &str, value: &Value) -> anyhow::Result<Vec<u8>> {
        let nonce: [u8; 12] = rand::random();
        let plain = serde_json::to_vec(value)?;
        let mut out = nonce.to_vec();
        out.extend(
            self.0
                .encrypt(
                    &Nonce::<Aes256Gcm>::from(nonce),
                    Payload {
                        msg: &plain,
                        aad: aad.as_bytes(),
                    },
                )
                .map_err(|_| anyhow::anyhow!("encryption failed"))?,
        );
        Ok(out)
    }

    pub(crate) fn open(&self, aad: &str, sealed: &[u8]) -> anyhow::Result<Value> {
        anyhow::ensure!(sealed.len() > 12, "entry data too short");
        let (nonce, cipher) = sealed.split_at(12);
        let nonce: [u8; 12] = nonce.try_into()?;
        let plain = self
            .0
            .decrypt(
                &Nonce::<Aes256Gcm>::from(nonce),
                Payload {
                    msg: cipher,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| anyhow::anyhow!("entry data cannot be decrypted with this master key"))?;
        Ok(serde_json::from_slice(&plain)?)
    }
}

fn aad(plugin: &str, id: &str) -> String {
    format!("{plugin}\0{id}")
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Entry {
    pub id: String,
    pub plugin: String,
    pub title: String,
    pub created_at: i64,
}

#[derive(Clone)]
pub struct Entries {
    pool: SqlitePool,
    key: MasterKey,
}

impl Entries {
    pub fn new(pool: SqlitePool, key: MasterKey) -> Self {
        Entries { pool, key }
    }

    pub async fn create(&self, plugin: &str, title: &str, data: &Value) -> anyhow::Result<Entry> {
        let entry = Entry {
            id: uuid::Uuid::now_v7().simple().to_string(),
            plugin: plugin.to_owned(),
            title: title.to_owned(),
            created_at: now_ms(),
        };
        self.insert(&mut *self.pool.acquire().await?, &entry, data).await?;
        Ok(entry)
    }

    pub async fn insert(&self, conn: &mut SqliteConnection, entry: &Entry, data: &Value) -> anyhow::Result<()> {
        sqlx::query("INSERT INTO entries (id, plugin, title, data, created_at) VALUES (?, ?, ?, ?, ?)")
            .bind(&entry.id)
            .bind(&entry.plugin)
            .bind(&entry.title)
            .bind(self.key.seal(&aad(&entry.plugin, &entry.id), data)?)
            .bind(entry.created_at)
            .execute(conn)
            .await?;
        Ok(())
    }

    pub async fn read_all(&self, conn: &mut SqliteConnection) -> anyhow::Result<Vec<(Entry, Value)>> {
        let rows: Vec<(String, String, String, i64, Vec<u8>)> =
            sqlx::query_as("SELECT id, plugin, title, created_at, data FROM entries ORDER BY created_at")
                .fetch_all(conn)
                .await?;
        rows.into_iter()
            .map(|(id, plugin, title, created_at, sealed)| {
                let data = self.key.open(&aad(&plugin, &id), &sealed)?;
                Ok((
                    Entry {
                        id,
                        plugin,
                        title,
                        created_at,
                    },
                    data,
                ))
            })
            .collect()
    }

    pub async fn list(&self) -> anyhow::Result<Vec<Entry>> {
        let rows: Vec<(String, String, String, i64)> =
            sqlx::query_as("SELECT id, plugin, title, created_at FROM entries ORDER BY created_at")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(id, plugin, title, created_at)| Entry {
                id,
                plugin,
                title,
                created_at,
            })
            .collect())
    }

    pub async fn disabled_plugins(&self) -> anyhow::Result<HashSet<String>> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT plugin FROM disabled_plugins")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn set_plugin_enabled(&self, plugin: &str, enabled: bool) -> anyhow::Result<()> {
        let sql = if enabled {
            "DELETE FROM disabled_plugins WHERE plugin = ?"
        } else {
            "INSERT OR IGNORE INTO disabled_plugins (plugin) VALUES (?)"
        };
        sqlx::query(sql).bind(plugin).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn data(&self, id: &str) -> anyhow::Result<Value> {
        let (plugin, sealed): (String, Vec<u8>) = sqlx::query_as("SELECT plugin, data FROM entries WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        self.key.open(&aad(&plugin, id), &sealed)
    }

    pub async fn delete(&self, id: &str) -> anyhow::Result<bool> {
        let done = sqlx::query("DELETE FROM entries WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn update(&self, plugin: &str, request: &str, entry: &str, data: &Value) -> anyhow::Result<bool> {
        let sealed = self.key.seal(&aad(plugin, entry), data)?;
        let mut tx = self.pool.begin().await?;
        let seen = sqlx::query("INSERT OR IGNORE INTO entry_requests (plugin, id, at) VALUES (?, ?, ?)")
            .bind(plugin)
            .bind(request)
            .bind(now_ms())
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 0;
        if seen {
            return Ok(true);
        }
        if !write(&mut tx, plugin, entry, sealed).await? {
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn replace(&self, plugin: &str, entry: &str, data: &Value) -> anyhow::Result<bool> {
        let sealed = self.key.seal(&aad(plugin, entry), data)?;
        write(&mut *self.pool.acquire().await?, plugin, entry, sealed).await
    }

    pub async fn purge_requests(&self, before: i64) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM entry_requests WHERE at < ?")
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

async fn write(conn: &mut SqliteConnection, plugin: &str, entry: &str, sealed: Vec<u8>) -> anyhow::Result<bool> {
    let done = sqlx::query("UPDATE entries SET data = ? WHERE id = ? AND plugin = ?")
        .bind(sealed)
        .bind(entry)
        .bind(plugin)
        .execute(conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

pub fn spawn_purge(entries: Entries) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = entries.purge_requests(now_ms() - 86_400_000).await {
                tracing::warn!(error = %e, "purging entry request ids failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn entries() -> (Entries, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("t.db")).await.unwrap();
        (Entries::new(pool, MasterKey::from_bytes(&[7; 32]).unwrap()), dir)
    }

    #[tokio::test]
    async fn data_is_encrypted_at_rest_and_bound_to_its_entry() {
        let (store, _dir) = entries().await;
        let e = store
            .create("esphome", "Node", &json!({"key": "s3cret"}))
            .await
            .unwrap();
        assert_eq!(store.data(&e.id).await.unwrap(), json!({"key": "s3cret"}));
        let (raw,): (Vec<u8>,) = sqlx::query_as("SELECT data FROM entries")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("s3cret"));

        let other = store.create("esphome", "Other", &json!({})).await.unwrap();
        sqlx::query("UPDATE entries SET data = ? WHERE id = ?")
            .bind(&raw)
            .bind(&other.id)
            .execute(&store.pool)
            .await
            .unwrap();
        assert!(store.data(&other.id).await.is_err());
        let wrong = Entries::new(store.pool.clone(), MasterKey::from_bytes(&[8; 32]).unwrap());
        assert!(wrong.data(&e.id).await.is_err());
    }

    #[tokio::test]
    async fn update_is_idempotent_per_request_and_owner_checked() {
        let (store, _dir) = entries().await;
        let e = store.create("esphome", "Node", &json!({"v": 1})).await.unwrap();
        assert!(store.update("esphome", "r1", &e.id, &json!({"v": 2})).await.unwrap());
        assert!(store.update("esphome", "r1", &e.id, &json!({"v": 3})).await.unwrap());
        assert_eq!(store.data(&e.id).await.unwrap(), json!({"v": 2}));
        assert!(!store.update("tapo", "r2", &e.id, &json!({"v": 4})).await.unwrap());
        assert!(!store.update("tapo", "r2", &e.id, &json!({"v": 4})).await.unwrap());
        assert_eq!(store.data(&e.id).await.unwrap(), json!({"v": 2}));
        assert!(!store.replace("tapo", &e.id, &json!({"v": 5})).await.unwrap());
        assert!(store.replace("esphome", &e.id, &json!({"v": 6})).await.unwrap());
        assert_eq!(store.data(&e.id).await.unwrap(), json!({"v": 6}));
    }
}
