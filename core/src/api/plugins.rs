use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::response::Redirect as Found303;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::{AppState, Flow, Redirect};
use crate::auth::{Admin, random_secret, request_host};
use crate::contract::LogLevel;
use crate::contract::{Reason, Reply};
use crate::entries::{Entries, Entry};
use crate::error::{ApiError, ApiResult};
use crate::logs::{Log, WITHHELD, clean};
use crate::plugins::{
    EntryStatus, PluginInfo, Plugins, RequestError, SetupInput as PluginSetup, UpdateError, compile, https_url,
};

const FLOW_TTL: Duration = Duration::from_secs(600);
const MAX_FLOWS: usize = 64;
const MAX_FLOW: usize = 64 * 1024;
const MAX_CODE: usize = 2048;
const CALLBACK: &str = "/api/v1/setup/callback";

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_plugins))
        .routes(routes!(plugin_logo))
        .routes(routes!(patch_plugin))
        .routes(routes!(start_setup))
        .routes(routes!(continue_setup))
        .routes(routes!(setup_callback))
        .routes(routes!(list_entries))
        .routes(routes!(delete_entry))
        .routes(routes!(update_setup))
}

fn enabled(state: &AppState) -> ApiResult<&(Plugins, Entries)> {
    state
        .plugins
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("plugins are not configured".into()))
}

#[utoipa::path(get, path = "/plugins", tag = "plugins", responses((status = 200, body = Vec<PluginInfo>)))]
async fn list_plugins(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<PluginInfo>>> {
    Ok(Json(enabled(&state)?.0.list().await))
}

#[utoipa::path(get, path = "/plugins/{id}/logo", tag = "plugins",
    responses((status = 200, content_type = "image/png", body = Vec<u8>), (status = 404)))]
async fn plugin_logo(_: Admin, Path(id): Path<String>, State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let logo = enabled(&state)?.0.logo(&id).await.ok_or(ApiError::NotFound)?;
    Ok(([(CONTENT_TYPE, HeaderValue::from_static("image/png"))], logo.to_vec()))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginPatch {
    pub enabled: bool,
}

#[utoipa::path(patch, path = "/plugins/{id}", tag = "plugins", request_body = PluginPatch,
    responses((status = 200, body = PluginInfo, description = "`enabled: false` stops every connection and keeps it off"),
        (status = 403), (status = 404), (status = 409, description = "64 integrations are off already"), (status = 503)))]
async fn patch_plugin(
    admin: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(patch): Json<PluginPatch>,
) -> ApiResult<Json<PluginInfo>> {
    let (plugins, _) = enabled(&state)?;
    let off = plugins.list().await.iter().filter(|p| !p.enabled && p.id != id).count();
    if !patch.enabled && off >= crate::backup::MAX_DISABLED_PLUGINS {
        return Err(ApiError::Conflict("too many integrations are off".into()));
    }
    let changed = plugins
        .set_enabled(id.clone(), patch.enabled)
        .await
        .ok_or(ApiError::NotFound)??;
    if changed {
        state.hub.sync().await;
        if let Some(cameras) = &state.cameras {
            cameras.touch();
        }
        if !patch.enabled {
            state
                .flows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|_, f| f.plugin != id);
            if let Some(cameras) = &state.cameras {
                cameras.kick();
            }
        }
        if let Some(found) = &state.found {
            found.touch();
        }
        let action = if patch.enabled { "Turned on" } else { "Turned off" };
        state.logs.write(Log::new(
            &id,
            LogLevel::Info,
            format!("{action} · {}", admin.0.user.name),
        ));
    }
    plugins
        .list()
        .await
        .into_iter()
        .find(|p| p.id == id)
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[derive(Deserialize, ToSchema)]
pub struct SetupInput {
    #[schema(value_type = Object)]
    pub data: Value,
}

#[derive(Deserialize, ToSchema)]
pub struct StartSetup {
    #[schema(value_type = Object)]
    pub data: Value,
    pub found: Option<i64>,
    pub address: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SetupStep {
    Form {
        flow: String,
        #[schema(value_type = Object)]
        schema: Value,
    },
    Redirect {
        url: String,
    },
    Done {
        entry: Entry,
    },
}

fn callback_url(headers: &HeaderMap, uri: &Uri) -> ApiResult<String> {
    let host = request_host(headers, uri).ok_or_else(|| ApiError::BadRequest("missing host".into()))?;
    let url = format!("https://{host}{CALLBACK}");
    match url::Url::parse(&url) {
        Ok(u) if u.as_str() == url => Ok(url),
        _ => Err(ApiError::BadRequest("invalid host".into())),
    }
}

fn with_state(url: &str, state: &str) -> Option<String> {
    if url.len() > MAX_FLOW || !https_url(url) {
        return None;
    }
    let mut url = url::Url::parse(url).ok()?;
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| k != "state")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(pairs)
        .append_pair("state", state);
    Some(url.into())
}

fn store(state: &AppState, flow: Flow) -> ApiResult<String> {
    let id = uuid::Uuid::now_v7().simple().to_string();
    let mut flows = state.flows.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    flows.retain(|_, f| f.expires > now);
    if flows.len() >= MAX_FLOWS {
        return Err(ApiError::Unavailable("too many setup flows".into()));
    }
    flows.insert(id.clone(), flow);
    Ok(id)
}

struct Step {
    plugin: String,
    data: Value,
    context: Value,
    first: bool,
    found: Option<i64>,
    host: Option<Value>,
    callback: String,
    flow: Option<String>,
    entry: Option<String>,
}

fn correlated(log: Log, flow: Option<&str>) -> Log {
    match flow {
        Some(flow) => log.correlation(flow),
        None => log,
    }
}

async fn step(state: &AppState, admin: &Admin, s: Step) -> ApiResult<Json<SetupStep>> {
    let (plugins, entries) = enabled(state)?;
    let Step {
        plugin,
        data,
        context,
        first,
        found,
        host,
        callback,
        flow: flow_id,
        entry: target,
    } = s;
    let request = PluginSetup {
        plugin: plugin.clone(),
        data,
        context,
        first,
        callback,
    };
    let flow = |context: Value, schema: jsonschema::Validator, redirect: Option<Redirect>| Flow {
        plugin: plugin.clone(),
        user: admin.0.user.id,
        credential: admin.0.credential_digest(),
        redirect,
        context,
        schema: Arc::new(schema),
        found,
        host: host.clone(),
        entry: target.clone(),
        expires: Instant::now() + FLOW_TTL,
    };
    let reply = match plugins.setup(request).await {
        Ok(reply) => reply,
        Err(RequestError::Timeout) => {
            let log = Log::new(&plugin, LogLevel::Error, "Setup failed: no answer").reason(Some(Reason::Timeout));
            state.logs.write(correlated(log, flow_id.as_deref()));
            return Err(ApiError::Timeout);
        }
        Err(e) => return Err(e.into()),
    };
    match reply {
        Reply::Form { schema, context } => {
            if schema.to_string().len() + context.to_string().len() > MAX_FLOW {
                return Err(ApiError::Unprocessable("setup form too large".into()));
            }
            let validator = compile(&schema).map_err(|_| ApiError::Unprocessable("invalid setup form".into()))?;
            let flow = store(state, flow(context, validator, None))?;
            Ok(Json(SetupStep::Form { flow, schema }))
        }
        Reply::Redirect { url, context } => {
            if context.to_string().len() > MAX_FLOW {
                return Err(ApiError::Unprocessable("setup context too large".into()));
            }
            let secret = random_secret();
            let url = with_state(&url, &secret).ok_or_else(|| ApiError::Unprocessable("invalid sign-in URL".into()))?;
            let empty =
                compile(&serde_json::json!({"type": "object", "maxProperties": 0})).map_err(ApiError::Unprocessable)?;
            store(state, flow(context, empty, Some(Redirect::Waiting(secret))))?;
            Ok(Json(SetupStep::Redirect { url }))
        }
        Reply::Done { title, data } => {
            if let Some(id) = target {
                if data.get("host") != host.as_ref() {
                    return Err(ApiError::Unprocessable("the plugin changed the device address".into()));
                }
                return updated(state, admin, &plugin, id, data).await;
            }
            if host.as_ref().is_some_and(|h| data.get("host") != Some(h)) {
                return Err(ApiError::Unprocessable("the plugin changed the device address".into()));
            }
            let claimed = match (found, state.found.as_ref()) {
                (Some(id), Some(f)) if f.added(id).await? => Some((id, f)),
                (Some(_), _) => return Err(ApiError::Conflict("already added".into())),
                _ => None,
            };
            let entry = match entries.create(&plugin, &title, &data).await {
                Ok(entry) => entry,
                Err(e) => {
                    if let Some((id, f)) = claimed {
                        let _ = f.reopen(id).await;
                    }
                    return Err(e.into());
                }
            };
            plugins.entry_added(entry.clone()).await;
            Ok(Json(SetupStep::Done { entry }))
        }
        Reply::Error {
            message,
            reason,
            code,
            details,
        } => {
            let message = clean(&message).unwrap_or_else(|| WITHHELD.to_owned());
            let log = Log::new(&plugin, LogLevel::Error, message.clone())
                .by_plugin()
                .reason(reason)
                .code(code.as_deref())
                .details(details);
            state.logs.write(correlated(log, flow_id.as_deref()));
            Err(ApiError::Unprocessable(message))
        }
        Reply::Ok => Err(ApiError::Unprocessable("unexpected reply".into())),
    }
}

async fn updated(state: &AppState, admin: &Admin, plugin: &str, id: String, data: Value) -> ApiResult<Json<SetupStep>> {
    let (plugins, entries) = enabled(state)?;
    plugins
        .update(plugin.to_owned(), id.clone(), data)
        .await
        .map_err(|e| match e {
            UpdateError::NotFound => ApiError::NotFound,
            UpdateError::Off => ApiError::Conflict("the integration is off".into()),
            UpdateError::Busy => ApiError::Conflict("the connection is being updated".into()),
            UpdateError::NotReady | UpdateError::Failed => {
                ApiError::Unavailable("the connection could not be updated; try again".into())
            }
        })?;
    state.logs.write(
        Log::new(
            plugin,
            LogLevel::Info,
            format!("Connection updated · {}", admin.0.user.name),
        )
        .entry(Some(&id)),
    );
    let entry = entries
        .list()
        .await?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or(ApiError::NotFound)?;
    Ok(Json(SetupStep::Done { entry }))
}

#[utoipa::path(post, path = "/plugins/{id}/setup", tag = "plugins", request_body = StartSetup,
    responses((status = 200, body = SetupStep, description = "`found` fills the form from a found item"),
        (status = 400), (status = 404), (status = 422), (status = 503), (status = 504)))]
async fn start_setup(
    admin: Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    Json(input): Json<StartSetup>,
) -> ApiResult<Json<SetupStep>> {
    let mut data = input.data;
    if let Some(found) = input.found {
        let item = crate::api::found::enabled(&state)?
            .get(found, &id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if input.address.as_deref() != Some(item.address.as_str()) {
            return Err(ApiError::Conflict("the device's address changed".into()));
        }
        let fields = data
            .as_object_mut()
            .ok_or_else(|| ApiError::BadRequest("data must be an object".into()))?;
        for (key, value) in item.prefill {
            fields.insert(key, Value::String(value));
        }
    }
    let callback = callback_url(&headers, &uri)?;
    let host = data.get("host").cloned();
    let s = Step {
        plugin: id,
        data,
        context: Value::Null,
        first: true,
        found: input.found,
        host,
        callback,
        flow: None,
        entry: None,
    };
    step(&state, &admin, s).await
}

#[utoipa::path(post, path = "/entries/{id}/setup", tag = "plugins", request_body = SetupInput,
    responses((status = 200, body = SetupStep, description = "Sets the connection up again in place; the stored host is kept"),
        (status = 400), (status = 404), (status = 409), (status = 422), (status = 503), (status = 504)))]
async fn update_setup(
    admin: Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
    Json(input): Json<SetupInput>,
) -> ApiResult<Json<SetupStep>> {
    let (plugins, entries) = enabled(&state)?;
    let entry = entries
        .list()
        .await?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or(ApiError::NotFound)?;
    if plugins.list().await.iter().any(|p| p.id == entry.plugin && !p.enabled) {
        return Err(ApiError::Conflict("the integration is off".into()));
    }
    let mut data = input.data;
    let fields = data
        .as_object_mut()
        .ok_or_else(|| ApiError::BadRequest("data must be an object".into()))?;
    if fields.contains_key("host") {
        return Err(ApiError::BadRequest("the address can't change".into()));
    }
    let host = entries.data(&id).await?.get("host").cloned();
    if let Some(h) = &host {
        fields.insert("host".into(), h.clone());
    }
    let callback = callback_url(&headers, &uri)?;
    let s = Step {
        plugin: entry.plugin,
        data,
        context: Value::Null,
        first: true,
        found: None,
        host,
        callback,
        flow: None,
        entry: Some(id),
    };
    step(&state, &admin, s).await
}

#[utoipa::path(post, path = "/setup/{flow}", tag = "plugins", request_body = SetupInput,
    responses((status = 200, body = SetupStep), (status = 400), (status = 404), (status = 422), (status = 503), (status = 504)))]
async fn continue_setup(
    admin: Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(flow): Path<String>,
    Json(input): Json<SetupInput>,
) -> ApiResult<Json<SetupStep>> {
    let callback = callback_url(&headers, &uri)?;
    let (plugin, context, found, host, target, data) = {
        let mut flows = state.flows.lock().unwrap_or_else(|e| e.into_inner());
        let f = match flows.get(&flow) {
            Some(f)
                if f.user == admin.0.user.id
                    && f.credential == admin.0.credential_digest()
                    && f.expires > Instant::now() =>
            {
                f
            }
            _ => return Err(ApiError::NotFound),
        };
        if !f.schema.is_valid(&input.data) {
            return Err(ApiError::BadRequest("data does not match the setup form".into()));
        }
        match &f.redirect {
            Some(Redirect::Waiting(_)) => return Err(ApiError::Conflict("sign-in not finished".into())),
            Some(Redirect::Returned(_)) => {
                let Some(Flow {
                    plugin,
                    context,
                    found,
                    host,
                    entry,
                    redirect: Some(Redirect::Returned(code)),
                    ..
                }) = flows.remove(&flow)
                else {
                    return Err(ApiError::NotFound);
                };
                (plugin, context, found, host, entry, serde_json::json!({ "code": code }))
            }
            None => (
                f.plugin.clone(),
                f.context.clone(),
                f.found,
                f.host.clone(),
                f.entry.clone(),
                input.data,
            ),
        }
    };
    let s = Step {
        plugin,
        data,
        context,
        first: false,
        found,
        host,
        callback,
        flow: Some(flow.clone()),
        entry: target,
    };
    let result = step(&state, &admin, s).await?;
    state.flows.lock().unwrap_or_else(|e| e.into_inner()).remove(&flow);
    Ok(result)
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct Callback {
    state: Option<String>,
    code: Option<String>,
}

#[utoipa::path(get, path = "/setup/callback", tag = "plugins", params(Callback), security(()),
    responses((status = 303, description = "Back to the setup wizard"), (status = 400)))]
async fn setup_callback(State(state): State<AppState>, Query(q): Query<Callback>) -> ApiResult<Found303> {
    let secret = q
        .state
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::BadRequest("invalid sign-in".into()))?;
    let mut flows = state.flows.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let id = flows
        .iter()
        .find(|(_, f)| f.expires > now && matches!(&f.redirect, Some(Redirect::Waiting(s)) if *s == secret))
        .map(|(id, _)| id.clone())
        .ok_or(ApiError::BadRequest("invalid sign-in".into()))?;
    match q.code.filter(|c| !c.is_empty() && c.len() <= MAX_CODE) {
        Some(code) => {
            let f = flows.get_mut(&id).ok_or(ApiError::NotFound)?;
            f.redirect = Some(Redirect::Returned(code));
            Ok(Found303::to(&format!(
                "/integrations/{}/setup?flow={id}{}",
                f.plugin,
                entry_query(f, "&")
            )))
        }
        None => {
            let f = flows.remove(&id).ok_or(ApiError::NotFound)?;
            Ok(Found303::to(&format!(
                "/integrations/{}/setup{}",
                f.plugin,
                entry_query(&f, "?")
            )))
        }
    }
}

fn entry_query(flow: &Flow, sep: &str) -> String {
    flow.entry
        .as_ref()
        .map(|e| format!("{sep}entry={e}"))
        .unwrap_or_default()
}

#[derive(Serialize, ToSchema)]
pub struct EntryInfo {
    pub id: String,
    pub plugin: String,
    pub title: String,
    pub created_at: i64,
    pub status: EntryStatus,
}

#[utoipa::path(get, path = "/entries", tag = "plugins", responses((status = 200, body = Vec<EntryInfo>)))]
async fn list_entries(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<EntryInfo>>> {
    let (plugins, entries) = enabled(&state)?;
    let statuses = plugins.statuses().await;
    let list = entries
        .list()
        .await?
        .into_iter()
        .map(|e| EntryInfo {
            status: statuses.get(&e.id).copied().unwrap_or(EntryStatus::Down),
            id: e.id,
            plugin: e.plugin,
            title: e.title,
            created_at: e.created_at,
        })
        .collect();
    Ok(Json(list))
}

#[utoipa::path(delete, path = "/entries/{id}", tag = "plugins", responses((status = 204), (status = 404)))]
async fn delete_entry(_: Admin, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let (plugins, entries) = enabled(&state)?;
    if !entries.delete(&id).await? {
        return Err(ApiError::NotFound);
    }
    state.notifications.forget_entry(&id);
    plugins.entry_removed(id).await;
    Ok(StatusCode::NO_CONTENT)
}
