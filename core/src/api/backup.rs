use std::net::IpAddr;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{FromRequestParts, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{AppendHeaders, IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use tokio::sync::OwnedSemaphorePermit;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::auth::cookie;
use crate::app::AppState;
use crate::auth::{self, Admin, AuthUser, ClientIp, Credential, FirstRun, Role, User};
use crate::backup::{self, Counts, Issue, OpenError, Opened, Payload, Reason, Section};
use crate::contract::LogLevel;
use crate::error::{ApiError, ApiResult};
use crate::logs::{CORE, CORE_VERSION, Log};
use crate::model::now_ms;
use crate::state::Update;

const MAX_UPLOAD: usize = 7 * 1024 * 1024;
const UPLOAD_DEADLINE: Duration = Duration::from_secs(30);
const GATE_WAIT: Duration = Duration::from_secs(10);

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(status))
        .routes(routes!(export))
        .routes(routes!(inspect))
        .routes(routes!(restore))
        .routes(routes!(first_run))
        .routes(routes!(first_admin))
}

#[derive(Serialize, ToSchema)]
pub struct LastExport {
    pub at: i64,
    pub version: String,
}

#[derive(Serialize, ToSchema)]
pub struct BackupStatus {
    pub core_version: &'static str,
    pub core_revision: Option<&'static str>,
    pub last_export: Option<LastExport>,
}

fn short_revision(sha: &str) -> Option<&str> {
    let valid = matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit());
    (valid && sha.bytes().any(|b| b != b'0')).then(|| &sha[..7])
}

#[utoipa::path(get, path = "/backup", tag = "backup", responses((status = 200, body = BackupStatus), (status = 403)))]
async fn status(_: Admin, State(state): State<AppState>) -> ApiResult<Json<BackupStatus>> {
    let last: Option<(i64, String)> = sqlx::query_as("SELECT at, version FROM backup_exports WHERE id = 1")
        .fetch_optional(&state.pool)
        .await?;
    Ok(Json(BackupStatus {
        core_version: CORE_VERSION,
        core_revision: option_env!("CASONA_REVISION").and_then(short_revision),
        last_export: last.map(|(at, version)| LastExport { at, version }),
    }))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportRequest {
    pub passphrase: String,
}

fn slot(state: &AppState) -> ApiResult<OwnedSemaphorePermit> {
    state
        .backup_slot
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::TooManyRequests)
}

#[utoipa::path(post, path = "/backup/export", tag = "backup", request_body = ExportRequest,
    responses((status = 200, content_type = "application/octet-stream", body = Vec<u8>, description = "The encrypted settings file"),
        (status = 400), (status = 403), (status = 429)))]
async fn export(_: Admin, State(state): State<AppState>, Json(body): Json<ExportRequest>) -> ApiResult<Response> {
    if !backup::valid_passphrase(&body.passphrase) {
        return Err(ApiError::BadRequest(format!(
            "passphrase: at least {} characters",
            backup::MIN_PASSPHRASE
        )));
    }
    let permit = slot(&state)?;
    let entries = state.plugins.as_ref().map(|(_, e)| e);
    let mut tx = state.pool.begin().await?;
    let mut payload = Payload::read(&mut tx, entries).await?;
    if let Some(address) = &state.address {
        payload.address = address.export(&mut tx).await?;
    }
    tx.commit().await?;
    let created = now_ms();
    let file = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        backup::seal(&payload, &body.passphrase, created)
    })
    .await
    .map_err(|e| ApiError::Internal(e.into()))?
    .inspect_err(|_| {
        state
            .logs
            .write(Log::new(CORE, LogLevel::Error, "Settings export failed"));
    })?;
    sqlx::query(
        "INSERT INTO backup_exports (id, at, version) VALUES (1, ?, ?) \
         ON CONFLICT (id) DO UPDATE SET at = excluded.at, version = excluded.version",
    )
    .bind(created)
    .bind(CORE_VERSION)
    .execute(&state.pool)
    .await?;
    state.logs.write(Log::new(CORE, LogLevel::Info, "Settings exported"));
    let name = format!("casona-{}.casona", jiff::ZonedDateTime::now().date());
    Ok((
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/octet-stream")),
            (
                CONTENT_DISPOSITION,
                HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
                    .map_err(|e| ApiError::Internal(e.into()))?,
            ),
        ],
        file,
    )
        .into_response())
}

pub enum Restorer {
    Admin(AuthUser),
    FirstRun,
}

impl FromRequestParts<AppState> for Restorer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        if auth::has_users(&state.pool).await? {
            let Admin(user) = Admin::from_request_parts(parts, state).await?;
            return Ok(Restorer::Admin(user));
        }
        FirstRun::from_request_parts(parts, state).await?;
        Ok(Restorer::FirstRun)
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreRequest {
    #[schema(format = Byte)]
    pub file: String,
    pub passphrase: String,
}

#[derive(Serialize, ToSchema)]
pub struct Inspected {
    pub created: i64,
    pub version: String,
    pub format: u32,
    pub supported: u32,
    pub counts: Counts,
    pub issues: Vec<Issue>,
    pub more: usize,
}

impl Inspected {
    fn of(opened: &Opened) -> Inspected {
        Inspected {
            created: opened.created,
            version: opened.version.clone(),
            format: opened.format,
            supported: backup::FORMAT,
            counts: opened.payload.counts(),
            issues: opened.report.issues.clone(),
            more: opened.report.more,
        }
    }
}

fn fit(state: &AppState, opened: &mut Opened) {
    if !opened.payload.entries.is_empty() && state.plugins.is_none() {
        opened.payload.entries.clear();
        opened.report.error(Section::Connections, Reason::Unavailable, None);
    }
    if opened.payload.address.is_some() && state.address.is_none() {
        opened.payload.address = None;
        opened
            .report
            .warn(Section::Settings, Reason::Unavailable, Some("address"));
    }
}

async fn open_upload(state: &AppState, ip: IpAddr, body: Body) -> ApiResult<(Opened, OwnedSemaphorePermit)> {
    if !state.backup_limit.attempt(ip) {
        return Err(ApiError::TooManyRequests);
    }
    let permit = slot(state)?;
    let bytes = tokio::time::timeout(
        UPLOAD_DEADLINE,
        http_body_util::Limited::new(body, MAX_UPLOAD).collect(),
    )
    .await
    .map_err(|_| ApiError::BadRequest("upload too slow".into()))?
    .map_err(|_| ApiError::BadRequest("file too large".into()))?
    .to_bytes();
    let request: RestoreRequest =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::BadRequest("invalid request".into()))?;
    let Ok(file) = STANDARD.decode(request.file) else {
        return Err(ApiError::Unprocessable(OpenError::Damaged.message()));
    };
    let (opened, permit) = tokio::task::spawn_blocking(move || (backup::open(&file, &request.passphrase), permit))
        .await
        .map_err(|e| ApiError::Internal(e.into()))?;
    match opened {
        Ok(mut opened) => {
            state.backup_limit.succeed(ip);
            fit(state, &mut opened);
            Ok((opened, permit))
        }
        Err(e) => {
            if e == OpenError::Damaged {
                state
                    .logs
                    .write(Log::new(CORE, LogLevel::Warning, "Restore failed: file damaged"));
            }
            Err(ApiError::Unprocessable(e.message()))
        }
    }
}

#[utoipa::path(post, path = "/backup/inspect", tag = "backup", request_body = RestoreRequest,
    params(("x-casona-setup-code" = Option<String>, Header, description = "First run only")),
    responses((status = 200, body = Inspected), (status = 400), (status = 403), (status = 409), (status = 422), (status = 429)))]
async fn inspect(
    _: Restorer,
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Body,
) -> ApiResult<Json<Inspected>> {
    let (opened, _permit) = open_upload(&state, ip, body).await?;
    Ok(Json(Inspected::of(&opened)))
}

#[utoipa::path(post, path = "/backup/restore", tag = "backup", request_body = RestoreRequest,
    params(("x-casona-setup-code" = Option<String>, Header, description = "First run only")),
    responses((status = 200, body = Inspected, description = "Replaced; every session ends"), (status = 400), (status = 403), (status = 409),
        (status = 422), (status = 429), (status = 503)))]
async fn restore(
    restorer: Restorer,
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Body,
) -> ApiResult<impl IntoResponse> {
    let (opened, permit) = open_upload(&state, ip, body).await?;
    let report = Inspected::of(&opened);
    let caller = match restorer {
        Restorer::Admin(user) => Some(user.credential),
        Restorer::FirstRun => None,
    };
    let task = tokio::spawn(replace(state, caller, opened, permit));
    task.await.map_err(|e| ApiError::Internal(e.into()))??;
    Ok((AppendHeaders([(SET_COOKIE, cookie("", 0))]), Json(report)))
}

async fn replace(
    state: AppState,
    caller: Option<Credential>,
    opened: Opened,
    _permit: OwnedSemaphorePermit,
) -> ApiResult<()> {
    let _gate = tokio::time::timeout(GATE_WAIT, state.gate.clone().write_owned())
        .await
        .map_err(|_| ApiError::Unavailable("busy, try again".into()))?;
    match &caller {
        Some(credential) => {
            let user = auth::current_user(&state.pool, credential).await?;
            if !user.is_some_and(|u| u.role == Role::Admin) {
                return Err(ApiError::Unauthorized);
            }
        }
        None if auth::has_users(&state.pool).await? => return Err(ApiError::Conflict("already set up".into())),
        None => {}
    }
    let (plugins, entries) = match &state.plugins {
        Some((p, e)) => (Some(p), Some(e)),
        None => (None, None),
    };
    let old = match entries {
        Some(e) => e.list().await?,
        None => Vec::new(),
    };
    if state.installer.as_deref().is_some_and(crate::api::installs::busy) {
        return Err(ApiError::Conflict("busy".into()));
    }
    state.automations.suspend();
    let result = async {
        if let Some(plugins) = plugins
            && !plugins.stop_all().await
        {
            return Err(ApiError::Unavailable("an integration did not stop".into()));
        }
        let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
        match &caller {
            Some(_) => snapshot(&state).await?,
            None => {
                let (users,): (bool,) = sqlx::query_as("SELECT EXISTS (SELECT 1 FROM users)")
                    .fetch_one(&mut *tx)
                    .await?;
                if users {
                    return Err(ApiError::Conflict("already set up".into()));
                }
            }
        }
        opened.payload.write(&mut tx, entries).await?;
        if let Some(address) = &state.address
            && !opened.payload.keep_address
        {
            address.import(&mut tx, opened.payload.address.as_ref()).await?;
        }
        tx.commit().await?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        if let Some(plugins) = plugins {
            for entry in old {
                plugins.entry_added(entry).await;
            }
        }
        state.automations.resume().await;
        state.logs.write(Log::new(CORE, LogLevel::Warning, "Restore failed"));
        return Err(e);
    }
    state.epoch.send_modify(|e| *e += 1);
    state.assistant.restored(opened.payload.assistant.clone()).await;
    if let Err(e) = state.hub.send(Update::ReplaceLabels(opened.payload.labels())).await {
        tracing::error!(error = %e, "restored labels not applied");
    }
    if let Some(plugins) = plugins
        && let Some(disabled) = opened.payload.disabled()
    {
        plugins.replace_disabled(disabled).await;
    }
    state.hub.sync().await;
    if let Some(cameras) = &state.cameras {
        cameras.touch();
    }
    state.automations.replace(opened.automations).await;
    if let Some(plugins) = plugins {
        for entry in opened.payload.entry_list() {
            plugins.entry_added(entry).await;
        }
    }
    if let Some(address) = &state.address {
        address.reload().await;
    }
    state.flows.lock().unwrap_or_else(|e| e.into_inner()).clear();
    crate::api::installs::spawn_reconcile(state.clone());
    state.setup_code.clear();
    state.layout.changed();
    let issues = opened.report.issues.len() + opened.report.more;
    state.logs.write(if issues == 0 {
        Log::new(CORE, LogLevel::Info, "Settings restored")
    } else {
        Log::new(
            CORE,
            LogLevel::Warning,
            format!("Settings restored with {issues} issues"),
        )
    });
    Ok(())
}

async fn snapshot(state: &AppState) -> anyhow::Result<()> {
    let Some(data) = &state.data else {
        return Ok(());
    };
    let dir = data.join("snapshots");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    crate::db::backup(&state.pool, &dir.join(format!("pre-restore-{}.db", now_ms()))).await
}

#[derive(Serialize, ToSchema)]
pub struct FirstRunStatus {
    pub fresh: bool,
}

#[utoipa::path(get, path = "/first-run", tag = "backup", security(()), responses((status = 200, body = FirstRunStatus)))]
async fn first_run(State(state): State<AppState>) -> ApiResult<Json<FirstRunStatus>> {
    Ok(Json(FirstRunStatus {
        fresh: !auth::has_users(&state.pool).await?,
    }))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAdmin {
    pub name: String,
    pub password: String,
}

#[utoipa::path(post, path = "/first-run/admin", tag = "backup", request_body = NewAdmin, security(()),
    params(("x-casona-setup-code" = String, Header)),
    responses((status = 201, body = User), (status = 400), (status = 403), (status = 409), (status = 429)))]
async fn first_admin(
    _: FirstRun,
    State(state): State<AppState>,
    Json(body): Json<NewAdmin>,
) -> ApiResult<(StatusCode, Json<User>)> {
    let user = auth::create_first_admin(&state.pool, &body.name, body.password)
        .await?
        .ok_or_else(|| ApiError::Conflict("already set up".into()))?;
    state.setup_code.clear();
    Ok((StatusCode::CREATED, Json(user)))
}

#[cfg(test)]
mod tests {
    use super::short_revision;

    #[test]
    fn only_shorten_complete_commit_ids() {
        let sha = "abcdef0123456789abcdef0123456789abcdef01";
        assert_eq!(short_revision(sha), Some("abcdef0"));
        assert_eq!(short_revision(&"a".repeat(64)), Some("aaaaaaa"));
        for invalid in ["", "unknown", "abcdef0", &"0".repeat(40), &"z".repeat(40)] {
            assert_eq!(short_revision(invalid), None);
        }
    }
}
