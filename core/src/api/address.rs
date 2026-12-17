use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN;
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::address::{self, Address, AddressStatus, RecordError, Token};
use crate::app::AppState;
use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(address_status))
        .routes(routes!(check_address))
        .routes(routes!(setup_address))
        .routes(routes!(address_ping))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddressCheck {
    pub name: String,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddressSetup {
    pub name: String,
    #[serde(default)]
    pub token: Option<String>,
    pub ip: String,
}

#[derive(Serialize, ToSchema)]
pub struct AddressPing {
    pub nonce: String,
}

fn address(state: &AppState) -> ApiResult<&Address> {
    state
        .address
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("master key not configured".into()))
}

fn parse(address: &Address, name: &str, token: Option<&str>) -> ApiResult<(String, Token)> {
    let name = address::parse_name(name).ok_or_else(|| ApiError::BadRequest("invalid name".into()))?;
    let token = match token {
        Some(token) => Token::parse(token),
        None => address.saved_token(&name),
    }
    .ok_or_else(|| ApiError::BadRequest("invalid token".into()))?;
    Ok((name, token))
}

impl From<RecordError> for ApiError {
    fn from(e: RecordError) -> Self {
        match e {
            RecordError::Refused => ApiError::Unprocessable(e.to_string()),
            RecordError::Unavailable => ApiError::Unavailable(e.to_string()),
        }
    }
}

#[utoipa::path(get, path = "/address", tag = "address",
    responses((status = 200, body = AddressStatus), (status = 403), (status = 503, description = "No master key")))]
async fn address_status(_: Admin, State(state): State<AppState>) -> ApiResult<Json<AddressStatus>> {
    Ok(Json(address(&state)?.status()))
}

#[utoipa::path(post, path = "/address/check", tag = "address", request_body = AddressCheck,
    responses((status = 204, description = "DuckDNS accepted the token for this name"), (status = 400), (status = 403),
        (status = 409, description = "A setup or renewal is running"), (status = 422, description = "DuckDNS refused the token"),
        (status = 503, description = "DuckDNS unavailable")))]
async fn check_address(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<AddressCheck>,
) -> ApiResult<StatusCode> {
    let address = address(&state)?;
    let (name, token) = parse(address, &body.name, body.token.as_deref())?;
    address
        .check(&name, &token)
        .await
        .map_err(|_| ApiError::Conflict("a setup or renewal is running".into()))??;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/address/setup", tag = "address", request_body = AddressSetup,
    responses((status = 202, description = "Started; follow GET /address"), (status = 400), (status = 403),
        (status = 409, description = "A setup or renewal is running"), (status = 503)))]
async fn setup_address(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<AddressSetup>,
) -> ApiResult<StatusCode> {
    let address = address(&state)?;
    let (name, token) = parse(address, &body.name, body.token.as_deref())?;
    let ip =
        address::parse_ip(&body.ip).ok_or_else(|| ApiError::BadRequest("ip must be a private IPv4 address".into()))?;
    address
        .start(name, token, ip)
        .map_err(|_| ApiError::Conflict("a setup or renewal is running".into()))?;
    Ok(StatusCode::ACCEPTED)
}

#[utoipa::path(get, path = "/address/ping", tag = "address", security(()),
    responses((status = 200, body = AddressPing), (status = 503)))]
async fn address_ping(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let nonce = address(&state)?.nonce().to_owned();
    Ok(([(ACCESS_CONTROL_ALLOW_ORIGIN, "*")], Json(AddressPing { nonce })))
}
