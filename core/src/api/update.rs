use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::update::{StartError, UpdateStatus, Updates, Version};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(update_status, start_update))
        .routes(routes!(check_updates))
        .routes(routes!(set_auto_update))
}

fn updates(state: &AppState) -> ApiResult<&Arc<Updates>> {
    state
        .updates
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("updates are not available".into()))
}

#[utoipa::path(get, path = "/update", tag = "update", responses((status = 200, body = UpdateStatus), (status = 403), (status = 503)))]
async fn update_status(_: Admin, State(state): State<AppState>) -> ApiResult<Json<UpdateStatus>> {
    Ok(Json(updates(&state)?.status().await?))
}

#[utoipa::path(post, path = "/update/check", tag = "update", responses((status = 200, body = UpdateStatus), (status = 403), (status = 503)))]
async fn check_updates(_: Admin, State(state): State<AppState>) -> ApiResult<Json<UpdateStatus>> {
    let updates = updates(&state)?;
    updates.check().await?;
    Ok(Json(updates.status().await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StartUpdate {
    pub version: String,
}

#[utoipa::path(post, path = "/update", tag = "update", request_body = StartUpdate,
    responses((status = 202, body = UpdateStatus), (status = 400), (status = 403), (status = 409), (status = 422), (status = 503)))]
async fn start_update(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<StartUpdate>,
) -> ApiResult<(StatusCode, Json<UpdateStatus>)> {
    let updates = updates(&state)?;
    let version = Version::parse(&body.version).ok_or_else(|| ApiError::BadRequest("version".into()))?;
    updates.start(Some(version)).await.map_err(|e| match e {
        StartError::Busy => ApiError::Conflict("busy".into()),
        StartError::NothingNewer => ApiError::Unprocessable("up_to_date".into()),
        StartError::Unsupported => ApiError::Unprocessable("not_release".into()),
    })?;
    Ok((StatusCode::ACCEPTED, Json(updates.status().await?)))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AutoUpdate {
    pub auto: bool,
}

#[utoipa::path(put, path = "/update/auto", tag = "update", request_body = AutoUpdate,
    responses((status = 204), (status = 403), (status = 503)))]
async fn set_auto_update(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<AutoUpdate>,
) -> ApiResult<StatusCode> {
    updates(&state)?.set_auto(body.auto).await?;
    Ok(StatusCode::NO_CONTENT)
}
