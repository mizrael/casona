use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::{ConnectInfo, FromRequestParts, Request};
use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::error::{ApiError, ApiResult};
use crate::model::{hex, now_ms};

pub const SESSION_COOKIE: &str = "__Host-casona";
pub const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const TOKEN_PREFIX: &str = "csn_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase", type_name = "TEXT")]
pub enum Role {
    Admin,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase", type_name = "TEXT")]
pub enum Lang {
    En,
    It,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub lang: Option<Lang>,
}

static ARGON2_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub async fn hash_password(password: String) -> anyhow::Result<String> {
    let _slot = ARGON2_SLOTS.acquire().await?;
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("hash failed: {e}"))
    })
    .await?
}

static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| {
    Argon2::default()
        .hash_password(&rand::random::<[u8; 32]>())
        .map(|h| h.to_string())
        .unwrap_or_default()
});

async fn verify_password(password: String, hash: Option<String>) -> bool {
    let Ok(_slot) = ARGON2_SLOTS.acquire().await else {
        return false;
    };
    tokio::task::spawn_blocking(move || {
        let stored = hash.as_deref().unwrap_or(DUMMY_HASH.as_str());
        let ok = PasswordHash::new(stored)
            .map(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
            .unwrap_or(false);
        ok && hash.is_some()
    })
    .await
    .unwrap_or(false)
}

pub fn random_secret() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

fn digest(secret: &str) -> String {
    hex(&Sha256::digest(secret.as_bytes()))
}

pub fn valid_password(password: &str) -> bool {
    password.chars().count() >= 12 && password.len() <= 1024
}

fn check_new_user(name: &str, password: &str) -> ApiResult<()> {
    if name.is_empty() || name.len() > 64 {
        return Err(ApiError::BadRequest("name must be 1-64 characters".into()));
    }
    if !valid_password(password) {
        return Err(ApiError::BadRequest("password must be at least 12 characters".into()));
    }
    Ok(())
}

pub async fn has_users(pool: &SqlitePool) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)")
        .fetch_one(pool)
        .await?)
}

pub async fn create_first_admin(pool: &SqlitePool, name: &str, password: String) -> ApiResult<Option<User>> {
    check_new_user(name, &password)?;
    let hash = hash_password(password).await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO users (name, password_hash, role, created_at) \
         SELECT ?, ?, 'admin', ? WHERE NOT EXISTS (SELECT 1 FROM users) RETURNING id",
    )
    .bind(name)
    .bind(hash)
    .bind(now_ms())
    .fetch_optional(pool)
    .await?;
    Ok(id.map(|id| User {
        id,
        name: name.to_owned(),
        role: Role::Admin,
        lang: None,
    }))
}

const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Default)]
pub struct SetupCode(Mutex<Option<(String, PathBuf)>>);

fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

impl SetupCode {
    pub fn generate(&self, path: PathBuf) -> std::io::Result<()> {
        let raw: String = rand::random::<[u8; 16]>()
            .iter()
            .map(|b| CODE_ALPHABET[(b & 31) as usize] as char)
            .collect();
        let code = raw
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join("-");
        crate::tls::replace(&path, code.as_bytes())?;
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((digest(&raw), path));
        Ok(())
    }

    pub fn matches(&self, input: &str) -> bool {
        let given = digest(&normalize_code(input));
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(stored, _)| stored == &given)
    }

    pub fn clear(&self) {
        if let Some((_, path)) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
            && let Err(error) = std::fs::remove_file(path)
        {
            tracing::error!(%error, "failed to remove expired setup code");
        }
    }
}

pub async fn create_user(pool: &SqlitePool, name: &str, password: String, role: Role) -> ApiResult<User> {
    check_new_user(name, &password)?;
    let hash = hash_password(password).await?;
    let id = sqlx::query("INSERT INTO users (name, password_hash, role, created_at) VALUES (?, ?, ?, ?)")
        .bind(name)
        .bind(hash)
        .bind(role)
        .bind(now_ms())
        .execute(pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.is_unique_violation() => ApiError::Conflict("user exists".into()),
            e => e.into(),
        })?
        .last_insert_rowid();
    Ok(User {
        id,
        name: name.to_owned(),
        role,
        lang: None,
    })
}

pub async fn login(pool: &SqlitePool, name: &str, password: String) -> ApiResult<Option<(User, String)>> {
    let row: Option<(i64, String, Role, Option<Lang>, String)> =
        sqlx::query_as("SELECT id, name, role, lang, password_hash FROM users WHERE name = ?")
            .bind(name)
            .fetch_optional(pool)
            .await?;
    let (user, hash) = match row {
        Some((id, name, role, lang, hash)) => (Some(User { id, name, role, lang }), Some(hash)),
        None => (None, None),
    };
    if !verify_password(password, hash.clone()).await {
        return Ok(None);
    }
    let (Some(user), Some(hash)) = (user, hash) else {
        return Ok(None);
    };
    let session = random_secret();
    sqlx::query("DELETE FROM sessions WHERE expires_at < ?")
        .bind(now_ms())
        .execute(pool)
        .await?;
    let created = sqlx::query(
        "INSERT INTO sessions (hash, user_id, expires_at) SELECT ?, id, ? FROM users WHERE id = ? AND password_hash = ?",
    )
    .bind(digest(&session))
    .bind(now_ms() + SESSION_TTL.as_millis() as i64)
    .bind(user.id)
    .bind(hash)
    .execute(pool)
    .await?;
    Ok((created.rows_affected() == 1).then_some((user, session)))
}

pub async fn update_profile(
    pool: &SqlitePool,
    user: &AuthUser,
    lang: Option<Lang>,
    password: Option<(String, String)>,
) -> ApiResult<Option<User>> {
    let (verified, hash) = match password {
        Some((current, new)) => {
            let stored: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
                .bind(user.user.id)
                .fetch_optional(pool)
                .await?;
            if !verify_password(current, stored.clone()).await {
                return Ok(None);
            }
            (stored, Some(hash_password(new).await?))
        }
        None => (None, None),
    };
    let mut tx = pool.begin().await?;
    let updated: Option<User> = sqlx::query_as(
        "UPDATE users SET lang = COALESCE(?, lang), password_hash = COALESCE(?, password_hash) \
         WHERE id = ? AND (? IS NULL OR password_hash = ?) RETURNING id, name, role, lang",
    )
    .bind(lang)
    .bind(&hash)
    .bind(user.user.id)
    .bind(&verified)
    .bind(&verified)
    .fetch_optional(&mut *tx)
    .await?;
    if updated.is_none() && hash.is_some() {
        return Ok(None);
    }
    let updated = updated.ok_or(ApiError::Unauthorized)?;
    if hash.is_some() {
        let keep = match &user.credential {
            Credential::Session(s) => digest(s),
            Credential::Token(_) => String::new(),
        };
        sqlx::query("DELETE FROM sessions WHERE user_id = ? AND hash != ?")
            .bind(user.user.id)
            .bind(keep)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Some(updated))
}

pub async fn logout(pool: &SqlitePool, session: &str) -> ApiResult<()> {
    sqlx::query("DELETE FROM sessions WHERE hash = ?")
        .bind(digest(session))
        .execute(pool)
        .await?;
    Ok(())
}

async fn user_by_session(pool: &SqlitePool, session: &str) -> ApiResult<Option<User>> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.name, u.role, u.lang FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.hash = ? AND s.expires_at > ?",
    )
    .bind(digest(session))
    .bind(now_ms())
    .fetch_optional(pool)
    .await?)
}

async fn user_by_token(pool: &SqlitePool, token: &str) -> ApiResult<Option<User>> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.name, u.role, u.lang FROM tokens t JOIN users u ON u.id = t.user_id WHERE t.hash = ?",
    )
    .bind(digest(token))
    .fetch_optional(pool)
    .await?)
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Token {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
}

pub async fn create_token(pool: &SqlitePool, user: i64, name: &str) -> ApiResult<(Token, String)> {
    if name.is_empty() || name.len() > 64 {
        return Err(ApiError::BadRequest("name must be 1-64 characters".into()));
    }
    let secret = format!("{TOKEN_PREFIX}{}", random_secret());
    let created_at = now_ms();
    let id = sqlx::query("INSERT INTO tokens (user_id, name, hash, created_at) VALUES (?, ?, ?, ?)")
        .bind(user)
        .bind(name)
        .bind(digest(&secret))
        .bind(created_at)
        .execute(pool)
        .await?
        .last_insert_rowid();
    Ok((
        Token {
            id,
            name: name.to_owned(),
            created_at,
        },
        secret,
    ))
}

pub struct RateLimiter {
    max: u32,
    window: Duration,
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl RateLimiter {
    pub fn new(max: u32, window: Duration) -> Self {
        RateLimiter {
            max,
            window,
            failures: Mutex::new(HashMap::new()),
        }
    }

    pub fn blocked(&self, ip: IpAddr) -> bool {
        let map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&ip)
            .is_some_and(|(n, start)| *n >= self.max && start.elapsed() < self.window)
    }

    pub fn attempt(&self, ip: IpAddr) -> bool {
        let mut map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(ip).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= self.window {
            *entry = (0, Instant::now());
        }
        if entry.0 >= self.max {
            return false;
        }
        entry.0 += 1;
        true
    }

    pub fn succeed(&self, ip: IpAddr) {
        let mut map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(&ip) {
            entry.0 = entry.0.saturating_sub(1);
        }
    }

    pub fn fail(&self, ip: IpAddr) {
        let mut map = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, (_, start)| start.elapsed() < self.window);
        }
        let entry = map.entry(ip).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= self.window {
            *entry = (0, Instant::now());
        }
        entry.0 += 1;
    }
}

pub fn client_ip(parts: &Parts) -> IpAddr {
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

pub struct ClientIp(pub IpAddr);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(ClientIp(client_ip(parts)))
    }
}

pub fn session_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v.to_owned())
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

pub fn request_host<'a>(headers: &'a HeaderMap, uri: &'a Uri) -> Option<&'a str> {
    headers
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .or_else(|| uri.authority().map(|a| a.as_str()))
}

pub fn same_origin(headers: &HeaderMap, uri: &Uri) -> bool {
    let host = request_host(headers, uri);
    let origin = headers.get(ORIGIN).and_then(|o| o.to_str().ok());
    matches!((host, origin), (Some(h), Some(o)) if o == format!("https://{h}"))
}

pub async fn require_same_origin(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let safe = matches!(*req.method(), Method::GET | Method::HEAD);
    let token_only = bearer(headers).is_some() && session_cookie(headers).is_none();
    if safe || token_only || same_origin(headers, req.uri()) {
        return next.run(req).await;
    }
    ApiError::Forbidden.into_response()
}

#[derive(Debug, Clone)]
pub enum Credential {
    Session(String),
    Token(String),
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: User,
    pub credential: Credential,
}

pub async fn current_user(pool: &SqlitePool, credential: &Credential) -> ApiResult<Option<User>> {
    match credential {
        Credential::Session(s) => user_by_session(pool, s).await,
        Credential::Token(t) => user_by_token(pool, t).await,
    }
}

pub async fn still_valid(pool: &SqlitePool, credential: &Credential) -> bool {
    let found = match credential {
        Credential::Session(s) => user_by_session(pool, s).await,
        Credential::Token(t) => user_by_token(pool, t).await,
    };
    !matches!(found, Ok(None))
}

impl AuthUser {
    pub fn via_cookie(&self) -> bool {
        matches!(self.credential, Credential::Session(_))
    }

    pub fn credential_digest(&self) -> String {
        match &self.credential {
            Credential::Session(s) => digest(&format!("session:{s}")),
            Credential::Token(t) => digest(&format!("token:{t}")),
        }
    }

    pub fn source(&self) -> String {
        format!("user:{}", self.user.id)
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        if let Some(token) = bearer(&parts.headers) {
            let ip = client_ip(parts);
            if state.token_limit.blocked(ip) {
                return Err(ApiError::TooManyRequests);
            }
            return match user_by_token(&state.pool, token).await? {
                Some(user) => Ok(AuthUser {
                    user,
                    credential: Credential::Token(token.to_owned()),
                }),
                None => {
                    state.token_limit.fail(ip);
                    Err(ApiError::Unauthorized)
                }
            };
        }
        let session = session_cookie(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let user = user_by_session(&state.pool, &session)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        Ok(AuthUser {
            user,
            credential: Credential::Session(session),
        })
    }
}

pub const SETUP_CODE_HEADER: &str = "x-casona-setup-code";

pub struct FirstRun;

impl FromRequestParts<AppState> for FirstRun {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        if has_users(&state.pool).await? {
            return Err(ApiError::Conflict("already set up".into()));
        }
        let ip = client_ip(parts);
        if !state.backup_limit.attempt(ip) {
            return Err(ApiError::TooManyRequests);
        }
        let code = parts.headers.get(SETUP_CODE_HEADER).and_then(|v| v.to_str().ok());
        if !code.is_some_and(|c| state.setup_code.matches(c)) {
            tracing::info!(%ip, "wrong setup code");
            return Err(ApiError::Forbidden);
        }
        state.backup_limit.succeed(ip);
        Ok(FirstRun)
    }
}

pub struct Admin(pub AuthUser);

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if user.user.role != Role::Admin {
            return Err(ApiError::Forbidden);
        }
        Ok(Admin(user))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter_blocks_after_max_failures_per_ip() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        limiter.fail(a);
        assert!(!limiter.blocked(a));
        limiter.fail(a);
        assert!(limiter.blocked(a));
        assert!(!limiter.blocked(b));
    }

    #[test]
    fn attempts_are_reserved_before_verification() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        assert!(limiter.attempt(a));
        assert!(limiter.attempt(a));
        assert!(!limiter.attempt(a));
        limiter.succeed(a);
        assert!(limiter.attempt(a));
    }

    #[test]
    fn origin_must_match_host_exactly() {
        let uri = Uri::from_static("/api/v1/ws");
        let mut h = HeaderMap::new();
        h.insert(HOST, "hub.local:8443".parse().unwrap());
        h.insert(ORIGIN, "https://hub.local:8443".parse().unwrap());
        assert!(same_origin(&h, &uri));
        h.insert(ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!same_origin(&h, &uri));
        h.insert(ORIGIN, "http://hub.local:8443".parse().unwrap());
        assert!(!same_origin(&h, &uri));
        h.remove(ORIGIN);
        assert!(!same_origin(&h, &uri));
    }

    #[test]
    fn rate_limiter_window_expires() {
        let limiter = RateLimiter::new(1, Duration::from_millis(0));
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        limiter.fail(a);
        assert!(!limiter.blocked(a));
    }
}
