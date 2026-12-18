use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::devices::{required, text};
use super::rooms::{Order, reorder};
use crate::app::AppState;
use crate::auth::{Admin, AuthUser, Role};
use crate::error::{ApiError, ApiResult};
use crate::model::Kind;
use crate::state::Snapshot;

pub const MAX_DASHBOARDS: i64 = 5;
pub const MAX_WIDGETS: i64 = 24;
pub const MAX_NAME: usize = 40;
pub const MAX_TITLE: usize = 40;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_dashboards, create_dashboard))
        .routes(routes!(delete_dashboard))
        .routes(routes!(set_home))
        .routes(routes!(add_widget))
        .routes(routes!(order_widgets))
        .routes(routes!(delete_widget))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case", type_name = "TEXT")]
pub enum WidgetType {
    Value,
    Control,
    Chart,
    Camera,
    Group,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MetricKey {
    CpuCores,
    MemoryBytes,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricSource {
    pub plugin: String,
    pub key: MetricKey,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<MetricSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct Widget {
    pub id: i64,
    #[serde(rename = "type")]
    #[schema(rename = "type")]
    pub kind: WidgetType,
    #[serde(flatten)]
    pub sources: Sources,
    pub title: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Dashboard {
    pub id: i64,
    pub name: String,
    pub home: bool,
    pub widgets: Vec<Widget>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Home {
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub dashboard: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewDashboard {
    pub name: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewWidget {
    #[serde(rename = "type")]
    #[schema(rename = "type")]
    pub kind: WidgetType,
    pub metric: Option<MetricSource>,
    #[serde(default)]
    pub entities: Vec<String>,
    pub device: Option<String>,
    pub room: Option<i64>,
    pub title: Option<String>,
}

fn allowed(kind: WidgetType) -> (&'static [Kind], usize) {
    match kind {
        WidgetType::Value => (&[Kind::Sensor, Kind::Thermostat, Kind::Binary], 1),
        WidgetType::Control => (&[Kind::Switch, Kind::Dimmer, Kind::Thermostat, Kind::Button], 1),
        WidgetType::Chart => (&[Kind::Sensor, Kind::Thermostat], 3),
        WidgetType::Camera => (&[Kind::Camera], 1),
        WidgetType::Group => (&[], 0),
    }
}

pub fn check_shape(kind: WidgetType, sources: &Sources) -> Result<(), String> {
    if let Some(metric) = &sources.metric {
        if kind != WidgetType::Value
            || !sources.entities.is_empty()
            || sources.device.is_some()
            || sources.room.is_some()
            || !(metric.plugin == "core" || crate::plugins::valid_plugin_id(&metric.plugin))
        {
            return Err("metric: expected one system value source".into());
        }
        return Ok(());
    }
    if kind == WidgetType::Group {
        return match (&sources.device, sources.room, sources.entities.is_empty()) {
            (Some(_), None, true) | (None, Some(_), true) => Ok(()),
            _ => Err("group: one device or one room".into()),
        };
    }
    if sources.device.is_some() || sources.room.is_some() {
        return Err("only a group takes a device or a room".into());
    }
    let (_, max) = allowed(kind);
    let count = sources.entities.len();
    if count == 0 || count > max {
        return Err(format!("entities: 1 to {max}"));
    }
    for (i, id) in sources.entities.iter().enumerate() {
        if sources.entities[..i].contains(id) {
            return Err("entities: listed twice".into());
        }
    }
    Ok(())
}

pub fn check_sources(kind: WidgetType, sources: &Sources, hub: &Snapshot) -> Result<(), String> {
    check_shape(kind, sources)?;
    if let Some(device) = &sources.device
        && !hub.devices.contains_key(device)
    {
        return Err("device: unknown".into());
    }
    let (kinds, _) = allowed(kind);
    for id in &sources.entities {
        match hub.entities.get(id) {
            Some(e) if kinds.contains(&e.kind) => {}
            Some(_) => return Err("entities: wrong kind for this widget".into()),
            None => return Err("entities: unknown".into()),
        }
    }
    Ok(())
}

#[utoipa::path(get, path = "/dashboards", tag = "dashboards", responses((status = 200, body = Vec<Dashboard>)))]
async fn list_dashboards(user: AuthUser, State(state): State<AppState>) -> ApiResult<Json<Vec<Dashboard>>> {
    let dashboards: Vec<(i64, String, bool)> =
        sqlx::query_as("SELECT id, name, id IS (SELECT dashboard FROM home) FROM dashboards ORDER BY id")
            .fetch_all(&state.pool)
            .await?;
    let rows: Vec<(i64, i64, WidgetType, String, Option<String>)> =
        sqlx::query_as("SELECT id, dashboard, type, sources, title FROM widgets ORDER BY dashboard, position, id")
            .fetch_all(&state.pool)
            .await?;
    let mut out: Vec<Dashboard> = dashboards
        .into_iter()
        .map(|(id, name, home)| Dashboard {
            id,
            name,
            home,
            widgets: Vec::new(),
        })
        .collect();
    for (id, dashboard, kind, sources, title) in rows {
        let Some(d) = out.iter_mut().find(|d| d.id == dashboard) else {
            continue;
        };
        let Ok(sources) = serde_json::from_str::<Sources>(&sources) else {
            tracing::warn!(widget = id, "invalid widget sources");
            continue;
        };
        if sources.metric.is_some() && user.user.role != Role::Admin {
            continue;
        }
        d.widgets.push(Widget {
            id,
            kind,
            sources,
            title,
        });
    }
    Ok(Json(out))
}

#[utoipa::path(post, path = "/dashboards", tag = "dashboards", request_body = NewDashboard,
    responses((status = 201, body = Dashboard), (status = 400), (status = 403), (status = 409, description = "Too many dashboards")))]
async fn create_dashboard(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<NewDashboard>,
) -> ApiResult<(StatusCode, Json<Dashboard>)> {
    let name = required(&body.name, "name", MAX_NAME)?;
    let _serial = state.layout.lock().await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM dashboards")
        .fetch_one(&state.pool)
        .await?;
    if count >= MAX_DASHBOARDS {
        return Err(ApiError::Conflict(format!("at most {MAX_DASHBOARDS} dashboards")));
    }
    let id: i64 = sqlx::query_scalar("INSERT INTO dashboards (name) VALUES (?) RETURNING id")
        .bind(&name)
        .fetch_one(&state.pool)
        .await?;
    state.layout.changed();
    Ok((
        StatusCode::CREATED,
        Json(Dashboard {
            id,
            name,
            home: false,
            widgets: Vec::new(),
        }),
    ))
}

#[utoipa::path(delete, path = "/dashboards/{id}", tag = "dashboards",
    responses((status = 204), (status = 403), (status = 404)))]
async fn delete_dashboard(_: Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _serial = state.layout.lock().await;
    let done = sqlx::query("DELETE FROM dashboards WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    state.layout.changed();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(put, path = "/home", tag = "dashboards", request_body = Home,
    responses((status = 204), (status = 400, description = "Unknown dashboard"), (status = 403)))]
async fn set_home(_: Admin, State(state): State<AppState>, Json(body): Json<Home>) -> ApiResult<StatusCode> {
    let _serial = state.layout.lock().await;
    let current: Option<i64> = sqlx::query_scalar("SELECT dashboard FROM home")
        .fetch_one(&state.pool)
        .await?;
    if current == body.dashboard {
        return Ok(StatusCode::NO_CONTENT);
    }
    let done =
        sqlx::query("UPDATE home SET dashboard = ? WHERE ? IS NULL OR EXISTS (SELECT 1 FROM dashboards WHERE id = ?)")
            .bind(body.dashboard)
            .bind(body.dashboard)
            .bind(body.dashboard)
            .execute(&state.pool)
            .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::BadRequest("dashboard: unknown".into()));
    }
    state.layout.changed();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/dashboards/{id}/widgets", tag = "dashboards", request_body = NewWidget,
    responses((status = 201, body = Widget), (status = 400), (status = 403), (status = 404), (status = 409, description = "Too many widgets")))]
async fn add_widget(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<NewWidget>,
) -> ApiResult<(StatusCode, Json<Widget>)> {
    let title = body
        .title
        .as_deref()
        .map(|t| text(t, "title", MAX_TITLE))
        .transpose()?
        .flatten();
    let sources = Sources {
        metric: body.metric,
        entities: body.entities,
        device: body.device,
        room: body.room,
    };
    state
        .hub
        .read(|s| check_sources(body.kind, &sources, s))
        .map_err(ApiError::BadRequest)?;
    if let Some(metric) = &sources.metric
        && !state.hub.metrics.known(&metric.plugin)
    {
        return Err(ApiError::BadRequest("metric: unknown service".into()));
    }
    let _serial = state.layout.lock().await;
    if let Some(room) = sources.room {
        let known: Option<i64> = sqlx::query_scalar("SELECT id FROM rooms WHERE id = ?")
            .bind(room)
            .fetch_optional(&state.pool)
            .await?;
        if known.is_none() {
            return Err(ApiError::BadRequest("room: unknown".into()));
        }
    }
    let found: Option<(i64, i64)> = sqlx::query_as(
        "SELECT (SELECT count(*) FROM widgets WHERE dashboard = d.id), \
         (SELECT coalesce(max(position) + 1, 0) FROM widgets WHERE dashboard = d.id) \
         FROM dashboards d WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let (count, next) = found.ok_or(ApiError::NotFound)?;
    if count >= MAX_WIDGETS {
        return Err(ApiError::Conflict(format!("at most {MAX_WIDGETS} widgets")));
    }
    let widget_id: i64 = sqlx::query_scalar(
        "INSERT INTO widgets (dashboard, position, type, sources, title) VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(id)
    .bind(next)
    .bind(body.kind)
    .bind(serde_json::to_string(&sources).map_err(anyhow::Error::from)?)
    .bind(&title)
    .fetch_one(&state.pool)
    .await?;
    state.layout.changed();
    Ok((
        StatusCode::CREATED,
        Json(Widget {
            id: widget_id,
            kind: body.kind,
            sources,
            title,
        }),
    ))
}

#[utoipa::path(put, path = "/dashboards/{id}/order", tag = "dashboards", request_body = Order,
    responses((status = 204), (status = 400, description = "ids must list every widget once"), (status = 403)))]
async fn order_widgets(
    _: Admin,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Order>,
) -> ApiResult<StatusCode> {
    let _serial = state.layout.lock().await;
    reorder(&state.pool, Some(id), &body.ids).await?;
    state.layout.changed();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/widgets/{id}", tag = "dashboards", responses((status = 204), (status = 403), (status = 404)))]
async fn delete_widget(_: Admin, State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let _serial = state.layout.lock().await;
    let done = sqlx::query("DELETE FROM widgets WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    state.layout.changed();
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Device, Entity};
    use serde_json::json;

    fn hub() -> Snapshot {
        let mut s = Snapshot::default();
        s.devices.insert(
            "d".into(),
            Device {
                id: "d".into(),
                plugin: "p".into(),
                entry: "e".into(),
                key: "d".into(),
                name: "D".into(),
                room: None,
                display_type: None,
                icon: None,
                model: None,
                manufacturer: None,
                parent: None,
                available: true,
                enabled: true,
                always_on: false,
                snapshot_minutes: None,
            },
        );
        for (key, kind) in [
            ("t", Kind::Sensor),
            ("h", Kind::Sensor),
            ("f", Kind::Sensor),
            ("x", Kind::Sensor),
            ("th", Kind::Thermostat),
            ("b", Kind::Binary),
            ("sw", Kind::Switch),
            ("bt", Kind::Button),
            ("c", Kind::Camera),
        ] {
            let id = format!("d.{key}");
            s.entities.insert(
                id.clone(),
                Entity {
                    id,
                    device: "d".into(),
                    key: key.into(),
                    kind,
                    name: key.into(),
                    state: json!(null),
                    unit: None,
                    modes: None,
                    sources: None,
                    risky: false,
                    available: true,
                },
            );
        }
        s
    }

    fn entities(ids: &[&str]) -> Sources {
        Sources {
            entities: ids.iter().map(|i| format!("d.{i}")).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn sources_must_match_the_widget_type() {
        let s = hub();
        use WidgetType::*;
        let ok = [
            (Value, entities(&["t"])),
            (Value, entities(&["b"])),
            (Value, entities(&["th"])),
            (Control, entities(&["sw"])),
            (Control, entities(&["th"])),
            (Control, entities(&["bt"])),
            (Chart, entities(&["t", "h", "th"])),
            (Camera, entities(&["c"])),
            (
                Group,
                Sources {
                    device: Some("d".into()),
                    ..Default::default()
                },
            ),
            (
                Group,
                Sources {
                    room: Some(1),
                    ..Default::default()
                },
            ),
        ];
        for (kind, sources) in ok {
            assert_eq!(check_sources(kind, &sources, &s), Ok(()), "{kind:?} {sources:?}");
        }
        let bad = [
            (Value, entities(&[])),
            (Value, entities(&["t", "h"])),
            (Value, entities(&["sw"])),
            (Control, entities(&["t"])),
            (Chart, entities(&["t", "h", "f", "x"])),
            (Chart, entities(&["t", "t"])),
            (Chart, entities(&["b"])),
            (Camera, entities(&["t"])),
            (Value, entities(&["missing"])),
            (
                Value,
                Sources {
                    entities: vec!["d.t".into()],
                    room: Some(1),
                    ..Default::default()
                },
            ),
            (Group, entities(&["t"])),
            (Group, Sources::default()),
            (
                Group,
                Sources {
                    device: Some("d".into()),
                    room: Some(1),
                    ..Default::default()
                },
            ),
            (
                Group,
                Sources {
                    device: Some("nope".into()),
                    ..Default::default()
                },
            ),
        ];
        for (kind, sources) in bad {
            assert!(check_sources(kind, &sources, &s).is_err(), "{kind:?} {sources:?}");
        }
    }
}
