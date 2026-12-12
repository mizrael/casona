use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use sqlx::SqlitePool;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::{Admin, AuthUser};
use crate::contract::Reply;
use crate::error::{ApiError, ApiResult};
use crate::model::{Device, Entity, Label};
use crate::state::{Hub, Update};

const MAX_LABEL: usize = 64;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_devices))
        .routes(routes!(get_device, patch_device))
        .routes(routes!(list_entities))
        .routes(routes!(get_entity))
        .routes(routes!(send_command))
}

#[utoipa::path(get, path = "/devices", tag = "devices", responses((status = 200, body = Vec<Device>)))]
async fn list_devices(_: AuthUser, State(state): State<AppState>) -> Json<Vec<Device>> {
    Json(state.hub.read(|s| s.devices.values().cloned().collect()))
}

#[utoipa::path(get, path = "/devices/{id}", tag = "devices", responses((status = 200, body = Device), (status = 404)))]
async fn get_device(_: AuthUser, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Device>> {
    state
        .hub
        .read(|s| s.devices.get(&id).cloned())
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DevicePatch {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<i64>)]
    pub room: Option<Option<i64>>,
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::<i64>::deserialize(d).map(Some)
}

pub(crate) fn text(value: &str, what: &str, max: usize) -> ApiResult<Option<String>> {
    let value = value.trim();
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(format!(
            "{what}: at most {max} characters, no control characters"
        )));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

pub(crate) fn required(value: &str, what: &str, max: usize) -> ApiResult<String> {
    text(value, what, max)?.ok_or_else(|| ApiError::BadRequest(format!("{what} is empty")))
}

#[utoipa::path(patch, path = "/devices/{id}", tag = "devices", request_body = DevicePatch,
    responses((status = 200, body = Device, description = "A null room clears it"), (status = 400), (status = 403), (status = 404)))]
async fn patch_device(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(patch): Json<DevicePatch>,
) -> ApiResult<Json<Device>> {
    let _serial = state.layout.lock().await;
    let mut device = state
        .hub
        .read(|s| s.devices.get(&id).cloned())
        .ok_or(ApiError::NotFound)?;
    let stored: Option<(Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT name, room FROM device_labels WHERE id = ?")
            .bind(&id)
            .fetch_optional(&state.pool)
            .await?;
    let mut label = stored.map(|(name, room)| Label { name, room }).unwrap_or(Label {
        name: None,
        room: device.room,
    });
    if let Some(name) = &patch.name {
        label.name = Some(required(name, "name", MAX_LABEL)?);
    }
    if let Some(room) = patch.room {
        if let Some(room) = room {
            let known: Option<i64> = sqlx::query_scalar("SELECT id FROM rooms WHERE id = ?")
                .bind(room)
                .fetch_optional(&state.pool)
                .await?;
            if known.is_none() {
                return Err(ApiError::BadRequest("room: unknown".into()));
            }
        }
        label.room = room;
    }
    if let Some(name) = &label.name {
        device.name = name.clone();
    }
    device.room = label.room;
    sqlx::query(
        "INSERT INTO device_labels (id, name, room) VALUES (?, ?, ?) \
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, room = excluded.room",
    )
    .bind(&id)
    .bind(&label.name)
    .bind(label.room)
    .execute(&state.pool)
    .await?;
    state.hub.send(Update::Label { device: id, label }).await?;
    Ok(Json(device))
}

pub async fn load_labels(pool: &SqlitePool, hub: &Hub) -> anyhow::Result<()> {
    let rows: Vec<(String, Option<String>, Option<i64>)> = sqlx::query_as("SELECT id, name, room FROM device_labels")
        .fetch_all(pool)
        .await?;
    for (device, name, room) in rows {
        hub.send(Update::Label {
            device,
            label: Label { name, room },
        })
        .await?;
    }
    Ok(())
}

#[utoipa::path(get, path = "/entities", tag = "entities", responses((status = 200, body = Vec<Entity>)))]
async fn list_entities(_: AuthUser, State(state): State<AppState>) -> Json<Vec<Entity>> {
    Json(state.hub.read(|s| s.entities.values().cloned().collect()))
}

#[utoipa::path(get, path = "/entities/{id}", tag = "entities", responses((status = 200, body = Entity), (status = 404)))]
async fn get_entity(_: AuthUser, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Entity>> {
    state
        .hub
        .read(|s| s.entities.get(&id).cloned())
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[utoipa::path(post, path = "/entities/{id}/commands/{name}", tag = "entities",
    request_body(content = Object, description = "Command data"),
    responses((status = 200, description = "The plugin ran the command"), (status = 400), (status = 404),
        (status = 422, description = "The plugin rejected the command"),
        (status = 503, description = "The plugin is not ready"),
        (status = 504, description = "No reply in time; outcome unknown")))]
async fn send_command(
    user: AuthUser,
    State(state): State<AppState>,
    Path((id, name)): Path<(String, String)>,
    Json(data): Json<serde_json::Value>,
) -> ApiResult<()> {
    if !state.hub.read(|s| s.entities.contains_key(&id)) {
        return Err(ApiError::NotFound);
    }
    let Some((plugins, _)) = &state.plugins else {
        return Err(ApiError::Unavailable("no plugin".into()));
    };
    match plugins.command(id, name, data, user.source(), None, 0).await? {
        Reply::Ok => Ok(()),
        Reply::Error { message, .. } => Err(ApiError::Unprocessable(message)),
        _ => Err(ApiError::Unprocessable("unexpected reply".into())),
    }
}
