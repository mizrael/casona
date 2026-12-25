use std::time::Duration;

use axum::body::Bytes;
use axum::http::Request;
use futures_util::future::BoxFuture;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;

use super::{Change, RecordError, Records, Token};

const UPDATE: &str = "https://www.duckdns.org/update";
const TIMEOUT: Duration = Duration::from_secs(15);

pub struct DuckDns {
    client: Client<HttpsConnector<HttpConnector>, Empty<Bytes>>,
    base: &'static str,
}

impl DuckDns {
    pub fn new() -> anyhow::Result<Self> {
        let https = HttpsConnectorBuilder::new()
            .with_provider_and_platform_verifier(crate::tls::provider())?
            .https_only()
            .enable_http1()
            .build();
        Ok(Self::with(https, UPDATE))
    }

    fn with(https: HttpsConnector<HttpConnector>, base: &'static str) -> Self {
        DuckDns {
            client: Client::builder(TokioExecutor::new()).build(https),
            base,
        }
    }

    fn url(&self, name: &str, token: &Token, change: &Change<'_>) -> String {
        let mut url = url::Url::parse(self.base).expect("static DuckDNS URL");
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("domains", name).append_pair("token", token.expose());
            match change {
                Change::A(ip) => query.append_pair("ip", &ip.to_string()),
                Change::Txt(value) => query.append_pair("txt", value),
                Change::ClearTxt => query.append_pair("txt", "removed").append_pair("clear", "true"),
            };
        }
        url.into()
    }

    async fn send(&self, url: String) -> Result<(), RecordError> {
        let req = Request::get(url)
            .body(Empty::new())
            .map_err(|_| RecordError::Unavailable)?;
        let res = tokio::time::timeout(TIMEOUT, self.client.request(req))
            .await
            .map_err(|_| RecordError::Unavailable)?
            .map_err(|_| RecordError::Unavailable)?;
        if !res.status().is_success() {
            return Err(RecordError::Unavailable);
        }
        let body = tokio::time::timeout(TIMEOUT, Limited::new(res.into_body(), 256).collect())
            .await
            .map_err(|_| RecordError::Unavailable)?
            .map_err(|_| RecordError::Unavailable)?
            .to_bytes();
        match body.trim_ascii() {
            b"OK" => Ok(()),
            b"KO" => Err(RecordError::Refused),
            _ => Err(RecordError::Unavailable),
        }
    }
}

impl Records for DuckDns {
    fn update<'a>(
        &'a self,
        name: &'a str,
        token: &'a Token,
        change: Change<'a>,
    ) -> BoxFuture<'a, Result<(), RecordError>> {
        let url = self.url(name, token, &change);
        Box::pin(self.send(url))
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    const TOKEN: &str = "6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d";

    async fn fake(replies: Vec<&'static str>) -> (DuckDns, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base: &'static str = format!("http://{}/update", listener.local_addr().unwrap()).leak();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            for reply in replies {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = vec![0; 4096];
                let n = stream.read(&mut buf).await.unwrap();
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                log.lock()
                    .unwrap()
                    .push(head.split_whitespace().nth(1).unwrap().to_owned());
                let (status, body) = reply.split_once(' ').unwrap();
                let res = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(res.as_bytes()).await.unwrap();
            }
        });
        let https = HttpsConnectorBuilder::new()
            .with_provider_and_platform_verifier(crate::tls::provider())
            .unwrap()
            .https_or_http()
            .enable_http1()
            .build();
        (DuckDns::with(https, base), seen)
    }

    #[tokio::test]
    async fn sends_updates_and_reads_ok_and_ko() {
        let (dns, seen) = fake(vec!["200 OK", "200 KO\n", "200 OK", "500 OK", "200 nope"]).await;
        let token = Token::parse(TOKEN).unwrap();
        assert_eq!(dns.update("demo", &token, Change::ClearTxt).await, Ok(()));
        assert_eq!(
            dns.update("demo", &token, Change::A(Ipv4Addr::new(192, 168, 1, 20)))
                .await,
            Err(RecordError::Refused)
        );
        assert_eq!(dns.update("demo", &token, Change::Txt("a b&c")).await, Ok(()));
        assert_eq!(
            dns.update("demo", &token, Change::ClearTxt).await,
            Err(RecordError::Unavailable)
        );
        assert_eq!(
            dns.update("demo", &token, Change::ClearTxt).await,
            Err(RecordError::Unavailable)
        );
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen[..3],
            [
                format!("/update?domains=demo&token={TOKEN}&txt=removed&clear=true"),
                format!("/update?domains=demo&token={TOKEN}&ip=192.168.1.20"),
                format!("/update?domains=demo&token={TOKEN}&txt=a+b%26c"),
            ]
        );
    }

    #[tokio::test]
    async fn unreachable_is_unavailable() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base: &'static str = format!("http://{}/update", listener.local_addr().unwrap()).leak();
        drop(listener);
        let https = HttpsConnectorBuilder::new()
            .with_provider_and_platform_verifier(crate::tls::provider())
            .unwrap()
            .https_or_http()
            .enable_http1()
            .build();
        let dns = DuckDns::with(https, base);
        let token = Token::parse(TOKEN).unwrap();
        let err = dns.update("demo", &token, Change::ClearTxt).await.unwrap_err();
        assert_eq!(err, RecordError::Unavailable);
        assert!(!format!("{err} {err:?}").contains(TOKEN));
    }
}
