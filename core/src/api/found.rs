use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::found::{Found, FoundItem};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_found))
        .routes(routes!(ignore_found))
}

pub fn enabled(state: &AppState) -> ApiResult<&Found> {
    state
        .found
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("discovery is not configured".into()))
}

#[utoipa::path(get, path = "/found", tag = "found", responses((status = 200, body = Vec<FoundItem>)))]
async fn list_found(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<FoundItem>>> {
    Ok(Json(enabled(&state)?.visible().await?))
}

#[utoipa::path(post, path = "/found/{id}/ignore", tag = "found", responses((status = 204), (status = 404)))]
async fn ignore_found(_: Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    if enabled(&state)?.ignore(id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
