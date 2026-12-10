use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use casona::app::AppState;
use casona::auth::{self, Role};
use casona::model::{Device, Entity, Kind, device_id, entity_id};
use casona::state::{Hub, Update};
use casona::{api, db, history};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

struct TestHub {
    state: AppState,
    router: Router,
    _dir: tempfile::TempDir,
}

async fn setup() -> TestHub {
    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![history::spawn_writer(pool.clone()).0]);
    let state = AppState::new(pool.clone(), hub);
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    auth::create_user(&pool, "bob", "bob-password-12".into(), Role::User)
        .await
        .unwrap();
    let router = api::router(state.clone(), false);
    TestHub {
        state,
        router,
        _dir: dir,
    }
}

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value, Option<String>) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(auth) = auth {
        req = if auth.starts_with("csn_") {
            req.header(header::AUTHORIZATION, format!("Bearer {auth}"))
        } else {
            req.header(header::COOKIE, auth)
        };
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), cookie)
}

async fn login(router: &Router, name: &str, password: &str) -> String {
    let (status, _, cookie) = call(
        router,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({"name": name, "password": password})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    cookie.unwrap()
}

async fn add_device(hub: &Hub) -> Entity {
    let id = device_id("entry1", "dev1");
    let device = Device {
        id: id.clone(),
        plugin: "test".into(),
        entry: "entry1".into(),
        key: "dev1".into(),
        name: "Living room".into(),
        room: Some("living".into()),
        model: None,
        manufacturer: None,
        available: true,
    };
    let entity = Entity {
        id: entity_id(&id, "temperature"),
        device: id,
        key: "temperature".into(),
        kind: Kind::Sensor,
        name: "Temperature".into(),
        state: json!(20.5),
        unit: Some("°C".into()),
        available: true,
    };
    hub.send(Update::UpsertDevice {
        device,
        entities: vec![entity.clone()],
    })
    .await
    .unwrap();
    while hub.read(|s| s.revision) == 0 {
        tokio::task::yield_now().await;
    }
    entity
}

#[tokio::test]
async fn login_sets_hardened_cookie_and_logout_revokes_it() {
    let t = setup().await;
    let req = Request::post("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"name": "bob", "password": "bob-password-12"}).to_string(),
        ))
        .unwrap();
    let res = t.router.clone().oneshot(req).await.unwrap();
    let set = res.headers()[header::SET_COOKIE].to_str().unwrap().to_owned();
    for attr in ["__Host-casona=", "HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(set.contains(attr), "{set}");
    }
    assert!(
        res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("script-src 'self'")
    );

    let cookie = set.split(';').next().unwrap().to_owned();
    let (status, me, _) = call(&t.router, "GET", "/api/v1/auth/me", Some(&cookie), None).await;
    assert_eq!((status, me["role"].as_str()), (StatusCode::OK, Some("user")));
    call(&t.router, "POST", "/api/v1/auth/logout", Some(&cookie), None).await;
    let (status, _, _) = call(&t.router, "GET", "/api/v1/auth/me", Some(&cookie), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_is_rate_limited() {
    let t = setup().await;
    for _ in 0..5 {
        let (status, _, _) = call(
            &t.router,
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({"name": "bob", "password": "wrong-password"})),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/auth/login",
        None,
        Some(json!({"name": "bob", "password": "bob-password-12"})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn roles_guard_user_management() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    assert_eq!(
        call(&t.router, "GET", "/api/v1/users", Some(&bob), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&t.router, "GET", "/api/v1/users", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, users, _) = call(&t.router, "GET", "/api/v1/users", Some(&admin), None).await;
    assert_eq!((status, users.as_array().unwrap().len()), (StatusCode::OK, 2));

    let new = json!({"name": "carol", "password": "short", "role": "user"});
    assert_eq!(
        call(&t.router, "POST", "/api/v1/users", Some(&admin), Some(new))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let new = json!({"name": "carol", "password": "carol-password-1", "role": "user"});
    let (status, carol, _) = call(&t.router, "POST", "/api/v1/users", Some(&admin), Some(new.clone())).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        call(&t.router, "POST", "/api/v1/users", Some(&admin), Some(new))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let uri = format!("/api/v1/users/{}", carol["id"]);
    assert_eq!(
        call(&t.router, "DELETE", &uri, Some(&admin), None).await.0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn tokens_are_shown_once_and_revocable() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let (status, created, _) = call(
        &t.router,
        "POST",
        "/api/v1/tokens",
        Some(&bob),
        Some(json!({"name": "script"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let secret = created["secret"].as_str().unwrap().to_owned();

    let (_, list, _) = call(&t.router, "GET", "/api/v1/tokens", Some(&secret), None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(list[0].get("secret").is_none());
    let stored: Vec<(String,)> = sqlx::query_as("SELECT hash FROM tokens")
        .fetch_all(&t.state.pool)
        .await
        .unwrap();
    assert_ne!(stored[0].0, secret);

    let uri = format!("/api/v1/tokens/{}", created["id"]);
    assert_eq!(
        call(&t.router, "DELETE", &uri, Some(&secret), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&t.router, "GET", "/api/v1/tokens", Some(&secret), None).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn devices_entities_and_commands() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let entity = add_device(&t.state.hub).await;

    let (_, devices, _) = call(&t.router, "GET", "/api/v1/devices", Some(&bob), None).await;
    assert_eq!(devices[0]["name"], "Living room");
    let (status, got, _) = call(
        &t.router,
        "GET",
        &format!("/api/v1/entities/{}", entity.id),
        Some(&bob),
        None,
    )
    .await;
    assert_eq!((status, got["state"].clone()), (StatusCode::OK, json!(20.5)));

    let cmd = format!("/api/v1/entities/{}/commands/set_mode", entity.id);
    assert_eq!(
        call(&t.router, "POST", &cmd, Some(&bob), Some(json!({}))).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let missing = "/api/v1/entities/nope.x/commands/set_mode";
    assert_eq!(
        call(&t.router, "POST", missing, Some(&bob), Some(json!({}))).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn user_events_are_fired_and_recorded() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let big = json!({"type": "user.big", "data": {"x": "a".repeat(20_000)}});
    assert_eq!(
        call(&t.router, "POST", "/api/v1/events", Some(&bob), Some(big)).await.0,
        StatusCode::BAD_REQUEST
    );
    let bad = json!({"type": "tapo.motion_detected", "data": {}});
    assert_eq!(
        call(&t.router, "POST", "/api/v1/events", Some(&bob), Some(bad)).await.0,
        StatusCode::BAD_REQUEST
    );
    let (status, event, _) = call(
        &t.router,
        "POST",
        "/api/v1/events",
        Some(&bob),
        Some(json!({"type": "user.doorbell", "data": {"n": 1}})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(event["source"], "user:2");

    for _ in 0..100 {
        let (_, list, _) = call(&t.router, "GET", "/api/v1/events?type=user.doorbell", Some(&bob), None).await;
        if list.as_array().unwrap().len() == 1 {
            assert_eq!(list[0]["data"]["n"], 1);
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("event not recorded");
}

#[tokio::test]
async fn openapi_is_served() {
    let t = setup().await;
    let (status, doc, _) = call(&t.router, "GET", "/api/v1/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(doc["paths"]["/entities/{id}/commands/{name}"]["post"].is_object());
}

async fn serve(router: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .unwrap();
    });
    addr
}

async fn next_json<S>(ws: &mut S) -> Value
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

#[tokio::test]
async fn websocket_checks_origin_and_streams_snapshot_then_changes() {
    let t = setup().await;
    let cookie = login(&t.router, "bob", "bob-password-12").await;
    let entity = add_device(&t.state.hub).await;
    let addr = serve(t.router.clone()).await;
    let url = format!("ws://{addr}/api/v1/ws");

    let mut evil = url.clone().into_client_request().unwrap();
    evil.headers_mut().insert("cookie", cookie.parse().unwrap());
    evil.headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(evil).await.is_err());

    let mut req = url.clone().into_client_request().unwrap();
    req.headers_mut().insert("cookie", cookie.parse().unwrap());
    req.headers_mut()
        .insert("origin", format!("https://{addr}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();

    let snapshot = next_json(&mut ws).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["revision"], 1);
    assert_eq!(snapshot["entities"][0]["id"], entity.id.as_str());

    ws.send(Message::Text(
        json!({"type": "subscribe", "entities": [entity.id]}).to_string().into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "snapshot");

    t.state
        .hub
        .send(Update::SetState {
            entity: entity.id.clone(),
            state: json!(22),
            available: true,
            cause: None,
            depth: 0,
        })
        .await
        .unwrap();
    let event = next_json(&mut ws).await;
    assert_eq!(event["type"], "event");
    assert_eq!(event["revision"], 2);
    assert_eq!(event["event"]["type"], "state.changed");
    assert_eq!(event["event"]["data"]["new"]["state"], 22);
}

#[tokio::test]
async fn websocket_accepts_bearer_without_origin() {
    let t = setup().await;
    let (_, secret) = auth::create_token(&t.state.pool, 2, "ws").await.unwrap();
    let addr = serve(t.router.clone()).await;
    let mut req = format!("ws://{addr}/api/v1/ws").into_client_request().unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {secret}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "snapshot");
}
