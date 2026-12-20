use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::{mpsc, oneshot, watch};
use utoipa::ToSchema;

use crate::contract::{Audience, LogLevel, NotifyMessage, NotifyPost, NotifyTitle};
use crate::found::Count;
use crate::logs::{self, CORE, Log, Logs};
use crate::model::{device_id, now_ms};
use crate::plugins::Plugins;

pub const MAX_PAYLOAD: usize = 1024;
pub const BURST: f64 = 10.0;
pub const PER_SECOND: f64 = 0.1;
const MAX_TITLE: usize = 100;
const PER_PLUGIN: i64 = 5;
const PLUGIN_ROWS: i64 = 256;
const TOUCH_MS: i64 = 3600 * 1000;
const EXPIRE_MS: i64 = 30 * 24 * 3600 * 1000;
const PURGE: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub key: String,
    pub level: LogLevel,
    pub audience: Audience,
    pub code: Option<String>,
    pub args: Option<String>,
    pub title_en: Option<String>,
    pub title_it: Option<String>,
    pub link: Option<String>,
    pub entry: Option<String>,
    pub device: Option<String>,
}

impl Notice {
    pub fn core(key: &str, level: LogLevel, code: &str, args: Value, link: Option<String>) -> Notice {
        Notice {
            key: key.to_owned(),
            level,
            audience: Audience::Admin,
            code: Some(code.to_owned()),
            args: Some(args.to_string()),
            title_en: None,
            title_it: None,
            link,
            entry: None,
            device: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Title {
    pub en: String,
    pub it: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Notification {
    pub id: i64,
    pub source: String,
    pub level: LogLevel,
    pub audience: Audience,
    pub code: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub args: Option<Value>,
    pub title: Option<Title>,
    pub link: Option<String>,
    pub changed: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Counts {
    pub admin: Count,
    pub all: Count,
}

pub enum Inbound {
    Message(String, Vec<u8>),
    Limited(String),
}

enum Command {
    Post(Notice),
    Clear(String),
    Dismiss(i64, oneshot::Sender<bool>),
    ForgetEntry(String),
    ForgetPlugin(String),
}

#[derive(Clone)]
pub struct Notifications {
    pool: SqlitePool,
    core: mpsc::UnboundedSender<Command>,
    counts: watch::Receiver<Counts>,
}

#[derive(Debug, PartialEq)]
pub enum Refused {
    Invalid,
    TooMany,
}

impl Refused {
    fn code(&self) -> &'static str {
        match self {
            Refused::Invalid => "invalid",
            Refused::TooMany => "too_many",
        }
    }
}

pub fn valid_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub fn clean_title(text: &str) -> Option<String> {
    let text = logs::clean(text)?;
    let lower = text.to_lowercase();
    (text.chars().count() <= MAX_TITLE
        && !lower.contains("://")
        && !lower.contains("www.")
        && !crate::details::assigns_secret(&lower))
    .then_some(text)
}

pub enum Parsed {
    Post(NotifyPost),
    Clear(String),
}

pub fn parse(payload: &[u8]) -> Option<Parsed> {
    if payload.len() > MAX_PAYLOAD {
        return None;
    }
    match serde_json::from_slice(payload).ok()? {
        NotifyMessage::Clear(c) if c.clear && valid_key(&c.key) => Some(Parsed::Clear(c.key)),
        NotifyMessage::Clear(_) => None,
        NotifyMessage::Post(p) if valid_key(&p.key) => Some(Parsed::Post(p)),
        NotifyMessage::Post(_) => None,
    }
}

pub fn plugin_notice(plugin: &str, post: NotifyPost) -> Option<Notice> {
    let (en, it) = match post.title {
        NotifyTitle::Text(text) => (clean_title(&text)?, None),
        NotifyTitle::Languages(l) => (
            clean_title(&l.en)?,
            match l.it {
                Some(it) => Some(clean_title(&it)?),
                None => None,
            },
        ),
    };
    if post.device.is_some() && post.entry.is_none() {
        return None;
    }
    let device = match post.device {
        Some(key) if key.is_empty() || key.len() > 256 || key.chars().any(char::is_control) => return None,
        other => other,
    };
    let link = match (&post.entry, &device, post.audience) {
        (Some(entry), Some(key), _) => Some(format!("/device/{}", device_id(entry, key))),
        (_, None, Audience::Admin) => Some(format!("/integrations/{plugin}")),
        _ => None,
    };
    Some(Notice {
        key: post.key,
        level: post.level,
        audience: post.audience,
        code: None,
        args: None,
        title_en: Some(en),
        title_it: it,
        link,
        entry: post.entry,
        device,
    })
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

fn audience(value: i64) -> Audience {
    if value == 1 { Audience::All } else { Audience::Admin }
}

fn audience_rank(audience: Audience) -> i64 {
    match audience {
        Audience::Admin => 0,
        Audience::All => 1,
    }
}

type Stored = (
    i64,
    i64,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub async fn store(pool: &SqlitePool, source: &str, notice: &Notice, now: i64) -> Result<bool, sqlx::Error> {
    let current: Option<Stored> = sqlx::query_as(
        "SELECT id, level, audience, code, args, title_en, title_it, link, entry, device \
         FROM notifications WHERE source = ? AND key = ?",
    )
    .bind(source)
    .bind(&notice.key)
    .fetch_optional(pool)
    .await?;
    let wanted = (
        rank(notice.level),
        audience_rank(notice.audience),
        notice.code.clone(),
        notice.args.clone(),
        notice.title_en.clone(),
        notice.title_it.clone(),
        notice.link.clone(),
        notice.entry.clone(),
        notice.device.clone(),
    );
    if let Some(row) = current {
        let have = (row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9);
        if have == wanted {
            sqlx::query("UPDATE notifications SET seen = ? WHERE id = ? AND seen < ?")
                .bind(now)
                .bind(row.0)
                .bind(now - TOUCH_MS)
                .execute(pool)
                .await?;
            return Ok(false);
        }
        sqlx::query(
            "UPDATE notifications SET level = ?, audience = ?, code = ?, args = ?, title_en = ?, title_it = ?, \
             link = ?, entry = ?, device = ?, changed = ?, seen = ?, dismissed = NULL WHERE id = ?",
        )
        .bind(wanted.0)
        .bind(wanted.1)
        .bind(&notice.code)
        .bind(&notice.args)
        .bind(&notice.title_en)
        .bind(&notice.title_it)
        .bind(&notice.link)
        .bind(&notice.entry)
        .bind(&notice.device)
        .bind(now)
        .bind(now)
        .bind(row.0)
        .execute(pool)
        .await?;
        return Ok(true);
    }
    sqlx::query(
        "INSERT INTO notifications (source, key, level, audience, code, args, title_en, title_it, link, entry, \
         device, changed, seen) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(source)
    .bind(&notice.key)
    .bind(wanted.0)
    .bind(wanted.1)
    .bind(&notice.code)
    .bind(&notice.args)
    .bind(&notice.title_en)
    .bind(&notice.title_it)
    .bind(&notice.link)
    .bind(&notice.entry)
    .bind(&notice.device)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(true)
}

async fn room_for(pool: &SqlitePool, source: &str, key: &str) -> sqlx::Result<bool> {
    let (exists, own, plugins): (bool, i64, i64) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM notifications WHERE source = ?1 AND key = ?2), \
         (SELECT COUNT(*) FROM notifications WHERE source = ?1), \
         (SELECT COUNT(*) FROM notifications WHERE source <> ?3)",
    )
    .bind(source)
    .bind(key)
    .bind(CORE)
    .fetch_one(pool)
    .await?;
    Ok(exists || (own < PER_PLUGIN && plugins < PLUGIN_ROWS))
}

async fn owns(pool: &SqlitePool, plugin: &str, entry: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM entries WHERE id = ? AND plugin = ?)")
        .bind(entry)
        .bind(plugin)
        .fetch_one(pool)
        .await
}

pub async fn accept(pool: &SqlitePool, plugin: &str, payload: &[u8], now: i64) -> Result<bool, Refused> {
    let fail = |_| Refused::Invalid;
    match parse(payload).ok_or(Refused::Invalid)? {
        Parsed::Clear(key) => Ok(sqlx::query("DELETE FROM notifications WHERE source = ? AND key = ?")
            .bind(plugin)
            .bind(key)
            .execute(pool)
            .await
            .map_err(fail)?
            .rows_affected()
            > 0),
        Parsed::Post(post) => {
            let notice = plugin_notice(plugin, post).ok_or(Refused::Invalid)?;
            if let Some(entry) = &notice.entry
                && !owns(pool, plugin, entry).await.map_err(fail)?
            {
                return Err(Refused::Invalid);
            }
            if !room_for(pool, plugin, &notice.key).await.map_err(fail)? {
                return Err(Refused::TooMany);
            }
            store(pool, plugin, &notice, now).await.map_err(fail)
        }
    }
}

pub async fn reset_core(pool: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM notifications WHERE source = ? AND key != 'update.result'")
        .bind(CORE)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn purge(pool: &SqlitePool, now: i64) -> sqlx::Result<u64> {
    let expired = sqlx::query("DELETE FROM notifications WHERE seen < ?")
        .bind(now - EXPIRE_MS)
        .execute(pool)
        .await?
        .rows_affected();
    let orphaned =
        sqlx::query("DELETE FROM notifications WHERE entry IS NOT NULL AND entry NOT IN (SELECT id FROM entries)")
            .execute(pool)
            .await?
            .rows_affected();
    Ok(expired + orphaned)
}

type Row = (
    i64,
    String,
    i64,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);

pub async fn visible(pool: &SqlitePool, admin: bool) -> sqlx::Result<Vec<Notification>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, source, level, audience, code, args, title_en, title_it, link, changed FROM notifications \
         WHERE dismissed IS NULL AND (? OR audience = 1) ORDER BY level DESC, changed DESC, id DESC",
    )
    .bind(admin)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Notification {
            id: r.0,
            source: r.1,
            level: level(r.2),
            audience: audience(r.3),
            code: r.4,
            args: r.5.and_then(|a| serde_json::from_str(&a).ok()),
            title: r.6.map(|en| Title { en, it: r.7 }),
            link: r.8,
            changed: r.9,
        })
        .collect())
}

impl Notifications {
    pub fn spawn(pool: SqlitePool, logs: Logs, plugins: Option<Plugins>, inbound: mpsc::Receiver<Inbound>) -> Self {
        let (core, commands) = mpsc::unbounded_channel();
        let (tx, counts) = watch::channel(Counts::default());
        tokio::spawn(writer(pool.clone(), logs, plugins, commands, inbound, tx));
        Notifications { pool, core, counts }
    }

    pub fn post(&self, notice: Notice) {
        let _ = self.core.send(Command::Post(notice));
    }

    pub fn clear(&self, key: &str) {
        let _ = self.core.send(Command::Clear(key.to_owned()));
    }

    pub fn forget_entry(&self, entry: &str) {
        let _ = self.core.send(Command::ForgetEntry(entry.to_owned()));
    }

    pub fn forget_plugin(&self, plugin: &str) {
        let _ = self.core.send(Command::ForgetPlugin(plugin.to_owned()));
    }

    pub async fn dismiss(&self, id: i64) -> bool {
        let (done, rx) = oneshot::channel();
        if self.core.send(Command::Dismiss(id, done)).is_err() {
            return false;
        }
        rx.await.unwrap_or(false)
    }

    pub async fn visible(&self, admin: bool) -> sqlx::Result<Vec<Notification>> {
        visible(&self.pool, admin).await
    }

    pub fn counts(&self) -> watch::Receiver<Counts> {
        self.counts.clone()
    }
}

async fn apply(pool: &SqlitePool, command: Command) -> sqlx::Result<()> {
    match command {
        Command::Post(notice) => {
            store(pool, CORE, &notice, now_ms()).await?;
        }
        Command::Clear(key) => {
            sqlx::query("DELETE FROM notifications WHERE source = ? AND key = ?")
                .bind(CORE)
                .bind(key)
                .execute(pool)
                .await?;
        }
        Command::Dismiss(id, done) => {
            let hidden = sqlx::query("UPDATE notifications SET dismissed = ? WHERE id = ? AND dismissed IS NULL")
                .bind(now_ms())
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected()
                == 1;
            let _ = done.send(hidden);
        }
        Command::ForgetEntry(entry) => {
            sqlx::query("DELETE FROM notifications WHERE entry = ?")
                .bind(entry)
                .execute(pool)
                .await?;
        }
        Command::ForgetPlugin(plugin) => {
            sqlx::query("DELETE FROM notifications WHERE source = ?")
                .bind(plugin)
                .execute(pool)
                .await?;
        }
    }
    Ok(())
}

async fn admitted(plugins: Option<&Plugins>, plugin: &str) -> bool {
    match plugins {
        Some(p) => p.list().await.iter().any(|i| i.id == plugin && i.enabled),
        None => false,
    }
}

fn dropped(logs: &Logs, plugin: &str, code: &str) {
    logs.write(
        Log::new(plugin, LogLevel::Warning, "Notification dropped")
            .code(Some(code))
            .by_plugin(),
    );
}

async fn signature(pool: &SqlitePool) -> sqlx::Result<(usize, u64, usize, u64)> {
    let rows: Vec<(i64, i64, i64)> =
        sqlx::query_as("SELECT id, audience, changed FROM notifications WHERE dismissed IS NULL ORDER BY id")
            .fetch_all(pool)
            .await?;
    let (mut admin, mut all) = (DefaultHasher::new(), DefaultHasher::new());
    let mut shared = 0;
    for row in &rows {
        row.hash(&mut admin);
        if row.1 == 1 {
            shared += 1;
            row.hash(&mut all);
        }
    }
    Ok((rows.len(), admin.finish(), shared, all.finish()))
}

async fn recount(pool: &SqlitePool, tx: &watch::Sender<Counts>, last: &mut Option<(u64, u64)>) {
    match signature(pool).await {
        Ok((admin, admin_sig, all, all_sig)) => {
            let before = *last;
            *last = Some((admin_sig, all_sig));
            tx.send_if_modified(|c| {
                let Some(before) = before else {
                    c.admin.count = admin;
                    c.all.count = all;
                    return admin > 0 || all > 0;
                };
                let mut changed = false;
                if before.0 != admin_sig {
                    c.admin = Count {
                        count: admin,
                        revision: c.admin.revision + 1,
                    };
                    changed = true;
                }
                if before.1 != all_sig {
                    c.all = Count {
                        count: all,
                        revision: c.all.revision + 1,
                    };
                    changed = true;
                }
                changed
            });
        }
        Err(e) => tracing::warn!(error = %e, "notifications: counting failed"),
    }
}

async fn writer(
    pool: SqlitePool,
    logs: Logs,
    plugins: Option<Plugins>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    mut inbound: mpsc::Receiver<Inbound>,
    tx: watch::Sender<Counts>,
) {
    let mut purge_tick = tokio::time::interval(PURGE);
    let mut last = None;
    recount(&pool, &tx, &mut last).await;
    let mut limited: HashMap<String, Instant> = HashMap::new();
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => {
                let Some(command) = command else { return };
                if let Err(e) = apply(&pool, command).await {
                    tracing::warn!(error = %e, "notifications: update failed");
                }
            }
            Some(message) = inbound.recv() => match message {
                Inbound::Limited(plugin) => {
                    let now = Instant::now();
                    if limited.get(&plugin).is_none_or(|at| now.duration_since(*at) >= PURGE) {
                        limited.insert(plugin.clone(), now);
                        dropped(&logs, &plugin, "rate_limit");
                    }
                    continue;
                }
                Inbound::Message(plugin, payload) => {
                    if !admitted(plugins.as_ref(), &plugin).await {
                        continue;
                    }
                    match accept(&pool, &plugin, &payload, now_ms()).await {
                        Ok(true) => {}
                        Ok(false) => continue,
                        Err(refused) => {
                            dropped(&logs, &plugin, refused.code());
                            continue;
                        }
                    }
                }
            },
            _ = purge_tick.tick() => {
                if let Err(e) = purge(&pool, now_ms()).await {
                    tracing::warn!(error = %e, "notifications: purge failed");
                }
            }
        }
        recount(&pool, &tx, &mut last).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn pool() -> (SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (crate::db::open(&dir.path().join("t.db")).await.unwrap(), dir)
    }

    async fn entry(pool: &SqlitePool, id: &str, plugin: &str) {
        sqlx::query("INSERT INTO entries (id, plugin, title, data, created_at) VALUES (?, ?, 't', x'00', 0)")
            .bind(id)
            .bind(plugin)
            .execute(pool)
            .await
            .unwrap();
    }

    fn post(value: Value) -> Vec<u8> {
        value.to_string().into_bytes()
    }

    #[test]
    fn titles_refuse_hidden_characters_links_and_secrets() {
        assert_eq!(clean_title("  Filter change due "), Some("Filter change due".into()));
        assert!(clean_title("Visit https://evil.example to fix").is_none());
        assert!(clean_title("Go to WWW.evil.example").is_none());
        assert!(clean_title("a\u{202e}b").is_none());
        assert!(clean_title("mail me at a@b.c").is_none());
        assert!(clean_title("Wrong PIN, password: 1234").is_none());
        assert!(clean_title("Session expired: sign in again").is_some());
        assert!(clean_title(&"x".repeat(101)).is_none());
        assert!(clean_title("").is_none());
    }

    #[test]
    fn payloads_are_parsed_strictly() {
        let ok = post(json!({"key": "filter", "level": "info", "title": {"en": "Filter", "it": "Filtro"}}));
        assert!(matches!(parse(&ok), Some(Parsed::Post(_))));
        assert!(
            matches!(parse(&post(json!({"key": "filter", "clear": true}))), Some(Parsed::Clear(k)) if k == "filter")
        );
        assert!(parse(&post(json!({"key": "filter", "clear": false}))).is_none());
        assert!(parse(&post(json!({"key": "a b", "level": "info", "title": "x"}))).is_none());
        assert!(parse(&post(json!({"key": "k", "level": "info", "title": "x", "link": "/x"}))).is_none());
        assert!(parse(&post(json!({"key": "k", "level": "info", "title": {"de": "x"}}))).is_none());
        assert!(parse(&vec![b' '; MAX_PAYLOAD + 1]).is_none());
    }

    #[test]
    fn plugins_never_choose_a_path() {
        let notice = |v: Value| match parse(&post(v)) {
            Some(Parsed::Post(p)) => plugin_notice("tapo", p),
            _ => None,
        };
        let device = notice(json!({"key": "k", "level": "warning", "title": "Battery low", "audience": "all", "entry": "e1", "device": "d1"})).unwrap();
        assert_eq!(device.link, Some(format!("/device/{}", device_id("e1", "d1"))));
        let admin = notice(json!({"key": "k", "level": "error", "title": "Sign-in refused"})).unwrap();
        assert_eq!(admin.link.as_deref(), Some("/integrations/tapo"));
        let all = notice(json!({"key": "k", "level": "info", "title": "Hi", "audience": "all"})).unwrap();
        assert_eq!(all.link, None);
        assert!(notice(json!({"key": "k", "level": "info", "title": "Hi", "device": "d1"})).is_none());
    }

    #[tokio::test]
    async fn posts_dedupe_reopen_cap_and_check_ownership() {
        let (pool, _dir) = pool().await;
        entry(&pool, "e1", "tapo").await;
        entry(&pool, "e2", "mysa").await;
        let msg = |key: &str, title: &str| post(json!({"key": key, "level": "warning", "title": title, "entry": "e1"}));
        assert_eq!(accept(&pool, "tapo", &msg("a", "One"), 1).await, Ok(true));
        assert_eq!(accept(&pool, "tapo", &msg("a", "One"), 2).await, Ok(false));
        sqlx::query("UPDATE notifications SET dismissed = 3")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(accept(&pool, "tapo", &msg("a", "One"), 4).await, Ok(false));
        assert!(visible(&pool, true).await.unwrap().is_empty());
        assert_eq!(accept(&pool, "tapo", &msg("a", "Two"), 5).await, Ok(true));
        assert_eq!(visible(&pool, true).await.unwrap().len(), 1);

        for k in ["b", "c", "d", "e"] {
            assert_eq!(accept(&pool, "tapo", &msg(k, "x"), 6).await, Ok(true));
        }
        assert_eq!(accept(&pool, "tapo", &msg("f", "x"), 7).await, Err(Refused::TooMany));
        assert_eq!(accept(&pool, "tapo", &msg("e", "y"), 7).await, Ok(true));
        let foreign = post(json!({"key": "z", "level": "info", "title": "x", "entry": "e2"}));
        assert_eq!(accept(&pool, "tapo", &foreign, 8).await, Err(Refused::Invalid));
        assert_eq!(
            accept(&pool, "tapo", &post(json!({"key": "e", "clear": true})), 9).await,
            Ok(true)
        );
        assert_eq!(accept(&pool, "tapo", &msg("f", "x"), 10).await, Ok(true));
    }

    #[tokio::test]
    async fn users_see_only_shared_rows_and_purge_drops_expired_and_orphans() {
        let (pool, _dir) = pool().await;
        entry(&pool, "e1", "tapo").await;
        let now = EXPIRE_MS * 2;
        let shared = post(
            json!({"key": "s", "level": "info", "title": {"en": "Filter", "it": "Filtro"}, "audience": "all", "entry": "e1", "device": "d"}),
        );
        accept(&pool, "tapo", &shared, now).await.unwrap();
        accept(
            &pool,
            "tapo",
            &post(json!({"key": "a", "level": "error", "title": "Down"})),
            now,
        )
        .await
        .unwrap();
        store(
            &pool,
            CORE,
            &Notice::core("old", LogLevel::Info, "x", json!({}), None),
            0,
        )
        .await
        .unwrap();
        let user = visible(&pool, false).await.unwrap();
        assert_eq!(user.len(), 1);
        assert_eq!(user[0].title.as_ref().unwrap().it.as_deref(), Some("Filtro"));
        let admin = visible(&pool, true).await.unwrap();
        assert_eq!(admin[0].level, LogLevel::Error);
        assert_eq!(admin.len(), 3);
        sqlx::query("DELETE FROM entries").execute(&pool).await.unwrap();
        assert_eq!(purge(&pool, now).await.unwrap(), 2);
        assert_eq!(visible(&pool, true).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn counts_change_per_audience() {
        let (pool, _dir) = pool().await;
        let notifications = Notifications::spawn(pool.clone(), Logs::spawn(pool.clone()), None, mpsc::channel(1).1);
        let mut counts = notifications.counts();
        let start = *counts.borrow_and_update();
        notifications.post(Notice::core(
            "install.x",
            LogLevel::Warning,
            "install_review",
            json!({"id": "x"}),
            None,
        ));
        counts.changed().await.unwrap();
        let after = *counts.borrow_and_update();
        assert_eq!(after.admin.count, 1);
        assert!(after.admin.revision > start.admin.revision);
        assert_eq!(after.all, start.all);
        let id = notifications.visible(true).await.unwrap()[0].id;
        assert!(notifications.dismiss(id).await);
        assert!(!notifications.dismiss(id).await);
        counts.changed().await.unwrap();
        assert_eq!(counts.borrow_and_update().admin.count, 0);
    }
}
