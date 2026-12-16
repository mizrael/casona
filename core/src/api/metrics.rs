use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::app::AppState;
use crate::auth::Admin;
use crate::error::{ApiError, ApiResult};
use crate::metric_history::{MetricStorage, MetricStore};
use crate::metrics::MetricsSnapshot;
use crate::model::now_ms;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(system_metrics))
        .routes(routes!(metric_storage, set_metric_retention))
        .routes(routes!(purge_metrics))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Selection {
    devices: Option<String>,
    plugin: Option<String>,
    range: Option<u32>,
    since: Option<i64>,
    until: Option<i64>,
}

#[utoipa::path(get, path = "/system/metrics", tag = "system", params(Selection),
    responses((status = 200, body = MetricsSnapshot), (status = 400), (status = 403)))]
async fn system_metrics(
    _: Admin,
    State(state): State<AppState>,
    Query(selection): Query<Selection>,
) -> ApiResult<Json<MetricsSnapshot>> {
    let ids: Vec<_> = selection
        .devices
        .as_deref()
        .into_iter()
        .flat_map(|v| v.split(','))
        .take(101)
        .collect();
    if ids.len() > 100
        || ids
            .iter()
            .any(|id| id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(ApiError::BadRequest("expected up to 100 device ids".into()));
    }
    let now = now_ms();
    let (start, end) = match (selection.range, selection.since, selection.until) {
        (None, None, None) => return Ok(Json(state.hub.metrics.snapshot(&ids))),
        (Some(seconds @ (600 | 3600 | 86400 | 604800)), None, None) => {
            let end = now / 30_000 * 30_000;
            (end - i64::from(seconds) * 1000, end)
        }
        (None, Some(start), Some(end))
            if start >= now - 30 * 86_400_000 - 60_000
                && start < end
                && end <= now + 60_000
                && start < now / 30_000 * 30_000 =>
        {
            (start, end)
        }
        _ => return Err(ApiError::BadRequest("invalid metrics range".into())),
    };
    if ids.len() > 20 {
        return Err(ApiError::BadRequest("expected up to 20 devices with history".into()));
    }
    let mut snapshot = state.hub.metrics.snapshot(&ids);
    let mut sources = match selection.plugin.as_deref() {
        Some(plugin) if plugin == "linux" || state.hub.metrics.known(plugin) => vec![plugin.to_owned()],
        Some(_) => return Err(ApiError::BadRequest("unknown service".into())),
        None => {
            let mut sources = vec!["linux".to_owned(), "core".to_owned()];
            sources.extend(snapshot.services.iter().map(|s| s.plugin.clone()));
            sources
        }
    };
    sources.extend(ids.iter().map(|id| format!("device:{id}")));
    if let Some(store) = &state.metric_store {
        match store.history(start, end, &sources, selection.plugin.is_none()).await {
            Ok(history) => snapshot.history = Some(history),
            Err(error) => tracing::warn!(%error, "metrics history unavailable"),
        }
    }
    Ok(Json(snapshot))
}

fn store(state: &AppState) -> ApiResult<&MetricStore> {
    state
        .metric_store
        .as_ref()
        .ok_or_else(|| ApiError::Unavailable("metrics storage unavailable".into()))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct MetricRetention {
    days: u32,
    confirm: bool,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct MetricPurge {
    confirm: bool,
}

#[utoipa::path(get, path = "/system/metrics/storage", tag = "system",
    responses((status = 200, body = MetricStorage), (status = 403), (status = 503)))]
async fn metric_storage(_: Admin, State(state): State<AppState>) -> ApiResult<Json<MetricStorage>> {
    Ok(Json(store(&state)?.storage().await?))
}

#[utoipa::path(put, path = "/system/metrics/storage", tag = "system", request_body = MetricRetention,
    responses((status = 200, body = MetricStorage), (status = 400), (status = 403), (status = 503)))]
async fn set_metric_retention(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<MetricRetention>,
) -> ApiResult<Json<MetricStorage>> {
    let store = store(&state)?;
    store.set_days(body.days, body.confirm).await?;
    Ok(Json(store.storage().await?))
}

#[utoipa::path(post, path = "/system/metrics/purge", tag = "system", request_body = MetricPurge,
    responses((status = 200, body = MetricStorage), (status = 400), (status = 403), (status = 503)))]
async fn purge_metrics(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<MetricPurge>,
) -> ApiResult<Json<MetricStorage>> {
    if !body.confirm {
        return Err(ApiError::BadRequest("confirm metrics purge".into()));
    }
    let store = store(&state)?;
    store.purge().await?;
    Ok(Json(store.storage().await?))
}
