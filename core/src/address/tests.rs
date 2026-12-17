use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;

const TOKEN: &str = "6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d";

#[derive(Default)]
struct FakeRecords {
    calls: Mutex<Vec<String>>,
    refuse: AtomicBool,
}

impl Records for Arc<FakeRecords> {
    fn update<'a>(&'a self, name: &'a str, _: &'a Token, change: Change<'a>) -> BoxFuture<'a, Result<(), RecordError>> {
        let call = match change {
            Change::A(ip) => format!("{name} a {ip}"),
            Change::Txt(v) => format!("{name} txt {v}"),
            Change::ClearTxt => format!("{name} clear"),
        };
        self.calls.lock().unwrap().push(call);
        let refuse = self.refuse.load(Ordering::SeqCst);
        Box::pin(async move { if refuse { Err(RecordError::Refused) } else { Ok(()) } })
    }
}

#[derive(Default)]
struct FakeIssuer {
    issued: AtomicUsize,
    fail: AtomicBool,
    expired: AtomicBool,
}

impl Issuer for Arc<FakeIssuer> {
    fn issue<'a>(&'a self, host: &'a str, dns: Challenge<'a>) -> BoxFuture<'a, anyhow::Result<Issued>> {
        Box::pin(async move {
            dns.set("proof").await?;
            dns.clear().await?;
            anyhow::ensure!(!self.fail.load(Ordering::SeqCst), "acme down");
            self.issued.fetch_add(1, Ordering::SeqCst);
            let key = rcgen::KeyPair::generate()?;
            let mut params = rcgen::CertificateParams::new(vec![host.to_owned()])?;
            params.not_before = rcgen::date_time_ymd(2000, 1, 1);
            params.not_after = if self.expired.load(Ordering::SeqCst) {
                rcgen::date_time_ymd(2001, 1, 1)
            } else {
                rcgen::date_time_ymd(2100, 1, 1)
            };
            Ok(Issued {
                chain: params.self_signed(&key)?.pem(),
                key: key.serialize_pem(),
            })
        })
    }
}

struct Fixture {
    address: Address,
    records: Arc<FakeRecords>,
    issuer: Arc<FakeIssuer>,
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("t.db")).await.unwrap();
        let (records, issuer) = (Arc::default(), Arc::default());
        let address = Fixture::open(&pool, dir.path(), &records, &issuer).await;
        Fixture {
            address,
            records,
            issuer,
            pool,
            dir,
        }
    }

    async fn open(pool: &SqlitePool, dir: &Path, records: &Arc<FakeRecords>, issuer: &Arc<FakeIssuer>) -> Address {
        let tls = crate::tls::load(&dir.join("tls")).unwrap();
        Address::load(Parts {
            pool: pool.clone(),
            key: MasterKey::from_bytes(&[7; 32]).unwrap(),
            certs: tls.certs,
            logs: Logs::spawn(pool.clone()),
            records: Box::new(records.clone()),
            issuer: Box::new(issuer.clone()),
            dir: dir.join("tls"),
            host_ip: None,
        })
        .await
        .unwrap()
    }

    async fn reopen(&self) -> Address {
        Fixture::open(&self.pool, self.dir.path(), &self.records, &self.issuer).await
    }

    async fn setup(&self, name: &str, ip: [u8; 4]) -> AddressJob {
        self.address
            .start(name.into(), Token::parse(TOKEN).unwrap(), ip.into())
            .unwrap();
        for _ in 0..500 {
            let setup = self.address.status().setup.unwrap();
            if setup.stage == AddressStage::Done || setup.error.is_some() {
                return setup;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("setup did not finish");
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.records.calls.lock().unwrap())
    }
}

#[test]
fn validates_input() {
    assert_eq!(parse_name(" Demo-1.duckdns.org "), Some("demo-1".into()));
    for bad in ["", "-a", "a-", "a.b", "a_b", "ü", &"a".repeat(64)] {
        assert_eq!(parse_name(bad), None, "{bad}");
    }
    assert!(Token::parse(TOKEN).is_some());
    for bad in [
        "",
        "6c3a1f2e9b4d4e1a8f7c2d5e6a7b8c9d",
        "{6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d}",
        "x&ip=1",
    ] {
        assert!(Token::parse(bad).is_none(), "{bad}");
    }
    assert!(!format!("{:?}", Token::parse(TOKEN).unwrap()).contains("6c3a"));
    assert_eq!(parse_ip("192.168.1.20"), Some(Ipv4Addr::new(192, 168, 1, 20)));
    for bad in ["8.8.8.8", "127.0.0.1", "0.0.0.0", "::1", "192.168.1"] {
        assert_eq!(parse_ip(bad), None, "{bad}");
    }
}

#[test]
fn host_hint_skips_docker_and_vm_ranges() {
    assert_eq!(host_hint("192.168.1.94"), Some(Ipv4Addr::new(192, 168, 1, 94)));
    assert_eq!(host_hint("10.0.0.5"), Some(Ipv4Addr::new(10, 0, 0, 5)));
    for vm in [
        "172.17.0.1",
        "172.16.0.2",
        "172.31.255.1",
        "192.168.65.3",
        "8.8.8.8",
        "127.0.0.1",
        "",
    ] {
        assert_eq!(host_hint(vm), None, "{vm}");
    }
}

#[test]
fn backoff_doubles_to_twelve_hours() {
    let hours: Vec<u64> = (1..8).map(|n| backoff(n).as_secs() / 3600).collect();
    assert_eq!(hours, [1, 2, 4, 8, 12, 12, 12]);
    assert_eq!(backoff(u32::MAX), 12 * HOUR);
}

#[tokio::test]
async fn setup_sets_records_issues_and_survives_a_restart() {
    let f = Fixture::new().await;
    let setup = f.setup("demo", [192, 168, 1, 20]).await;
    assert_eq!((setup.stage, setup.error), (AddressStage::Done, None));
    assert_eq!(
        f.calls(),
        ["demo clear", "demo a 192.168.1.20", "demo txt proof", "demo clear"]
    );
    let status = f.address.status();
    assert_eq!(status.name.as_deref(), Some("demo"));
    assert_eq!(status.ip.as_deref(), Some("192.168.1.20"));
    assert!(status.ok && status.expires.is_some());
    assert!(f.address.serves("demo.duckdns.org"));
    assert_eq!(f.address.host().as_deref(), Some("demo.duckdns.org"));

    let sealed: Vec<u8> = sqlx::query_scalar("SELECT token FROM address")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(!sealed.windows(8).any(|w| w == &TOKEN.as_bytes()[..8]));
    let key = f.dir.path().join("tls/acme/demo.duckdns.org-key.pem");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(key).unwrap().permissions()) & 0o777,
        0o600
    );

    let again = f.reopen().await;
    assert!(again.serves("demo.duckdns.org"));
    assert!(again.status().ok);
    assert!(!again.due(now_ms()));
    assert_eq!(f.issuer.issued.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn refused_token_stops_before_saving() {
    let f = Fixture::new().await;
    f.records.refuse.store(true, Ordering::SeqCst);
    let setup = f.setup("demo", [192, 168, 1, 20]).await;
    assert_eq!(
        (setup.stage, setup.error),
        (AddressStage::Token, Some(AddressFailure::TokenRefused))
    );
    assert_eq!(f.calls(), ["demo clear"]);
    assert_eq!(f.address.status().name, None);
    assert_eq!(f.reopen().await.status().name, None);
}

#[tokio::test]
async fn new_ip_keeps_the_certificate_and_new_name_replaces_it() {
    let f = Fixture::new().await;
    f.setup("demo", [192, 168, 1, 20]).await;
    f.calls();
    f.setup("demo", [10, 0, 0, 5]).await;
    assert_eq!(f.calls(), ["demo clear", "demo a 10.0.0.5"]);
    assert_eq!(f.issuer.issued.load(Ordering::SeqCst), 1);

    f.setup("test", [10, 0, 0, 5]).await;
    assert_eq!(f.issuer.issued.load(Ordering::SeqCst), 2);
    assert!(f.address.serves("test.duckdns.org"));
    let files: Vec<_> = std::fs::read_dir(f.dir.path().join("tls/acme"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|n| n.starts_with("test.duckdns.org")));
}

#[tokio::test]
async fn certificate_failure_keeps_the_settings_for_renewal() {
    let f = Fixture::new().await;
    f.issuer.fail.store(true, Ordering::SeqCst);
    let setup = f.setup("demo", [192, 168, 1, 20]).await;
    assert_eq!(
        (setup.stage, setup.error),
        (AddressStage::Certificate, Some(AddressFailure::CertificateFailed))
    );
    assert_eq!(f.address.status().name.as_deref(), Some("demo"));
    assert!(!f.address.status().ok);

    let restored = f.reopen().await;
    let mut failures = 0;
    assert_eq!(restored.tick(&mut failures).await, HOUR);
    assert_eq!(restored.tick(&mut failures).await, 2 * HOUR);
    f.issuer.fail.store(false, Ordering::SeqCst);
    assert!(restored.tick(&mut failures).await >= HOUR);
    assert_eq!(failures, 0);
    assert!(restored.serves("demo.duckdns.org") && restored.status().ok);
}

#[tokio::test]
async fn renews_when_due_and_waits_otherwise() {
    let f = Fixture::new().await;
    let mut failures = 0;
    assert_eq!(f.address.tick(&mut failures).await, DAY);
    f.issuer.expired.store(true, Ordering::SeqCst);
    f.setup("demo", [192, 168, 1, 20]).await;
    assert!(!f.address.status().ok);
    f.calls();
    f.issuer.expired.store(false, Ordering::SeqCst);
    assert_eq!(f.address.tick(&mut failures).await, DAY);
    assert_eq!(f.issuer.issued.load(Ordering::SeqCst), 2);
    assert_eq!(f.calls()[0], "demo a 192.168.1.20");
    assert_eq!(f.address.tick(&mut failures).await, DAY);
    assert_eq!(f.issuer.issued.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn one_job_at_a_time() {
    let f = Fixture::new().await;
    let _work = f.address.0.work.lock().await;
    assert!(
        f.address
            .start("demo".into(), Token::parse(TOKEN).unwrap(), [192, 168, 1, 20].into())
            .is_err()
    );
    assert!(f.address.check("demo", &Token::parse(TOKEN).unwrap()).await.is_err());
    assert!(f.calls().is_empty());
}

#[tokio::test]
async fn export_and_import_carry_the_settings_to_another_instance() {
    let f = Fixture::new().await;
    f.setup("demo", [192, 168, 1, 20]).await;
    let mut conn = f.pool.acquire().await.unwrap();
    let saved = f.address.export(&mut conn).await.unwrap().unwrap();
    assert_eq!(
        (saved.name.as_str(), saved.ip.as_str(), saved.token.as_str()),
        ("demo", "192.168.1.20", TOKEN)
    );
    assert!(saved.valid() && !format!("{saved:?}").contains(&TOKEN[..8]));

    let other = Fixture::new().await;
    let mut conn = other.pool.acquire().await.unwrap();
    other.address.import(&mut conn, Some(&saved)).await.unwrap();
    other.address.reload().await;
    let status = other.address.status();
    assert_eq!(
        (status.name.as_deref(), status.ip.as_deref(), status.ok),
        (Some("demo"), Some("192.168.1.20"), false)
    );
    assert!(other.address.due(now_ms()));

    other.address.import(&mut conn, None).await.unwrap();
    other.address.reload().await;
    assert_eq!(other.address.status().name, None);
    let bad = Saved {
        ip: "8.8.8.8".into(),
        ..saved
    };
    assert!(other.address.import(&mut conn, Some(&bad)).await.is_err());
}

#[tokio::test]
async fn setup_failure_waits_and_restore_issues_promptly() {
    let f = Fixture::new().await;
    tokio::spawn(f.address.clone().renewals());
    tokio::time::sleep(Duration::from_millis(50)).await;
    f.issuer.fail.store(true, Ordering::SeqCst);
    f.setup("demo", [192, 168, 1, 20]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        f.calls(),
        ["demo clear", "demo a 192.168.1.20", "demo txt proof", "demo clear"]
    );

    f.issuer.fail.store(false, Ordering::SeqCst);
    let mut conn = f.pool.acquire().await.unwrap();
    let saved = f.address.export(&mut conn).await.unwrap();
    f.address.import(&mut conn, saved.as_ref()).await.unwrap();
    f.address.reload().await;
    for _ in 0..500 {
        if f.address.status().ok {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(f.address.serves("demo.duckdns.org") && f.address.status().ok);
}
