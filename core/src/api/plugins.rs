use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::{AppState, Flow};
use crate::auth::Admin;
use crate::contract::Reply;
use crate::entries::{Entries, Entry};
use crate::error::{ApiError, ApiResult};
use crate::plugins::{PluginInfo, Plugins, compile};

const FLOW_TTL: Duration = Duration::from_secs(600);
const MAX_FLOWS: usize = 64;
const MAX_FLOW: usize = 64 * 1024;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_plugins))
        .routes(routes!(start_setup))
        .routes(routes!(continue_setup))
        .routes(routes!(list_entries))
        .routes(routes!(delete_entry))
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
    Done {
        entry: Entry,
    },
}

async fn step(
    state: &AppState,
    admin: &Admin,
    plugin: String,
    data: Value,
    context: Value,
    first: bool,
    found: Option<i64>,
) -> ApiResult<Json<SetupStep>> {
    let (plugins, entries) = enabled(state)?;
    match plugins.setup(plugin.clone(), data, context, first).await? {
        Reply::Form { schema, context } => {
            if schema.to_string().len() + context.to_string().len() > MAX_FLOW {
                return Err(ApiError::Unprocessable("setup form too large".into()));
            }
            let validator = compile(&schema).map_err(|_| ApiError::Unprocessable("invalid setup form".into()))?;
            let flow = uuid::Uuid::now_v7().simple().to_string();
            let mut flows = state.flows.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            flows.retain(|_, f| f.expires > now);
            if flows.len() >= MAX_FLOWS {
                return Err(ApiError::Unavailable("too many setup flows".into()));
            }
            flows.insert(
                flow.clone(),
                Flow {
                    plugin,
                    user: admin.0.user.id,
                    context,
                    schema: Arc::new(validator),
                    found,
                    expires: now + FLOW_TTL,
                },
            );
            Ok(Json(SetupStep::Form { flow, schema }))
        }
        Reply::Done { title, data } => {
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
        Reply::Error { message } => Err(ApiError::Unprocessable(message)),
        Reply::Ok => Err(ApiError::Unprocessable("unexpected reply".into())),
    }
}

#[utoipa::path(post, path = "/plugins/{id}/setup", tag = "plugins", request_body = StartSetup,
    responses((status = 200, body = SetupStep, description = "`found` fills the form from a found item"),
        (status = 400), (status = 404), (status = 422), (status = 503), (status = 504)))]
async fn start_setup(
    admin: Admin,
    State(state): State<AppState>,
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
    step(&state, &admin, id, data, Value::Null, true, input.found).await
}

#[utoipa::path(post, path = "/setup/{flow}", tag = "plugins", request_body = SetupInput,
    responses((status = 200, body = SetupStep), (status = 400), (status = 404), (status = 422), (status = 503), (status = 504)))]
async fn continue_setup(
    admin: Admin,
    State(state): State<AppState>,
    Path(flow): Path<String>,
    Json(input): Json<SetupInput>,
) -> ApiResult<Json<SetupStep>> {
    let (plugin, context, schema, found) = {
        let flows = state.flows.lock().unwrap_or_else(|e| e.into_inner());
        match flows.get(&flow) {
            Some(f) if f.user == admin.0.user.id && f.expires > Instant::now() => {
                (f.plugin.clone(), f.context.clone(), f.schema.clone(), f.found)
            }
            _ => return Err(ApiError::NotFound),
        }
    };
    if !schema.is_valid(&input.data) {
        return Err(ApiError::BadRequest("data does not match the setup form".into()));
    }
    let result = step(&state, &admin, plugin, input.data, context, false, found).await?;
    state.flows.lock().unwrap_or_else(|e| e.into_inner()).remove(&flow);
    Ok(result)
}

#[utoipa::path(get, path = "/entries", tag = "plugins", responses((status = 200, body = Vec<Entry>)))]
async fn list_entries(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<Entry>>> {
    Ok(Json(enabled(&state)?.1.list().await?))
}

#[utoipa::path(delete, path = "/entries/{id}", tag = "plugins", responses((status = 204), (status = 404)))]
async fn delete_entry(_: Admin, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let (plugins, entries) = enabled(&state)?;
    if !entries.delete(&id).await? {
        return Err(ApiError::NotFound);
    }
    plugins.entry_removed(id).await;
    Ok(StatusCode::NO_CONTENT)
}
