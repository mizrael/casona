use super::*;
use crate::auth::{self, Credential, Role};
use crate::automations::Automations;
use crate::entries::{Entries, MasterKey};
use crate::plugins::{Input as PluginInput, Outgoing, Plugins};
use crate::state::{Hub, Update};
use tokio::sync::mpsc;
use tower::ServiceExt;

struct Home {
    state: AppState,
    user: AuthUser,
    out: mpsc::Receiver<Outgoing>,
    _dir: tempfile::TempDir,
}

impl Home {
    async fn new(risky: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("voice.db")).await.unwrap();
        let user = auth::create_user(&pool, "listener", "test-password-1".into(), Role::User)
            .await
            .unwrap();
        let (_, token) = auth::create_token(&pool, user.id, "fixture").await.unwrap();
        let user = AuthUser {
            user,
            credential: Credential::Token(token),
        };
        let entries = Entries::new(pool.clone(), MasterKey::from_bytes(&[3; 32]).unwrap());
        let entry = entries.create("fixture", "Kitchen", &json!({})).await.unwrap();
        let hub = Hub::spawn(vec![]);
        let logs = Logs::spawn(pool.clone());
        let (tx, rx) = mpsc::channel(32);
        let (sender, mut out) = mpsc::channel(1024);
        let plugins = Plugins::spawn(hub.clone(), entries.clone(), sender, tx.clone(), rx, None, logs.clone())
            .await
            .unwrap();
        let send = async |suffix: &str, body: Value| {
            tx.send(PluginInput::Message {
                topic: format!("hub/plugins/fixture/{suffix}"),
                payload: match body {
                    Value::String(v) => v.into_bytes(),
                    _ => serde_json::to_vec(&body).unwrap(),
                },
            })
            .await
            .unwrap();
        };
        tx.send(PluginInput::Connected).await.unwrap();
        send("manifest", json!({"version":"1","setup":{"type":"object"}})).await;
        send("status", json!("online")).await;
        let start = tokio::time::timeout(Duration::from_secs(3), out.recv())
            .await
            .unwrap()
            .unwrap();
        let start: Value = serde_json::from_slice(&start.payload).unwrap();
        let id = start["id"].as_str().unwrap();
        send(
            "devices",
            json!({"entry":entry.id,"request":id,"devices":[{"key":"speaker","name":"Kitchen","entities":[
                {"key":"audio","kind":"media_player","name":"Radio","sources":["Jazz"],"risky":risky},
                {"key":"a","kind":"button","name":"Chime"},
                {"key":"b","kind":"button","name":"Alert","risky":true}
            ]},
            {"key":"desk","name":"Desk","entities":[{"key":"light","kind":"dimmer","name":"Light","risky":risky}]},
            {"key":"night","name":"Night","entities":[{"key":"light","kind":"dimmer","name":"Light"}]},
            {"key":"fan","name":"Fan","entities":[{"key":"power","kind":"switch","name":"Power"}]},
            {"key":"hub","name":"Hub","entities":[{"key":"siren","kind":"switch","name":"Siren","risky":true}]}
            ]}),
        )
        .await;
        send("state",json!({"entry":entry.id,"request":id,"device":"speaker","entity":"audio","state":{"status":"idle","volume":40},"available":true})).await;
        for key in ["a", "b"] {
            send(
                "state",
                json!({"entry":entry.id,"request":id,"device":"speaker","entity":key,"state":null,"available":true}),
            )
            .await;
        }
        for (device, entity, state) in [
            ("desk", "light", json!({"on":true,"brightness":40})),
            ("night", "light", json!({"on":false,"brightness":50})),
            ("fan", "power", json!(false)),
            ("hub", "siren", json!(false)),
        ] {
            send(
                "state",
                json!({"entry":entry.id,"request":id,"device":device,"entity":entity,"state":state,"available":true}),
            )
            .await;
        }
        let (mut events, _) = hub.subscribe();
        send(&format!("reply/{id}"), json!({"type":"ok"})).await;
        tokio::time::timeout(Duration::from_secs(3), async {
            while !hub.read(|s| s.entities.values().filter(|e| e.available).count() == 7) {
                events.recv().await.unwrap();
            }
        })
        .await
        .unwrap();
        let automations = Automations::load(pool.clone()).await.unwrap();
        let state = AppState::new(pool, hub, automations, logs).with_plugins(plugins, entries);
        Self {
            state,
            user,
            out,
            _dir: dir,
        }
    }

    async fn ask(&self) -> VoiceReply {
        self.state
            .assistant
            .run(&self.state, &self.user, Input::Text("accendi la radio".into()))
            .await
            .unwrap()
    }

    async fn command(&mut self, name: &str, result: Option<Value>) {
        let body = self.receive_command(result).await;
        assert_eq!(body["name"], name);
        assert_eq!(body["data"], json!({}));
    }

    async fn receive_command(&mut self, result: Option<Value>) -> Value {
        let out = tokio::time::timeout(Duration::from_secs(3), self.out.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(out.topic, "hub/plugins/fixture/command");
        let body: Value = serde_json::from_slice(&out.payload).unwrap();
        assert!(matches!(
            self.state
                .assistant
                .run(&self.state, &self.user, Input::Text("stop".into()))
                .await,
            Err(ApiError::TooManyRequests)
        ));
        let id = body["id"].as_str().unwrap();
        let response = match result {
            None => PluginInput::Expired(id.into()),
            Some(value) => PluginInput::Message {
                topic: format!("hub/plugins/fixture/reply/{id}"),
                payload: serde_json::to_vec(&value).unwrap(),
            },
        };
        self.state
            .plugins
            .as_ref()
            .unwrap()
            .0
            .sender()
            .send(response)
            .await
            .unwrap();
        body
    }
}

#[tokio::test]
async fn provisioned_speech_never_uses_or_approves_a_saved_endpoint() {
    let dir = tempfile::tempdir().unwrap();
    let pool = crate::db::open(&dir.path().join("voice.db")).await.unwrap();
    let legacy = Recognition {
        origin: "https://legacy.invalid".into(),
        ip: "10.0.0.15".into(),
        language: None,
    };
    legacy.write(&mut pool.acquire().await.unwrap(), true).await.unwrap();
    let path = dir.path().join("whisper");
    let manual = settings::Server::load(&mut pool.acquire().await.unwrap(), &path)
        .await
        .unwrap();
    assert!(manual.speech.is_some());
    let assistant = Assistant::default();
    std::fs::create_dir(&path).unwrap();
    let root = rcgen::generate_simple_self_signed(vec!["fixture.invalid".into()])
        .unwrap()
        .cert
        .pem();
    let link = speech::tests::link(&root);
    for (contents, valid) in [
        (None, false),
        (Some("{}".into()), false),
        (Some(link.to_string()), true),
    ] {
        if let Some(contents) = contents {
            std::fs::write(path.join("link.json"), contents).unwrap();
        }
        legacy.write(&mut pool.acquire().await.unwrap(), false).await.unwrap();
        *assistant.server.write().await = settings::Server::load(&mut pool.acquire().await.unwrap(), &path)
            .await
            .unwrap();
        let client = assistant.server.read().await.speech.clone();
        assert_eq!(client.is_some(), valid);
        let status = serde_json::to_value(assistant.settings().await).unwrap();
        assert_eq!(status["managed"], true);
        assert_eq!(status["approved"], false);
        assert_eq!(status["settings"], json!({"origin":"","ip":"","language":null}));
        assert!(!status.to_string().contains(link["token"].as_str().unwrap()));
        assert!(assistant.save(&pool, legacy.clone()).await.is_err());
        assistant
            .save(
                &pool,
                Recognition {
                    language: Some(Lang::It),
                    ..Recognition::default()
                },
            )
            .await
            .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let saved = Recognition::read(&mut conn).await.unwrap();
        assert_eq!(
            saved,
            Recognition {
                language: Some(Lang::It),
                ..legacy.clone()
            }
        );
        let approved: bool = sqlx::query_scalar("SELECT approved FROM assistant")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert!(!approved);
        assistant.restored(legacy.clone()).await;
        let server = assistant.server.read().await;
        assert_eq!(server.settings, Recognition::default());
        assert_eq!(
            server.speech.as_ref().map(Arc::as_ptr),
            client.as_ref().map(Arc::as_ptr)
        );
    }
}

#[tokio::test]
async fn managed_endpoint_survives_restart_and_only_valid_links_replace_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("voice.db");
    let path = dir.path().join("whisper");
    std::fs::create_dir(&path).unwrap();
    let file = path.join("link.json");
    let root = rcgen::generate_simple_self_signed(vec!["fixture.test".into()])
        .unwrap()
        .cert
        .pem();
    let mut link = speech::tests::link(&root);
    std::fs::write(&file, link.to_string()).unwrap();
    let pool = crate::db::open(&db).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let manual = Recognition {
        origin: "https://manual.test".into(),
        ip: "10.42.0.7".into(),
        language: Some(Lang::It),
    };
    manual.write(&mut conn, true).await.unwrap();
    let server = settings::Server::load(&mut conn, &path).await.unwrap();
    assert!(server.speech.is_some());
    let export = crate::backup::Payload::read(&mut conn, None).await.unwrap();
    assert_eq!(export.assistant, manual);
    let exported = serde_json::to_string(&export).unwrap();
    for field in ["origin", "ip", "token", "ca_pem"] {
        assert!(!exported.contains(&link[field].to_string()));
    }
    drop(conn);
    pool.close().await;

    let pool = crate::db::open(&db).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let read = async |conn: &mut sqlx::SqliteConnection| {
        sqlx::query_as::<_, (String, String)>("SELECT origin, ip FROM whisper")
            .fetch_one(conn)
            .await
            .unwrap()
    };
    let initial = read(&mut conn).await;
    assert_eq!(initial, ("https://dictation.test:8743".into(), "10.23.45.67".into()));
    sqlx::query("PRAGMA query_only = ON").execute(&mut *conn).await.unwrap();
    let restarted = settings::Server::load(&mut conn, &path).await.unwrap();
    assert!(restarted.speech.is_some());
    assert_eq!(restarted.settings.language, Some(Lang::It));
    sqlx::query("PRAGMA query_only = OFF")
        .execute(&mut *conn)
        .await
        .unwrap();
    link["origin"] = json!("https://repaired.test");
    link["ip"] = json!("10.42.0.8");
    let mut invalid = link.clone();
    invalid["token"] = json!("invalid");
    std::fs::write(&file, invalid.to_string()).unwrap();
    assert!(settings::Server::load(&mut conn, &path).await.unwrap().speech.is_none());
    assert_eq!(read(&mut conn).await, initial);
    std::fs::write(&file, link.to_string()).unwrap();
    assert!(settings::Server::load(&mut conn, &path).await.unwrap().speech.is_some());
    assert_eq!(
        read(&mut conn).await,
        ("https://repaired.test".into(), "10.42.0.8".into())
    );
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(&path).unwrap();
    let missing = settings::Server::load(&mut conn, &path).await.unwrap();
    assert!(missing.speech.is_none());
    assert!(missing.settings.origin.is_empty());
}

#[tokio::test]
async fn signed_in_status_reports_online_without_peer_information() {
    let home = Home::new(false).await;
    home.state.assistant.server.write().await.online = true;
    let Credential::Token(token) = home.user.credential else {
        unreachable!()
    };
    let request = axum::http::Request::get("/api/v1/assistant/status")
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = crate::api::router(home.state, false, None)
        .oneshot(request)
        .await
        .unwrap();
    let body = axum::body::to_bytes(response.into_body(), 1024).await.unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({"online":true}));
}

#[tokio::test]
async fn testing_a_spoken_command_only_returns_the_transcript() {
    let mut home = Home::new(false).await;
    let state = &home.state;
    let admin = auth::create_user(&state.pool, "admin", "test-password-2".into(), Role::Admin)
        .await
        .unwrap();
    let (_, token) = auth::create_token(&state.pool, admin.id, "fixture").await.unwrap();
    let app = axum::Router::new().route(
        "/v1/audio/transcriptions",
        axum::routing::post(|body: Bytes| async move {
            let body = String::from_utf8_lossy(&body);
            if body.contains("name=\"language\"\r\n\r\nauto\r\n") {
                return r#"{"language":"en","text":"turn the radio on"}"#;
            }
            assert!(body.contains("name=\"language\"\r\n\r\nit\r\n"));
            r#"{"text":"accendi la radio"}"#
        }),
    );
    let speech = speech::tests::fake("homeserver.invalid", app).await;
    let mut server = state.assistant.server.write().await;
    server.speech = Some(Arc::new(speech));
    server.online = true;
    drop(server);
    let router = crate::api::router(state.clone(), false, None);
    let request = || {
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        let request = axum::http::Request::post("/api/v1/assistant/transcribe")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "audio/wav")
            .body(axum::body::Body::from(wav.as_slice()))
            .unwrap();
        router.clone().oneshot(request)
    };
    let permit = state.assistant.permit(admin.id, true).unwrap();
    assert_eq!(request().await.unwrap().status(), 429);
    drop(permit);
    for (language, expected) in [
        (None, json!({"language":"en","text":"turn the radio on"})),
        (Some(Lang::It), json!({"language":"it","text":"accendi la radio"})),
    ] {
        state.assistant.server.write().await.settings.language = language;
        let response = request().await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body = axum::body::to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
    }
    assert!(home.out.try_recv().is_err());
    assert!(state.assistant.pending.lock().unwrap().is_empty());
    assert!(state.assistant.recent.lock().unwrap().is_empty());
    assert_eq!(state.assistant.users.lock().unwrap()[&admin.id].requests.len(), 3);
    let mut revision = state.logs.revision();
    state.logs.write(Log::new("assistant", LogLevel::Info, "marker"));
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            revision.changed().await.unwrap();
            let messages: Vec<String> = sqlx::query_scalar("SELECT message FROM logs WHERE plugin = 'assistant'")
                .fetch_all(&state.pool)
                .await
                .unwrap();
            if messages.iter().any(|m| m == "marker") {
                assert_eq!(messages, ["marker"]);
                break;
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn audio_and_text_use_the_same_user_and_command_without_retry() {
    let mut home = Home::new(false).await;
    let app = axum::Router::new().route(
        "/v1/audio/transcriptions",
        axum::routing::post(|| async { r#"{"language":"en","text":"turn the radio on"}"# }),
    );
    let speech = speech::tests::fake("homeserver.invalid", app).await;
    let mut server = home.state.assistant.server.write().await;
    server.speech = Some(Arc::new(speech));
    server.online = true;
    drop(server);
    let ok = Some(json!({"type":"ok"}));
    for (input, lang, result, outcome) in [
        (
            Input::Audio(Bytes::from_static(b"RIFF")),
            Lang::En,
            ok.clone(),
            VoiceOutcome::Ok,
        ),
        (Input::Text("accendi la radio".into()), Lang::It, ok, VoiceOutcome::Ok),
        (Input::Text("play radio".into()), Lang::En, None, VoiceOutcome::Unknown),
        (
            Input::Text("metti la radio".into()),
            Lang::It,
            Some(json!({"type":"error","reason":"timeout","message":"timed out"})),
            VoiceOutcome::Unknown,
        ),
    ] {
        let state = home.state.clone();
        let user = home.user.clone();
        let (mut events, _) = state.hub.subscribe();
        let request = tokio::spawn(async move { state.assistant.run(&state, &user, input).await.unwrap() });
        home.command("play", result).await;
        let reply = request.await.unwrap();
        assert_eq!(reply.language, Some(lang));
        assert!(reply.outcome == outcome);
        let event = &events.recv().await.unwrap().event;
        assert_eq!(event.kind, "command.sent");
        assert_eq!(event.source, home.user.source());
        assert!(home.out.try_recv().is_err());
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let rows: Vec<String> = sqlx::query_scalar("SELECT details FROM logs WHERE plugin = 'assistant'")
                .fetch_all(&home.state.pool)
                .await
                .unwrap();
            if rows.len() >= 4 {
                assert_eq!(rows.len(), 4);
                assert!(rows.iter().all(|d| !d.contains("radio") && !d.contains("RIFF")));
                assert!(rows.iter().any(|d| d.contains("unknown")));
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn bilingual_power_and_brightness_dispatch_the_exact_plugin_payload() {
    let mut home = Home::new(false).await;
    for (phrase, lang, device, entity, name, data) in [
        ("turn on night", Lang::En, "night", "light", "turn_on", json!({})),
        ("spegni desk", Lang::It, "desk", "light", "turn_off", json!({})),
        ("accendi fan", Lang::It, "fan", "power", "turn_on", json!({})),
        ("turn fan off", Lang::En, "fan", "power", "turn_off", json!({})),
        (
            "set desk to 1%",
            Lang::En,
            "desk",
            "light",
            "set_brightness",
            json!({"brightness":1}),
        ),
        (
            "imposta desk al 100 per cento",
            Lang::It,
            "desk",
            "light",
            "set_brightness",
            json!({"brightness":100}),
        ),
    ] {
        let state = home.state.clone();
        let user = home.user.clone();
        let request = tokio::spawn(async move {
            state
                .assistant
                .run(&state, &user, Input::Text(phrase.into()))
                .await
                .unwrap()
        });
        let body = home.receive_command(Some(json!({"type":"ok"}))).await;
        assert_eq!(body["device"], device);
        assert_eq!(body["entity"], entity);
        assert_eq!(body["name"], name);
        assert_eq!(body["data"], data);
        let reply = request.await.unwrap();
        assert_eq!(reply.language, Some(lang));
        assert!(reply.outcome == VoiceOutcome::Ok);
        assert!(home.out.try_recv().is_err());
    }
}

#[tokio::test]
async fn invalid_ambiguous_and_off_brightness_never_dispatch() {
    let mut home = Home::new(false).await;
    for phrase in [
        "turn on light",
        "set light to 60 percent",
        "imposta fan al 60%",
        "set desk to 0%",
        "imposta desk al 101%",
        "set desk to 1.5%",
        "set desk to -1%",
        "imposta desk a 60 gradi",
        "set night to 60%",
    ] {
        let state = &home.state;
        let reply = state
            .assistant
            .run(state, &home.user, Input::Text(phrase.into()))
            .await
            .unwrap();
        assert!(
            matches!(reply.outcome, VoiceOutcome::Unrecognized | VoiceOutcome::Error),
            "{phrase}"
        );
        assert!(home.out.try_recv().is_err());
    }
}

#[tokio::test]
async fn confirmation_keeps_the_siren_guard_and_rechecks_dimmer_power() {
    let mut home = Home::new(true).await;
    let state = &home.state;
    let siren = state
        .assistant
        .run(state, &home.user, Input::Text("turn on siren".into()))
        .await
        .unwrap();
    assert!(siren.outcome == VoiceOutcome::Confirm);
    state.assistant.cancel(&home.user, &siren.id.unwrap()).unwrap();
    let held = state
        .assistant
        .run(state, &home.user, Input::Text("imposta desk al 60%".into()))
        .await
        .unwrap();
    assert!(held.outcome == VoiceOutcome::Confirm);
    assert_eq!(held.actions[0].data, json!({"brightness":60}));
    assert!(home.out.try_recv().is_err());
    let (mut events, _) = state.hub.subscribe();
    state
        .hub
        .send(Update::SetState {
            entity: held.actions[0].entity.clone(),
            state: json!({"on":false,"brightness":40}),
            available: true,
            cause: None,
            depth: 0,
        })
        .await
        .unwrap();
    events.recv().await.unwrap();
    let reply = state
        .assistant
        .confirm(state, &home.user, &held.id.unwrap())
        .await
        .unwrap();
    assert!(reply.outcome == VoiceOutcome::Error);
    assert!(home.out.try_recv().is_err());
}

#[tokio::test]
async fn one_risky_target_holds_the_group_and_partial_delivery_is_unknown() {
    let mut home = Home::new(false).await;
    let state = home.state.clone();
    let user = home.user.clone();
    let room = sqlx::query_scalar("INSERT INTO rooms (name,icon,position) VALUES ('Studio','office',0) RETURNING id")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    let device = state
        .hub
        .read(|s| s.devices.values().find(|d| d.key == "speaker").unwrap().id.clone());
    let (mut events, _) = state.hub.subscribe();
    state
        .hub
        .send(Update::Label {
            device,
            label: crate::model::Label {
                room: Some(room),
                ..Default::default()
            },
        })
        .await
        .unwrap();
    events.recv().await.unwrap();
    let held = state
        .assistant
        .run(&state, &user, Input::Text("press studio buttons".into()))
        .await
        .unwrap();
    assert_eq!(held.actions.len(), 2);
    assert!(held.outcome == VoiceOutcome::Confirm);
    assert!(home.out.try_recv().is_err());
    let request = tokio::spawn(async move { state.assistant.confirm(&state, &user, &held.id.unwrap()).await.unwrap() });
    home.command("press", Some(json!({"type":"ok"}))).await;
    home.command("press", Some(json!({"type":"error","message":"failed"})))
        .await;
    assert!(request.await.unwrap().outcome == VoiceOutcome::Unknown);
    assert!(home.out.try_recv().is_err());
}

#[tokio::test]
async fn risky_actions_are_single_use_and_credential_bound() {
    let mut home = Home::new(true).await;
    let a = home.state.assistant.clone();
    let reply = home.ask().await;
    assert!(reply.outcome == VoiceOutcome::Confirm);
    let id = reply.id.unwrap();
    let mut other = home.user.clone();
    other.credential = Credential::Token("another-token".into());
    assert!(matches!(
        a.confirm(&home.state, &other, &id).await,
        Err(ApiError::NotFound)
    ));
    assert!(home.out.try_recv().is_err());
    let state = home.state.clone();
    let user = home.user.clone();
    let confirm_id = id.clone();
    let request = tokio::spawn(async move { state.assistant.confirm(&state, &user, &confirm_id).await.unwrap() });
    home.command("play", Some(json!({"type":"ok"}))).await;
    assert!(request.await.unwrap().outcome == VoiceOutcome::Ok);
    assert!(matches!(
        a.confirm(&home.state, &home.user, &id).await,
        Err(ApiError::NotFound)
    ));
    let cancelled = home.ask().await.id.unwrap();
    a.cancel(&home.user, &cancelled).unwrap();
    assert!(matches!(
        a.confirm(&home.state, &home.user, &cancelled).await,
        Err(ApiError::NotFound)
    ));
    let expired = home.ask().await.id.unwrap();
    a.pending.lock().unwrap().get_mut(&expired).unwrap().until = Instant::now();
    assert!(matches!(
        a.confirm(&home.state, &home.user, &expired).await,
        Err(ApiError::NotFound)
    ));
    let reply = home.ask().await;
    let (mut events, _) = home.state.hub.subscribe();
    home.state
        .hub
        .send(Update::SetState {
            entity: reply.actions[0].entity.clone(),
            state: Value::Null,
            available: false,
            cause: None,
            depth: 0,
        })
        .await
        .unwrap();
    events.recv().await.unwrap();
    let result = a.confirm(&home.state, &home.user, &reply.id.unwrap()).await.unwrap();
    assert!(result.outcome == VoiceOutcome::Error);
    assert!(home.out.try_recv().is_err());
}
