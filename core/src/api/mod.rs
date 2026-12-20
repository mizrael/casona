mod address;
mod assistant;
mod auth;
mod automations;
mod backup;
pub mod dashboards;
pub mod devices;
mod events;
mod found;
pub mod installs;
mod logs;
mod metrics;
mod notifications;
mod plugins;
pub(crate) mod rooms;
mod update;
mod users;

use std::path::Path;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::HeaderValue;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use http_body_util::{BodyExt, Limited};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;

use crate::address::Address;
use crate::app::AppState;
use crate::auth::SESSION_COOKIE;
use crate::error::ApiError;

const MAX_BODY: usize = 2 * 1024 * 1024;
const BODY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(OpenApi)]
#[openapi(
    info(title = "Casona", version = "1", license(name = "Apache-2.0", identifier = "Apache-2.0")),
    servers((url = "/api/v1")),
    modifiers(&Security),
    security(("bearer" = []), ("session" = []))
)]
struct ApiDoc;

struct Security;

impl Modify for Security {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(SESSION_COOKIE))),
        );
    }
}

pub fn openapi() -> utoipa::openapi::OpenApi {
    api().split_for_parts().1
}

fn api() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .merge(address::router())
        .merge(assistant::router())
        .merge(auth::router())
        .merge(automations::router())
        .merge(backup::router())
        .merge(dashboards::router())
        .merge(devices::router())
        .merge(events::router())
        .merge(found::router())
        .merge(installs::router())
        .merge(logs::router())
        .merge(metrics::router())
        .merge(notifications::router())
        .merge(plugins::router())
        .merge(rooms::router())
        .merge(update::router())
        .merge(users::router())
}

pub fn router(state: AppState, hsts: bool, web: Option<&Path>) -> Router {
    let (api, doc) = api().split_for_parts();
    let api = api
        .route("/ws", get(crate::ws::upgrade))
        .route("/cameras/{entity}/stream", get(crate::cameras::upgrade))
        .route("/cameras/{entity}/snapshot", get(crate::cameras::snapshot))
        .route("/openapi.json", get(move || async move { Json(doc) }))
        .fallback(|| async { ApiError::NotFound })
        .layer(middleware::from_fn_with_state(state.clone(), settings_gate))
        .layer(middleware::from_fn(crate::auth::require_same_origin));
    let router = Router::new().nest("/api/v1", api);
    let router = match web {
        Some(dir) => router
            .nest_service("/assets", ServeDir::new(dir.join("assets")))
            .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")))),
        None => router.fallback(|| async { ApiError::NotFound }),
    };
    let address = state.address.clone();
    router
        .with_state(state)
        .layer(middleware::from_fn(cache_control))
        .layer(middleware::from_fn_with_state(address.clone(), csp))
        .layer(header(X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(X_FRAME_OPTIONS, "DENY"))
        .layer(header(REFERRER_POLICY, "no-referrer"))
        .layer(middleware::from_fn_with_state(
            Pin {
                user_supplied: hsts,
                address,
            },
            hsts_for_trusted_names,
        ))
}

const CSP: &str = "default-src 'self'; script-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; media-src blob:";

async fn csp(State(address): State<Option<Address>>, req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let value = address
        .as_ref()
        .and_then(Address::host)
        .and_then(|host| HeaderValue::from_str(&format!("{CSP}; connect-src 'self' https://{host}:*")).ok())
        .unwrap_or(HeaderValue::from_static(CSP));
    res.headers_mut().insert(CONTENT_SECURITY_POLICY, value);
    res
}

#[derive(Clone)]
struct Pin {
    user_supplied: bool,
    address: Option<Address>,
}

async fn settings_gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if path.ends_with("/backup/restore") || path.ends_with("/backup/inspect") {
        return next.run(req).await;
    }
    let limit = if path.ends_with("/assistant/transcribe") {
        assistant::MAX_WAV_BYTES
    } else if path.ends_with("/assistant/utterances") {
        512 * 1024
    } else {
        MAX_BODY
    };
    let (parts, body) = req.into_parts();
    let body = match tokio::time::timeout(BODY_DEADLINE, Limited::new(body, limit).collect()).await {
        Ok(Ok(collected)) => collected.to_bytes(),
        Ok(Err(_)) => return ApiError::BadRequest("request too large".into()).into_response(),
        Err(_) => return ApiError::BadRequest("request too slow".into()).into_response(),
    };
    let _guard = state.gate.clone().read_owned().await;
    next.run(Request::from_parts(parts, Body::from(body))).await
}

async fn cache_control(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let value = if path.starts_with("/api/") {
        "no-store"
    } else if path.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut res = next.run(req).await;
    if !res.status().is_success() && value.contains("immutable") {
        res.headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return res;
    }
    res.headers_mut()
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static(value));
    res
}

async fn hsts_for_trusted_names(State(pin): State<Pin>, req: Request, next: Next) -> Response {
    let host = crate::auth::request_host(req.headers(), req.uri()).and_then(hostname);
    let pinned = host.is_some_and(|host| {
        (pin.user_supplied && !is_local(&host)) || pin.address.as_ref().is_some_and(|a| a.serves(&host))
    });
    let mut res = next.run(req).await;
    if pinned {
        res.headers_mut()
            .insert(STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=31536000"));
    }
    res
}

fn hostname(authority: &str) -> Option<String> {
    let authority = authority.parse::<axum::http::uri::Authority>().ok()?;
    let host = authority.host().trim_start_matches('[').trim_end_matches(']');
    Some(host.trim_end_matches('.').to_ascii_lowercase())
}

fn is_local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.parse::<std::net::IpAddr>().is_ok()
}

#[cfg(test)]
fn is_local_host(authority: &str) -> bool {
    hostname(authority).is_some_and(|h| is_local(&h))
}

fn header(name: axum::http::HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value))
}

#[cfg(test)]
mod tests {
    #[test]
    fn hsts_skips_localhost_and_ip_hosts() {
        for host in [
            "localhost:8443",
            "LocalHost.",
            "app.localhost",
            "127.0.0.1:8443",
            "[::1]:8443",
            "192.168.1.5",
        ] {
            assert!(super::is_local_host(host), "{host}");
        }
        for host in [
            "casona.local:8443",
            "hub.example.com",
            "localhost.example.com",
            "bad host",
        ] {
            assert!(!super::is_local_host(host), "{host}");
        }
    }

    #[test]
    fn operation_ids_are_unique() {
        let doc = serde_json::to_value(super::openapi()).unwrap();
        let mut seen = std::collections::HashSet::new();
        for item in doc["paths"].as_object().unwrap().values() {
            for op in item.as_object().unwrap().values() {
                if let Some(id) = op["operationId"].as_str() {
                    assert!(seen.insert(id.to_owned()), "duplicate operationId {id}");
                }
            }
        }
    }

    #[test]
    fn openapi_file_is_current() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/openapi.json");
        let text = serde_json::to_string_pretty(&super::openapi()).unwrap() + "\n";
        if std::env::var_os("UPDATE_SCHEMAS").is_some() {
            std::fs::write(&path, text).unwrap();
        } else {
            assert_eq!(
                std::fs::read_to_string(&path).unwrap_or_default(),
                text,
                "{} is stale; run UPDATE_SCHEMAS=1 cargo test openapi",
                path.display()
            );
        }
    }
}
