use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::devices::required;
use crate::app::AppState;
use crate::auth::{Admin, AuthUser};
use crate::error::{ApiError, ApiResult};
use crate::state::Update;

const MAX_ROOMS: i64 = 64;
const MAX_NAME: usize = 64;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_rooms, create_room))
        .routes(routes!(patch_room, delete_room))
        .routes(routes!(order_rooms))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case", type_name = "TEXT")]
pub enum RoomIcon {
    Living,
    Kitchen,
    Dining,
    Bedroom,
    Bathroom,
    Entrance,
    Office,
    Basement,
    Garage,
    Garden,
    FrontYard,
    BackYard,
    Laundry,
    Kids,
    Attic,
    Storage,
    Balcony,
    Workshop,
    Gym,
    Other,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Room {
    pub id: i64,
    pub name: String,
    pub icon: RoomIcon,
    pub position: i64,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewRoom {
    pub name: String,
    pub icon: RoomIcon,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomPatch {
    pub name: Option<String>,
    pub icon: Option<RoomIcon>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub ids: Vec<i64>,
}

fn duplicate(e: sqlx::Error) -> ApiError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            ApiError::Conflict("a room with that name exists".into())
        }
        _ => e.into(),
    }
}

async fn fetch(pool: &sqlx::SqlitePool, id: i64) -> ApiResult<Room> {
    sqlx::query_as("SELECT id, name, icon, position FROM rooms WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(ApiError::NotFound)
}

#[utoipa::path(get, path = "/rooms", tag = "rooms", responses((status = 200, body = Vec<Room>)))]
async fn list_rooms(_: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Vec<Room>>> {
    Ok(Json(
        sqlx::query_as("SELECT id, name, icon, position FROM rooms ORDER BY position, id")
            .fetch_all(&state.pool)
            .await?,
    ))
}

#[utoipa::path(post, path = "/rooms", tag = "rooms", request_body = NewRoom,
    responses((status = 201, body = Room), (status = 400), (status = 403), (status = 409, description = "Name taken or too many rooms")))]
async fn create_room(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<NewRoom>,
) -> ApiResult<(StatusCode, Json<Room>)> {
    let name = required(&body.name, "name", MAX_NAME)?;
    let _serial = state.layout.lock().await;
    let (count, next): (i64, i64) = sqlx::query_as("SELECT count(*), coalesce(max(position) + 1, 0) FROM rooms")
        .fetch_one(&state.pool)
        .await?;
    if count >= MAX_ROOMS {
        return Err(ApiError::Conflict(format!("at most {MAX_ROOMS} rooms")));
    }
    let id: i64 = sqlx::query_scalar("INSERT INTO rooms (name, icon, position) VALUES (?, ?, ?) RETURNING id")
        .bind(&name)
        .bind(body.icon)
        .bind(next)
        .fetch_one(&state.pool)
        .await
        .map_err(duplicate)?;
    state.layout.changed();
    Ok((StatusCode::CREATED, Json(fetch(&state.pool, id).await?)))
}

#[utoipa::path(patch, path = "/rooms/{id}", tag = "rooms", request_body = RoomPatch,
    responses((status = 200, body = Room), (status = 400), (status = 403), (status = 404), (status = 409)))]
async fn patch_room(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RoomPatch>,
) -> ApiResult<Json<Room>> {
    let name = body
        .name
        .as_deref()
        .map(|n| required(n, "name", MAX_NAME))
        .transpose()?;
    let _serial = state.layout.lock().await;
    let done = sqlx::query("UPDATE rooms SET name = coalesce(?, name), icon = coalesce(?, icon) WHERE id = ?")
        .bind(name)
        .bind(body.icon)
        .bind(id)
        .execute(&state.pool)
        .await
        .map_err(duplicate)?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    state.layout.changed();
    Ok(Json(fetch(&state.pool, id).await?))
}

#[utoipa::path(delete, path = "/rooms/{id}", tag = "rooms",
    responses((status = 204, description = "Its devices have no room now"), (status = 403), (status = 404)))]
async fn delete_room(_: Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _serial = state.layout.lock().await;
    let done = sqlx::query("DELETE FROM rooms WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    state.hub.send(Update::RoomDeleted(id)).await?;
    state.layout.changed();
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn reorder(pool: &sqlx::SqlitePool, dashboard: Option<i64>, ids: &[i64]) -> ApiResult<()> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let current: Vec<i64> = match dashboard {
        Some(dashboard) => {
            sqlx::query_scalar("SELECT id FROM widgets WHERE dashboard = ?")
                .bind(dashboard)
                .fetch_all(&mut *tx)
                .await?
        }
        None => sqlx::query_scalar("SELECT id FROM rooms").fetch_all(&mut *tx).await?,
    };
    let mut want = ids.to_vec();
    want.sort_unstable();
    want.dedup();
    let mut have = current;
    have.sort_unstable();
    if want.len() != ids.len() || want != have {
        return Err(ApiError::BadRequest("ids must list each item once".into()));
    }
    let sql = match dashboard {
        Some(_) => "UPDATE widgets SET position = ? WHERE id = ?",
        None => "UPDATE rooms SET position = ? WHERE id = ?",
    };
    for (position, id) in ids.iter().enumerate() {
        sqlx::query(sql)
            .bind(position as i64)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[utoipa::path(put, path = "/rooms/order", tag = "rooms", request_body = Order,
    responses((status = 204), (status = 400, description = "ids must list every room once"), (status = 403)))]
async fn order_rooms(_: Admin, State(state): State<AppState>, Json(body): Json<Order>) -> ApiResult<StatusCode> {
    let _serial = state.layout.lock().await;
    reorder(&state.pool, None, &body.ids).await?;
    state.layout.changed();
    Ok(StatusCode::NO_CONTENT)
}
