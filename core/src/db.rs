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
    async fn free_text_rooms_become_rooms_deduped_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", dir.path().join("t.db").display()))
            .unwrap()
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new().connect_with(options).await.unwrap();
        let mut before = sqlx::migrate!("./migrations");
        let at = before.migrations.iter().position(|m| m.version == 7).unwrap();
        before.migrations = before.migrations[..at].to_vec().into();
        before.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO device_labels (id, name, room) VALUES \
             ('a', NULL, 'Basement bathroom'), ('b', 'Lamp', ' basement BATHROOM '), \
             ('c', NULL, 'Kitchen'), ('d', 'Fan', NULL), ('e', NULL, '')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let rooms: Vec<(i64, String, String, i64)> =
            sqlx::query_as("SELECT id, name, icon, position FROM rooms ORDER BY position")
                .fetch_all(&pool)
                .await
                .unwrap();
        let names: Vec<(&str, &str, i64)> = rooms.iter().map(|r| (r.1.as_str(), r.2.as_str(), r.3)).collect();
        assert_eq!(names, [("Basement bathroom", "other", 0), ("Kitchen", "other", 1)]);
        let labels: Vec<(String, Option<String>, Option<i64>)> =
            sqlx::query_as("SELECT id, name, room FROM device_labels ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let bath = Some(rooms[0].0);
        let kitchen = Some(rooms[1].0);
        assert_eq!(
            labels,
            [
                ("a".into(), None, bath),
                ("b".into(), Some("Lamp".into()), bath),
                ("c".into(), None, kitchen),
                ("d".into(), Some("Fan".into()), None),
                ("e".into(), None, None),
            ]
        );
        sqlx::query("DELETE FROM rooms WHERE id = ?")
            .bind(bath)
            .execute(&pool)
            .await
            .unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM device_labels WHERE room IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 4);
        let (home,): (String,) = sqlx::query_as("SELECT name FROM dashboards WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(home, "Home");
    }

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
