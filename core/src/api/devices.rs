use axum::Json;
use axum::extract::{Path, State};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::model::{Device, Entity};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_devices))
        .routes(routes!(get_device))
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
    responses((status = 404), (status = 503, description = "No plugin can run the command")))]
async fn send_command(
    _: AuthUser,
    State(state): State<AppState>,
    Path((id, _name)): Path<(String, String)>,
    Json(_data): Json<serde_json::Value>,
) -> ApiResult<()> {
    if !state.hub.read(|s| s.entities.contains_key(&id)) {
        return Err(ApiError::NotFound);
    }
    Err(ApiError::Unavailable("no plugin".into()))
}
