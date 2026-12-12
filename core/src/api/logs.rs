use axum::Json;
use axum::extract::{Path, Query, State};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::logs::{Filter, LogDetail, LogEntry};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list_logs)).routes(routes!(get_log))
}

#[utoipa::path(get, path = "/logs", tag = "logs", params(Filter),
    responses((status = 200, body = Vec<LogEntry>, description = "Newest first; `level` is the minimum level; `details` is always null")))]
async fn list_logs(
    _: Admin,
    State(state): State<AppState>,
    Query(filter): Query<Filter>,
) -> ApiResult<Json<Vec<LogEntry>>> {
    Ok(Json(state.logs.list(&filter).await?))
}

#[utoipa::path(get, path = "/logs/{id}", tag = "logs",
    responses((status = 200, body = LogDetail, description = "The entry with its details and up to 5 related entries, oldest first"),
        (status = 404)))]
async fn get_log(_: Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<Json<LogDetail>> {
    state.logs.get(id).await?.map(Json).ok_or(ApiError::NotFound)
}
