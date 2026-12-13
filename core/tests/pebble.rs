use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::http::Request;
use casona::address::{Acme, Address, AddressStage, Change, Parts, RecordError, Records, Token};
use futures_util::future::BoxFuture;
use http_body_util::Full;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use serde_json::json;

struct ChallTestSrv {
    base: String,
    client: Client<HttpConnector, Full<Bytes>>,
}

impl Records for ChallTestSrv {
    fn update<'a>(&'a self, name: &'a str, _: &'a Token, change: Change<'a>) -> BoxFuture<'a, Result<(), RecordError>> {
        let host = format!("_acme-challenge.{name}.duckdns.org.");
        let (path, body) = match change {
            Change::A(ip) => (
                "add-a",
                json!({"host": format!("{name}.duckdns.org."), "addresses": [ip.to_string()]}),
            ),
            Change::Txt(value) => ("set-txt", json!({"host": host, "value": value})),
            Change::ClearTxt => ("clear-txt", json!({"host": host})),
        };
        let req = Request::post(format!("{}/{path}", self.base))
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap();
        Box::pin(async move {
            let res = self.client.request(req).await.map_err(|_| RecordError::Unavailable)?;
            res.status().is_success().then_some(()).ok_or(RecordError::Unavailable)
        })
    }
}

fn env(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

#[tokio::test]
#[ignore = "needs the pebble compose profile; see docs/notes/deploy.md"]
async fn issues_a_certificate_through_pebble() {
    let dir = tempfile::tempdir().unwrap();
    let pool = casona::db::open(&dir.path().join("t.db")).await.unwrap();
    let tls = casona::tls::load(&dir.path().join("tls")).unwrap();
    let certs = tls.certs.clone();
    let parts = || Parts {
        pool: pool.clone(),
        key: casona::entries::MasterKey::from_bytes(&[7; 32]).unwrap(),
        certs: certs.clone(),
        logs: casona::logs::Logs::spawn(pool.clone()),
        records: Box::new(ChallTestSrv {
            base: env("CHALLTESTSRV", "http://challtestsrv:8055"),
            client: Client::builder(TokioExecutor::new()).build_http(),
        }),
        issuer: Box::new(Acme {
            directory: env("PEBBLE_DIRECTORY", "https://pebble:14000/dir"),
            dir: dir.path().join("tls"),
            root: Some(env("PEBBLE_ROOT", "/pebble/pebble.minica.pem").into()),
            propagation: Duration::ZERO,
        }),
        dir: dir.path().join("tls"),
        host_ip: None,
    };
    let address = Address::spawn(parts()).await.unwrap();
    address
        .start(
            "demo-test".into(),
            Token::parse("6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d").unwrap(),
            [192, 168, 1, 20].into(),
        )
        .unwrap();
    let mut setup = None;
    for _ in 0..240 {
        setup = address.status().setup;
        if setup
            .as_ref()
            .is_some_and(|s| s.stage == AddressStage::Done || s.error.is_some())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let setup = setup.unwrap();
    assert_eq!((setup.stage, setup.error), (AddressStage::Done, None));
    let status = address.status();
    assert!(status.ok, "{status:?}");
    assert!(status.expires.unwrap() - status.issued.unwrap() > 30 * 24 * 3600 * 1000);
    assert!(certs.serves("demo-test.duckdns.org"));
    assert!(dir.path().join("tls/acme/demo-test.duckdns.org.pem").exists());

    let fresh = casona::tls::load(&dir.path().join("tls")).unwrap();
    let restarted = Address::spawn(Parts {
        certs: Arc::clone(&fresh.certs),
        ..parts()
    })
    .await
    .unwrap();
    assert!(restarted.status().ok);
    assert!(fresh.certs.serves("demo-test.duckdns.org"));
}
