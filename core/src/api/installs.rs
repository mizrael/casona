use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::{Admin, random_secret};
use crate::automations::model::{Condition, Step, Trigger};
use crate::contract::LogLevel;
use crate::error::{ApiError, ApiResult};
use crate::installer::{self, CallError, Checked, Installer, InstallerState, Scan, Stage};
use crate::logs::{CORE, Log};
use crate::model::now_ms;

const FLOW_TTL: Duration = Duration::from_secs(600);
const KEEP: Duration = Duration::from_secs(24 * 3600);
const MAX_FLOWS: usize = 8;
const MAX_KEPT: usize = 32;
const UPDATE_EVERY_MS: i64 = 24 * 3600 * 1000;
const ONLINE_WAIT: Duration = Duration::from_secs(60);

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(installer_state))
        .routes(routes!(list_flows, start_install))
        .routes(routes!(get_flow, confirm, cancel))
        .routes(routes!(accept))
        .routes(routes!(check_update))
        .routes(routes!(usage))
        .routes(routes!(uninstall))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FlowKind {
    Install,
    Update,
    Uninstall,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FlowStatus {
    Confirm,
    Preparing { stage: Stage, percent: Option<u8> },
    Findings { scan: Scan },
    Installing,
    Removing,
    Done,
    Failed { code: String },
    Expired,
}

impl FlowStatus {
    fn preparing() -> Self {
        FlowStatus::Preparing {
            stage: Stage::Download,
            percent: None,
        }
    }

    fn running(&self) -> bool {
        matches!(
            self,
            FlowStatus::Preparing { .. } | FlowStatus::Installing | FlowStatus::Removing
        )
    }

    fn finished(&self) -> bool {
        matches!(self, FlowStatus::Done | FlowStatus::Failed { .. } | FlowStatus::Expired)
    }
}

pub struct Flow {
    user: i64,
    expires: Instant,
    view: FlowView,
    file: Vec<u8>,
    receipt: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FlowView {
    pub flow: String,
    pub id: String,
    pub kind: FlowKind,
    pub source: Option<String>,
    pub author: Option<String>,
    pub publisher: Option<String>,
    pub image: Option<String>,
    pub digest: Option<String>,
    pub current_digest: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub compose: Option<serde_json::Value>,
    #[serde(flatten)]
    pub status: FlowStatus,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InstallRequest {
    pub url: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfirmRequest {
    #[serde(default)]
    pub trust_site: bool,
    #[serde(default)]
    pub trust_author: bool,
}

#[derive(Serialize, ToSchema)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct Usage {
    pub entries: usize,
    pub devices: usize,
    pub dashboards: Vec<Named>,
    pub automations: Vec<Named>,
}

fn enabled(state: &AppState) -> ApiResult<&Arc<Installer>> {
    state
        .installer
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("installer is not configured".into()))
}

fn refused(error: CallError) -> ApiError {
    match error {
        CallError::Unavailable => ApiError::Unavailable("installer_unavailable".into()),
        CallError::Timeout => ApiError::Timeout,
        CallError::Code(code) if code == "busy" => ApiError::Conflict(code),
        CallError::Code(code) => ApiError::Unprocessable(code),
    }
}

fn code(error: CallError) -> String {
    match error {
        CallError::Code(code) => code,
        CallError::Unavailable => "installer_unavailable".into(),
        CallError::Timeout => "timeout".into(),
    }
}

fn store(installer: &Installer, admin: &Admin, view: FlowView, file: Vec<u8>) -> ApiResult<FlowView> {
    let mut flows = installer.flows.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    sweep(&mut flows, now);
    if flows.values().filter(|f| !f.view.status.finished()).count() >= MAX_FLOWS || flows.len() >= MAX_KEPT {
        return Err(ApiError::Unavailable("too many install flows".into()));
    }
    flows.insert(
        view.flow.clone(),
        Flow {
            user: admin.0.user.id,
            expires: now + FLOW_TTL,
            view: view.clone(),
            file,
            receipt: None,
        },
    );
    Ok(view)
}

fn with_flow<T>(
    installer: &Installer,
    admin: &Admin,
    flow: &str,
    f: impl FnOnce(&mut Flow) -> ApiResult<T>,
) -> ApiResult<T> {
    let mut flows = installer.flows.lock().unwrap_or_else(|e| e.into_inner());
    sweep(&mut flows, Instant::now());
    match flows.get_mut(flow) {
        Some(found) if found.user == admin.0.user.id => f(found),
        _ => Err(ApiError::NotFound),
    }
}

fn sweep(flows: &mut std::collections::HashMap<String, Flow>, now: Instant) {
    flows.retain(|_, f| f.expires > now || !f.view.status.finished());
    for f in flows.values_mut().filter(|f| f.expires <= now) {
        f.view.status = match f.view.status {
            FlowStatus::Confirm | FlowStatus::Findings { .. } => FlowStatus::Expired,
            _ => FlowStatus::Failed { code: "timeout".into() },
        };
        f.receipt = None;
        f.file = Vec::new();
        f.expires = now + KEEP;
    }
}

fn with_progress(installer: &Installer, mut view: FlowView) -> FlowView {
    if let FlowStatus::Preparing { stage, percent } = &mut view.status
        && let Some(progress) = installer.progress(&view.id)
    {
        *stage = progress.stage;
        *percent = progress.percent;
    }
    view
}

fn busy_with(installer: &Installer, id: &str) -> bool {
    let flows = installer.flows.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    flows.values().any(|f| {
        f.expires > now
            && f.view.id == id
            && (f.view.status.running() || matches!(f.view.status, FlowStatus::Findings { .. }))
    })
}

fn reuse(installer: &Installer, admin: &Admin, id: &str, digest: &str) -> Option<FlowView> {
    let mut flows = installer.flows.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let flow = flows.values_mut().find(|f| {
        f.expires > now
            && f.user == admin.0.user.id
            && f.view.kind == FlowKind::Update
            && f.view.id == id
            && f.view.digest.as_deref() == Some(digest)
            && f.view.status == FlowStatus::Confirm
    })?;
    flow.expires = now + FLOW_TTL;
    Some(flow.view.clone())
}

fn set_status(installer: &Installer, flow: &str, status: FlowStatus, receipt: Option<String>) {
    let mut flows = installer.flows.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = flows.get_mut(flow) {
        f.expires = Instant::now() + if status.finished() { KEEP } else { FLOW_TTL };
        if status.finished() {
            f.file = Vec::new();
        }
        f.view.status = status;
        f.receipt = receipt;
    }
}

struct Record {
    url: String,
    repository: String,
}

async fn record(state: &AppState, id: &str) -> ApiResult<Option<Record>> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT url, repository FROM installed_plugins WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    Ok(row.map(|(url, repository)| Record { url, repository }))
}

async fn has_connections(state: &AppState, id: &str) -> ApiResult<bool> {
    let Some((plugins, entries)) = state.plugins.as_ref() else {
        return Ok(false);
    };
    let used = entries.list().await?.iter().any(|e| e.plugin == id);
    Ok(used || plugins.online().await.iter().any(|p| p == id))
}

fn view(checked: &Checked, kind: FlowKind, source: &url::Url) -> FlowView {
    let author = installer::author(source);
    let publisher = installer::publisher(&checked.image);
    FlowView {
        flow: random_secret(),
        id: checked.id.clone(),
        kind,
        source: Some(source.to_string()),
        publisher: Some(publisher),
        author: Some(author),
        image: Some(checked.image.clone()),
        digest: Some(checked.digest.clone()),
        current_digest: checked.current_digest.clone(),
        compose: Some(checked.compose.clone()),
        status: FlowStatus::Confirm,
    }
}

#[utoipa::path(get, path = "/plugins/installer", tag = "plugins",
    responses((status = 200, body = InstallerState), (status = 503)))]
async fn installer_state(_: Admin, State(state): State<AppState>) -> ApiResult<Json<InstallerState>> {
    Ok(Json(enabled(&state)?.state().await.map_err(refused)?))
}

#[utoipa::path(post, path = "/plugins/install", tag = "plugins", request_body = InstallRequest,
    responses((status = 200, body = FlowView), (status = 409), (status = 422), (status = 503)))]
async fn start_install(
    admin: Admin,
    State(state): State<AppState>,
    Json(input): Json<InstallRequest>,
) -> ApiResult<Json<FlowView>> {
    let installer = enabled(&state)?;
    let fetched = installer::fetch(input.url.trim(), None)
        .await
        .map_err(|e| ApiError::Unprocessable(e.code().into()))?;
    let file = fetched.body.unwrap_or_default();
    let checked = installer.check(&file).await.map_err(refused)?;
    let kind = if checked.installed {
        match record(&state, &checked.id).await? {
            Some(r) if r.url == fetched.source.as_str() && r.repository == checked.image => FlowKind::Update,
            Some(_) => return Err(ApiError::Conflict("source_changed".into())),
            None => return Err(ApiError::Conflict("exists".into())),
        }
    } else {
        if has_connections(&state, &checked.id).await? {
            return Err(ApiError::Conflict("has_connections".into()));
        }
        FlowKind::Install
    };
    if kind == FlowKind::Update && checked.current_digest.as_deref() == Some(checked.digest.as_str()) {
        return Err(ApiError::Conflict("up_to_date".into()));
    }
    Ok(Json(store(
        installer,
        &admin,
        view(&checked, kind, &fetched.source),
        file,
    )?))
}

#[utoipa::path(get, path = "/plugins/install", tag = "plugins",
    responses((status = 200, body = Vec<FlowView>, description = "This admin's flows, newest first; finished ones stay a day")))]
async fn list_flows(admin: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<FlowView>>> {
    let installer = enabled(&state)?;
    let mut views: Vec<(Instant, FlowView)> = {
        let mut flows = installer.flows.lock().unwrap_or_else(|e| e.into_inner());
        sweep(&mut flows, Instant::now());
        flows
            .values()
            .filter(|f| f.user == admin.0.user.id)
            .map(|f| (f.expires, f.view.clone()))
            .collect()
    };
    views.sort_by_key(|(expires, _)| std::cmp::Reverse(*expires));
    Ok(Json(
        views.into_iter().map(|(_, v)| with_progress(installer, v)).collect(),
    ))
}

#[utoipa::path(get, path = "/plugins/install/{flow}", tag = "plugins",
    responses((status = 200, body = FlowView), (status = 404)))]
async fn get_flow(admin: Admin, State(state): State<AppState>, Path(flow): Path<String>) -> ApiResult<Json<FlowView>> {
    let installer = enabled(&state)?;
    let view = with_flow(installer, &admin, &flow, |f| Ok(f.view.clone()))?;
    Ok(Json(with_progress(installer, view)))
}

#[utoipa::path(post, path = "/plugins/install/{flow}", tag = "plugins", request_body = ConfirmRequest,
    responses((status = 202, body = FlowView), (status = 400), (status = 404), (status = 409)))]
async fn confirm(
    admin: Admin,
    State(state): State<AppState>,
    Path(flow): Path<String>,
    Json(input): Json<ConfirmRequest>,
) -> ApiResult<(StatusCode, Json<FlowView>)> {
    let installer = enabled(&state)?;
    let id = with_flow(installer, &admin, &flow, |f| Ok(f.view.id.clone()))?;
    if busy_with(installer, &id) {
        return Err(ApiError::Conflict("busy".into()));
    }
    let (view, file) = with_flow(installer, &admin, &flow, |f| {
        if f.view.status != FlowStatus::Confirm {
            return Err(ApiError::Conflict("flow already started".into()));
        }
        if f.view.kind == FlowKind::Install && !(input.trust_site && input.trust_author) {
            return Err(ApiError::BadRequest("trust_required".into()));
        }
        f.view.status = FlowStatus::preparing();
        f.expires = Instant::now() + FLOW_TTL + Duration::from_secs(660);
        Ok((f.view.clone(), f.file.clone()))
    })?;
    let user = admin.0.user.id;
    tokio::spawn(prepare(state.clone(), view.clone(), file, user));
    Ok((StatusCode::ACCEPTED, Json(view)))
}

#[utoipa::path(post, path = "/plugins/install/{flow}/accept", tag = "plugins",
    responses((status = 202, body = FlowView), (status = 404), (status = 409)))]
async fn accept(
    admin: Admin,
    State(state): State<AppState>,
    Path(flow): Path<String>,
) -> ApiResult<(StatusCode, Json<FlowView>)> {
    let installer = enabled(&state)?;
    let (view, file, receipt) = with_flow(installer, &admin, &flow, |f| {
        let receipt = match (&f.view.status, &f.receipt) {
            (FlowStatus::Findings { .. }, Some(receipt)) => receipt.clone(),
            _ => return Err(ApiError::Conflict("nothing to accept".into())),
        };
        f.view.status = FlowStatus::Installing;
        f.expires = Instant::now() + FLOW_TTL;
        Ok((f.view.clone(), f.file.clone(), receipt))
    })?;
    tokio::spawn(commit(state.clone(), view.clone(), file, receipt, admin.0.user.id));
    Ok((StatusCode::ACCEPTED, Json(view)))
}

#[utoipa::path(delete, path = "/plugins/install/{flow}", tag = "plugins",
    responses((status = 204), (status = 404), (status = 409)))]
async fn cancel(admin: Admin, State(state): State<AppState>, Path(flow): Path<String>) -> ApiResult<StatusCode> {
    let installer = enabled(&state)?;
    let receipt = with_flow(installer, &admin, &flow, |f| match f.view.status {
        FlowStatus::Confirm
        | FlowStatus::Findings { .. }
        | FlowStatus::Done
        | FlowStatus::Failed { .. }
        | FlowStatus::Expired => Ok(f.receipt.take()),
        _ => Err(ApiError::Conflict("flow is running".into())),
    })?;
    installer.flows.lock().unwrap_or_else(|e| e.into_inner()).remove(&flow);
    if let Some(receipt) = receipt {
        let installer = installer.clone();
        tokio::spawn(async move {
            let _ = installer.discard(&receipt).await;
        });
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn prepare(state: AppState, view: FlowView, file: Vec<u8>, user: i64) {
    let Some(installer) = state.installer.clone() else {
        return;
    };
    let update = view.kind == FlowKind::Update;
    let prepared = match installer.prepare(update, &view.id, &file).await {
        Ok(p) if p.id == view.id && Some(&p.digest) == view.digest.as_ref() => p,
        Ok(p) => {
            let _ = installer.discard(&p.receipt).await;
            set_status(
                &installer,
                &view.flow,
                FlowStatus::Failed {
                    code: "not_prepared".into(),
                },
                None,
            );
            return;
        }
        Err(e) => {
            set_status(&installer, &view.flow, FlowStatus::Failed { code: code(e) }, None);
            return;
        }
    };
    let scan = Scan::parse(&prepared.scan);
    if scan.clean() {
        set_status(&installer, &view.flow, FlowStatus::Installing, None);
        commit(state, view, file, prepared.receipt, user).await;
    } else {
        set_status(
            &installer,
            &view.flow,
            FlowStatus::Findings { scan },
            Some(prepared.receipt),
        );
    }
}

async fn commit(state: AppState, view: FlowView, file: Vec<u8>, receipt: String, user: i64) {
    let Some(installer) = state.installer.clone() else {
        return;
    };
    let update = view.kind == FlowKind::Update;
    let status = match installer.commit(update, &receipt, &file).await {
        Ok(_) => match saved(&state, &view, user).await {
            Ok(()) if update && !online_within(&state, &view.id, ONLINE_WAIT).await => {
                let _ = installer.rollback(&view.id).await;
                state.logs.write(Log::new(
                    CORE,
                    LogLevel::Error,
                    format!("Update of {} failed; previous version restored", view.id),
                ));
                FlowStatus::Failed {
                    code: "start_failed".into(),
                }
            }
            Ok(()) => {
                let verb = if update { "Updated" } else { "Installed" };
                state
                    .logs
                    .write(Log::new(CORE, LogLevel::Info, format!("{verb} {}", view.id)));
                FlowStatus::Done
            }
            Err(e) => {
                tracing::error!(error = %e, "saving install record failed");
                FlowStatus::Failed {
                    code: "internal".into(),
                }
            }
        },
        Err(e) => FlowStatus::Failed { code: code(e) },
    };
    set_status(&installer, &view.flow, status, None);
}

async fn saved(state: &AppState, view: &FlowView, user: i64) -> anyhow::Result<()> {
    if view.kind == FlowKind::Update {
        sqlx::query("UPDATE installed_plugins SET pending = NULL WHERE id = ?")
            .bind(&view.id)
            .execute(&state.pool)
            .await?;
        return Ok(());
    }
    sqlx::query(
        "INSERT OR REPLACE INTO installed_plugins (id, url, repository, author, publisher, trusted_by, trusted_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&view.id)
    .bind(&view.source)
    .bind(&view.image)
    .bind(&view.author)
    .bind(view.image.as_deref().map(installer::publisher))
    .bind(user)
    .bind(now_ms())
    .execute(&state.pool)
    .await?;
    Ok(())
}

async fn online_within(state: &AppState, id: &str, wait: Duration) -> bool {
    let Some((plugins, _)) = state.plugins.as_ref() else {
        return true;
    };
    let deadline = Instant::now() + wait;
    loop {
        if plugins.online().await.iter().any(|p| p == id) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

#[derive(sqlx::FromRow)]
struct UpdateRow {
    url: String,
    repository: String,
    etag: Option<String>,
    last_modified: Option<String>,
    checked_at: Option<i64>,
    pending: Option<Vec<u8>>,
}

#[utoipa::path(get, path = "/plugins/{id}/update", tag = "plugins",
    responses((status = 200, body = Option<FlowView>, description = "null when there is no update"), (status = 503)))]
async fn check_update(
    admin: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Option<FlowView>>> {
    let installer = enabled(&state)?;
    let Some(row) = sqlx::query_as::<_, UpdateRow>(
        "SELECT url, repository, etag, last_modified, checked_at, pending FROM installed_plugins WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?
    else {
        return Ok(Json(None));
    };
    let source = installer::check_url(&row.url).map_err(|_| ApiError::Unprocessable("invalid_url".into()))?;
    let mut pending = row.pending;
    if row.checked_at.is_none_or(|at| now_ms() - at >= UPDATE_EVERY_MS) {
        let fetched = installer::fetch(&row.url, Some((&row.etag, &row.last_modified))).await;
        sqlx::query("UPDATE installed_plugins SET checked_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(&id)
            .execute(&state.pool)
            .await?;
        if let Ok(fetched) = fetched
            && fetched.source == source
            && let Some(body) = fetched.body
        {
            pending = Some(body);
            sqlx::query("UPDATE installed_plugins SET etag = ?, last_modified = ?, pending = ? WHERE id = ?")
                .bind(&fetched.etag)
                .bind(&fetched.last_modified)
                .bind(&pending)
                .bind(&id)
                .execute(&state.pool)
                .await?;
        }
    }
    let Some(file) = pending else {
        return Ok(Json(None));
    };
    let Ok(checked) = installer.check(&file).await else {
        return Ok(Json(None));
    };
    if checked.id != id
        || checked.image != row.repository
        || !checked.installed
        || checked.current_digest.as_deref() == Some(checked.digest.as_str())
    {
        return Ok(Json(None));
    }
    if let Some(existing) = reuse(installer, &admin, &id, &checked.digest) {
        return Ok(Json(Some(existing)));
    }
    Ok(Json(Some(store(
        installer,
        &admin,
        view(&checked, FlowKind::Update, &source),
        file,
    )?)))
}

#[utoipa::path(get, path = "/plugins/{id}/usage", tag = "plugins",
    responses((status = 200, body = Usage)))]
async fn usage(_: Admin, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Usage>> {
    let entries = match state.plugins.as_ref() {
        Some((_, entries)) => entries.list().await?.into_iter().filter(|e| e.plugin == id).count(),
        None => 0,
    };
    let (devices, entities): (HashSet<String>, HashSet<String>) = state.hub.read(|s| {
        let devices: HashSet<String> = s
            .devices
            .values()
            .filter(|d| d.plugin == id)
            .map(|d| d.id.clone())
            .collect();
        let entities = s
            .entities
            .values()
            .filter(|e| devices.contains(&e.device))
            .map(|e| e.id.clone())
            .collect();
        (devices, entities)
    });
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT d.id, d.name, w.sources FROM widgets w JOIN dashboards d ON d.id = w.dashboard ORDER BY d.id",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut seen = BTreeSet::new();
    let mut dashboards = Vec::new();
    for (dashboard, name, sources) in rows {
        let Ok(sources) = serde_json::from_str::<crate::api::dashboards::Sources>(&sources) else {
            continue;
        };
        let used = sources.device.as_ref().is_some_and(|d| devices.contains(d))
            || sources.entities.iter().any(|e| entities.contains(e));
        if used && seen.insert(dashboard) {
            dashboards.push(Named {
                id: dashboard.to_string(),
                name,
            });
        }
    }
    let prefix = format!("{id}.");
    let automations = state
        .automations
        .list()
        .await
        .into_iter()
        .filter(|(name, body)| {
            body.compile(name)
                .is_ok_and(|a| automation_uses(&a, &entities, &prefix))
        })
        .map(|(name, _)| Named { id: name.clone(), name })
        .collect();
    Ok(Json(Usage {
        entries,
        devices: devices.len(),
        dashboards,
        automations,
    }))
}

fn automation_uses(
    automation: &crate::automations::model::Automation,
    entities: &HashSet<String>,
    prefix: &str,
) -> bool {
    fn condition(c: &Condition, entities: &HashSet<String>) -> bool {
        match c {
            Condition::State(test) => entities.contains(&test.entity),
            Condition::Time { .. } => false,
            Condition::All(all) | Condition::Any(all) => all.iter().any(|c| condition(c, entities)),
            Condition::Not(c) => condition(c, entities),
        }
    }
    let trigger = match &automation.trigger {
        Trigger::State(test) => entities.contains(&test.entity),
        Trigger::Event { kind, .. } => kind.starts_with(prefix),
        Trigger::Time(_) => false,
    };
    trigger
        || automation.condition.as_ref().is_some_and(|c| condition(c, entities))
        || automation
            .steps
            .iter()
            .any(|s| matches!(s, Step::Command { entity, .. } if entities.contains(entity)))
}

#[utoipa::path(delete, path = "/plugins/{id}", tag = "plugins",
    responses((status = 202, body = FlowView), (status = 404), (status = 503)))]
async fn uninstall(
    admin: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, Json<FlowView>)> {
    let installer = enabled(&state)?;
    let current = installer.state().await.map_err(refused)?;
    let digest = match current.installed.iter().find(|i| i.id == id) {
        Some(installed) => Some(installed.digest.clone()),
        None if record(&state, &id).await?.is_some() => None,
        None => return Err(ApiError::NotFound),
    };
    if busy_with(installer, &id) {
        return Err(ApiError::Conflict("busy".into()));
    }
    let view = FlowView {
        flow: random_secret(),
        id: id.clone(),
        kind: FlowKind::Uninstall,
        source: None,
        author: None,
        publisher: None,
        image: None,
        digest,
        current_digest: None,
        compose: None,
        status: FlowStatus::Removing,
    };
    let view = store(installer, &admin, view, Vec::new())?;
    tokio::spawn(remove(state.clone(), view.clone()));
    Ok((StatusCode::ACCEPTED, Json(view)))
}

async fn remove(state: AppState, view: FlowView) {
    let Some(installer) = state.installer.clone() else {
        return;
    };
    let id = view.id.clone();
    let status = match installer.remove(&id).await {
        Err(CallError::Code(c)) if c != "not_installed" => FlowStatus::Failed { code: c },
        Err(CallError::Code(_)) | Ok(()) => match forget(&state, &id).await {
            Ok(()) => FlowStatus::Done,
            Err(e) => {
                tracing::error!(error = %e, "removing integration data failed");
                FlowStatus::Failed {
                    code: "internal".into(),
                }
            }
        },
        Err(e) => FlowStatus::Failed { code: code(e) },
    };
    set_status(&installer, &view.flow, status, None);
}

async fn forget(state: &AppState, id: &str) -> anyhow::Result<()> {
    let devices = state
        .hub
        .read(|s| s.devices.values().filter(|d| d.plugin == id).count());
    let mut tx = state.pool.begin().await?;
    let removed: Vec<(String,)> = sqlx::query_as("DELETE FROM entries WHERE plugin = ? RETURNING id")
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    for table in [
        "DELETE FROM installed_plugins WHERE id = ?",
        "DELETE FROM disabled_plugins WHERE plugin = ?",
    ] {
        sqlx::query(table).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if let Some((plugins, _)) = state.plugins.as_ref() {
        for (entry,) in &removed {
            plugins.entry_removed(entry.clone()).await;
        }
        plugins.forget(id.to_owned()).await;
    }
    state.notifications.forget_plugin(id);
    state.logs.write(Log::new(
        CORE,
        LogLevel::Info,
        format!("Uninstalled {id}: {} connections, {devices} devices", removed.len()),
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(status: FlowStatus, expires: Instant) -> Flow {
        Flow {
            user: 1,
            expires,
            view: FlowView {
                flow: "f".into(),
                id: "demo".into(),
                kind: FlowKind::Install,
                source: None,
                author: None,
                publisher: None,
                image: None,
                digest: None,
                current_digest: None,
                compose: None,
                status,
            },
            file: b"file".to_vec(),
            receipt: Some("r".into()),
        }
    }

    #[test]
    fn expired_waiting_flows_stay_a_day_as_expired_and_finished_ones_then_go() {
        let now = Instant::now();
        let past = now - Duration::from_secs(1);
        let mut flows = std::collections::HashMap::from([
            ("confirm".to_owned(), flow(FlowStatus::Confirm, past)),
            ("stuck".to_owned(), flow(FlowStatus::Installing, past)),
            ("old".to_owned(), flow(FlowStatus::Done, past)),
            ("live".to_owned(), flow(FlowStatus::preparing(), now + FLOW_TTL)),
        ]);
        sweep(&mut flows, now);
        assert!(!flows.contains_key("old"));
        let expired = &flows["confirm"];
        assert_eq!(expired.view.status, FlowStatus::Expired);
        assert!(expired.receipt.is_none() && expired.file.is_empty() && expired.expires > now + FLOW_TTL);
        assert_eq!(
            flows["stuck"].view.status,
            FlowStatus::Failed { code: "timeout".into() }
        );
        assert!(flows["live"].view.status.running());
    }
}
