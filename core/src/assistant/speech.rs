use std::net::Ipv4Addr;
use std::time::Duration;

use anyhow::{anyhow, ensure};
use axum::body::Bytes;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, HOST, HeaderValue};
use axum::http::{Request, uri::Authority};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::{BodyExt, Full, Limited};
use hyper_rustls::{ConfigBuilderExt, FixedServerNameResolver, HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustls::{ClientConfig, RootCertStore};
use serde::Deserialize;
use tokio::time::timeout;

use super::settings::endpoint;
use crate::auth::Lang;

const TRANSCRIPTIONS: &str = "/v1/audio/transcriptions";
const MAX_RESPONSE: usize = 64 * 1024;

pub(super) struct Speech {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    endpoint: String,
    host: Authority,
    authorization: Option<HeaderValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    version: u8,
    pub origin: String,
    pub ip: String,
    ca_pem: String,
    token: String,
}

impl Link {
    pub(super) fn parse(bytes: &[u8]) -> anyhow::Result<Self> {
        let link: Self = serde_json::from_slice(bytes).map_err(|_| anyhow!("invalid speech link"))?;
        ensure!(link.version == 1, "unexpected speech link");
        Ok(link)
    }
}

#[derive(Deserialize)]
struct Transcript {
    text: String,
    language: Option<String>,
    detected_language: Option<String>,
}

impl Speech {
    pub(super) fn paired(link: &Link, saved: Option<(String, String)>) -> anyhow::Result<(Self, bool)> {
        let saved = saved.filter(|(origin, ip)| origin == &link.origin && ip == &link.ip);
        let (origin, ip) = match &saved {
            Some((origin, ip)) => endpoint(origin, ip),
            None => endpoint(&link.origin, &link.ip),
        }
        .ok_or_else(|| anyhow!("invalid speech endpoint"))?;
        let authority = link.origin.strip_suffix('/').unwrap_or(&link.origin);
        ensure!(
            authority.eq_ignore_ascii_case(&origin) || authority.eq_ignore_ascii_case(&format!("{origin}:443")),
            "invalid speech origin"
        );
        ensure!(
            URL_SAFE_NO_PAD.decode(&link.token).is_ok_and(|bytes| bytes.len() == 32),
            "invalid speech credential"
        );
        let mut certs = CertificateDer::pem_slice_iter(link.ca_pem.as_bytes());
        let mut roots = RootCertStore::empty();
        roots.add(certs.next().ok_or_else(|| anyhow!("missing speech root"))??)?;
        ensure!(certs.next().is_none(), "expected one speech root");
        let tls = ClientConfig::builder_with_provider(crate::tls::provider())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let mut speech = Self::with_tls(&origin, ip, tls)?;
        ensure!(
            speech.host.host().parse::<Ipv4Addr>().is_err(),
            "expected speech hostname"
        );
        let mut header = HeaderValue::from_str(&format!("Bearer {}", link.token))?;
        header.set_sensitive(true);
        speech.authorization = Some(header);
        Ok((speech, saved.is_none()))
    }

    pub(super) fn new(origin: &str, ip: Ipv4Addr) -> anyhow::Result<Self> {
        let tls = ClientConfig::builder_with_provider(crate::tls::provider())
            .with_safe_default_protocol_versions()?
            .try_with_platform_verifier()
            .map_err(|_| anyhow!("speech TLS unavailable"))?
            .with_no_client_auth();
        Self::with_tls(origin, ip, tls)
    }

    fn with_tls(origin: &str, ip: Ipv4Addr, tls: ClientConfig) -> anyhow::Result<Self> {
        let host: Authority = origin
            .strip_prefix("https://")
            .and_then(|authority| authority.parse().ok())
            .ok_or_else(|| anyhow!("invalid speech origin"))?;
        let name = ServerName::try_from(host.host().to_owned()).map_err(|_| anyhow!("invalid speech host"))?;
        let https = HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_only()
            .with_server_name_resolver(FixedServerNameResolver::new(name))
            .enable_http1()
            .build();
        Ok(Self {
            client: Client::builder(TokioExecutor::new()).build(https),
            endpoint: format!("https://{ip}:{}", host.port_u16().unwrap_or(443)),
            host,
            authorization: None,
        })
    }

    async fn send(&self, request: axum::http::request::Builder, body: Bytes) -> Option<Bytes> {
        let mut request = request.header(HOST, self.host.as_str()).body(Full::new(body)).ok()?;
        if let Some(header) = &self.authorization {
            request.headers_mut().insert(AUTHORIZATION, header.clone());
        }
        let response = self.client.request(request).await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body = Limited::new(response.into_body(), MAX_RESPONSE).collect().await.ok()?;
        Some(body.to_bytes())
    }

    pub(super) async fn healthy(&self) -> bool {
        let request = Request::get(format!("{}/health", self.endpoint));
        matches!(
            timeout(Duration::from_secs(3), self.send(request, Bytes::new())).await,
            Ok(Some(_))
        )
    }

    pub(super) async fn transcribe(&self, wav: Bytes, language: Option<Lang>) -> anyhow::Result<(Lang, String)> {
        timeout(Duration::from_secs(10), async {
            let first = self.recognize(&wav, language).await?;
            if let Some(lang) = language {
                return Some((lang, first.text));
            }
            let detected = first.detected_language.or(first.language)?;
            match detected.trim().to_ascii_lowercase().as_str() {
                "en" | "english" => Some((Lang::En, first.text)),
                "it" | "italian" => Some((Lang::It, first.text)),
                "" | "auto" => None,
                _ => Some((Lang::En, self.recognize(&wav, Some(Lang::En)).await?.text)),
            }
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(|| anyhow!("speech transcription failed"))
    }

    async fn recognize(&self, wav: &[u8], language: Option<Lang>) -> Option<Transcript> {
        let language = match language {
            None => "auto",
            Some(Lang::En) => "en",
            Some(Lang::It) => "it",
        };
        let boundary = format!("casona-{:032x}", rand::random::<u128>());
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\n{language}\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\nverbose_json\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(wav);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let request = Request::post(format!("{}{TRANSCRIPTIONS}", self.endpoint))
            .header(CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"));
        let response = self.send(request, body.into()).await?;
        serde_json::from_slice(&response).ok()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::net::TcpListener;

    use axum::Router;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::Redirect;
    use axum::routing::{get, post};
    use axum_server::tls_rustls::RustlsConfig;
    use serde_json::{Value, json};

    use super::*;

    const HOSTNAME: &str = "homeserver.invalid";

    pub(in crate::assistant) fn link(root: &str) -> Value {
        json!({
            "version": 1, "origin": "https://dictation.test:8743", "ip": "10.23.45.67",
            "ca_pem": root, "token": crate::auth::random_secret()
        })
    }

    async fn serve(app: Router, chain: Vec<Vec<u8>>, key: Vec<u8>) -> u16 {
        let tls = RustlsConfig::from_der(chain, key).await.unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = axum_server::from_tcp_rustls(listener, tls).unwrap();
        tokio::spawn(async move { server.serve(app.into_make_service()).await.unwrap() });
        port
    }

    pub(in crate::assistant) async fn fake(cert_name: &str, app: Router) -> Speech {
        let generated = rcgen::generate_simple_self_signed(vec![cert_name.to_owned()]).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(generated.cert.der().clone()).unwrap();
        let port = serve(
            app,
            vec![generated.cert.der().to_vec()],
            generated.signing_key.serialize_der(),
        )
        .await;
        let origin = format!("https://{HOSTNAME}:{port}");
        let tls = ClientConfig::builder_with_provider(crate::tls::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        Speech::with_tls(&origin, Ipv4Addr::LOCALHOST, tls).unwrap()
    }

    #[tokio::test]
    async fn managed_speech_authenticates_both_routes_and_trusts_only_its_issuer() {
        use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};

        let ca = || {
            let mut params = CertificateParams::default();
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params
        };
        let root = CertifiedIssuer::self_signed(ca(), KeyPair::generate().unwrap()).unwrap();
        let intermediate = CertifiedIssuer::signed_by(ca(), KeyPair::generate().unwrap(), &root).unwrap();
        let key = KeyPair::generate().unwrap();
        let leaf = CertificateParams::new(vec!["dictation.test".into()])
            .unwrap()
            .signed_by(&key, &intermediate)
            .unwrap();
        let mut config = link(&root.pem());
        let expected = format!("Bearer {}", config["token"].as_str().unwrap());
        let handle = move |headers: HeaderMap| async move {
            assert_eq!(headers[HOST], "dictation.test:8743");
            if headers.get(AUTHORIZATION).is_some_and(|v| v == &expected) {
                Ok(r#"{"language":"it","text":"accendi la radio"}"#)
            } else {
                Err(StatusCode::UNAUTHORIZED)
            }
        };
        let app = Router::new()
            .route("/health", get(handle.clone()))
            .route(TRANSCRIPTIONS, post(handle));
        let port = serve(
            app,
            vec![leaf.der().to_vec(), intermediate.der().to_vec()],
            key.serialize_der(),
        )
        .await;
        let client = |config: &Value| {
            let link = Link::parse(&serde_json::to_vec(config).unwrap()).unwrap();
            let (mut client, _) = Speech::paired(&link, None).unwrap();
            assert_eq!(client.endpoint, "https://10.23.45.67:8743");
            client.endpoint = format!("https://127.0.0.1:{port}");
            client
        };
        let speech = client(&config);
        assert!(speech.healthy().await);
        assert_eq!(speech.transcribe(Bytes::new(), None).await.unwrap().0, Lang::It);
        let mut wrong_name = config.clone();
        wrong_name["origin"] = json!("https://other.test:8743");
        assert!(!client(&wrong_name).healthy().await);
        let mut wrong_root = config.clone();
        wrong_root["ca_pem"] = json!(
            CertifiedIssuer::self_signed(ca(), KeyPair::generate().unwrap())
                .unwrap()
                .pem()
        );
        assert!(!client(&wrong_root).healthy().await);
        config["token"] = json!(crate::auth::random_secret());
        let denied = client(&config);
        assert!(!denied.healthy().await);
        assert!(denied.transcribe(Bytes::new(), None).await.is_err());
    }

    #[test]
    fn rejects_invalid_links_without_echoing_credentials() {
        let root = rcgen::generate_simple_self_signed(vec![HOSTNAME.into()])
            .unwrap()
            .cert
            .pem();
        for (field, value) in [
            ("version", json!(2)),
            ("ip", json!("203.0.113.1")),
            ("ip", json!("127.0.0.1")),
            ("ip", json!("169.254.1.2")),
            ("origin", json!("http://dictation.test")),
            ("origin", json!("https://user@dictation.test")),
            ("origin", json!("https://dictation.test/path")),
            ("origin", json!("https://dictation.test/path/..")),
            ("origin", json!("https://dictation.test?query")),
            ("origin", json!("https://dictation.test#fragment")),
            ("origin", json!("https://dictation.test:0")),
            ("origin", json!("https://dictation.test:65536")),
            ("origin", json!("https://10.23.45.67")),
            ("origin", json!("https://[::1]")),
            ("ca_pem", json!("")),
            ("ca_pem", json!(root.repeat(2))),
            ("token", json!("short")),
            ("token", json!("+".repeat(43))),
        ] {
            let mut config = link(&root);
            config[field] = value;
            let error = Link::parse(&serde_json::to_vec(&config).unwrap())
                .and_then(|link| Speech::paired(&link, None))
                .err()
                .unwrap();
            assert!(!format!("{error:?}").contains(config["token"].as_str().unwrap()));
        }
    }

    #[tokio::test]
    async fn pins_the_address_but_uses_the_origin_for_tls_and_host() {
        let app = Router::new().route("/health", get(|| async { "ok" })).route(
            "/v1/audio/transcriptions",
            post(|headers: HeaderMap, body: Bytes| async move {
                assert!(!headers.contains_key(AUTHORIZATION));
                assert!(headers[HOST].to_str().unwrap().starts_with("homeserver.invalid:"));
                let boundary = headers[CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .strip_prefix("multipart/form-data; boundary=")
                    .unwrap();
                let body = String::from_utf8_lossy(&body);
                assert!(body.starts_with(&format!("--{boundary}\r\n")));
                assert!(body.contains("name=\"language\"\r\n\r\nauto\r\n"));
                assert!(body.contains("name=\"response_format\"\r\n\r\nverbose_json\r\n"));
                assert!(body.contains("name=\"file\"; filename=\"audio.wav\""));
                assert!(body.ends_with(&format!("audio/wav\r\n\r\nRIFF\0\r\n--{boundary}--\r\n")));
                r#"{"language":"italian","text":"accendi la radio","segments":[]}"#
            }),
        );
        let speech = fake(HOSTNAME, app).await;
        assert!(speech.healthy().await);
        let result = speech.transcribe(Bytes::from_static(b"RIFF\0"), None).await.unwrap();
        assert_eq!(result, (Lang::It, "accendi la radio".into()));
        let untrusted = Speech::new(&format!("https://{}", speech.host), Ipv4Addr::LOCALHOST).unwrap();
        assert!(!untrusted.healthy().await);
        assert!(Speech::new(&format!("http://{}", speech.host), Ipv4Addr::LOCALHOST).is_err());
    }

    #[tokio::test]
    async fn rejects_a_trusted_certificate_for_another_host() {
        let app = Router::new().route("/health", get(|| async { "ok" }));
        assert!(!fake("other.invalid", app).await.healthy().await);
    }

    #[tokio::test]
    async fn auto_retries_another_language_in_english_but_fixed_never_retries() {
        let (sent, mut seen) = tokio::sync::mpsc::unbounded_channel();
        let app = Router::new().route(
            TRANSCRIPTIONS,
            post(move |body: String| async move {
                let (_, part) = body.split_once("name=\"language\"\r\n\r\n").unwrap();
                let language = part.lines().next().unwrap();
                sent.send(language.to_owned()).unwrap();
                match language {
                    "auto" => r#"{"language":"auto","detected_language":"fr","text":"bonjour"}"#,
                    "en" => r#"{"language":"en","text":"hello"}"#,
                    "it" => r#"{"text":"ciao"}"#,
                    _ => panic!(),
                }
            }),
        );
        let speech = fake(HOSTNAME, app).await;
        let wav = Bytes::from_static(b"RIFF");
        assert_eq!(
            speech.transcribe(wav.clone(), None).await.unwrap(),
            (Lang::En, "hello".into())
        );
        assert_eq!(
            speech.transcribe(wav, Some(Lang::It)).await.unwrap(),
            (Lang::It, "ciao".into())
        );
        assert_eq!(seen.try_recv().unwrap(), "auto");
        assert_eq!(seen.try_recv().unwrap(), "en");
        assert_eq!(seen.try_recv().unwrap(), "it");
        assert!(seen.try_recv().is_err());
    }

    #[tokio::test]
    async fn rejects_redirects_and_oversize_responses_without_leaking_content() {
        let app = Router::new()
            .route("/health", get(|| async { Redirect::temporary("/ok") }))
            .route("/ok", get(|| async { "ok" }))
            .route(
                TRANSCRIPTIONS,
                post(|| async { format!(r#"{{"language":"en","text":"private{}"}}"#, "x".repeat(MAX_RESPONSE)) }),
            );
        let speech = fake(HOSTNAME, app).await;
        assert!(!speech.healthy().await);
        let error = speech
            .transcribe(Bytes::from_static(b"private"), None)
            .await
            .unwrap_err();
        assert!(!format!("{error:?}").contains("private"));
    }
}
