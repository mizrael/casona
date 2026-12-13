use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::{self, Admin, AuthUser, Role, Token, User};
use crate::error::{ApiError, ApiResult};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_users, create_user))
        .routes(routes!(delete_user))
        .routes(routes!(list_tokens, create_token))
        .routes(routes!(delete_token))
}

#[utoipa::path(get, path = "/users", tag = "users", responses((status = 200, body = Vec<User>), (status = 403)))]
async fn list_users(_: Admin, State(state): State<AppState>) -> ApiResult<Json<Vec<User>>> {
    Ok(Json(
        sqlx::query_as("SELECT id, name, role, lang FROM users ORDER BY id")
            .fetch_all(&state.pool)
            .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct NewUser {
    pub name: String,
    pub password: String,
    pub role: Role,
}

#[utoipa::path(post, path = "/users", tag = "users", request_body = NewUser,
    responses((status = 201, body = User), (status = 400), (status = 403), (status = 409)))]
async fn create_user(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<NewUser>,
) -> ApiResult<(StatusCode, Json<User>)> {
    let user = auth::create_user(&state.pool, &body.name, body.password, body.role).await?;
    Ok((StatusCode::CREATED, Json(user)))
}

#[utoipa::path(delete, path = "/users/{id}", tag = "users", responses((status = 204), (status = 400), (status = 404)))]
async fn delete_user(Admin(admin): Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    if admin.user.id == id {
        return Err(ApiError::BadRequest("cannot delete yourself".into()));
    }
    let done = sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/tokens", tag = "tokens", responses((status = 200, body = Vec<Token>)))]
async fn list_tokens(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Vec<Token>>> {
    Ok(Json(
        sqlx::query_as("SELECT id, name, created_at FROM tokens WHERE user_id = ? ORDER BY id")
            .bind(user.user.id)
            .fetch_all(&state.pool)
            .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct NewToken {
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedToken {
    #[serde(flatten)]
    pub token: Token,
    pub secret: String,
}

#[utoipa::path(post, path = "/tokens", tag = "tokens", request_body = NewToken,
    responses((status = 201, body = CreatedToken, description = "The secret is shown only once")))]
async fn create_token(
    user: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<NewToken>,
) -> ApiResult<(StatusCode, Json<CreatedToken>)> {
    let (token, secret) = auth::create_token(&state.pool, user.user.id, &body.name).await?;
    Ok((StatusCode::CREATED, Json(CreatedToken { token, secret })))
}

#[utoipa::path(delete, path = "/tokens/{id}", tag = "tokens", responses((status = 204), (status = 404)))]
async fn delete_token(user: AuthUser, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let done = sqlx::query("DELETE FROM tokens WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.user.id)
        .execute(&state.pool)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}
