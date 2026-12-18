use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::{Admin, AuthUser, Role};
use crate::error::{ApiError, ApiResult};
use crate::notifications::Notification;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_notifications))
        .routes(routes!(dismiss_notification))
}

#[utoipa::path(get, path = "/notifications", tag = "notifications",
    responses((status = 200, body = Vec<Notification>, description = "Not dismissed, errors first, then newest; users get only rows for everyone")))]
async fn list_notifications(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Vec<Notification>>> {
    Ok(Json(state.notifications.visible(user.user.role == Role::Admin).await?))
}

#[utoipa::path(post, path = "/notifications/{id}/dismiss", tag = "notifications",
    responses((status = 204, description = "Hidden for everyone until its source changes it"), (status = 404)))]
async fn dismiss_notification(_: Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    if state.notifications.dismiss(id).await {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
