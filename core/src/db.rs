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

async fn exclusive(path: &Path) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?.foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    let (mode,): (String,) = sqlx::query_as("PRAGMA journal_mode = DELETE").fetch_one(&pool).await?;
    anyhow::ensure!(mode == "delete", "{} is in use", path.display());
    Ok(pool)
}

pub async fn rollback(db: &Path, snapshot: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(snapshot.is_file(), "{} not found", snapshot.display());
    let staged = db.with_extension("db.rollback");
    if staged.exists() {
        std::fs::remove_file(&staged)?;
    }
    std::fs::copy(snapshot, &staged)?;
    let copy = exclusive(&staged).await?;
    let (check,): (String,) = sqlx::query_as("PRAGMA integrity_check").fetch_one(&copy).await?;
    anyhow::ensure!(check == "ok", "{} is damaged", snapshot.display());
    sqlx::query("DELETE FROM sessions").execute(&copy).await?;
    copy.close().await;
    std::fs::File::open(&staged)?.sync_all()?;
    if db.exists() {
        exclusive(db)
            .await
            .map_err(|e| anyhow::anyhow!("stop core first: {e}"))?
            .close()
            .await;
    }
    std::fs::rename(&staged, db)?;
    if let Some(dir) = db.parent() {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn before_migration(dir: &Path, version: i64) -> SqlitePool {
        let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", dir.join("t.db").display()))
            .unwrap()
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new().connect_with(options).await.unwrap();
        let mut before = sqlx::migrate!("./migrations");
        let at = before.migrations.iter().position(|m| m.version == version).unwrap();
        before.migrations = before.migrations[..at].to_vec().into();
        before.run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn free_text_rooms_become_rooms_deduped_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let pool = before_migration(dir.path(), 7).await;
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
    }

    #[tokio::test]
    async fn home_keeps_a_filled_dashboard_and_drops_an_empty_one_for_auto() {
        for filled in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let pool = before_migration(dir.path(), 19).await;
            if filled {
                sqlx::query(
                    "INSERT INTO widgets (dashboard, position, type, sources) VALUES (1, 0, 'group', '{\"room\":1}')",
                )
                .execute(&pool)
                .await
                .unwrap();
            }
            sqlx::migrate!("./migrations").run(&pool).await.unwrap();
            let home: Option<i64> = sqlx::query_scalar("SELECT dashboard FROM home")
                .fetch_one(&pool)
                .await
                .unwrap();
            let boards: Vec<i64> = sqlx::query_scalar("SELECT id FROM dashboards")
                .fetch_all(&pool)
                .await
                .unwrap();
            if filled {
                assert_eq!((home, boards), (Some(1), vec![1]));
                sqlx::query("DELETE FROM dashboards WHERE id = 1")
                    .execute(&pool)
                    .await
                    .unwrap();
                let home: Option<i64> = sqlx::query_scalar("SELECT dashboard FROM home")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                assert_eq!(home, None);
            } else {
                assert_eq!((home, boards), (None, vec![]));
            }
        }
    }

    #[tokio::test]
    async fn new_room_icons_preserve_selections_and_device_assignments() {
        use crate::api::rooms::RoomIcon;

        let dir = tempfile::tempdir().unwrap();
        let pool = before_migration(dir.path(), 13).await;
        sqlx::query("INSERT INTO rooms (id, name, icon, position) VALUES (42, 'Den', 'living', 3)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO device_labels (id, room) VALUES ('lamp', 42)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let selected: RoomIcon =
            sqlx::query_scalar("SELECT rooms.icon FROM rooms JOIN device_labels ON room = rooms.id")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(selected, RoomIcon::Living);
        let icon: RoomIcon = sqlx::query_scalar("UPDATE rooms SET icon = ? WHERE id = 42 RETURNING icon")
            .bind(RoomIcon::FrontYard)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(icon, RoomIcon::FrontYard);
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

    #[tokio::test]
    async fn rollback_restores_the_snapshot_without_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("casona.db");
        let pool = open(&live).await.unwrap();
        sqlx::query("INSERT INTO users (name, password_hash, role, created_at) VALUES ('a', 'x', 'admin', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sessions (hash, user_id, expires_at) VALUES ('s', 1, 9999999999999)")
            .execute(&pool)
            .await
            .unwrap();
        let snapshot = dir.path().join("snap.db");
        backup(&pool, &snapshot).await.unwrap();
        sqlx::query("DELETE FROM users").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO users (name, password_hash, role, created_at) VALUES ('b', 'x', 'admin', 0)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        rollback(&live, &snapshot).await.unwrap();
        let pool = open(&live).await.unwrap();
        let names: Vec<(String,)> = sqlx::query_as("SELECT name FROM users").fetch_all(&pool).await.unwrap();
        assert_eq!(names, [("a".to_owned(),)]);
        let (sessions,): (i64,) = sqlx::query_as("SELECT count(*) FROM sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sessions, 0);
    }

    #[tokio::test]
    async fn rollback_refuses_while_the_database_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("casona.db");
        let pool = open(&live).await.unwrap();
        let snapshot = dir.path().join("snap.db");
        backup(&pool, &snapshot).await.unwrap();
        assert!(rollback(&live, &snapshot).await.is_err());
        pool.close().await;
    }
}
