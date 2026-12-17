use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use sqlx::{FromRow, Row, SqlitePool};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::{Admin, AuthUser};
use crate::contract::{LogLevel, Reply};
use crate::error::{ApiError, ApiResult};
use crate::logs::Log;
use crate::model::{Device, DeviceIcon, DisplayType, Entity, Label, SNAPSHOT_MINUTES};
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
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<DisplayType>)]
    pub display_type: Option<Option<DisplayType>>,
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<DeviceIcon>)]
    pub icon: Option<Option<DeviceIcon>>,
    pub enabled: Option<bool>,
    pub always_on: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<u32>)]
    pub snapshot_minutes: Option<Option<u32>>,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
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
    responses((status = 200, body = Device, description = "Null clears room, display_type or icon; `enabled` turns the device off or on; `always_on` keeps its camera streams running; `snapshot_minutes` (15, 60 or 180, null for none) refreshes its camera preview"), (status = 400), (status = 403), (status = 404)))]
async fn patch_device(
    admin: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(patch): Json<DevicePatch>,
) -> ApiResult<Json<Device>> {
    let _serial = state.layout.lock().await;
    let mut device = state
        .hub
        .read(|s| s.devices.get(&id).cloned())
        .ok_or(ApiError::NotFound)?;
    let mut label = sqlx::query_as::<_, Label>(
        "SELECT name, room, display_type, icon, enabled, always_on, snapshot_minutes FROM device_labels WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?
    .unwrap_or(Label {
        room: device.room,
        ..Label::default()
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
    if let Some(display_type) = patch.display_type {
        label.display_type = display_type;
    }
    if let Some(icon) = patch.icon {
        label.icon = icon;
    }
    let toggled = patch.enabled.filter(|e| *e != label.enabled);
    if let Some(enabled) = toggled {
        label.enabled = enabled;
    }
    if let Some(always_on) = patch.always_on {
        label.always_on = always_on;
    }
    if let Some(minutes) = patch.snapshot_minutes {
        if minutes.is_some_and(|m| !SNAPSHOT_MINUTES.contains(&m)) {
            return Err(ApiError::BadRequest("snapshot_minutes: 15, 60 or 180".into()));
        }
        label.snapshot_minutes = minutes;
    }
    label.apply(&mut device);
    sqlx::query(
        "INSERT INTO device_labels (id, name, room, display_type, icon, enabled, always_on, snapshot_minutes) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, room = excluded.room, \
         display_type = excluded.display_type, icon = excluded.icon, enabled = excluded.enabled, \
         always_on = excluded.always_on, snapshot_minutes = excluded.snapshot_minutes",
    )
    .bind(&id)
    .bind(&label.name)
    .bind(label.room)
    .bind(label.display_type)
    .bind(label.icon)
    .bind(label.enabled)
    .bind(label.always_on)
    .bind(label.snapshot_minutes)
    .execute(&state.pool)
    .await?;
    state
        .hub
        .send(Update::Label {
            device: id.clone(),
            label,
        })
        .await?;
    state.hub.sync().await;
    if let Some(cameras) = &state.cameras {
        cameras.touch();
    }
    if let Some(enabled) = toggled {
        let action = if enabled { "Turned on" } else { "Turned off" };
        state.logs.write(
            Log::new(
                &device.plugin,
                LogLevel::Info,
                format!("{action} · {}", admin.0.user.name),
            )
            .entry(Some(&device.entry))
            .device(&device.id, &device.name),
        );
        if enabled {
            if let Some((plugins, _)) = &state.plugins {
                plugins.refresh(device.entry.clone()).await;
            }
        } else if let Some(cameras) = &state.cameras {
            cameras.kick();
        }
    }
    state
        .hub
        .read(|s| s.devices.get(&id).cloned())
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn load_labels(pool: &SqlitePool, hub: &Hub) -> anyhow::Result<()> {
    let rows = sqlx::query(
        "SELECT id, name, room, display_type, icon, enabled, always_on, snapshot_minutes FROM device_labels",
    )
    .fetch_all(pool)
    .await?;
    let labels = rows
        .iter()
        .map(|row| Ok((row.try_get("id")?, Label::from_row(row)?)))
        .collect::<sqlx::Result<_>>()?;
    hub.send(Update::ReplaceLabels(labels)).await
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
        (status = 409, description = "The device or its integration is turned off"),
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
