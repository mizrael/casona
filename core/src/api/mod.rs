mod auth;
mod automations;
mod devices;
mod events;
mod plugins;
mod users;

use axum::Json;
use axum::Router;
use axum::http::HeaderValue;
use axum::http::header::{
    CONTENT_SECURITY_POLICY, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::routing::get;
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
        .merge(plugins::router())
        .merge(users::router())
}

pub fn router(state: AppState, hsts: bool) -> Router {
    let (api, doc) = api().split_for_parts();
    let api = api
        .route("/ws", get(crate::ws::upgrade))
        .route("/openapi.json", get(move || async move { Json(doc) }))
        .fallback(|| async { ApiError::NotFound });
    let router = Router::new()
        .nest("/api/v1", api)
        .fallback(|| async { ApiError::NotFound })
        .with_state(state)
        .layer(header(
            CONTENT_SECURITY_POLICY,
            "default-src 'self'; script-src 'self'; frame-ancestors 'none'",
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

fn header(name: axum::http::HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value))
}
