use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Serialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::Admin;
use crate::automations::StoreError;
use crate::automations::model::{Automation, AutomationBody, Step};
use crate::contract::check_command;
use crate::error::{ApiError, ApiResult};

const MAX_BODY: usize = 64 * 1024;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list_automations)).routes(routes!(
        get_automation,
        put_automation,
        delete_automation
    ))
}

#[derive(Serialize, ToSchema)]
pub struct StoredAutomation {
    pub id: String,
    #[serde(flatten)]
    pub body: AutomationBody,
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Full => ApiError::Conflict(e.to_string()),
            StoreError::Db(e) => e.into(),
        }
    }
}

#[utoipa::path(get, path = "/automations", tag = "automations",
    responses((status = 200, body = Vec<StoredAutomation>), (status = 403)))]
async fn list_automations(_: Admin, State(state): State<AppState>) -> Json<Vec<StoredAutomation>> {
    Json(
        state
            .automations
            .list()
            .await
            .into_iter()
            .map(|(id, body)| StoredAutomation { id, body })
            .collect(),
    )
}

#[utoipa::path(get, path = "/automations/{id}", tag = "automations",
    responses((status = 200, body = StoredAutomation), (status = 403), (status = 404)))]
async fn get_automation(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<StoredAutomation>> {
    let body = state.automations.get(&id).await.ok_or(ApiError::NotFound)?;
    Ok(Json(StoredAutomation { id, body }))
}

#[utoipa::path(put, path = "/automations/{id}", tag = "automations", request_body = AutomationBody,
    responses((status = 201, body = StoredAutomation), (status = 200, body = StoredAutomation),
        (status = 400), (status = 403), (status = 409, description = "Too many automations")))]
async fn put_automation(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    raw: Bytes,
) -> ApiResult<(StatusCode, Json<StoredAutomation>)> {
    if raw.len() > MAX_BODY {
        return Err(ApiError::BadRequest("automation too large".into()));
    }
    let body: AutomationBody = serde_json::from_slice(&raw).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let automation = body.compile(&id).map_err(ApiError::BadRequest)?;
    check_commands(&state, &automation)?;
    let created = state.automations.put(body.clone(), automation).await?;
    let status = if created { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(StoredAutomation { id, body })))
}

fn check_commands(state: &AppState, automation: &Automation) -> ApiResult<()> {
    state.hub.read(|s| {
        for step in &automation.steps {
            if let Step::Command { entity, name, data } = step {
                let kind = s
                    .entities
                    .get(entity)
                    .map(|e| e.kind)
                    .ok_or_else(|| ApiError::BadRequest(format!("unknown entity {entity}")))?;
                check_command(kind, name, data).map_err(|e| ApiError::BadRequest(format!("{entity}: {e}")))?;
            }
        }
        Ok(())
    })
}

#[utoipa::path(delete, path = "/automations/{id}", tag = "automations",
    responses((status = 204), (status = 403), (status = 404)))]
async fn delete_automation(_: Admin, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    if state.automations.delete(&id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
