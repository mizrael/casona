mod acme;
mod duckdns;

use std::fmt;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use utoipa::ToSchema;

pub use acme::{Acme, LETS_ENCRYPT};
pub use duckdns::DuckDns;

use crate::contract::LogLevel;
use crate::entries::MasterKey;
use crate::logs::{CORE, Log, Logs};
use crate::model::now_ms;
use crate::tls::{Certs, replace, validity};

pub const SUFFIX: &str = ".duckdns.org";
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(24 * 3600);
const DAY_MS: i64 = 24 * 3600 * 1000;
const WARN_DAYS: i64 = 14;
const ISSUE_TIMEOUT: Duration = Duration::from_secs(600);
const TOKEN_AAD: &str = "address\0token";

#[derive(Clone)]
pub struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(…)")
    }
}

impl Token {
    pub fn parse(text: &str) -> Option<Token> {
        let text = text.trim();
        (text.len() == 36 && uuid::Uuid::try_parse(text).is_ok()).then(|| Token(text.to_owned()))
    }

    fn expose(&self) -> &str {
        &self.0
    }
}

pub fn parse_name(text: &str) -> Option<String> {
    let name = text.trim().to_ascii_lowercase();
    let name = name.strip_suffix(SUFFIX).unwrap_or(&name);
    let valid = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    valid.then(|| name.to_owned())
}

pub fn parse_ip(text: &str) -> Option<Ipv4Addr> {
    text.trim().parse::<Ipv4Addr>().ok().filter(Ipv4Addr::is_private)
}

pub fn host_hint(text: &str) -> Option<Ipv4Addr> {
    parse_ip(text).filter(|ip| {
        let [a, b, c, _] = ip.octets();
        !(a == 172 && (16..32).contains(&b)) && !(a == 192 && b == 168 && c == 65)
    })
}

pub fn host(name: &str) -> String {
    format!("{name}{SUFFIX}")
}

pub enum Change<'a> {
    A(Ipv4Addr),
    Txt(&'a str),
    ClearTxt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    #[error("DuckDNS refused the token")]
    Refused,
    #[error("DuckDNS is unavailable")]
    Unavailable,
}

pub trait Records: Send + Sync {
    fn update<'a>(
        &'a self,
        name: &'a str,
        token: &'a Token,
        change: Change<'a>,
    ) -> BoxFuture<'a, Result<(), RecordError>>;
}

pub struct Issued {
    pub chain: String,
    pub key: String,
}

pub trait Issuer: Send + Sync {
    fn issue<'a>(&'a self, host: &'a str, dns: Challenge<'a>) -> BoxFuture<'a, anyhow::Result<Issued>>;
}

pub struct Challenge<'a> {
    records: &'a dyn Records,
    name: &'a str,
    token: &'a Token,
}

impl Challenge<'_> {
    pub async fn set(&self, value: &str) -> Result<(), RecordError> {
        self.records.update(self.name, self.token, Change::Txt(value)).await
    }

    pub async fn clear(&self) -> Result<(), RecordError> {
        self.records.update(self.name, self.token, Change::ClearTxt).await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AddressStage {
    Token,
    Record,
    Certificate,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AddressFailure {
    TokenRefused,
    DuckdnsUnavailable,
    CertificateFailed,
    Internal,
}

impl From<RecordError> for AddressFailure {
    fn from(e: RecordError) -> Self {
        match e {
            RecordError::Refused => AddressFailure::TokenRefused,
            RecordError::Unavailable => AddressFailure::DuckdnsUnavailable,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AddressJob {
    pub name: String,
    pub stage: AddressStage,
    pub error: Option<AddressFailure>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AddressStatus {
    pub name: Option<String>,
    pub ip: Option<String>,
    pub issued: Option<i64>,
    pub expires: Option<i64>,
    pub ok: bool,
    pub lan_ip: Option<String>,
    pub nonce: String,
    pub setup: Option<AddressJob>,
}

#[derive(Debug)]
pub struct Busy;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub name: String,
    pub ip: String,
    pub token: String,
}

impl fmt::Debug for Saved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Saved")
            .field("name", &self.name)
            .field("ip", &self.ip)
            .finish_non_exhaustive()
    }
}

impl Saved {
    pub fn valid(&self) -> bool {
        parse_name(&self.name).as_deref() == Some(self.name.as_str())
            && parse_ip(&self.ip).is_some_and(|ip| ip.to_string() == self.ip)
            && Token::parse(&self.token).is_some_and(|t| t.0 == self.token)
    }
}

pub struct Parts {
    pub pool: SqlitePool,
    pub key: MasterKey,
    pub certs: Arc<Certs>,
    pub logs: Logs,
    pub records: Box<dyn Records>,
    pub issuer: Box<dyn Issuer>,
    pub dir: PathBuf,
    pub host_ip: Option<Ipv4Addr>,
}

#[derive(Clone)]
pub struct Address(Arc<Inner>);

struct Inner {
    parts: Parts,
    nonce: String,
    state: Mutex<State>,
    work: Arc<tokio::sync::Mutex<()>>,
    wake: tokio::sync::Notify,
}

#[derive(Default)]
struct State {
    config: Option<Config>,
    cert: Option<Cert>,
    failed: bool,
    warned: Option<i64>,
    setup: Option<AddressJob>,
}

#[derive(Clone)]
struct Config {
    name: String,
    ip: Ipv4Addr,
    token: Token,
}

struct Cert {
    host: String,
    from: i64,
    until: i64,
}

impl Cert {
    fn renew_at(&self) -> i64 {
        self.until - (self.until - self.from) / 3
    }
}

impl Address {
    pub async fn spawn(parts: Parts) -> anyhow::Result<Address> {
        let address = Address::load(parts).await?;
        tokio::spawn(address.clone().renewals());
        Ok(address)
    }

    async fn load(parts: Parts) -> anyhow::Result<Address> {
        let nonce: [u8; 16] = rand::random();
        let address = Address(Arc::new(Inner {
            parts,
            nonce: nonce.iter().map(|b| format!("{b:02x}")).collect(),
            state: Mutex::default(),
            work: Arc::default(),
            wake: tokio::sync::Notify::new(),
        }));
        address.read().await?;
        Ok(address)
    }

    async fn read(&self) -> anyhow::Result<()> {
        *self.state() = State::default();
        let row: Option<(String, String, Vec<u8>)> = sqlx::query_as("SELECT name, ip, token FROM address WHERE id = 1")
            .fetch_optional(&self.0.parts.pool)
            .await?;
        let Some((name, ip, sealed)) = row else {
            return Ok(());
        };
        let token = self
            .0
            .parts
            .key
            .open(TOKEN_AAD, &sealed)
            .ok()
            .and_then(|v| v.as_str().and_then(Token::parse));
        let (Some(token), Some(ip)) = (token, parse_ip(&ip)) else {
            tracing::warn!("secure address settings cannot be read; run its setup again");
            return Ok(());
        };
        let host = host(&name);
        let (cert, key) = self.files(&host);
        if let (Ok(chain), Ok(key)) = (std::fs::read(cert), std::fs::read(key)) {
            match (self.0.parts.certs.set(&host, &chain, &key), validity(&chain)) {
                (Ok(()), Some((from, until))) => self.state().cert = Some(Cert { host, from, until }),
                (result, _) => tracing::warn!(ok = result.is_ok(), "stored secure address certificate is unusable"),
            }
        }
        self.state().config = Some(Config { name, ip, token });
        Ok(())
    }

    pub async fn export(&self, conn: &mut SqliteConnection) -> anyhow::Result<Option<Saved>> {
        let row: Option<(String, String, Vec<u8>)> = sqlx::query_as("SELECT name, ip, token FROM address WHERE id = 1")
            .fetch_optional(conn)
            .await?;
        let Some((name, ip, sealed)) = row else {
            return Ok(None);
        };
        let token = self.0.parts.key.open(TOKEN_AAD, &sealed)?;
        let token = token
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("secure address token unreadable"))?;
        Ok(Some(Saved {
            name,
            ip,
            token: token.to_owned(),
        }))
    }

    pub async fn import(&self, conn: &mut SqliteConnection, saved: Option<&Saved>) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM address").execute(&mut *conn).await?;
        let Some(saved) = saved else {
            return Ok(());
        };
        anyhow::ensure!(saved.valid(), "invalid secure address");
        let sealed = self.0.parts.key.seal(TOKEN_AAD, &Value::String(saved.token.clone()))?;
        sqlx::query("INSERT INTO address (id, name, ip, token) VALUES (1, ?, ?, ?)")
            .bind(&saved.name)
            .bind(&saved.ip)
            .bind(sealed)
            .execute(conn)
            .await?;
        Ok(())
    }

    pub async fn reload(&self) {
        let _work = self.0.work.lock().await;
        if let Err(e) = self.read().await {
            tracing::error!(error = %e, "reloading secure address");
        }
        self.0.wake.notify_one();
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn files(&self, host: &str) -> (PathBuf, PathBuf) {
        let dir = self.0.parts.dir.join("acme");
        (dir.join(format!("{host}.pem")), dir.join(format!("{host}-key.pem")))
    }

    pub fn nonce(&self) -> &str {
        &self.0.nonce
    }

    pub fn host(&self) -> Option<String> {
        self.state().config.as_ref().map(|c| host(&c.name))
    }

    pub fn saved_token(&self, name: &str) -> Option<Token> {
        let state = self.state();
        state
            .config
            .as_ref()
            .filter(|c| c.name == name)
            .map(|c| c.token.clone())
    }

    pub fn serves(&self, host: &str) -> bool {
        self.0.parts.certs.serves(host)
    }

    pub fn status(&self) -> AddressStatus {
        let state = self.state();
        let config = state.config.as_ref();
        let cert = state
            .cert
            .as_ref()
            .filter(|cert| config.is_some_and(|c| cert.host == host(&c.name)));
        AddressStatus {
            name: config.map(|c| c.name.clone()),
            ip: config.map(|c| c.ip.to_string()),
            issued: cert.map(|c| c.from),
            expires: cert.map(|c| c.until),
            ok: cert.is_some_and(|c| c.until - now_ms() > WARN_DAYS * DAY_MS) && !state.failed,
            lan_ip: self.0.parts.host_ip.map(|ip| ip.to_string()),
            nonce: self.0.nonce.clone(),
            setup: state.setup.clone(),
        }
    }

    pub async fn check(&self, name: &str, token: &Token) -> Result<Result<(), RecordError>, Busy> {
        let _work = self.0.work.try_lock().map_err(|_| Busy)?;
        Ok(self.0.parts.records.update(name, token, Change::ClearTxt).await)
    }

    pub fn start(&self, name: String, token: Token, ip: Ipv4Addr) -> Result<(), Busy> {
        let work = self.0.work.clone().try_lock_owned().map_err(|_| Busy)?;
        self.state().setup = Some(AddressJob {
            name: name.clone(),
            stage: AddressStage::Token,
            error: None,
        });
        let address = self.clone();
        tokio::spawn(async move {
            let result = address.setup(Config { name, ip, token }).await;
            if let Some(setup) = address.state().setup.as_mut() {
                match result {
                    Ok(()) => setup.stage = AddressStage::Done,
                    Err(failure) => setup.error = Some(failure),
                }
            }
            let failed = result == Err(AddressFailure::CertificateFailed);
            if failed {
                address.state().failed = true;
            }
            drop(work);
            if failed {
                address.0.wake.notify_one();
            }
        });
        Ok(())
    }

    fn stage(&self, stage: AddressStage) {
        if let Some(setup) = self.state().setup.as_mut() {
            setup.stage = stage;
        }
    }

    async fn setup(&self, config: Config) -> Result<(), AddressFailure> {
        let records = &*self.0.parts.records;
        records.update(&config.name, &config.token, Change::ClearTxt).await?;
        self.stage(AddressStage::Record);
        records
            .update(&config.name, &config.token, Change::A(config.ip))
            .await?;
        self.save(&config).await.map_err(|e| {
            tracing::error!(error = %e, "saving secure address");
            AddressFailure::Internal
        })?;
        self.state().config = Some(config.clone());
        self.stage(AddressStage::Certificate);
        if self.due(now_ms()) {
            self.issue(&config).await.map_err(|e| {
                tracing::warn!(error = %e, "secure address certificate failed");
                AddressFailure::CertificateFailed
            })?;
        } else {
            self.state().failed = false;
        }
        self.0.parts.logs.write(Log::new(
            CORE,
            LogLevel::Info,
            format!("Secure address set · {}", host(&config.name)),
        ));
        Ok(())
    }

    async fn save(&self, config: &Config) -> anyhow::Result<()> {
        let sealed = self
            .0
            .parts
            .key
            .seal(TOKEN_AAD, &Value::String(config.token.expose().to_owned()))?;
        sqlx::query(
            "INSERT INTO address (id, name, ip, token) VALUES (1, ?, ?, ?) \
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, ip = excluded.ip, token = excluded.token",
        )
        .bind(&config.name)
        .bind(config.ip.to_string())
        .bind(sealed)
        .execute(&self.0.parts.pool)
        .await?;
        Ok(())
    }

    fn due(&self, now: i64) -> bool {
        let state = self.state();
        let Some(config) = &state.config else {
            return false;
        };
        state
            .cert
            .as_ref()
            .is_none_or(|cert| cert.host != host(&config.name) || now >= cert.renew_at())
    }

    async fn issue(&self, config: &Config) -> anyhow::Result<()> {
        let host = host(&config.name);
        let challenge = Challenge {
            records: &*self.0.parts.records,
            name: &config.name,
            token: &config.token,
        };
        let issued = tokio::time::timeout(ISSUE_TIMEOUT, self.0.parts.issuer.issue(&host, challenge))
            .await
            .map_err(|_| anyhow::anyhow!("certificate request timed out"))??;
        let (from, until) =
            validity(issued.chain.as_bytes()).ok_or_else(|| anyhow::anyhow!("certificate without validity"))?;
        let (cert, key) = self.files(&host);
        if let Some(dir) = cert.parent() {
            std::fs::create_dir_all(dir)?;
            remove_others(dir, &host);
        }
        replace(&key, issued.key.as_bytes())?;
        replace(&cert, issued.chain.as_bytes())?;
        self.0
            .parts
            .certs
            .set(&host, issued.chain.as_bytes(), issued.key.as_bytes())?;
        {
            let mut state = self.state();
            state.cert = Some(Cert {
                host: host.clone(),
                from,
                until,
            });
            state.failed = false;
            state.warned = None;
        }
        Ok(())
    }

    async fn renewals(self) {
        let mut failures = 0;
        let mut wait = Duration::ZERO;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.0.wake.notified() => {
                    if self.state().failed {
                        wait = HOUR;
                        continue;
                    }
                }
            }
            let _work = self.0.work.lock().await;
            wait = self.tick(&mut failures).await;
        }
    }

    async fn tick(&self, failures: &mut u32) -> Duration {
        let now = now_ms();
        let Some(config) = self.state().config.clone() else {
            return DAY;
        };
        self.warn_expiry(now);
        if !self.due(now) {
            return self.until_due(now);
        }
        let host = host(&config.name);
        let result = async {
            self.0
                .parts
                .records
                .update(&config.name, &config.token, Change::A(config.ip))
                .await?;
            self.issue(&config).await
        }
        .await;
        match result {
            Ok(()) => {
                *failures = 0;
                self.0
                    .parts
                    .logs
                    .write(Log::new(CORE, LogLevel::Info, format!("Certificate renewed · {host}")));
                self.until_due(now_ms())
            }
            Err(e) => {
                *failures += 1;
                self.state().failed = true;
                let code = match e.downcast_ref::<RecordError>() {
                    Some(RecordError::Refused) => "duckdns_refused",
                    Some(RecordError::Unavailable) => "duckdns_unavailable",
                    None => "acme_failed",
                };
                tracing::warn!(error = %e, "certificate renewal failed");
                self.0.parts.logs.write(
                    Log::new(CORE, LogLevel::Warning, format!("Certificate renewal failed · {host}")).code(Some(code)),
                );
                backoff(*failures)
            }
        }
    }

    fn until_due(&self, now: i64) -> Duration {
        let renew_at = self.state().cert.as_ref().map_or(now, Cert::renew_at);
        Duration::from_millis(u64::try_from(renew_at - now).unwrap_or(0)).clamp(HOUR, DAY)
    }

    fn warn_expiry(&self, now: i64) {
        let mut state = self.state();
        let Some(cert) = &state.cert else {
            return;
        };
        let days = (cert.until - now).div_euclid(DAY_MS);
        if days > WARN_DAYS || state.warned == Some(days) {
            return;
        }
        let message = format!("Certificate expires in {days} days · {}", cert.host);
        state.warned = Some(days);
        drop(state);
        self.0.parts.logs.write(Log::new(CORE, LogLevel::Warning, message));
    }
}

fn backoff(failures: u32) -> Duration {
    (HOUR * 2u32.pow(failures.saturating_sub(1).min(4))).min(12 * HOUR)
}

fn remove_others(dir: &Path, host: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let keep = [format!("{host}.pem"), format!("{host}-key.pem")];
    for entry in entries.flatten() {
        if !keep.iter().any(|k| entry.file_name() == k.as_str()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests;
