mod auth;
mod automations;
pub mod devices;
mod events;
mod found;
mod plugins;
mod users;

use std::path::Path;

use axum::Json;
use axum::Router;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;

use crate::app::AppState;
use crate::auth::SESSION_COOKIE;
use crate::error::ApiError;

#[derive(OpenApi)]
#[openapi(
    info(title = "Casona", version = "1"),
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
        .merge(auth::router())
        .merge(automations::router())
        .merge(devices::router())
        .merge(events::router())
        .merge(found::router())
        .merge(plugins::router())
        .merge(users::router())
}

pub fn router(state: AppState, hsts: bool, web: Option<&Path>) -> Router {
    let (api, doc) = api().split_for_parts();
    let api = api
        .route("/ws", get(crate::ws::upgrade))
        .route("/cameras/{entity}/stream", get(crate::cameras::upgrade))
        .route("/openapi.json", get(move || async move { Json(doc) }))
        .fallback(|| async { ApiError::NotFound })
        .layer(middleware::from_fn(crate::auth::require_same_origin));
    let router = Router::new().nest("/api/v1", api);
    let router = match web {
        Some(dir) => router
            .nest_service("/assets", ServeDir::new(dir.join("assets")))
            .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")))),
        None => router.fallback(|| async { ApiError::NotFound }),
    };
    let router = router
        .with_state(state)
        .layer(middleware::from_fn(cache_control))
        .layer(header(
            CONTENT_SECURITY_POLICY,
            "default-src 'self'; script-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; media-src blob:",
        ))
        .layer(header(X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(X_FRAME_OPTIONS, "DENY"))
        .layer(header(REFERRER_POLICY, "no-referrer"));
    if hsts {
        router.layer(header(STRICT_TRANSPORT_SECURITY, "max-age=31536000"))
    } else {
        router
    }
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

fn header(name: axum::http::HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value))
}

#[cfg(test)]
mod tests {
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
