use std::path::Path;
use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub async fn open(path: &Path) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

pub async fn backup(pool: &SqlitePool, target: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(!target.exists(), "{} already exists", target.display());
    sqlx::query("VACUUM INTO ?")
        .bind(target.to_string_lossy().as_ref())
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn backup_writes_a_consistent_copy() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(&dir.path().join("casona.db")).await.unwrap();
        sqlx::query("INSERT INTO users (name, password_hash, role, created_at) VALUES ('a', 'x', 'admin', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let target = dir.path().join("backup.db");
        backup(&pool, &target).await.unwrap();
        assert!(backup(&pool, &target).await.is_err());

        let copy = open(&target).await.unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM users")
            .fetch_one(&copy)
            .await
            .unwrap();
        assert_eq!(n, 1);
    }
}
