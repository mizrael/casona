mod phrases;
mod settings;
mod speech;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{Notify, RwLock};
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::{AuthUser, Lang, current_user};
use crate::contract::{LogLevel, Reason, Reply};
use crate::error::{ApiError, ApiResult};
use crate::logs::{Log, Logs};
use crate::plugins::RequestError;
use crate::state::Snapshot;

pub use settings::{Recognition, VoiceSettings};

const CONFIRM_TTL: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Assistant {
    server: RwLock<settings::Server>,
    changed: Notify,
    users: Mutex<HashMap<i64, Usage>>,
    pending: Mutex<HashMap<String, Pending>>,
    recent: Mutex<VecDeque<Sample>>,
}

#[derive(Default)]
struct Usage {
    active: bool,
    requests: VecDeque<Instant>,
}

struct Permit<'a>(&'a Assistant, i64);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if let Some(usage) = self.0.users.lock().unwrap().get_mut(&self.1) {
            usage.active = false;
        }
    }
}

pub(crate) enum Input {
    Audio(Bytes),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct VoiceAction {
    pub entity: String,
    pub command: String,
    #[schema(value_type = Object)]
    pub data: Value,
}

#[derive(Clone, Copy, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VoiceOutcome {
    Ok,
    Confirm,
    Unrecognized,
    Unknown,
    Error,
}

#[derive(Clone, Serialize, ToSchema)]
pub struct VoiceReply {
    text: String,
    language: Option<Lang>,
    outcome: VoiceOutcome,
    actions: Vec<VoiceAction>,
    id: Option<String>,
    expires_in: Option<u64>,
}

struct Sample {
    _transcript: String,
    speech: Option<u64>,
    route: u64,
    validate: u64,
}

struct Audit {
    logs: Logs,
    actor: String,
    confirmation: &'static str,
    reply: VoiceReply,
}

impl Drop for Audit {
    fn drop(&mut self) {
        let level = if self.reply.outcome == VoiceOutcome::Ok {
            LogLevel::Info
        } else {
            LogLevel::Warning
        };
        self.logs
            .write(Log::new("assistant", level, "Direct command").details(Some(json!({
                "actor": self.actor,
                "language": self.reply.language,
                "path": "direct",
                "actions": self.reply.actions,
                "confirmation": self.confirmation,
                "outcome": self.reply.outcome,
            }))));
    }
}

struct Pending {
    credential: String,
    until: Instant,
    audit: Audit,
}

impl Assistant {
    async fn transcribe(&self, wav: Bytes) -> ApiResult<(Lang, String)> {
        let offline = || ApiError::Unavailable("speech unavailable".into());
        let (client, language) = {
            let server = self.server.read().await;
            if !server.online {
                return Err(offline());
            }
            (server.speech.clone().ok_or_else(offline)?, server.settings.language)
        };
        client.transcribe(wav, language).await.map_err(|_| offline())
    }

    pub(crate) async fn test_speech(&self, user: &AuthUser, wav: Bytes) -> ApiResult<(Lang, String)> {
        let _permit = self.permit(user.user.id, true)?;
        self.transcribe(wav).await
    }

    fn permit(&self, user: i64, new: bool) -> ApiResult<Permit<'_>> {
        let mut users = self.users.lock().unwrap();
        let now = Instant::now();
        let recent = |t: &Instant| now.duration_since(*t) < Duration::from_secs(60);
        users.retain(|_, u| u.active || u.requests.back().is_some_and(recent));
        let usage = users.entry(user).or_default();
        usage.requests.retain(recent);
        if usage.active || (new && usage.requests.len() >= 10) {
            return Err(ApiError::TooManyRequests);
        }
        if new {
            usage.requests.push_back(now);
        }
        usage.active = true;
        Ok(Permit(self, user))
    }

    pub(crate) async fn run(
        self: &Arc<Self>,
        state: &AppState,
        user: &AuthUser,
        input: Input,
    ) -> ApiResult<VoiceReply> {
        let _permit = self.permit(user.user.id, true)?;
        let mut audit = Audit {
            logs: state.logs.clone(),
            actor: user.source(),
            confirmation: "none",
            reply: VoiceReply {
                text: String::new(),
                language: None,
                outcome: VoiceOutcome::Error,
                actions: vec![],
                id: None,
                expires_in: None,
            },
        };
        let reply = &mut audit.reply;
        let speech_ms = match input {
            Input::Text(text) => {
                reply.text = text;
                reply.language = self.server.read().await.settings.language;
                None
            }
            Input::Audio(wav) => {
                let start = Instant::now();
                let (lang, text) = self.transcribe(wav).await?;
                reply.text = text;
                reply.language = Some(lang);
                Some(start.elapsed().as_millis() as u64)
            }
        };
        let start = Instant::now();
        let rooms = sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM rooms")
            .fetch_all(&state.pool)
            .await?
            .into_iter()
            .collect();
        let matched = state
            .hub
            .read(|s| phrases::resolve(&reply.text, reply.language, s, &rooms));
        let route = start.elapsed().as_millis() as u64;
        let start = Instant::now();
        let risky = if let Some((lang, actions)) = matched {
            reply.language = Some(lang);
            reply.actions = actions;
            state.hub.read(|s| validate(s, &reply.actions))
        } else {
            reply.outcome = VoiceOutcome::Unrecognized;
            None
        };
        {
            let mut recent = self.recent.lock().unwrap();
            if recent.len() == 100 {
                recent.pop_front();
            }
            recent.push_back(Sample {
                _transcript: reply.text.clone(),
                speech: speech_ms,
                route,
                validate: start.elapsed().as_millis() as u64,
            });
        }
        match risky {
            None => Ok(reply.clone()),
            Some(false) => dispatch(state, user, &mut audit).await,
            Some(true) => self.hold(user, audit),
        }
    }

    fn hold(self: &Arc<Self>, user: &AuthUser, mut audit: Audit) -> ApiResult<VoiceReply> {
        let mut pending = self.pending.lock().unwrap();
        if pending.len() >= 64 {
            return Err(ApiError::TooManyRequests);
        }
        let id = uuid::Uuid::now_v7().simple().to_string();
        let mut reply = audit.reply.clone();
        reply.outcome = VoiceOutcome::Confirm;
        reply.id = Some(id.clone());
        reply.expires_in = Some(CONFIRM_TTL.as_secs());
        audit.confirmation = "expired";
        let until = Instant::now() + CONFIRM_TTL;
        pending.insert(
            id.clone(),
            Pending {
                credential: user.credential_digest(),
                until,
                audit,
            },
        );
        let assistant = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep_until(until.into()).await;
            if let Some(assistant) = assistant.upgrade() {
                assistant.pending.lock().unwrap().remove(&id);
            }
        });
        Ok(reply)
    }

    fn take(&self, user: &AuthUser, id: &str) -> ApiResult<Audit> {
        let mut pending = self.pending.lock().unwrap();
        let item = pending.get(id).ok_or(ApiError::NotFound)?;
        if item.credential != user.credential_digest() || item.until <= Instant::now() {
            return Err(ApiError::NotFound);
        }
        Ok(pending.remove(id).unwrap().audit)
    }

    pub(crate) fn cancel(&self, user: &AuthUser, id: &str) -> ApiResult<()> {
        let mut audit = self.take(user, id)?;
        audit.confirmation = "cancelled";
        Ok(())
    }

    pub(crate) async fn confirm(&self, state: &AppState, user: &AuthUser, id: &str) -> ApiResult<VoiceReply> {
        let _permit = self.permit(user.user.id, false)?;
        let mut audit = self.take(user, id)?;
        audit.confirmation = "confirmed";
        dispatch(state, user, &mut audit).await
    }
}

fn validate(snapshot: &Snapshot, actions: &[VoiceAction]) -> Option<bool> {
    let mut risky = false;
    for action in actions {
        let entity = snapshot.entities.get(&action.entity)?;
        if !entity.available || entity.check_command(&action.command, &action.data).is_err() {
            return None;
        }
        risky |= entity.risky;
    }
    (!actions.is_empty()).then_some(risky)
}

async fn dispatch(state: &AppState, user: &AuthUser, audit: &mut Audit) -> ApiResult<VoiceReply> {
    let reply = &mut audit.reply;
    let confirmed = audit.confirmation == "confirmed";
    let Some((plugins, _)) = &state.plugins else {
        return Ok(reply.clone());
    };
    if !state
        .hub
        .read(|s| validate(s, &reply.actions))
        .is_some_and(|risky| !risky || confirmed)
    {
        return Ok(reply.clone());
    }
    for action in &reply.actions {
        if current_user(&state.pool, &user.credential)
            .await?
            .is_none_or(|u| u.id != user.user.id)
        {
            return Err(ApiError::Unauthorized);
        }
        match plugins.voice_command(action, user.source(), confirmed).await {
            Ok(Reply::Ok) => reply.outcome = VoiceOutcome::Unknown,
            Err(RequestError::Timeout)
            | Ok(Reply::Error {
                reason: Some(Reason::Timeout),
                ..
            }) => {
                reply.outcome = VoiceOutcome::Unknown;
                return Ok(reply.clone());
            }
            _ => return Ok(reply.clone()),
        }
    }
    reply.outcome = VoiceOutcome::Ok;
    Ok(reply.clone())
}
