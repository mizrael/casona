use axum::Json;
use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{AppendHeaders, IntoResponse};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::{self, AuthUser, ClientIp, Lang, SESSION_COOKIE, SESSION_TTL, User};
use crate::error::{ApiError, ApiResult};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(login))
        .routes(routes!(logout))
        .routes(routes!(me, update_me))
}

#[derive(Deserialize, ToSchema)]
pub struct Login {
    pub name: String,
    pub password: String,
}

pub(super) fn cookie(value: &str, max_age: u64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={value}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={max_age}"
    ))
    .expect("cookie is ascii")
}

#[utoipa::path(post, path = "/auth/login", tag = "auth", request_body = Login,
    responses((status = 200, body = User), (status = 401), (status = 429)))]
async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(body): Json<Login>,
) -> ApiResult<impl IntoResponse> {
    if !state.login_limit.attempt(ip) {
        return Err(ApiError::TooManyRequests);
    }
    let Some((user, session)) = auth::login(&state.pool, &body.name, body.password).await? else {
        tracing::info!(%ip, "login failed");
        return Err(ApiError::Unauthorized);
    };
    state.login_limit.succeed(ip);
    Ok((
        AppendHeaders([(SET_COOKIE, cookie(&session, SESSION_TTL.as_secs()))]),
        Json(user),
    ))
}

#[utoipa::path(post, path = "/auth/logout", tag = "auth", responses((status = 204)))]
async fn logout(headers: HeaderMap, State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let Some(session) = auth::session_cookie(&headers) else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    auth::logout(&state.pool, &session).await?;
    Ok((StatusCode::NO_CONTENT, AppendHeaders([(SET_COOKIE, cookie("", 0))])).into_response())
}

#[utoipa::path(get, path = "/auth/me", tag = "auth", responses((status = 200, body = User), (status = 401)))]
async fn me(user: AuthUser) -> Json<User> {
    Json(user.user)
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileUpdate {
    pub lang: Option<Lang>,
    pub password: Option<String>,
    pub current_password: Option<String>,
}

#[utoipa::path(patch, path = "/auth/me", tag = "auth", request_body = ProfileUpdate,
    responses((status = 200, body = User), (status = 400), (status = 401), (status = 403, description = "Wrong current password"), (status = 429)))]
async fn update_me(
    user: AuthUser,
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(body): Json<ProfileUpdate>,
) -> ApiResult<Json<User>> {
    let password = match (body.password, body.current_password) {
        (Some(new), Some(current)) => Some((current, new)),
        (None, None) => None,
        _ => return Err(ApiError::BadRequest("password needs the current password".into())),
    };
    if let Some((_, new)) = &password {
        if !auth::valid_password(new) {
            return Err(ApiError::BadRequest("password must be at least 12 characters".into()));
        }
        if !state.login_limit.attempt(ip) {
            return Err(ApiError::TooManyRequests);
        }
    }
    let Some(updated) = auth::update_profile(&state.pool, &user, body.lang, password).await? else {
        tracing::info!(%ip, user = user.user.id, "wrong current password");
        return Err(ApiError::Forbidden);
    };
    Ok(Json(updated))
}
