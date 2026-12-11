use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::history;
use crate::model::{Event, new_event, valid_user_event_type};
use crate::state::Update;

const MAX_DATA: usize = 16 * 1024;
const MAX_ENTITIES: usize = 3;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list_events, fire_event))
}

#[utoipa::path(get, path = "/events", tag = "events", params(history::Query),
    responses((status = 200, body = Vec<Event>), (status = 400, description = "More than 3 entities")))]
async fn list_events(
    _: AuthUser,
    State(state): State<AppState>,
    Query(q): Query<history::Query>,
) -> ApiResult<Json<Vec<Event>>> {
    if q.entity.as_deref().is_some_and(|e| e.split(',').count() > MAX_ENTITIES) {
        return Err(ApiError::BadRequest(format!(
            "entity: at most {MAX_ENTITIES}, comma-separated"
        )));
    }
    Ok(Json(history::query(&state.pool, &q).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct Fire {
    #[serde(rename = "type")]
    #[schema(rename = "type")]
    pub kind: String,
    #[serde(default)]
    #[schema(value_type = Object)]
    pub data: serde_json::Value,
}

#[utoipa::path(post, path = "/events", tag = "events", request_body = Fire,
    responses((status = 202, body = Event), (status = 400)))]
async fn fire_event(
    user: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<Fire>,
) -> ApiResult<(StatusCode, Json<Event>)> {
    if !valid_user_event_type(&body.kind) {
        return Err(ApiError::BadRequest("type must be user.<name>".into()));
    }
    if body.data.to_string().len() > MAX_DATA {
        return Err(ApiError::BadRequest("data too large".into()));
    }
    let event = new_event(&body.kind, user.source(), body.data, None, 0);
    state.hub.send(Update::Fire(event.clone())).await?;
    Ok((StatusCode::ACCEPTED, Json(event)))
}
