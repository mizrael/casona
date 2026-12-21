use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use casona::app::AppState;
use casona::auth::{self, Role};
use casona::automations::{Automations, engine};
use casona::logs::Logs;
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
    let automations = Automations::load(pool.clone()).await.unwrap();
    let (dispatcher, rx) = engine::channel();
    let hub = Hub::spawn(vec![dispatcher, history::spawn_writer(pool.clone()).0]);
    engine::spawn(rx, automations.subscribe(), hub.clone(), None);
    let state = AppState::new(pool.clone(), hub, automations, Logs::spawn(pool.clone()));
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    auth::create_user(&pool, "bob", "bob-password-12".into(), Role::User)
        .await
        .unwrap();
    let router = api::router(state.clone(), false, None);
    TestHub {
        state,
        router,
        _dir: dir,
    }
}

const HOST: &str = "hub.test";
const ORIGIN: &str = "https://hub.test";

async fn call(
    router: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value, Option<String>) {
    send(router, method, uri, auth, body, Some(ORIGIN)).await
}

async fn send(
    router: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    body: Option<Value>,
    origin: Option<&str>,
) -> (StatusCode, Value, Option<String>) {
    let mut req = Request::builder().method(method).uri(uri).header(header::HOST, HOST);
    if let Some(origin) = origin {
        req = req.header(header::ORIGIN, origin);
    }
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
        room: None,
        display_type: None,
        icon: None,
        model: None,
        manufacturer: None,
        parent: None,
        available: true,
        enabled: true,
        always_on: false,
    };
    let entity = Entity {
        id: entity_id(&id, "temperature"),
        device: id,
        key: "temperature".into(),
        kind: Kind::Sensor,
        name: "Temperature".into(),
        state: json!(20.5),
        unit: Some("°C".into()),
        modes: None,
        sources: None,
        risky: false,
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
async fn voice_restricts_the_speech_destination_not_the_browser() {
    let t = setup().await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let router = t
        .router
        .clone()
        .layer(axum::Extension(axum::extract::ConnectInfo(
            "203.0.113.7:50000".parse::<SocketAddr>().unwrap(),
        )))
        .layer(tower_http::set_header::SetRequestHeaderLayer::overriding(
            header::HeaderName::from_static("x-forwarded-for"),
            header::HeaderValue::from_static("203.0.113.8"),
        ));
    let path = "/api/v1/assistant/settings";
    let settings = json!({"origin":"https://homeserver.invalid:8443","ip":"192.168.40.10","language":"it"});
    let status = "/api/v1/assistant/status";
    assert_eq!(
        call(&router, "GET", status, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&router, "GET", status, Some(&bob), None).await.1,
        json!({"online":false})
    );
    assert_eq!(
        call(&router, "GET", path, Some(&bob), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&router, "PUT", path, Some(&bob), Some(settings.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    for (field, value) in [
        ("ip", "169.254.1.1"),
        ("ip", "127.0.0.1"),
        ("ip", "100.64.1.2"),
        ("ip", "8.8.8.8"),
        ("origin", "https://192.168.40.12"),
        ("origin", "http://homeserver.invalid"),
        ("origin", "https://user@homeserver.invalid"),
        ("origin", "https://homeserver.invalid/path"),
    ] {
        let mut invalid = settings.clone();
        invalid[field] = json!(value);
        assert_eq!(
            call(&router, "PUT", path, Some(&admin), Some(invalid)).await.0,
            StatusCode::BAD_REQUEST,
            "{value}"
        );
    }
    let audio = async |path: &str, cookie: &str, origin: &str, bytes: Vec<u8>| {
        let req = Request::post(path)
            .header(header::HOST, HOST)
            .header(header::ORIGIN, origin)
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "audio/wav")
            .body(Body::from(bytes))
            .unwrap();
        router.clone().oneshot(req).await.unwrap().status()
    };
    let test = "/api/v1/assistant/transcribe";
    assert_eq!(audio(test, &bob, ORIGIN, wav(2)).await, StatusCode::FORBIDDEN);
    assert_eq!(
        call(&router, "POST", test, Some(&admin), Some(json!({"text":"play radio"})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    for (route, caller) in [("/api/v1/assistant/utterances", &bob), (test, &admin)] {
        assert_eq!(audio(route, "", ORIGIN, wav(2)).await, StatusCode::UNAUTHORIZED);
        assert_eq!(
            audio(route, caller, "https://other.invalid", wav(2)).await,
            StatusCode::FORBIDDEN
        );
        let mut stereo = wav(4);
        stereo[22] = 2;
        for invalid in [
            vec![0; 32],
            stereo,
            wav(0),
            wav(3),
            wav(320_002),
            vec![0; 512 * 1024 + 1],
        ] {
            assert_eq!(audio(route, caller, ORIGIN, invalid).await, StatusCode::BAD_REQUEST);
        }
        assert_eq!(
            audio(route, caller, ORIGIN, wav(320_000)).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
    assert_eq!(
        call(&router, "PUT", path, Some(&admin), Some(settings)).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, status, _) = call(&router, "GET", path, Some(&admin), None).await;
    assert_eq!(status["approved"], true);
    assert_eq!(status["online"], false);
}

fn wav(bytes: u32) -> Vec<u8> {
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(16_000_u32.to_le_bytes());
    wav.extend(32_000_u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(44 + bytes as usize, 0);
    wav
}

#[tokio::test]
async fn voice_typed_fallback_limits_requests_per_user_not_per_session() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let other = login(&t.router, "bob", "bob-password-12").await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let uri = "/api/v1/assistant/utterances";
    let ask = async |who: &str, text: &str| call(&t.router, "POST", uri, Some(who), Some(json!({"text":text}))).await;
    assert_eq!(ask(&bob, " ").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(ask(&bob, &"a".repeat(1025)).await.0, StatusCode::BAD_REQUEST);
    for _ in 0..10 {
        assert_eq!(ask(&bob, "make it cozy").await.1["outcome"], "unrecognized");
    }
    assert_eq!(ask(&other, "make it cozy").await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ask(&admin, "make it cozy").await.0, StatusCode::OK);
    let (_, stats, _) = call(&t.router, "GET", "/api/v1/assistant/settings", Some(&admin), None).await;
    assert!(stats["route"]["p95"].is_number());
    assert!(stats["speech"].is_null());
    assert!(!stats.to_string().contains("cozy"));
}

#[tokio::test]
async fn login_sets_hardened_cookie_and_logout_revokes_it() {
    let t = setup().await;
    let req = Request::post("/api/v1/auth/login")
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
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
async fn profile_sets_language_and_password_change_needs_the_current_one() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let other = login(&t.router, "bob", "bob-password-12").await;
    let (_, me, _) = call(&t.router, "GET", "/api/v1/auth/me", Some(&bob), None).await;
    assert_eq!(me["lang"], Value::Null);

    let (status, me, _) = call(
        &t.router,
        "PATCH",
        "/api/v1/auth/me",
        Some(&bob),
        Some(json!({"lang": "it"})),
    )
    .await;
    assert_eq!((status, me["lang"].as_str()), (StatusCode::OK, Some("it")));
    for bad in [
        json!({"lang": "de"}),
        json!({"password": "new-password-123"}),
        json!({"password": "short", "current_password": "bob-password-12"}),
        json!({"role": "admin"}),
    ] {
        let (status, _, _) = call(&t.router, "PATCH", "/api/v1/auth/me", Some(&bob), Some(bad.clone())).await;
        assert!(status.is_client_error() && status != StatusCode::FORBIDDEN, "{bad}");
    }
    let wrong = json!({"password": "new-password-123", "current_password": "nope-nope-nope"});
    let (status, _, _) = call(&t.router, "PATCH", "/api/v1/auth/me", Some(&bob), Some(wrong)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let change = json!({"password": "new-password-123", "current_password": "bob-password-12"});
    let (status, me, _) = call(&t.router, "PATCH", "/api/v1/auth/me", Some(&bob), Some(change)).await;
    assert_eq!((status, me["lang"].as_str()), (StatusCode::OK, Some("it")));
    assert_eq!(
        call(&t.router, "GET", "/api/v1/auth/me", Some(&bob), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(&t.router, "GET", "/api/v1/auth/me", Some(&other), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    login(&t.router, "bob", "new-password-123").await;
    let (_, users, _) = call(
        &t.router,
        "GET",
        "/api/v1/users",
        Some(&login(&t.router, "admin", "admin-password-1").await),
        None,
    )
    .await;
    assert_eq!(users[1]["lang"], "it");
}

#[tokio::test]
async fn cookie_mutations_require_same_origin() {
    let t = setup().await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let tokens = "/api/v1/tokens";
    for origin in [
        Some("https://evil.example"),
        Some("https://sub.hub.test"),
        Some("http://hub.test"),
        None,
    ] {
        let (status, _, _) = send(
            &t.router,
            "POST",
            tokens,
            Some(&admin),
            Some(json!({"name": "a"})),
            origin,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin:?}");
    }
    let (status, created, _) = call(&t.router, "POST", tokens, Some(&admin), Some(json!({"name": "b"}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let secret = created["secret"].as_str().unwrap();
    let (status, _, _) = send(
        &t.router,
        "POST",
        tokens,
        Some(secret),
        Some(json!({"name": "c"})),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let mixed = Request::post("/api/v1/auth/logout")
        .header(header::HOST, HOST)
        .header(header::AUTHORIZATION, format!("Bearer {secret}"))
        .header(header::COOKIE, &admin)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        t.router.clone().oneshot(mixed).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let (status, _, _) = send(
        &t.router,
        "GET",
        tokens,
        Some(&admin),
        None,
        Some("https://evil.example"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let creds = json!({"name": "bob", "password": "bob-password-12"});
    let (status, _, cookie) = send(&t.router, "POST", "/api/v1/auth/login", None, Some(creds), None).await;
    assert_eq!((status, cookie), (StatusCode::FORBIDDEN, None));
    let (status, _, _) = send(&t.router, "POST", "/api/v1/auth/logout", Some(&admin), None, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = call(&t.router, "GET", "/api/v1/auth/me", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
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
async fn device_labels_rename_and_move_and_survive_plugin_updates() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let entity = add_device(&t.state.hub).await;
    let (_, kitchen, _) = call(
        &t.router,
        "POST",
        "/api/v1/rooms",
        Some(&admin),
        Some(json!({ "name": "Kitchen", "icon": "kitchen" })),
    )
    .await;
    let uri = format!("/api/v1/devices/{}", entity.device);
    let patch = json!({ "name": " Heater ", "room": kitchen["id"], "display_type": "plug", "icon": "moon" });

    assert_eq!(
        call(&t.router, "PATCH", &uri, Some(&bob), Some(patch.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    for bad in [
        json!({ "name": "" }),
        json!({ "name": "x".repeat(65) }),
        json!({ "room": 999 }),
        json!({ "room": "Kitchen" }),
        json!({ "display_type": "dimmer" }),
        json!({ "icon": "unknown" }),
        json!({ "colour": "red" }),
    ] {
        assert!(
            call(&t.router, "PATCH", &uri, Some(&admin), Some(bad))
                .await
                .0
                .is_client_error()
        );
    }
    let (status, got, _) = call(&t.router, "PATCH", &uri, Some(&admin), Some(patch)).await;
    assert_eq!(
        (status, got["name"].clone(), got["room"].clone()),
        (StatusCode::OK, json!("Heater"), kitchen["id"].clone())
    );

    let mut device = t.state.hub.read(|s| s.devices[&entity.device].clone());
    assert_eq!(got["display_type"], "plug");
    assert_eq!(got["icon"], "moon");
    device.name = "Living room".into();
    device.room = None;
    device.display_type = None;
    device.icon = None;
    device.model = Some("refreshed".into());
    t.state
        .hub
        .send(Update::UpsertDevice {
            device,
            entities: vec![entity.clone()],
        })
        .await
        .unwrap();
    let mut got = Value::Null;
    for _ in 0..100 {
        got = call(&t.router, "GET", &uri, Some(&bob), None).await.1;
        if got["model"] == "refreshed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(got["model"], "refreshed");
    assert_eq!(got["display_type"], "plug");
    assert_eq!(got["icon"], "moon");
    assert_eq!(
        (got["name"].clone(), got["room"].clone()),
        (json!("Heater"), kitchen["id"].clone())
    );

    call(&t.router, "PATCH", &uri, Some(&admin), Some(json!({ "room": null }))).await;
    let hub = Hub::spawn(Vec::new());
    api::devices::load_labels(&t.state.pool, &hub).await.unwrap();
    add_device(&hub).await;
    let device = hub.read(|s| s.devices[&entity.device].clone());
    assert_eq!((device.name.as_str(), device.room), ("Heater", None));
    assert_eq!(json!(device.display_type), "plug");
    assert_eq!(json!(device.icon), "moon");
    let (_, reset, _) = call(&t.router, "PATCH", &uri, Some(&admin), Some(json!({ "icon": null }))).await;
    assert_eq!(reset["display_type"], "plug");
    assert!(reset["icon"].is_null());
    let (_, reset, _) = call(
        &t.router,
        "PATCH",
        &uri,
        Some(&admin),
        Some(json!({ "display_type": null })),
    )
    .await;
    assert!(reset["display_type"].is_null());
    assert_eq!(reset["name"], "Heater");
}

#[tokio::test]
async fn rooms_are_admin_only_bounded_and_deleting_one_clears_its_devices() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let entity = add_device(&t.state.hub).await;
    let new = |name: &str| json!({ "name": name, "icon": "other" });

    assert_eq!(
        call(&t.router, "POST", "/api/v1/rooms", Some(&bob), Some(new("A")))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, a, _) = call(&t.router, "POST", "/api/v1/rooms", Some(&admin), Some(new("Attic"))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, b, _) = call(&t.router, "POST", "/api/v1/rooms", Some(&admin), Some(new("Basement"))).await;
    for (body, want) in [
        (new("attic"), StatusCode::CONFLICT),
        (new(" "), StatusCode::BAD_REQUEST),
        (
            json!({ "name": "X", "icon": "castle" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        assert_eq!(
            call(&t.router, "POST", "/api/v1/rooms", Some(&admin), Some(body))
                .await
                .0,
            want
        );
    }
    let uri = |r: &Value| format!("/api/v1/rooms/{}", r["id"]);
    let (status, renamed, _) = call(
        &t.router,
        "PATCH",
        &uri(&a),
        Some(&admin),
        Some(json!({ "name": "Loft", "icon": "kids" })),
    )
    .await;
    assert_eq!(
        (status, renamed["name"].clone(), renamed["icon"].clone()),
        (StatusCode::OK, json!("Loft"), json!("kids"))
    );

    let order = json!({ "ids": [b["id"], a["id"]] });
    assert_eq!(
        call(
            &t.router,
            "PUT",
            "/api/v1/rooms/order",
            Some(&admin),
            Some(json!({ "ids": [b["id"]] }))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/rooms/order", Some(&admin), Some(order))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (_, list, _) = call(&t.router, "GET", "/api/v1/rooms", Some(&bob), None).await;
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Basement", "Loft"]);

    let device = format!("/api/v1/devices/{}", entity.device);
    call(
        &t.router,
        "PATCH",
        &device,
        Some(&admin),
        Some(json!({ "room": b["id"] })),
    )
    .await;
    assert_eq!(
        call(&t.router, "DELETE", &uri(&b), Some(&admin), None).await.0,
        StatusCode::NO_CONTENT
    );
    let mut room = Value::Null;
    for _ in 0..100 {
        room = call(&t.router, "GET", &device, Some(&bob), None).await.1["room"].clone();
        if room.is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(room.is_null());
    let (label,): (Option<i64>,) = sqlx::query_as("SELECT room FROM device_labels WHERE id = ?")
        .bind(&entity.device)
        .fetch_one(&t.state.pool)
        .await
        .unwrap();
    assert_eq!(label, None);
    assert_eq!(
        call(&t.router, "DELETE", &uri(&b), Some(&admin), None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn metrics_history_changes_require_admin_and_confirmation_and_leave_hub_data_alone() {
    let mut t = setup().await;
    t.state.metric_store = Some(casona::metric_history::MetricStore::open(t._dir.path()).await.unwrap());
    let router = api::router(t.state.clone(), false, None);
    let admin = login(&router, "admin", "admin-password-1").await;
    let bob = login(&router, "bob", "bob-password-12").await;
    let entity = add_device(&t.state.hub).await;
    let energy = json!({ "name": "Energy" });
    call(&router, "POST", "/api/v1/dashboards", Some(&admin), Some(energy)).await;
    let storage = "/api/v1/system/metrics/storage";
    let purge = "/api/v1/system/metrics/purge";
    assert_eq!(
        call(&router, "GET", storage, Some(&bob), None).await.0,
        StatusCode::FORBIDDEN
    );
    for (method, url) in [("PUT", storage), ("POST", purge)] {
        let body = |confirm: bool| {
            if method == "PUT" {
                json!({"days":1,"confirm":confirm})
            } else {
                json!({"confirm":confirm})
            }
        };
        assert_eq!(
            call(&router, method, url, Some(&bob), Some(body(true))).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(&router, method, url, Some(&admin), Some(body(false))).await.0,
            StatusCode::BAD_REQUEST
        );
        let (status, usage, _) = call(&router, method, url, Some(&admin), Some(body(true))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(usage["days"], 1);
    }
    assert!(t.state.hub.read(|s| s.entities.contains_key(&entity.id)));
    assert_eq!(
        call(&router, "GET", "/api/v1/dashboards", Some(&bob), None).await.1[0]["name"],
        "Energy"
    );
    let (_, data, _) = call(&router, "GET", "/api/v1/system/metrics?range=600", Some(&admin), None).await;
    assert_eq!(data["history"]["step_ms"], 30_000);
    assert_eq!(data["history"]["series"], json!([]));
    assert_eq!(
        call(&router, "GET", "/api/v1/system/metrics?range=42", Some(&admin), None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn system_metrics_and_widget_sources_are_private() {
    let t = setup().await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let metrics = "/api/v1/system/metrics";
    assert_eq!(
        call(&t.router, "GET", metrics, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&t.router, "GET", metrics, Some(&bob), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, snapshot, _) = call(&t.router, "GET", metrics, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(snapshot["core"].is_object());
    let board = json!({ "name": "System" });
    let (_, board, _) = call(&t.router, "POST", "/api/v1/dashboards", Some(&admin), Some(board)).await;
    let widgets = &format!("/api/v1/dashboards/{}/widgets", board["id"]);
    let source = json!({"plugin":"core","key":"cpu_cores"});
    for invalid in [
        json!({"type":"chart","metric":source}),
        json!({"type":"value","metric":source,"room":1}),
        json!({"type":"value","metric":{"plugin":"unknown","key":"cpu_cores"}}),
    ] {
        assert_eq!(
            call(&t.router, "POST", widgets, Some(&admin), Some(invalid)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let body = json!({"type":"value","metric":source,"title":"Private"});
    assert_eq!(
        call(&t.router, "POST", widgets, Some(&admin), Some(body)).await.0,
        StatusCode::CREATED
    );
    let dashboards = "/api/v1/dashboards";
    let (_, list, _) = call(&t.router, "GET", dashboards, Some(&admin), None).await;
    assert_eq!(list[0]["widgets"][0]["metric"], source);
    let (_, list, _) = call(&t.router, "GET", dashboards, Some(&bob), None).await;
    assert_eq!(list[0]["widgets"], json!([]));
}

#[tokio::test]
async fn dashboards_are_admin_only_bounded_and_validated() {
    let t = setup().await;
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let entity = add_device(&t.state.hub).await;

    let (status, list, _) = call(&t.router, "GET", "/api/v1/dashboards", Some(&bob), None).await;
    assert_eq!((status, list), (StatusCode::OK, json!([])));
    assert_eq!(
        call(
            &t.router,
            "POST",
            "/api/v1/dashboards",
            Some(&bob),
            Some(json!({ "name": "X" }))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let mut ids = Vec::new();
    for i in 0..5 {
        let (status, d, _) = call(
            &t.router,
            "POST",
            "/api/v1/dashboards",
            Some(&admin),
            Some(json!({ "name": format!("D{i}") })),
        )
        .await;
        assert_eq!((status, d["home"].clone()), (StatusCode::CREATED, json!(false)));
        ids.push(d["id"].as_i64().unwrap());
    }
    assert_eq!(
        call(
            &t.router,
            "POST",
            "/api/v1/dashboards",
            Some(&admin),
            Some(json!({ "name": "Six" }))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let home = |id: Value| Some(json!({ "dashboard": id }));
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/home", Some(&bob), home(json!(ids[0])))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/home", Some(&admin), home(json!(999)))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert!(
        call(&t.router, "PUT", "/api/v1/home", Some(&admin), Some(json!({})))
            .await
            .0
            .is_client_error()
    );
    let revision = t.state.layout.revision();
    let before = *revision.borrow();
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/home", Some(&admin), home(json!(ids[0])))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let after = *revision.borrow();
    assert!(after > before);
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/home", Some(&admin), home(json!(ids[0])))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(*revision.borrow(), after);
    let homes = |list: &Value| -> Vec<bool> { list.as_array().unwrap().iter().map(|d| d["home"] == true).collect() };
    let (_, list, _) = call(&t.router, "GET", "/api/v1/dashboards", Some(&bob), None).await;
    assert_eq!(homes(&list), [true, false, false, false, false]);
    assert_eq!(
        call(
            &t.router,
            "DELETE",
            &format!("/api/v1/dashboards/{}", ids[0]),
            Some(&admin),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, list, _) = call(&t.router, "GET", "/api/v1/dashboards", Some(&bob), None).await;
    assert_eq!(homes(&list), [false; 4]);
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/home", Some(&admin), home(json!(ids[1])))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&t.router, "PUT", "/api/v1/home", Some(&admin), home(Value::Null))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (_, list, _) = call(&t.router, "GET", "/api/v1/dashboards", Some(&bob), None).await;
    assert_eq!(homes(&list), [false; 4]);

    let board = format!("/api/v1/dashboards/{}", ids[1]);
    let widgets = &format!("{board}/widgets");
    let value = json!({ "type": "value", "entities": [entity.id], "title": "Temp" });
    assert_eq!(
        call(&t.router, "POST", widgets, Some(&bob), Some(value.clone()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    for bad in [
        json!({ "type": "control", "entities": [entity.id] }),
        json!({ "type": "value", "entities": [entity.id], "title": "x".repeat(41) }),
        json!({ "type": "group", "room": 42 }),
        json!({ "type": "value", "entities": [entity.id], "extra": 1 }),
    ] {
        assert!(
            call(&t.router, "POST", widgets, Some(&admin), Some(bad))
                .await
                .0
                .is_client_error()
        );
    }
    let mut created = Vec::new();
    for _ in 0..24 {
        let (status, w, _) = call(&t.router, "POST", widgets, Some(&admin), Some(value.clone())).await;
        assert_eq!(status, StatusCode::CREATED);
        created.push(w["id"].clone());
    }
    assert_eq!(
        call(&t.router, "POST", widgets, Some(&admin), Some(value.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    created.reverse();
    assert_eq!(
        call(
            &t.router,
            "PUT",
            &format!("{board}/order"),
            Some(&admin),
            Some(json!({ "ids": created }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, list, _) = call(&t.router, "GET", "/api/v1/dashboards", Some(&bob), None).await;
    assert_eq!(list[0]["widgets"][0]["id"], created[0]);
    assert_eq!(list[0]["widgets"][0]["entities"], json!([entity.id]));
    assert_eq!(list[0]["widgets"][0]["title"], "Temp");
    assert_eq!(
        call(
            &t.router,
            "DELETE",
            &format!("/api/v1/widgets/{}", created[0]),
            Some(&admin),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );

    let other = format!("/api/v1/dashboards/{}", ids[2]);
    call(
        &t.router,
        "POST",
        &format!("{other}/widgets"),
        Some(&admin),
        Some(value),
    )
    .await;
    assert_eq!(
        call(&t.router, "DELETE", &other, Some(&admin), None).await.0,
        StatusCode::NO_CONTENT
    );
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM widgets WHERE dashboard = ?")
        .bind(ids[2])
        .fetch_one(&t.state.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn spa_is_served_with_fallback_and_api_404s_stay_json() {
    let t = setup().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<!doctype html>app").unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/a.js"), "1").unwrap();
    let router = api::router(t.state.clone(), false, Some(dir.path()));
    let get = |uri: &'static str| {
        let router = router.clone();
        async move {
            router
                .oneshot(Request::get(uri).body(Body::empty()).unwrap())
                .await
                .unwrap()
        }
    };
    let res = get("/automations/new").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
    assert!(
        res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("script-src 'self'")
    );
    let res = get("/assets/a.js").await;
    assert!(
        res.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    for uri in ["/assets/gone.js", "/api/v1/nope"] {
        let res = get(uri).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    }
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
async fn automations_are_admin_only_validated_and_run() {
    let t = setup().await;
    let sensor = add_device(&t.state.hub).await;
    let mut switch = sensor.clone();
    switch.id = entity_id(&sensor.device, "relay");
    switch.key = "relay".into();
    switch.kind = Kind::Switch;
    switch.state = json!(false);
    let device = t.state.hub.read(|s| s.devices[&sensor.device].clone());
    t.state
        .hub
        .send(Update::UpsertDevice {
            device,
            entities: vec![sensor.clone(), switch.clone()],
        })
        .await
        .unwrap();
    while !t.state.hub.read(|s| s.entities.contains_key(&switch.id)) {
        tokio::task::yield_now().await;
    }
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let uri = "/api/v1/automations/ring";
    let body = json!({ "when": { "event": "user.ring" }, "do": [ { "event": "user.rang" } ] });

    for (method, b) in [("GET", None), ("PUT", Some(body.clone())), ("DELETE", None)] {
        assert_eq!(
            call(&t.router, method, uri, Some(&bob), b).await.0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        call(&t.router, "GET", "/api/v1/automations", Some(&bob), None).await.0,
        StatusCode::FORBIDDEN
    );

    let bad = [
        json!({ "when": { "event": "user.ring" }, "do": [ { "event": "user.rang" } ], "mode": "queued" }),
        json!({ "when": { "event": "user.ring" }, "do": [ { "command": "nope.x", "name": "turn_on" } ] }),
        json!({ "when": { "event": "user.ring" }, "do": [ { "command": switch.id, "name": "press" } ] }),
        json!({ "when": { "event": "user.ring" }, "do": [ { "command": sensor.id, "name": "turn_on" } ] }),
        json!({ "when": { "event": "user.ring" }, "do": [ { "command": switch.id, "name": "turn_on", "data": { "x": 1 } } ] }),
    ];
    for b in bad {
        let (status, err, _) = call(&t.router, "PUT", uri, Some(&admin), Some(b.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{b} {err}");
    }
    assert_eq!(
        call(
            &t.router,
            "PUT",
            "/api/v1/automations/Bad",
            Some(&admin),
            Some(body.clone())
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    let ok = json!({ "when": { "event": "user.ring" },
                     "do": [ { "command": switch.id, "name": "turn_on" }, { "event": "user.rang" } ] });
    assert_eq!(
        call(&t.router, "PUT", uri, Some(&admin), Some(ok.clone())).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        call(&t.router, "PUT", uri, Some(&admin), Some(body.clone())).await.0,
        StatusCode::OK
    );
    let (_, list, _) = call(&t.router, "GET", "/api/v1/automations", Some(&admin), None).await;
    assert_eq!(
        list,
        json!([{ "id": "ring", "when": body["when"], "do": body["do"], "enabled": true }])
    );
    let reloaded = Automations::load(t.state.pool.clone()).await.unwrap();
    assert_eq!(reloaded.list().await.len(), 1);

    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/events",
        Some(&bob),
        Some(json!({ "type": "user.ring" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let mut rang = Value::Null;
    for _ in 0..200 {
        let (_, events, _) = call(&t.router, "GET", "/api/v1/events?type=user.rang", Some(&bob), None).await;
        if let Some(e) = events.as_array().and_then(|a| a.first()) {
            rang = e.clone();
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(rang["source"], "automation:ring");
    assert_eq!(rang["depth"], 1);

    let mut off = body.clone();
    off["enabled"] = json!(false);
    assert_eq!(
        call(&t.router, "PUT", uri, Some(&admin), Some(off)).await.0,
        StatusCode::OK
    );
    call(
        &t.router,
        "POST",
        "/api/v1/events",
        Some(&bob),
        Some(json!({ "type": "user.ring" })),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let (_, events, _) = call(&t.router, "GET", "/api/v1/events?type=user.rang", Some(&bob), None).await;
    assert_eq!(events.as_array().unwrap().len(), 1);

    assert_eq!(
        call(&t.router, "DELETE", uri, Some(&admin), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&t.router, "GET", uri, Some(&admin), None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&t.router, "DELETE", uri, Some(&admin), None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn openapi_is_served() {
    let t = setup().await;
    let (status, doc, _) = call(&t.router, "GET", "/api/v1/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(doc["paths"]["/entities/{id}/commands/{name}"]["post"].is_object());
    assert!(doc["paths"]["/automations/{id}"]["put"].is_object());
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
    let notices = next_json(&mut ws).await;
    assert_eq!(
        (&notices["type"], &notices["count"]),
        (&json!("notifications"), &json!(0))
    );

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
    assert_eq!(next_json(&mut ws).await["type"], "notifications");

    let admin = login(&t.router, "admin", "admin-password-1").await;
    call(
        &t.router,
        "POST",
        "/api/v1/rooms",
        Some(&admin),
        Some(json!({ "name": "Hall", "icon": "entrance" })),
    )
    .await;
    assert_eq!(next_json(&mut ws).await, json!({ "type": "layout", "revision": 1 }));
}

#[tokio::test]
async fn setup_forms_keep_the_plugin_property_order() {
    use casona::entries::{Entries, MasterKey};
    use casona::plugins::{Input, Plugins};
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
    let (out_tx, mut out) = mpsc::channel(1024);
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx.clone(), rx, None, logs.clone())
        .await
        .unwrap();
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    let automations = Automations::load(pool.clone()).await.unwrap();
    let router = api::router(
        AppState::new(pool.clone(), hub.clone(), automations, logs).with_plugins(plugins, entries),
        false,
        None,
    );
    let admin = login(&router, "admin", "admin-password-1").await;
    let msg = |topic: &str, payload: String| Input::Message {
        topic: topic.into(),
        payload: payload.into_bytes(),
    };
    let order = ["username", "password", "host", "account"];
    let props = |keys: &[&str]| {
        let body = keys
            .iter()
            .map(|k| format!(r#""{k}":{{"type":"string"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        format!(r#"{{"type":"object","properties":{{{body}}}}}"#)
    };
    let keys = |v: &Value| v["properties"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    tx.send(Input::Connected).await.unwrap();
    tx.send(msg(
        "hub/plugins/esp/manifest",
        format!(r#"{{"version":"1","setup":{}}}"#, props(&order)),
    ))
    .await
    .unwrap();
    tx.send(msg("hub/plugins/esp/status", "online".into())).await.unwrap();

    let mut body = Value::Null;
    for _ in 0..500 {
        body = call(&router, "GET", "/api/v1/plugins", Some(&admin), None).await.1;
        if body[0]["online"] == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(keys(&body[0]["setup"]), order);

    let r = router.clone();
    let a = admin.clone();
    let setup = tokio::spawn(async move {
        call(
            &r,
            "POST",
            "/api/v1/plugins/esp/setup",
            Some(&a),
            Some(json!({"data": {}})),
        )
        .await
    });
    let o = tokio::time::timeout(std::time::Duration::from_secs(5), out.recv())
        .await
        .unwrap()
        .unwrap();
    let id = serde_json::from_slice::<Value>(&o.payload).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let reversed: Vec<&str> = order.iter().rev().copied().collect();
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{id}"),
        format!(r#"{{"type":"form","schema":{},"context":null}}"#, props(&reversed)),
    ))
    .await
    .unwrap();
    let (status, body, _) = setup.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(keys(&body["schema"]), reversed);
}

#[tokio::test]
async fn setup_wizard_creates_an_entry_and_commands_reach_the_plugin() {
    use casona::entries::{Entries, MasterKey};
    use casona::plugins::{Input, Plugins};
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
    let (out_tx, mut out) = mpsc::channel(1024);
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx.clone(), rx, None, logs.clone())
        .await
        .unwrap();
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    let automations = Automations::load(pool.clone()).await.unwrap();
    let router = api::router(
        AppState::new(pool.clone(), hub.clone(), automations, logs).with_plugins(plugins, entries),
        false,
        None,
    );
    let admin = login(&router, "admin", "admin-password-1").await;
    let msg = |topic: &str, payload: Value| Input::Message {
        topic: topic.into(),
        payload: match payload {
            Value::String(s) => s.into_bytes(),
            v => v.to_string().into_bytes(),
        },
    };
    tx.send(Input::Connected).await.unwrap();
    tx.send(msg(
        "hub/plugins/esp/manifest",
        json!({"version": "1", "setup": {"type": "object", "required": ["host"]}}),
    ))
    .await
    .unwrap();
    tx.send(msg("hub/plugins/esp/status", json!("online"))).await.unwrap();

    let (status, _, _) = call(
        &router,
        "POST",
        "/api/v1/plugins/esp/setup",
        Some(&admin),
        Some(json!({"data": {}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let r = router.clone();
    let a = admin.clone();
    let setup = tokio::spawn(async move {
        call(
            &r,
            "POST",
            "/api/v1/plugins/esp/setup",
            Some(&a),
            Some(json!({"data": {"host": "h"}})),
        )
        .await
    });
    let next = async |out: &mut mpsc::Receiver<casona::plugins::Outgoing>| -> Value {
        let o = tokio::time::timeout(std::time::Duration::from_secs(5), out.recv())
            .await
            .unwrap()
            .unwrap();
        serde_json::from_slice(&o.payload).unwrap()
    };
    let req = next(&mut out).await;
    assert_eq!(req["context"], Value::Null);
    let id = req["id"].as_str().unwrap();
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{id}"),
        json!({"type": "form", "schema": {"type": "object", "required": ["pin"]}, "context": {"step": 2}}),
    ))
    .await
    .unwrap();
    let (status, body, _) = setup.await.unwrap();
    assert_eq!((status, body["type"].as_str()), (StatusCode::OK, Some("form")));
    let flow = format!("/api/v1/setup/{}", body["flow"].as_str().unwrap());

    let (status, _, _) = call(&router, "POST", &flow, Some(&admin), Some(json!({"data": {}}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let r = router.clone();
    let a = admin.clone();
    let f = flow.clone();
    let setup = tokio::spawn(async move { call(&r, "POST", &f, Some(&a), Some(json!({"data": {"pin": "1"}}))).await });
    let id = next(&mut out).await["id"].as_str().unwrap().to_owned();
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{id}"),
        json!({"type": "done", "title": "Node", "data": {"host": "elsewhere"}}),
    ))
    .await
    .unwrap();
    assert_eq!(setup.await.unwrap().0, StatusCode::UNPROCESSABLE_ENTITY);

    let r = router.clone();
    let a = admin.clone();
    let f = flow.clone();
    let setup = tokio::spawn(async move { call(&r, "POST", &f, Some(&a), Some(json!({"data": {"pin": "1"}}))).await });
    let req = next(&mut out).await;
    assert_eq!(req["context"], json!({"step": 2}));
    let id = req["id"].as_str().unwrap();
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{id}"),
        json!({"type": "done", "title": "Node", "data": {"host": "h"}}),
    ))
    .await
    .unwrap();
    let (status, body, _) = setup.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    let entry = body["entry"]["id"].as_str().unwrap().to_owned();
    let (status, _, _) = call(
        &router,
        "POST",
        &flow,
        Some(&admin),
        Some(json!({"data": {"pin": "1"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let start = next(&mut out).await;
    let start_id = start["id"].as_str().unwrap();
    tx.send(msg(
        "hub/plugins/esp/devices",
        json!({"entry": entry, "request": start_id, "devices": [{"key": "aa", "name": "Node",
            "entities": [{"key": "relay", "kind": "switch", "name": "Relay"}]}]}),
    ))
    .await
    .unwrap();
    tx.send(msg(&format!("hub/plugins/esp/reply/{start_id}"), json!({"type": "ok"})))
        .await
        .unwrap();
    let relay = entity_id(&device_id(&entry, "aa"), "relay");
    for _ in 0..500 {
        if hub.read(|s| s.entities.contains_key(&relay)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let r = router.clone();
    let a = admin.clone();
    let uri = format!("/api/v1/entities/{relay}/commands/turn_on");
    let command = tokio::spawn(async move { call(&r, "POST", &uri, Some(&a), Some(json!({}))).await });
    let req = next(&mut out).await;
    let id = req["id"].as_str().unwrap();
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{id}"),
        json!({"type": "error", "message": "relay stuck"}),
    ))
    .await
    .unwrap();
    let (status, body, _) = command.await.unwrap();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "relay stuck");

    let (status, body, _) = call(&router, "GET", "/api/v1/entries", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["status"], "ready");
    assert!(!body.to_string().contains("\"h\""));

    let r = router.clone();
    let a = admin.clone();
    let setup = tokio::spawn(async move {
        call(
            &r,
            "POST",
            "/api/v1/plugins/esp/setup",
            Some(&a),
            Some(json!({"data": {"host": "h2"}})),
        )
        .await
    });
    let id = next(&mut out).await["id"].as_str().unwrap().to_owned();
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{id}"),
        json!({"type": "error", "message": "Sign-in refused for alice@example.com"}),
    ))
    .await
    .unwrap();
    let (status, body, _) = setup.await.unwrap();
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("Message withheld"))
    );

    auth::create_user(&pool, "bob", "bob-password-12".into(), Role::User)
        .await
        .unwrap();
    let bob = login(&router, "bob", "bob-password-12").await;
    let (status, _, _) = call(&router, "GET", "/api/v1/logs", Some(&bob), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let mut messages = Vec::new();
    let mut ids = Vec::new();
    for _ in 0..100 {
        let (status, body, _) = call(
            &router,
            "GET",
            "/api/v1/logs?plugin=esp&level=error",
            Some(&admin),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        messages = body
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["message"].as_str().unwrap().to_owned())
            .collect();
        ids = body
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_i64().unwrap())
            .collect();
        if messages.len() == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        messages,
        ["Message withheld", "Command turn_on failed on Node: relay stuck"]
    );

    let uri = format!("/api/v1/logs/{}", ids[1]);
    let (status, _, _) = call(&router, "GET", &uri, Some(&bob), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body, _) = call(&router, "GET", &uri, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["device_name"], "Node");
    assert_eq!(body["entry_name"], "Node");
    assert_eq!(
        body["details"],
        json!({"command": "turn_on", "args": {}, "source": body["details"]["source"]})
    );
    let related: Vec<&str> = body["related"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["message"].as_str().unwrap())
        .collect();
    assert!(related.contains(&"Connection started"), "{related:?}");
    assert!(!body.to_string().contains("alice@example.com"));
    let (status, _, _) = call(&router, "GET", "/api/v1/logs/999999", Some(&admin), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let device = format!("/api/v1/devices/{}", device_id(&entry, "aa"));
    let command = format!("/api/v1/entities/{relay}/commands/turn_on");
    let off = Some(json!({"enabled": false}));
    let (status, _, _) = call(&router, "PATCH", &device, Some(&bob), off.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body, _) = call(&router, "PATCH", &device, Some(&admin), off.clone()).await;
    assert_eq!(
        (status, &body["enabled"], &body["available"]),
        (StatusCode::OK, &json!(false), &json!(false))
    );
    let (status, _, _) = call(&router, "POST", &command, Some(&admin), Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _, _) = call(&router, "PATCH", &device, Some(&admin), Some(json!({"enabled": true}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(next(&mut out).await["entry"], json!(entry));
    let always = Some(json!({"always_on": true}));
    let (status, _, _) = call(&router, "PATCH", &device, Some(&bob), always.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body, _) = call(&router, "PATCH", &device, Some(&admin), always).await;
    assert_eq!((status, &body["always_on"]), (StatusCode::OK, &json!(true)));
    let (_, body, _) = call(&router, "PATCH", &device, Some(&admin), Some(json!({"name": "Node"}))).await;
    assert_eq!(body["always_on"], json!(true));

    let (status, _, _) = call(&router, "PATCH", "/api/v1/plugins/nope", Some(&admin), off.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(&router, "PATCH", "/api/v1/plugins/esp", Some(&bob), off.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body, _) = call(&router, "PATCH", "/api/v1/plugins/esp", Some(&admin), off).await;
    assert_eq!((status, &body["enabled"]), (StatusCode::OK, &json!(false)));
    let (_, body, _) = call(&router, "GET", "/api/v1/entries", Some(&admin), None).await;
    assert_eq!(body[0]["status"], "off");
    let (status, _, _) = call(
        &router,
        "POST",
        "/api/v1/plugins/esp/setup",
        Some(&admin),
        Some(json!({"data": {"host": "h3"}})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _, _) = call(
        &router,
        "PATCH",
        "/api/v1/plugins/esp",
        Some(&admin),
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    loop {
        let req = next(&mut out).await;
        if req["data"].is_object() {
            assert_eq!(req["entry"], json!(entry));
            break;
        }
    }
}

#[tokio::test]
async fn found_items_are_admin_only_prefill_setup_and_stay_hidden_once_ignored() {
    use casona::entries::{Entries, MasterKey};
    use casona::found::Found;
    use casona::plugins::{Input, Plugins};
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
    let (out_tx, mut out) = mpsc::channel(1024);
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx.clone(), rx, None, logs.clone())
        .await
        .unwrap();
    let (found_tx, found_rx) = mpsc::channel(16);
    let found = Found::spawn(pool.clone(), hub.clone(), plugins.clone(), found_rx);
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    auth::create_user(&pool, "bob", "bob-password-12".into(), Role::User)
        .await
        .unwrap();
    let automations = Automations::load(pool.clone()).await.unwrap();
    let router = api::router(
        AppState::new(pool.clone(), hub.clone(), automations, logs)
            .with_plugins(plugins, entries)
            .with_found(found),
        false,
        None,
    );
    let admin = login(&router, "admin", "admin-password-1").await;
    let bob = login(&router, "bob", "bob-password-12").await;
    let msg = |topic: &str, payload: Value| Input::Message {
        topic: topic.into(),
        payload: match payload {
            Value::String(s) => s.into_bytes(),
            v => v.to_string().into_bytes(),
        },
    };
    let announce = |name: &str, mac: &str, ip: &str| {
        json!({"source": "esphome", "address": ip, "name": name, "id": mac})
            .to_string()
            .into_bytes()
    };
    found_tx
        .send(announce("Kitchen", "00:00:5e:00:53:01", "10.0.0.5"))
        .await
        .unwrap();
    found_tx
        .send(announce("Porch", "00:00:5e:00:53:02", "10.0.0.6"))
        .await
        .unwrap();
    found_tx.send(b"{\"source\":\"esphome\"}".to_vec()).await.unwrap();

    let list = async || call(&router, "GET", "/api/v1/found", Some(&admin), None).await.1;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(list().await, json!([]));

    tx.send(Input::Connected).await.unwrap();
    tx.send(msg(
        "hub/plugins/esphome/manifest",
        json!({"version": "1", "setup": {"type": "object", "required": ["host", "encryption_key"]}}),
    ))
    .await
    .unwrap();
    tx.send(msg("hub/plugins/esphome/status", json!("online")))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let items = list().await;
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[0]["name"], "Kitchen");
    assert_eq!(items[0]["prefill"], json!({"host": "10.0.0.5"}));
    assert!(items[0].get("ident").is_none());
    let kitchen = items[0]["id"].as_i64().unwrap();
    let porch = items[1]["id"].as_i64().unwrap();

    let (status, _, _) = call(&router, "GET", "/api/v1/found", Some(&bob), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let ignore = format!("/api/v1/found/{porch}/ignore");
    let (status, _, _) = call(&router, "POST", &ignore, Some(&bob), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = call(&router, "POST", &ignore, Some(&admin), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    found_tx
        .send(announce("Porch", "00:00:5e:00:53:02", "10.0.0.6"))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(list().await.as_array().unwrap().len(), 1);

    let (status, _, _) = call(
        &router,
        "POST",
        "/api/v1/plugins/esphome/setup",
        Some(&admin),
        Some(json!({"data": {"encryption_key": "k"}, "found": porch})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = call(
        &router,
        "POST",
        "/api/v1/plugins/esphome/setup",
        Some(&admin),
        Some(json!({"data": {"encryption_key": "k"}, "found": kitchen, "address": "10.0.0.9"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let r = router.clone();
    let a = admin.clone();
    let setup = tokio::spawn(async move {
        call(
            &r,
            "POST",
            "/api/v1/plugins/esphome/setup",
            Some(&a),
            Some(json!({"data": {"host": "10.9.9.9", "encryption_key": "k"}, "found": kitchen, "address": "10.0.0.5"})),
        )
        .await
    });
    let o = tokio::time::timeout(std::time::Duration::from_secs(5), out.recv())
        .await
        .unwrap()
        .unwrap();
    let req: Value = serde_json::from_slice(&o.payload).unwrap();
    assert_eq!(req["data"], json!({"host": "10.0.0.5", "encryption_key": "k"}));
    let id = req["id"].as_str().unwrap();
    tx.send(msg(
        &format!("hub/plugins/esphome/reply/{id}"),
        json!({"type": "done", "title": "Kitchen", "data": {"host": "10.0.0.5"}}),
    ))
    .await
    .unwrap();
    let (status, _, _) = setup.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list().await, json!([]));
}

#[tokio::test]
async fn oauth_setup_uses_a_single_use_state_bound_to_the_session() {
    use casona::entries::{Entries, MasterKey};
    use casona::plugins::{Input, Plugins};
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
    let (out_tx, mut out) = mpsc::channel(1024);
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx.clone(), rx, None, logs.clone())
        .await
        .unwrap();
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    let automations = Automations::load(pool.clone()).await.unwrap();
    let state = AppState::new(pool.clone(), hub.clone(), automations, logs).with_plugins(plugins, entries);
    let router = api::router(state.clone(), false, None);
    let admin = login(&router, "admin", "admin-password-1").await;
    let other = login(&router, "admin", "admin-password-1").await;
    let msg = |topic: &str, payload: Value| Input::Message {
        topic: topic.into(),
        payload: match payload {
            Value::String(s) => s.into_bytes(),
            v => v.to_string().into_bytes(),
        },
    };
    tx.send(Input::Connected).await.unwrap();
    tx.send(msg(
        "hub/plugins/res/manifest",
        json!({"version": "1", "setup": {"type": "object"}, "oauth": {"portal": "https://portal.test"}}),
    ))
    .await
    .unwrap();
    tx.send(msg("hub/plugins/res/status", json!("online"))).await.unwrap();
    let next = async |out: &mut mpsc::Receiver<casona::plugins::Outgoing>| -> Value {
        let o = tokio::time::timeout(std::time::Duration::from_secs(5), out.recv())
            .await
            .unwrap()
            .unwrap();
        serde_json::from_slice(&o.payload).unwrap()
    };
    let answer = async |router: &Router,
                        out: &mut mpsc::Receiver<casona::plugins::Outgoing>,
                        uri: &str,
                        auth: &str,
                        data: Value,
                        reply: Value|
           -> (Value, StatusCode, Value) {
        let (r, a, u) = (router.clone(), auth.to_owned(), uri.to_owned());
        let call = tokio::spawn(async move { call(&r, "POST", &u, Some(&a), Some(json!({ "data": data }))).await });
        let req = next(out).await;
        let id = req["id"].as_str().unwrap();
        tx.send(msg(&format!("hub/plugins/res/reply/{id}"), reply))
            .await
            .unwrap();
        let (status, body, _) = call.await.unwrap();
        (req, status, body)
    };
    let callback = async |query: &str| -> (StatusCode, Option<String>) {
        let req = Request::builder()
            .uri(format!("/api/v1/setup/callback?{query}"))
            .header(header::HOST, HOST)
            .body(Body::empty())
            .unwrap();
        let res = router.clone().oneshot(req).await.unwrap();
        let location = res
            .headers()
            .get(header::LOCATION)
            .map(|l| l.to_str().unwrap().to_owned());
        (res.status(), location)
    };

    let (_, body, _) = call(&router, "GET", "/api/v1/plugins", Some(&admin), None).await;
    assert_eq!(body[0]["oauth_portal"], "https://portal.test");

    let (_, status, _) = answer(
        &router,
        &mut out,
        "/api/v1/plugins/res/setup",
        &admin,
        json!({}),
        json!({"type": "redirect", "url": "http://auth.test/authorize", "context": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (req, status, body) = answer(
        &router,
        &mut out,
        "/api/v1/plugins/res/setup",
        &admin,
        json!({}),
        json!({"type": "redirect", "url": "https://auth.test/authorize?client_id=k&state=evil", "context": {"secret": "s"}}),
    )
    .await;
    assert_eq!(req["callback"], "https://hub.test/api/v1/setup/callback");
    assert_eq!((status, body["type"].as_str()), (StatusCode::OK, Some("redirect")));
    let url = url::Url::parse(body["url"].as_str().unwrap()).unwrap();
    let states: Vec<String> = url
        .query_pairs()
        .filter(|(k, _)| k == "state")
        .map(|(_, v)| v.into_owned())
        .collect();
    assert_eq!(states.len(), 1);
    assert_ne!(states[0], "evil");
    assert!(url.query_pairs().any(|(k, v)| k == "client_id" && v == "k"));
    assert!(!body.to_string().contains("secret"));
    let secret = &states[0];

    assert_eq!(callback("state=evil&code=c").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(callback("code=c").await.0, StatusCode::BAD_REQUEST);
    let (status, location) = callback(&format!("state={secret}&code=c1")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = location.unwrap();
    let flow = location
        .strip_prefix("/integrations/res/setup?flow=")
        .unwrap()
        .to_owned();
    assert_eq!(
        callback(&format!("state={secret}&code=c2")).await.0,
        StatusCode::BAD_REQUEST
    );

    let uri = format!("/api/v1/setup/{flow}");
    let (status, _, _) = call(&router, "POST", &uri, Some(&other), Some(json!({"data": {}}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(
        &router,
        "POST",
        &uri,
        Some(&admin),
        Some(json!({"data": {"code": "x"}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (req, status, body) = answer(
        &router,
        &mut out,
        &uri,
        &admin,
        json!({}),
        json!({"type": "done", "title": "Home", "data": {"t": 1}}),
    )
    .await;
    assert_eq!(req["data"], json!({"code": "c1"}));
    assert_eq!(req["context"], json!({"secret": "s"}));
    assert_eq!((status, body["type"].as_str()), (StatusCode::OK, Some("done")));
    let (status, _, _) = call(&router, "POST", &uri, Some(&admin), Some(json!({"data": {}}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(next(&mut out).await["entry"].is_string());

    let (_, _, body) = answer(
        &router,
        &mut out,
        "/api/v1/plugins/res/setup",
        &admin,
        json!({}),
        json!({"type": "redirect", "url": "https://auth.test/authorize", "context": {}}),
    )
    .await;
    let url = url::Url::parse(body["url"].as_str().unwrap()).unwrap();
    let secret = url.query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned();
    for f in state.flows.lock().unwrap().values_mut() {
        f.expires = std::time::Instant::now();
    }
    assert_eq!(
        callback(&format!("state={secret}&code=c")).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[derive(Default)]
struct FakeGo2rtc {
    calls: std::sync::Mutex<Vec<(String, String)>>,
    streams: std::sync::Mutex<std::collections::HashSet<String>>,
    preload_calls: std::sync::Mutex<Vec<(String, String)>>,
    preloads: std::sync::Mutex<std::collections::HashSet<String>>,
}

async fn fake_go2rtc() -> (SocketAddr, std::sync::Arc<FakeGo2rtc>) {
    use axum::extract::ws::{Message as AxMessage, WebSocketUpgrade};
    use axum::extract::{RawQuery, State};
    use axum::http::Method;
    use axum::routing::{any, get};
    use std::sync::Arc;

    fn param(query: &str, key: &str) -> String {
        query
            .split('&')
            .find_map(|p| p.strip_prefix(&format!("{key}=")))
            .unwrap_or_default()
            .to_owned()
    }

    fn authorized(headers: &axum::http::HeaderMap) -> bool {
        headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Basic Y29yZTpnMnItcGFzcw==")
    }

    async fn streams(
        State(fake): State<Arc<FakeGo2rtc>>,
        method: Method,
        headers: axum::http::HeaderMap,
        RawQuery(query): RawQuery,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        if !authorized(&headers) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let query = query.unwrap_or_default();
        fake.calls.lock().unwrap().push((method.to_string(), query.clone()));
        match method {
            Method::GET => axum::Json(json!({"stale": {}})).into_response(),
            Method::PUT => {
                fake.streams.lock().unwrap().insert(param(&query, "name"));
                StatusCode::OK.into_response()
            }
            _ => {
                fake.streams.lock().unwrap().remove(&param(&query, "src"));
                StatusCode::OK.into_response()
            }
        }
    }

    async fn preload(
        State(fake): State<Arc<FakeGo2rtc>>,
        method: Method,
        headers: axum::http::HeaderMap,
        RawQuery(query): RawQuery,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        if !authorized(&headers) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let query = query.unwrap_or_default();
        fake.preload_calls
            .lock()
            .unwrap()
            .push((method.to_string(), query.clone()));
        let src = param(&query, "src");
        match method {
            Method::GET => axum::Json(json!({"old": {"query": "video&audio"}})).into_response(),
            Method::PUT if fake.streams.lock().unwrap().contains(&src) => {
                fake.preloads.lock().unwrap().insert(src);
                StatusCode::OK.into_response()
            }
            Method::DELETE if fake.preloads.lock().unwrap().remove(&src) || src == "old" => {
                StatusCode::OK.into_response()
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }

    async fn ws(
        State(fake): State<Arc<FakeGo2rtc>>,
        headers: axum::http::HeaderMap,
        RawQuery(query): RawQuery,
        upgrade: WebSocketUpgrade,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        if !authorized(&headers) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let known = fake
            .streams
            .lock()
            .unwrap()
            .contains(&param(&query.unwrap_or_default(), "src"));
        upgrade.on_upgrade(move |mut socket| async move {
            let Some(Ok(AxMessage::Text(hello))) = socket.recv().await else {
                return;
            };
            assert_eq!(serde_json::from_str::<Value>(&hello).unwrap()["type"], "mse");
            if !known {
                let error = json!({"type": "error", "value": "mse: stream not found"}).to_string();
                let _ = socket.send(AxMessage::Text(error.into())).await;
                return;
            }
            let mime = json!({"type": "mse", "value": "video/mp4; codecs=\"avc1.640029\""});
            let _ = socket.send(AxMessage::Text(mime.to_string().into())).await;
            let other = json!({"type": "debug", "value": "rtsp://u:p@192.168.1.40/stream1"});
            let _ = socket.send(AxMessage::Text(other.to_string().into())).await;
            let _ = socket.send(AxMessage::Binary(vec![1u8, 2, 3].into())).await;
            while socket.recv().await.is_some() {}
        })
    }

    let fake = Arc::new(FakeGo2rtc::default());
    let router = Router::new()
        .route("/api/streams", any(streams))
        .route("/api/preload", any(preload))
        .route(
            "/api/frame.jpeg",
            get(|headers: axum::http::HeaderMap, RawQuery(query): RawQuery| async move {
                use axum::response::IntoResponse;
                let query = query.unwrap_or_default();
                if !authorized(&headers) || !query.contains("timeout=35s") {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                vec![0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2].into_response()
            }),
        )
        .route("/api/ws", get(ws))
        .with_state(fake.clone());
    (serve(router).await, fake)
}

#[tokio::test]
async fn camera_stream_relays_only_mse_from_go2rtc_to_viewers() {
    use casona::cameras::{Cameras, stream_name};

    let (g2r, fake) = fake_go2rtc().await;
    let mut t = setup().await;
    let cameras = Cameras::spawn(format!("http://{g2r}"), "g2r-pass", t.state.hub.clone());
    t.state = t.state.clone().with_cameras(Some(cameras.clone()));
    t.router = api::router(t.state.clone(), false, None);
    let sensor = add_device(&t.state.hub).await;
    let id = device_id("entry1", "cam1");
    let camera = entity_id(&id, "camera");
    t.state
        .hub
        .send(Update::UpsertDevice {
            device: Device {
                id: id.clone(),
                plugin: "tapo".into(),
                entry: "entry1".into(),
                key: "cam1".into(),
                name: "Camera".into(),
                room: None,
                display_type: None,
                icon: None,
                model: None,
                manufacturer: None,
                parent: None,
                available: true,
                enabled: true,
                always_on: false,
            },
            entities: vec![Entity {
                id: camera.clone(),
                device: id,
                key: "camera".into(),
                kind: Kind::Camera,
                name: "Camera".into(),
                state: Value::Null,
                unit: None,
                modes: None,
                sources: None,
                risky: false,
                available: true,
            }],
        })
        .await
        .unwrap();
    while t.state.hub.read(|s| !s.entities.contains_key(&camera)) {
        tokio::task::yield_now().await;
    }
    cameras.replace(
        "entry1",
        "tapo",
        vec![(camera.clone(), "rtsp://u:p@192.168.1.40/stream1".into())],
    );
    let name = stream_name(&camera);
    for _ in 0..200 {
        if fake.streams.lock().unwrap().contains(&name) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    {
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls[0].0, "GET");
        assert_eq!(calls[1], ("DELETE".into(), "src=stale".into()));
        assert_eq!(
            calls[2],
            (
                "PUT".into(),
                format!("name={name}&src=rtsp%3A%2F%2Fu%3Ap%40192.168.1.40%2Fstream1")
            )
        );
    }
    fake.streams.lock().unwrap().clear();

    let cookie = login(&t.router, "bob", "bob-password-12").await;
    let shot = format!("/api/v1/cameras/{camera}/snapshot");
    let (status, _, _) = call(&t.router, "GET", &shot, Some(&cookie), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(cameras.capture("nope.camera").await.is_err());
    let label = |enabled| Update::Label {
        device: device_id("entry1", "cam1"),
        label: casona::model::Label {
            enabled,
            ..Default::default()
        },
    };
    t.state.hub.send(label(false)).await.unwrap();
    t.state.hub.sync().await;
    assert!(cameras.capture(&camera).await.is_err());
    t.state.hub.send(label(true)).await.unwrap();
    t.state.hub.sync().await;
    cameras.capture(&camera).await.unwrap();
    let (status, _, _) = call(&t.router, "GET", &shot, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let req = axum::http::Request::builder()
        .uri(&shot)
        .header(header::HOST, HOST)
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let res = t.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    assert!(res.headers()[header::LAST_MODIFIED].to_str().unwrap().ends_with(" GMT"));
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2]);
    let addr = serve(t.router.clone()).await;
    let url = |entity: &str| format!("ws://{addr}/api/v1/cameras/{entity}/stream");
    let request = |entity: &str, origin: Option<&str>| {
        let mut req = url(entity).into_client_request().unwrap();
        req.headers_mut().insert("cookie", cookie.parse().unwrap());
        if let Some(origin) = origin {
            req.headers_mut().insert("origin", origin.parse().unwrap());
        }
        req
    };
    let origin = format!("https://{addr}");
    assert!(tokio_tungstenite::connect_async(url(&camera)).await.is_err());
    assert!(
        tokio_tungstenite::connect_async(request(&camera, Some("https://evil.example")))
            .await
            .is_err()
    );
    assert!(
        tokio_tungstenite::connect_async(request(&sensor.id, Some(&origin)))
            .await
            .is_err()
    );

    let (mut bad, _) = tokio_tungstenite::connect_async(request(&camera, Some(&origin)))
        .await
        .unwrap();
    bad.send(Message::Text(
        json!({"type": "mse", "value": "avc1\"x"}).to_string().into(),
    ))
    .await
    .unwrap();
    assert!(matches!(bad.next().await, Some(Ok(Message::Close(_))) | None));

    let (mut ws, _) = tokio_tungstenite::connect_async(request(&camera, Some(&origin)))
        .await
        .unwrap();
    ws.send(Message::Text(
        json!({"type": "mse", "value": "avc1.640029"}).to_string().into(),
    ))
    .await
    .unwrap();
    let Some(Ok(Message::Text(mime))) = ws.next().await else {
        panic!("no mse reply")
    };
    assert_eq!(
        serde_json::from_str::<Value>(&mime).unwrap(),
        json!({"type": "mse", "value": "video/mp4; codecs=\"avc1.640029\""})
    );
    let Some(Ok(Message::Binary(media))) = ws.next().await else {
        panic!("no media")
    };
    assert_eq!(&media[..], &[1, 2, 3]);
    assert!(fake.streams.lock().unwrap().contains(&name));
    assert_eq!(
        fake.preload_calls.lock().unwrap()[..2],
        [("GET".into(), String::new()), ("DELETE".into(), "src=old".into())]
    );

    t.state
        .hub
        .send(Update::Label {
            device: device_id("entry1", "cam1"),
            label: casona::model::Label {
                always_on: true,
                ..Default::default()
            },
        })
        .await
        .unwrap();
    t.state.hub.sync().await;
    cameras.touch();
    for _ in 0..200 {
        if fake.preloads.lock().unwrap().contains(&name) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(fake.preloads.lock().unwrap().contains(&name));
    t.state
        .hub
        .send(Update::Label {
            device: device_id("entry1", "cam1"),
            label: casona::model::Label {
                always_on: true,
                enabled: false,
                ..Default::default()
            },
        })
        .await
        .unwrap();
    t.state.hub.sync().await;
    cameras.touch();
    for _ in 0..200 {
        if fake.preloads.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(fake.preloads.lock().unwrap().is_empty());
    assert!(fake.streams.lock().unwrap().contains(&name));
    t.state
        .hub
        .send(Update::Label {
            device: device_id("entry1", "cam1"),
            label: casona::model::Label {
                always_on: true,
                ..Default::default()
            },
        })
        .await
        .unwrap();
    t.state.hub.sync().await;
    cameras.touch();
    for _ in 0..200 {
        if fake.preloads.lock().unwrap().contains(&name) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    cameras.replace("entry1", "tapo", Vec::new());
    for _ in 0..200 {
        if !fake.streams.lock().unwrap().contains(&name) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(!fake.streams.lock().unwrap().contains(&name));
    assert!(fake.preloads.lock().unwrap().is_empty());
}

struct BackupHub {
    state: AppState,
    router: Router,
    entries: casona::entries::Entries,
    dir: tempfile::TempDir,
}

impl BackupHub {
    fn issue_setup_code(&self) -> String {
        let path = self.dir.path().join("code");
        self.state.setup_code.generate(path.clone()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::read_to_string(path).unwrap()
    }
}

async fn backup_hub(users: bool) -> BackupHub {
    use casona::entries::{Entries, MasterKey};
    use casona::plugins::Plugins;
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
    let (out_tx, mut out) = mpsc::channel(1024);
    tokio::spawn(async move { while out.recv().await.is_some() {} });
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx, rx, None, logs.clone())
        .await
        .unwrap();
    if users {
        auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
            .await
            .unwrap();
        auth::create_user(&pool, "bob", "bob-password-12".into(), Role::User)
            .await
            .unwrap();
    }
    let automations = Automations::load(pool.clone()).await.unwrap();
    let state = AppState::new(pool, hub, automations, logs)
        .with_plugins(plugins, entries.clone())
        .with_data(dir.path().to_owned());
    let router = api::router(state.clone(), false, None);
    BackupHub {
        state,
        router,
        entries,
        dir,
    }
}

const PASSPHRASE: &str = "copper kettle harbour lamp";

async fn upload(
    router: &Router,
    uri: &str,
    auth: Option<&str>,
    code: Option<&str>,
    file: &[u8],
    passphrase: &str,
) -> (StatusCode, Value) {
    use base64::Engine;
    let mut req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(auth) = auth {
        req = req.header(header::COOKIE, auth);
    }
    if let Some(code) = code {
        req = req.header("x-casona-setup-code", code);
    }
    let body = json!({
        "file": base64::engine::general_purpose::STANDARD.encode(file),
        "passphrase": passphrase,
    });
    let res = router
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn export(router: &Router, auth: Option<&str>, passphrase: &str) -> (StatusCode, Vec<u8>, Option<String>) {
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/v1/backup/export")
        .header(header::HOST, HOST)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(auth) = auth {
        req = req.header(header::COOKIE, auth);
    }
    let res = router
        .clone()
        .oneshot(
            req.body(Body::from(json!({ "passphrase": passphrase }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let name = res
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .map(|v| v.to_str().unwrap().to_owned());
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        name,
    )
}

async fn stored_text(pool: &sqlx::SqlitePool) -> String {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as("SELECT message, details FROM logs")
        .fetch_all(pool)
        .await
        .unwrap();
    format!("{rows:?}")
}

#[tokio::test]
async fn export_and_restore_replace_settings_and_end_sessions() {
    let t = backup_hub(true).await;
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let (_, initial, _) = call(&t.router, "GET", "/api/v1/backup", Some(&admin), None).await;
    assert!(initial["last_export"].is_null());
    assert_eq!(initial["core_version"], env!("CARGO_PKG_VERSION"));
    let bob = login(&t.router, "bob", "bob-password-12").await;
    let voice = "/api/v1/assistant/settings";
    let settings = json!({"origin":"https://homeserver.invalid","ip":"192.168.40.4","language":"it"});
    assert_eq!(
        call(&t.router, "PUT", voice, Some(&admin), Some(settings.clone()))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let entry = t
        .entries
        .create("mysa", "Home", &json!({"refresh_token": "s3cret-token"}))
        .await
        .unwrap();
    let (status, room, _) = call(
        &t.router,
        "POST",
        "/api/v1/rooms",
        Some(&admin),
        Some(json!({"name": "Kitchen", "icon": "kitchen"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, token, _) = call(
        &t.router,
        "POST",
        "/api/v1/tokens",
        Some(&admin),
        Some(json!({"name": " script "})),
    )
    .await;
    let secret = token["secret"].as_str().unwrap().to_owned();
    let board = json!({"name": "Ground floor"});
    let (_, board, _) = call(&t.router, "POST", "/api/v1/dashboards", Some(&admin), Some(board)).await;
    let home = json!({"dashboard": board["id"]});
    call(&t.router, "PUT", "/api/v1/home", Some(&admin), Some(home)).await;

    assert_eq!(export(&t.router, None, PASSPHRASE).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(export(&t.router, Some(&bob), PASSPHRASE).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        export(&t.router, Some(&admin), "too short").await.0,
        StatusCode::BAD_REQUEST
    );
    let (status, file, name) = export(&t.router, Some(&admin), PASSPHRASE).await;
    assert_eq!(status, StatusCode::OK);
    assert!(name.unwrap().contains(".casona"));
    assert!(!String::from_utf8_lossy(&file).contains("s3cret"));
    let (_, last, _) = call(&t.router, "GET", "/api/v1/backup", Some(&admin), None).await;
    assert!(last["last_export"]["at"].is_i64());

    call(
        &t.router,
        "DELETE",
        &format!("/api/v1/rooms/{}", room["id"]),
        Some(&admin),
        None,
    )
    .await;
    call(
        &t.router,
        "POST",
        "/api/v1/users",
        Some(&admin),
        Some(json!({"name": "carol", "password": "carol-password-1", "role": "user"})),
    )
    .await;
    t.entries.delete(&entry.id).await.unwrap();
    let board_url = format!("/api/v1/dashboards/{}", board["id"]);
    call(&t.router, "DELETE", &board_url, Some(&admin), None).await;

    let addr = serve(t.router.clone()).await;
    let mut req = format!("ws://{addr}/api/v1/ws").into_client_request().unwrap();
    req.headers_mut().insert("cookie", bob.parse().unwrap());
    req.headers_mut()
        .insert("origin", format!("https://{addr}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "snapshot");

    let uri = "/api/v1/backup/inspect";
    assert_eq!(
        upload(&t.router, uri, Some(&bob), None, &file, PASSPHRASE).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, body) = upload(&t.router, uri, Some(&admin), None, &file, "copper kettle harbour lamb").await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("Wrong passphrase"))
    );
    let (status, body) = upload(&t.router, uri, Some(&admin), None, &file[..file.len() - 1], PASSPHRASE).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("File damaged or not a Casona backup")
        )
    );
    let (status, summary) = upload(&t.router, uri, Some(&admin), None, &file, PASSPHRASE).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        summary["counts"],
        json!({"users": 2, "tokens": 1, "rooms": 1, "dashboards": 1, "automations": 0, "connections": 1, "settings": 2})
    );
    assert_eq!((&summary["issues"], &summary["more"]), (&json!([]), &json!(0)));
    assert_eq!(summary["format"], summary["supported"]);

    sqlx::query("UPDATE updates SET auto = 1 WHERE id = 1")
        .execute(&t.state.pool)
        .await
        .unwrap();
    let (status, report) = upload(
        &t.router,
        "/api/v1/backup/restore",
        Some(&admin),
        None,
        &file,
        PASSPHRASE,
    )
    .await;
    assert_eq!((status, &report), (StatusCode::OK, &summary));
    let auto: bool = sqlx::query_scalar("SELECT auto FROM updates WHERE id = 1")
        .fetch_one(&t.state.pool)
        .await
        .unwrap();
    assert!(!auto, "restore must leave automatic updates off");
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(_))) => continue,
                _ => return,
            }
        }
    })
    .await;
    assert!(closed.is_ok());
    assert_eq!(
        call(&t.router, "GET", "/api/v1/auth/me", Some(&admin), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let (_, restored, _) = call(&t.router, "GET", voice, Some(&admin), None).await;
    assert_eq!(restored["settings"], settings);
    assert_eq!(restored["approved"], false);
    assert_eq!(restored["online"], false);
    let (_, users, _) = call(&t.router, "GET", "/api/v1/users", Some(&admin), None).await;
    let names: Vec<&str> = users
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["admin", "bob"]);
    let (_, rooms, _) = call(&t.router, "GET", "/api/v1/rooms", Some(&admin), None).await;
    assert_eq!(rooms[0]["name"], "Kitchen");
    let (_, boards, _) = call(&t.router, "GET", "/api/v1/dashboards", Some(&admin), None).await;
    assert_eq!((&boards[0]["id"], &boards[0]["home"]), (&board["id"], &json!(true)));
    assert_eq!(
        t.entries.data(&entry.id).await.unwrap(),
        json!({"refresh_token": "s3cret-token"})
    );
    assert_eq!(
        call(&t.router, "GET", "/api/v1/auth/me", Some(&secret), None).await.0,
        StatusCode::OK
    );
    let snapshots = std::fs::read_dir(t.dir.path().join("snapshots")).unwrap().count();
    assert_eq!(snapshots, 1);

    let logged = stored_text(&t.state.pool).await;
    assert!(logged.contains("Settings exported") && logged.contains("Settings restored"));
    let (hash,): (String,) = sqlx::query_as("SELECT password_hash FROM users WHERE name = 'admin'")
        .fetch_one(&t.state.pool)
        .await
        .unwrap();
    let (token_hash,): (String,) = sqlx::query_as("SELECT hash FROM tokens")
        .fetch_one(&t.state.pool)
        .await
        .unwrap();
    for secret in [PASSPHRASE, "s3cret", &hash, &token_hash] {
        assert!(!logged.contains(secret));
        assert!(!summary.to_string().contains(secret));
    }
}

#[tokio::test]
async fn first_run_needs_the_setup_code_and_it_works_once() {
    let source = backup_hub(true).await;
    let admin = login(&source.router, "admin", "admin-password-1").await;
    let (_, file, _) = export(&source.router, Some(&admin), PASSPHRASE).await;

    let t = backup_hub(false).await;
    let (_, fresh, _) = call(&t.router, "GET", "/api/v1/first-run", None, None).await;
    assert_eq!(fresh, json!({"fresh": true}));
    let code = t.issue_setup_code();
    let uri = "/api/v1/backup/inspect";
    assert_eq!(
        upload(&t.router, uri, None, None, &file, PASSPHRASE).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        upload(&t.router, uri, None, Some("WRONG-CODE"), &file, PASSPHRASE)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, preview) = upload(&t.router, uri, None, Some(&code.to_lowercase()), &file, PASSPHRASE).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["counts"]["users"], 2);
    assert!(!auth::has_users(&t.state.pool).await.unwrap());
    assert!(t.dir.path().join("code").exists());
    let restore = "/api/v1/backup/restore";
    assert_eq!(
        upload(&t.router, restore, None, Some(&code), &file, PASSPHRASE).await.0,
        StatusCode::OK
    );
    assert_eq!(
        upload(&t.router, restore, None, Some(&code), &file, PASSPHRASE).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert!(!std::fs::exists(t.dir.path().join("snapshots")).unwrap());
    assert!(!t.dir.path().join("code").exists());
    let logs = stored_text(&t.state.pool).await;
    assert!(!logs.contains(PASSPHRASE) && !logs.contains(&code));
    login(&t.router, "bob", "bob-password-12").await;
    let (_, fresh, _) = call(&t.router, "GET", "/api/v1/first-run", None, None).await;
    assert_eq!(fresh, json!({"fresh": false}));
}

#[tokio::test]
async fn first_admin_needs_the_setup_code() {
    let t = backup_hub(false).await;
    let code = t.issue_setup_code();
    let new_admin = |code: Option<&str>| {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/v1/first-run/admin")
            .header(header::HOST, HOST)
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(code) = code {
            req = req.header("x-casona-setup-code", code);
        }
        let req = req
            .body(Body::from(
                json!({"name": "alice", "password": "a long password"}).to_string(),
            ))
            .unwrap();
        let router = t.router.clone();
        async move { router.oneshot(req).await.unwrap().status() }
    };
    assert_eq!(new_admin(None).await, StatusCode::FORBIDDEN);
    assert_eq!(new_admin(Some("0000-0000-0000-0000")).await, StatusCode::FORBIDDEN);
    assert_eq!(new_admin(Some(&code)).await, StatusCode::CREATED);
    assert!(!t.dir.path().join("code").exists());
    assert_eq!(new_admin(Some(&code)).await, StatusCode::CONFLICT);
    login(&t.router, "alice", "a long password").await;
}

struct FakeDns;

impl casona::address::Records for FakeDns {
    fn update<'a>(
        &'a self,
        name: &'a str,
        _: &'a casona::address::Token,
        _: casona::address::Change<'a>,
    ) -> futures_util::future::BoxFuture<'a, Result<(), casona::address::RecordError>> {
        Box::pin(async move {
            match name {
                "refused" => Err(casona::address::RecordError::Refused),
                _ => Ok(()),
            }
        })
    }
}

struct FakeAcme;

impl casona::address::Issuer for FakeAcme {
    fn issue<'a>(
        &'a self,
        host: &'a str,
        _: casona::address::Challenge<'a>,
    ) -> futures_util::future::BoxFuture<'a, anyhow::Result<casona::address::Issued>> {
        Box::pin(async move {
            let key = rcgen::KeyPair::generate()?;
            let mut params = rcgen::CertificateParams::new(vec![host.to_owned()])?;
            params.not_before = rcgen::date_time_ymd(2000, 1, 1);
            params.not_after = rcgen::date_time_ymd(2100, 1, 1);
            Ok(casona::address::Issued {
                chain: params.self_signed(&key)?.pem(),
                key: key.serialize_pem(),
            })
        })
    }
}

async fn headers_for(router: &Router, host: &str, uri: &str) -> (StatusCode, header::HeaderMap, Value) {
    let req = Request::builder()
        .uri(uri)
        .header(header::HOST, host)
        .body(Body::empty())
        .unwrap();
    let res = router.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn secure_address_is_admin_only_hides_the_token_and_pins_only_its_name() {
    const TOKEN: &str = "6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d";
    let mut t = setup().await;
    let (_, headers, _) = headers_for(&t.router, HOST, "/api/v1/address/ping").await;
    assert!(
        !headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("connect-src")
    );

    let dir = tempfile::tempdir().unwrap();
    let tls = casona::tls::load(dir.path()).unwrap();
    let address = casona::address::Address::spawn(casona::address::Parts {
        pool: t.state.pool.clone(),
        key: casona::entries::MasterKey::from_bytes(&[7; 32]).unwrap(),
        certs: tls.certs,
        logs: t.state.logs.clone(),
        records: Box::new(FakeDns),
        issuer: Box::new(FakeAcme),
        dir: dir.path().into(),
        host_ip: Some([192, 168, 1, 94].into()),
    })
    .await
    .unwrap();
    t.state = t.state.clone().with_address(Some(address));
    t.router = api::router(t.state.clone(), false, None);
    let admin = login(&t.router, "admin", "admin-password-1").await;
    let bob = login(&t.router, "bob", "bob-password-12").await;

    let (status, _, _) = call(&t.router, "GET", "/api/v1/address", Some(&bob), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let check = |name: &str, token: &str| json!({"name": name, "token": token});
    for (body, want) in [
        (check("demo", "nope"), StatusCode::BAD_REQUEST),
        (json!({"name": "demo"}), StatusCode::BAD_REQUEST),
        (check("bad name", TOKEN), StatusCode::BAD_REQUEST),
        (check("refused", TOKEN), StatusCode::UNPROCESSABLE_ENTITY),
        (check("demo", TOKEN), StatusCode::NO_CONTENT),
    ] {
        let (status, _, _) = call(&t.router, "POST", "/api/v1/address/check", Some(&admin), Some(body)).await;
        assert_eq!(status, want);
    }
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/address/check",
        Some(&bob),
        Some(check("demo", TOKEN)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let setup = |ip: &str| json!({"name": "demo", "token": TOKEN, "ip": ip});
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/address/setup",
        Some(&admin),
        Some(setup("8.8.8.8")),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/address/setup",
        Some(&bob),
        Some(setup("192.168.1.20")),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/address/setup",
        Some(&admin),
        Some(setup("192.168.1.20")),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let mut body = Value::Null;
    for _ in 0..500 {
        body = call(&t.router, "GET", "/api/v1/address", Some(&admin), None).await.1;
        if body["setup"]["stage"] == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(body["setup"]["stage"], "done", "{body}");
    assert_eq!(
        (body["name"].as_str(), body["ip"].as_str(), body["ok"].as_bool()),
        (Some("demo"), Some("192.168.1.20"), Some(true))
    );
    assert!(!body.to_string().contains("6c3a1f2e"));
    assert_eq!(body["lan_ip"], "192.168.1.94");
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/address/check",
        Some(&admin),
        Some(json!({"name": "demo"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = call(
        &t.router,
        "POST",
        "/api/v1/address/check",
        Some(&admin),
        Some(json!({"name": "other"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, headers, ping) = headers_for(&t.router, "demo.duckdns.org:8443", "/api/v1/address/ping").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ping["nonce"], body["nonce"]);
    assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    assert_eq!(headers[header::STRICT_TRANSPORT_SECURITY], "max-age=31536000");
    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS).is_none());
    let (_, headers, _) = headers_for(&t.router, "192.168.1.20:8443", "/").await;
    assert!(headers.get(header::STRICT_TRANSPORT_SECURITY).is_none());
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .ends_with("; connect-src 'self' https://demo.duckdns.org:*")
    );
    let (_, headers, _) = headers_for(&t.router, "hub.test", "/").await;
    assert!(headers.get(header::STRICT_TRANSPORT_SECURITY).is_none());
}

#[tokio::test]
async fn uninstall_removes_the_container_then_the_connections_and_forgets_the_plugin() {
    use casona::entries::{Entries, MasterKey};
    use casona::installer::Installer;
    use casona::plugins::{Input, Plugins};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let digest = format!("sha256:{}", "a".repeat(64));
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    let installed = digest.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            log.lock().unwrap().push(line.trim().to_owned());
            let reply = match line.split(' ').next().unwrap() {
                "state" => json!({"ok": true, "installed": [{"id": "acme", "digest": installed}], "scanner": ""}),
                "remove" => json!({"ok": true, "id": "acme"}),
                _ => json!({"ok": false, "code": "internal"}),
            };
            stream
                .get_mut()
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .unwrap();
        }
    });

    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(
        pool.clone(),
        MasterKey::from_bytes(&rand::random::<[u8; 32]>()).unwrap(),
    );
    let password = auth::random_secret();
    let (out_tx, mut out) = mpsc::channel(1024);
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx.clone(), rx, None, logs.clone())
        .await
        .unwrap();
    auth::create_user(&pool, "admin", password.clone(), Role::Admin)
        .await
        .unwrap();
    let automations = Automations::load(pool.clone()).await.unwrap();
    entries.create("acme", "Home", &json!({})).await.unwrap();
    let router = api::router(
        AppState::new(pool.clone(), hub.clone(), automations, logs)
            .with_installer(Installer::new(socket))
            .with_plugins(plugins, entries.clone()),
        false,
        None,
    );
    let admin = login(&router, "admin", &password).await;
    tx.send(Input::Connected).await.unwrap();
    tx.send(Input::Message {
        topic: "hub/plugins/acme/manifest".into(),
        payload: json!({"version": "1", "setup": {"type": "object"}})
            .to_string()
            .into_bytes(),
    })
    .await
    .unwrap();

    let (status, body, _) = call(&router, "GET", "/api/v1/plugins/installer", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"installed": [{"id": "acme", "digest": digest}], "scanner": null, "updates": false, "built_in": null, "removed": []})
    );
    sqlx::query(
        "INSERT INTO installed_plugins (id, url, repository, author, publisher, trusted_by, trusted_at, digest) VALUES ('acme', 'https://acme.example/c.yml?token=x', 'ghcr.io/acme/p', 'acme.example', 'acme', 1, 7, ?)",
    )
    .bind(format!("sha256:{}", "b".repeat(64)))
    .execute(&pool)
    .await
    .unwrap();
    let (_, body, _) = call(&router, "GET", "/api/v1/plugins/installer", Some(&admin), None).await;
    assert_eq!(body["installed"], json!([{"id": "acme", "digest": digest}]));
    sqlx::query("UPDATE installed_plugins SET digest = ?")
        .bind(&digest)
        .execute(&pool)
        .await
        .unwrap();
    let (_, body, _) = call(&router, "GET", "/api/v1/plugins/installer", Some(&admin), None).await;
    assert_eq!(
        body["installed"],
        json!([{"id": "acme", "digest": digest, "source": "https://acme.example/c.yml",
                "publisher": "acme", "repository": "ghcr.io/acme/p", "installed_at": 7}])
    );
    let (_, body, _) = call(&router, "GET", "/api/v1/plugins/acme/usage", Some(&admin), None).await;
    assert_eq!(body["entries"], 1);
    let (status, _, _) = call(&router, "DELETE", "/api/v1/plugins/ghost", Some(&admin), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(
        &router,
        "POST",
        "/api/v1/plugins/install/unknown",
        Some(&admin),
        Some(json!({"trust_site": true, "trust_author": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body, _) = call(&router, "DELETE", "/api/v1/plugins/acme", Some(&admin), None).await;
    assert_eq!(
        (status, body["kind"].as_str()),
        (StatusCode::ACCEPTED, Some("uninstall"))
    );
    let flow = format!("/api/v1/plugins/install/{}", body["flow"].as_str().unwrap());
    let mut done = false;
    for _ in 0..50 {
        let (_, body, _) = call(&router, "GET", &flow, Some(&admin), None).await;
        if body["status"] == "done" {
            done = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(done);
    assert!(seen.lock().unwrap().contains(&"remove acme 0".to_owned()));
    assert!(entries.list().await.unwrap().is_empty());
    let mut cleared = Vec::new();
    while let Ok(o) = out.try_recv() {
        if o.retain && o.payload.is_empty() {
            cleared.push(o.topic);
        }
    }
    assert_eq!(cleared, ["hub/plugins/acme/manifest", "hub/plugins/acme/status"]);
    tx.send(Input::Message {
        topic: "hub/plugins/acme/status".into(),
        payload: Vec::new(),
    })
    .await
    .unwrap();
    let (_, body, _) = call(&router, "GET", "/api/v1/plugins", Some(&admin), None).await;
    assert_eq!(body, json!([]));
}

#[tokio::test]
async fn built_ins_uninstall_and_reinstall_through_the_installer_and_persist() {
    use casona::installer::Installer;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        let mut removed = false;
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            log.lock().unwrap().push(line.trim().to_owned());
            let reply = match line.trim() {
                "state - 0" => json!({"ok": true, "installed": [], "scanner": "",
                    "built_in": ["tapo", "../x"], "removed": if removed { vec!["tapo"] } else { vec![] }}),
                "remove tapo 0" => {
                    removed = true;
                    json!({"ok": true, "id": "tapo"})
                }
                "reinstall tapo 0" => {
                    removed = false;
                    json!({"ok": true, "id": "tapo"})
                }
                _ => json!({"ok": false, "code": "internal"}),
            };
            stream
                .get_mut()
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .unwrap();
        }
    });
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let password = auth::random_secret();
    auth::create_user(&pool, "admin", password.clone(), Role::Admin)
        .await
        .unwrap();
    let logs = Logs::spawn(pool.clone());
    let automations = Automations::load(pool.clone()).await.unwrap();
    let state =
        AppState::new(pool.clone(), Hub::spawn(vec![]), automations, logs).with_installer(Installer::new(socket));
    let router = api::router(state.clone(), false, None);
    let admin = login(&router, "admin", &password).await;
    let uninstalled = || async {
        sqlx::query_scalar::<_, String>("SELECT plugin FROM uninstalled_plugins")
            .fetch_all(&pool)
            .await
            .unwrap()
    };

    let (_, body, _) = call(&router, "GET", "/api/v1/plugins/installer", Some(&admin), None).await;
    assert_eq!((&body["built_in"], &body["removed"]), (&json!(["tapo"]), &json!([])));
    let (status, _, _) = call(&router, "POST", "/api/v1/plugins/tapo/reinstall", Some(&admin), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body, _) = call(&router, "DELETE", "/api/v1/plugins/tapo", Some(&admin), None).await;
    assert_eq!(
        (status, body["kind"].as_str()),
        (StatusCode::ACCEPTED, Some("uninstall"))
    );
    assert_eq!(wait_flow(&router, &admin, &body).await, "done");
    assert!(seen.lock().unwrap().contains(&"remove tapo 0".to_owned()));
    assert_eq!(uninstalled().await, ["tapo"]);
    let (status, _, _) = call(&router, "DELETE", "/api/v1/plugins/tapo", Some(&admin), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body, _) = call(&router, "POST", "/api/v1/plugins/tapo/reinstall", Some(&admin), None).await;
    assert_eq!(
        (status, body["kind"].as_str()),
        (StatusCode::ACCEPTED, Some("reinstall"))
    );
    assert_eq!(wait_flow(&router, &admin, &body).await, "done");
    assert!(seen.lock().unwrap().contains(&"reinstall tapo 0".to_owned()));
    assert!(uninstalled().await.is_empty());

    sqlx::query("INSERT INTO uninstalled_plugins (plugin) VALUES ('tapo')")
        .execute(&pool)
        .await
        .unwrap();
    seen.lock().unwrap().clear();
    api::installs::spawn_reconcile(state);
    for _ in 0..50 {
        if seen.lock().unwrap().contains(&"remove tapo 0".to_owned()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(seen.lock().unwrap().contains(&"remove tapo 0".to_owned()));
    assert_eq!(uninstalled().await, ["tapo"]);
}

async fn wait_flow(router: &Router, admin: &str, body: &Value) -> String {
    let flow = format!("/api/v1/plugins/install/{}", body["flow"].as_str().unwrap());
    for _ in 0..50 {
        let (_, body, _) = call(router, "GET", &flow, Some(admin), None).await;
        let status = body["status"].as_str().unwrap_or_default().to_owned();
        if status != "installing" && status != "removing" {
            return status;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    String::new()
}

#[tokio::test]
async fn updating_a_connection_keeps_its_id_and_pinned_host() {
    use casona::entries::{Entries, MasterKey};
    use casona::plugins::{Input, Plugins};
    use tokio::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let hub = Hub::spawn(vec![]);
    let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
    let entry = entries
        .create("esp", "Node", &json!({"host": "10.0.0.5", "key": "old"}))
        .await
        .unwrap();
    let (out_tx, mut out) = mpsc::channel(1024);
    let (tx, rx) = mpsc::channel(64);
    let logs = Logs::spawn(pool.clone());
    let plugins = Plugins::spawn(hub.clone(), entries.clone(), out_tx, tx.clone(), rx, None, logs.clone())
        .await
        .unwrap();
    auth::create_user(&pool, "admin", "admin-password-1".into(), Role::Admin)
        .await
        .unwrap();
    auth::create_user(&pool, "user", "user-password-1".into(), Role::User)
        .await
        .unwrap();
    let automations = Automations::load(pool.clone()).await.unwrap();
    let router = api::router(
        AppState::new(pool.clone(), hub.clone(), automations, logs).with_plugins(plugins, entries.clone()),
        false,
        None,
    );
    let admin = login(&router, "admin", "admin-password-1").await;
    let user = login(&router, "user", "user-password-1").await;
    let msg = |topic: &str, payload: Value| Input::Message {
        topic: topic.into(),
        payload: match payload {
            Value::String(s) => s.into_bytes(),
            v => v.to_string().into_bytes(),
        },
    };
    let next = async |out: &mut mpsc::Receiver<casona::plugins::Outgoing>| -> (String, Value) {
        let o = tokio::time::timeout(std::time::Duration::from_secs(5), out.recv())
            .await
            .unwrap()
            .unwrap();
        (o.topic, serde_json::from_slice(&o.payload).unwrap())
    };
    tx.send(Input::Connected).await.unwrap();
    tx.send(msg(
        "hub/plugins/esp/manifest",
        json!({"version": "1", "setup": {"type": "object"}}),
    ))
    .await
    .unwrap();
    tx.send(msg("hub/plugins/esp/status", json!("online"))).await.unwrap();
    let (topic, start) = next(&mut out).await;
    assert_eq!(topic, "hub/plugins/esp/start");
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{}", start["id"].as_str().unwrap()),
        json!({"type": "ok"}),
    ))
    .await
    .unwrap();

    let uri = format!("/api/v1/entries/{}/setup", entry.id);
    let body = Some(json!({"data": {"key": "new"}}));
    assert_eq!(
        call(&router, "POST", &uri, Some(&user), body.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &router,
            "POST",
            "/api/v1/entries/missing/setup",
            Some(&admin),
            body.clone()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let moved = Some(json!({"data": {"host": "10.0.0.9"}}));
    assert_eq!(
        call(&router, "POST", &uri, Some(&admin), moved).await.0,
        StatusCode::BAD_REQUEST
    );

    let r = router.clone();
    let (a, u, b) = (admin.clone(), uri.clone(), body.clone());
    let setup = tokio::spawn(async move { call(&r, "POST", &u, Some(&a), b).await });
    let (_, req) = next(&mut out).await;
    assert_eq!(req["data"], json!({"key": "new", "host": "10.0.0.5"}));
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{}", req["id"].as_str().unwrap()),
        json!({"type": "done", "title": "Other", "data": {"host": "10.0.0.9", "key": "new"}}),
    ))
    .await
    .unwrap();
    assert_eq!(setup.await.unwrap().0, StatusCode::UNPROCESSABLE_ENTITY);

    let r = router.clone();
    let (a, u, b) = (admin.clone(), uri.clone(), body.clone());
    let setup = tokio::spawn(async move { call(&r, "POST", &u, Some(&a), b).await });
    let (_, req) = next(&mut out).await;
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{}", req["id"].as_str().unwrap()),
        json!({"type": "done", "title": "Other", "data": {"host": "10.0.0.5", "key": "new"}}),
    ))
    .await
    .unwrap();
    let (topic, stop) = next(&mut out).await;
    assert_eq!(topic, "hub/plugins/esp/stop");
    assert_eq!(entries.data(&entry.id).await.unwrap()["key"], "old");
    tx.send(msg(
        &format!("hub/plugins/esp/reply/{}", stop["id"].as_str().unwrap()),
        json!({"type": "ok"}),
    ))
    .await
    .unwrap();
    let (topic, start) = next(&mut out).await;
    assert_eq!(topic, "hub/plugins/esp/start");
    assert_eq!(start["data"], json!({"host": "10.0.0.5", "key": "new"}));
    let (status, body, _) = setup.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["type"], "done");
    assert_eq!(body["entry"]["id"], entry.id.as_str());
    assert_eq!(body["entry"]["title"], "Node");
}

#[tokio::test]
async fn notifications_are_filtered_by_role_and_only_admins_dismiss() {
    use casona::contract::{Audience, LogLevel};
    use casona::notifications::{self, Notice};
    let t = setup().await;
    let password = auth::random_secret();
    auth::create_user(&t.state.pool, "ann", password.clone(), Role::Admin)
        .await
        .unwrap();
    auth::create_user(&t.state.pool, "uma", password.clone(), Role::User)
        .await
        .unwrap();
    let admin = login(&t.router, "ann", &password).await;
    let bob = login(&t.router, "uma", &password).await;
    let mut shared = Notice::core("shared", LogLevel::Info, "x", json!({}), None);
    shared.audience = Audience::All;
    notifications::store(&t.state.pool, "tapo", &shared, 1).await.unwrap();
    t.state.notifications.post(Notice::core(
        "install.demo",
        LogLevel::Warning,
        "install_review",
        json!({"id": "demo"}),
        Some("/integrations/install/f".into()),
    ));
    let list = async |auth: &str| {
        call(&t.router, "GET", "/api/v1/notifications", Some(auth), None)
            .await
            .1
    };
    let mut rows = list(&admin).await;
    while rows.as_array().unwrap().len() < 2 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        rows = list(&admin).await;
    }
    assert_eq!(rows[0]["code"], "install_review");
    assert_eq!(rows[0]["args"]["id"], "demo");
    let user = list(&bob).await;
    assert_eq!(user.as_array().unwrap().len(), 1);
    assert_eq!(user[0]["source"], "tapo");

    let id = rows[0]["id"].as_i64().unwrap();
    let dismiss = format!("/api/v1/notifications/{id}/dismiss");
    assert_eq!(
        call(&t.router, "POST", &dismiss, Some(&bob), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&t.router, "POST", &dismiss, Some(&admin), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&t.router, "POST", &dismiss, Some(&admin), None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(list(&admin).await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn update_endpoints_report_state_and_refuse_without_a_newer_release() {
    use casona::installer::Installer;
    use casona::update::Updates;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let reply = match line.split(' ').next().unwrap() {
                "state" => json!({"ok": true, "installed": [], "scanner": "", "updates": true}),
                _ => json!({"ok": false, "code": "internal"}),
            };
            stream
                .get_mut()
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .unwrap();
        }
    });
    let pool = db::open(&dir.path().join("t.db")).await.unwrap();
    let password = auth::random_secret();
    auth::create_user(&pool, "admin", password.clone(), Role::Admin)
        .await
        .unwrap();
    auth::create_user(&pool, "guest", password.clone(), Role::User)
        .await
        .unwrap();
    let logs = Logs::spawn(pool.clone());
    let automations = Automations::load(pool.clone()).await.unwrap();
    let mut state = AppState::new(pool.clone(), Hub::spawn(vec![]), automations, logs.clone())
        .with_installer(Installer::new(socket));
    state.updates = Updates::new(
        pool.clone(),
        state.installer.clone().unwrap(),
        state.notifications.clone(),
        logs,
        dir.path(),
    )
    .map(std::sync::Arc::new);
    let router = api::router(state, false, None);
    let admin = login(&router, "admin", &password).await;
    let guest = login(&router, "guest", &password).await;

    assert_eq!(
        call(&router, "GET", "/api/v1/update", Some(&guest), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, body, _) = call(&router, "GET", "/api/v1/update", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["current"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        (&body["latest"], &body["supported"], &body["auto"]),
        (&Value::Null, &json!(true), &json!(false))
    );
    assert_eq!(
        call(
            &router,
            "POST",
            "/api/v1/update",
            Some(&admin),
            Some(json!({"version": "99.0.0"}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    sqlx::query("UPDATE updates SET latest = 'v0.0.1' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    let (_, body, _) = call(&router, "GET", "/api/v1/update", Some(&admin), None).await;
    assert_eq!(body["latest"], Value::Null);

    sqlx::query("UPDATE updates SET latest = 'v99.0.0' WHERE id = 1")
        .execute(&pool)
        .await
        .unwrap();
    std::fs::write(
        dir.path().join("update.json"),
        r#"{"txn":"0123456789abcdef0123456789abcdef","from":"v0.1.0","to":"v99.0.0","stage":"download","percent":40,"result":null,"code":null}"#,
    )
    .unwrap();
    let (_, body, _) = call(&router, "GET", "/api/v1/update", Some(&admin), None).await;
    assert_eq!(body["latest"], "99.0.0");
    assert_eq!(
        body["run"],
        json!({"from": "0.1.0", "to": "99.0.0", "stage": "download", "percent": 40, "result": null, "code": null})
    );
    assert_eq!(
        call(
            &router,
            "POST",
            "/api/v1/update",
            Some(&admin),
            Some(json!({"version": "99.0.0"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let (status, _, _) = call(
        &router,
        "PUT",
        "/api/v1/update/auto",
        Some(&admin),
        Some(json!({"auto": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body, _) = call(&router, "GET", "/api/v1/update", Some(&admin), None).await;
    assert_eq!(body["auto"], true);
}
