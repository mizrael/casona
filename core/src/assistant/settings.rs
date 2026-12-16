use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};
use url::{Host, Url};
use utoipa::ToSchema;

use super::speech::{Link, Speech};
use super::{Assistant, Sample};
use crate::address::parse_ip;
use crate::auth::Lang;
use crate::contract::LogLevel;
use crate::error::{ApiError, ApiResult};
use crate::logs::{Log, Logs};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
pub struct Recognition {
    pub origin: String,
    pub ip: String,
    pub language: Option<Lang>,
}

pub(super) fn endpoint(origin: &str, ip: &str) -> Option<(String, Ipv4Addr)> {
    let ip = parse_ip(ip)?;
    let url = Url::parse(origin).ok()?;
    if origin.len() > 512
        || url.scheme() != "https"
        || url.port() == Some(0)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || origin.contains(['@', '\\'])
        || origin.chars().any(char::is_whitespace)
    {
        return None;
    }
    match url.host()? {
        Host::Ipv4(addr) if addr == ip => {}
        Host::Domain(_) => {}
        _ => return None,
    }
    Some((url.origin().ascii_serialization(), ip))
}

impl Recognition {
    pub(crate) fn valid(&self) -> bool {
        (self.origin.is_empty() && self.ip.is_empty()) || endpoint(&self.origin, &self.ip).is_some()
    }

    pub(crate) async fn read(conn: &mut SqliteConnection) -> sqlx::Result<Self> {
        sqlx::query_as("SELECT origin, ip, language FROM assistant WHERE id = 1")
            .fetch_one(conn)
            .await
    }

    pub(crate) async fn write(&self, conn: &mut SqliteConnection, approved: bool) -> sqlx::Result<()> {
        sqlx::query("UPDATE assistant SET origin = ?, ip = ?, language = ?, approved = ? WHERE id = 1")
            .bind(&self.origin)
            .bind(&self.ip)
            .bind(self.language)
            .bind(approved)
            .execute(conn)
            .await?;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Server {
    pub settings: Recognition,
    pub speech: Option<Arc<Speech>>,
    pub online: bool,
    managed: bool,
}

impl Server {
    pub(super) async fn load(conn: &mut SqliteConnection, directory: &Path) -> sqlx::Result<Self> {
        let settings = Recognition::read(conn).await?;
        let saved: Option<(String, String)> = sqlx::query_as("SELECT origin, ip FROM whisper WHERE id = 1")
            .fetch_optional(&mut *conn)
            .await?;
        if saved.is_none() && matches!(directory.try_exists(), Ok(false)) {
            let approved: bool = sqlx::query_scalar("SELECT approved FROM assistant WHERE id = 1")
                .fetch_one(&mut *conn)
                .await?;
            return Ok(Self::manual(settings.clone(), approved).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "speech disabled");
                Self {
                    settings,
                    ..Self::default()
                }
            }));
        }
        let speech = Self::paired(conn, directory, saved).await;
        if speech.is_err() {
            tracing::warn!("managed speech link unavailable");
        }
        Ok(Self {
            managed: true,
            speech: speech.ok().map(Arc::new),
            settings: Recognition {
                language: settings.language,
                ..Recognition::default()
            },
            online: false,
        })
    }

    async fn paired(
        conn: &mut SqliteConnection,
        directory: &Path,
        saved: Option<(String, String)>,
    ) -> anyhow::Result<Speech> {
        let link = Link::parse(&std::fs::read(directory.join("link.json"))?)?;
        let (speech, changed) = Speech::paired(&link, saved)?;
        if !changed {
            return Ok(speech);
        }
        sqlx::query(
            "INSERT INTO whisper (id, origin, ip) VALUES (1, ?, ?) \
             ON CONFLICT(id) DO UPDATE SET origin = excluded.origin, ip = excluded.ip",
        )
        .bind(&link.origin)
        .bind(&link.ip)
        .execute(conn)
        .await?;
        Ok(speech)
    }

    fn manual(settings: Recognition, approved: bool) -> ApiResult<Self> {
        if !settings.valid() {
            return Err(ApiError::BadRequest(
                "expected a Whisper HTTPS origin and private IPv4 address".into(),
            ));
        }
        let speech = if approved && let Some((origin, ip)) = endpoint(&settings.origin, &settings.ip) {
            Some(Arc::new(Speech::new(&origin, ip)?))
        } else {
            None
        };
        Ok(Self {
            settings,
            speech,
            ..Self::default()
        })
    }
}

#[derive(Serialize, ToSchema)]
pub struct VoiceSettings {
    settings: Recognition,
    managed: bool,
    approved: bool,
    online: bool,
    speech: Option<Latency>,
    route: Option<Latency>,
    validate: Option<Latency>,
}

#[derive(Serialize, ToSchema)]
struct Latency {
    p50: u64,
    p95: u64,
}

impl Assistant {
    pub async fn start(self: &Arc<Self>, pool: &SqlitePool, logs: Logs) -> anyhow::Result<()> {
        let mut conn = pool.acquire().await?;
        let server = Server::load(&mut conn, Path::new("/run/casona/whisper")).await?;
        *self.server.write().await = server;
        drop(conn);
        let assistant = self.clone();
        tokio::spawn(async move {
            loop {
                let client = assistant.server.read().await.speech.clone();
                if let Some(client) = client {
                    let online = client.healthy().await;
                    let mut server = assistant.server.write().await;
                    if server.speech.as_ref().is_some_and(|s| Arc::ptr_eq(s, &client)) && server.online != online {
                        server.online = online;
                        let (level, message) = if online {
                            (LogLevel::Info, "Speech online")
                        } else {
                            (LogLevel::Warning, "Speech offline")
                        };
                        logs.write(Log::new("assistant", level, message));
                    }
                }
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(30)) => {}
                    () = assistant.changed.notified() => {}
                }
            }
        });
        Ok(())
    }

    pub(crate) async fn save(&self, pool: &SqlitePool, settings: Recognition) -> ApiResult<()> {
        let mut conn = pool.acquire().await?;
        let mut current = self.server.write().await;
        if current.managed {
            if !settings.origin.is_empty() || !settings.ip.is_empty() {
                return Err(ApiError::BadRequest("speech endpoint managed by deployment".into()));
            }
            sqlx::query("UPDATE assistant SET language = ? WHERE id = 1")
                .bind(settings.language)
                .execute(&mut *conn)
                .await?;
            current.settings.language = settings.language;
            return Ok(());
        }
        let server = Server::manual(settings, true)?;
        server.settings.write(&mut conn, server.speech.is_some()).await?;
        *current = server;
        self.changed.notify_one();
        Ok(())
    }

    pub(crate) async fn restored(&self, settings: Recognition) {
        let mut current = self.server.write().await;
        if current.managed {
            current.settings.language = settings.language;
        } else {
            *current = Server {
                settings,
                ..Server::default()
            };
            self.changed.notify_one();
        }
        self.pending.lock().unwrap().clear();
        self.recent.lock().unwrap().clear();
    }

    pub(crate) async fn online(&self) -> bool {
        self.server.read().await.online
    }

    pub(crate) async fn settings(&self) -> VoiceSettings {
        let server = self.server.read().await;
        let recent = self.recent.lock().unwrap();
        let latency = |get: fn(&Sample) -> Option<u64>| {
            let mut times: Vec<_> = recent.iter().filter_map(get).collect();
            times.sort_unstable();
            let n = times.len();
            (n > 0).then(|| Latency {
                p50: times[n.div_ceil(2) - 1],
                p95: times[(n * 95).div_ceil(100) - 1],
            })
        };
        VoiceSettings {
            settings: server.settings.clone(),
            managed: server.managed,
            approved: !server.managed && server.speech.is_some(),
            online: server.online,
            speech: latency(|s| s.speech),
            route: latency(|s| Some(s.route)),
            validate: latency(|s| Some(s.validate)),
        }
    }
}
