use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use axum_server::tls_rustls::RustlsConfig;
use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

pub struct Tls {
    pub config: RustlsConfig,
    pub user_supplied: bool,
    pub certs: Arc<Certs>,
}

#[derive(Debug)]
pub struct Certs {
    fallback: Arc<CertifiedKey>,
    named: RwLock<Option<(String, Arc<CertifiedKey>)>>,
}

impl ResolvesServerCert for Certs {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        if let Some(sni) = hello.server_name()
            && let Ok(named) = self.named.read()
            && let Some((host, key)) = named.as_ref()
            && host.eq_ignore_ascii_case(sni)
        {
            return Some(key.clone());
        }
        Some(self.fallback.clone())
    }
}

impl Certs {
    pub fn new(cert_pem: &[u8], key_pem: &[u8]) -> anyhow::Result<Self> {
        Ok(Certs {
            fallback: Arc::new(certified(cert_pem, key_pem)?),
            named: RwLock::default(),
        })
    }

    pub fn set(&self, host: &str, cert_pem: &[u8], key_pem: &[u8]) -> anyhow::Result<()> {
        let key = Arc::new(certified(cert_pem, key_pem)?);
        *self
            .named
            .write()
            .map_err(|_| anyhow::anyhow!("certificate lock poisoned"))? = Some((host.to_owned(), key));
        Ok(())
    }

    pub fn serves(&self, host: &str) -> bool {
        self.named
            .read()
            .is_ok_and(|named| named.as_ref().is_some_and(|(h, _)| h.eq_ignore_ascii_case(host)))
    }
}

fn certified(cert_pem: &[u8], key_pem: &[u8]) -> anyhow::Result<CertifiedKey> {
    let chain = CertificateDer::pem_slice_iter(cert_pem).collect::<Result<Vec<_>, _>>()?;
    anyhow::ensure!(!chain.is_empty(), "no certificate in PEM");
    let key = PrivateKeyDer::from_pem_slice(key_pem)?;
    Ok(CertifiedKey::from_der(chain, key, &provider())?)
}

pub(crate) fn provider() -> Arc<CryptoProvider> {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
}

pub fn load(dir: &Path) -> anyhow::Result<Tls> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    let user_supplied = cert.exists() && key.exists();
    let (cert, key) = if user_supplied { (cert, key) } else { self_signed(dir)? };
    let certs = Arc::new(Certs::new(&std::fs::read(cert)?, &std::fs::read(key)?)?);
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(certs.clone());
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Tls {
        config: RustlsConfig::from_config(Arc::new(config)),
        user_supplied,
        certs,
    })
}

fn self_signed(dir: &Path) -> anyhow::Result<(PathBuf, PathBuf)> {
    let (cert, key) = (dir.join("selfsigned-cert.pem"), dir.join("selfsigned-key.pem"));
    if cert.exists() && key.exists() {
        return Ok((cert, key));
    }
    std::fs::create_dir_all(dir)?;
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned(), "casona".to_owned()])?;
    write_private(&key, generated.signing_key.serialize_pem().as_bytes())?;
    std::fs::write(&cert, generated.cert.pem())?;
    tracing::info!(path = %cert.display(), "generated self-signed certificate");
    Ok((cert, key))
}

pub(crate) fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(contents)
}

pub(crate) fn replace(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    write_private(&tmp, contents)?;
    std::fs::rename(tmp, path)
}

pub fn validity(cert_pem: &[u8]) -> Option<(i64, i64)> {
    let der = CertificateDer::pem_slice_iter(cert_pem).next()?.ok()?;
    der_validity(&der)
}

fn der_validity(der: &[u8]) -> Option<(i64, i64)> {
    let (0x30, cert, _) = tlv(der)? else { return None };
    let (0x30, tbs, _) = tlv(cert)? else { return None };
    let (tag, _, rest) = tlv(tbs)?;
    let rest = if tag == 0xa0 { tlv(rest)?.2 } else { rest };
    let (_, _, rest) = tlv(rest)?;
    let (_, _, rest) = tlv(rest)?;
    let (0x30, times, _) = tlv(rest)? else { return None };
    let (tag, from, rest) = tlv(times)?;
    let from = time(tag, from)?;
    let (tag, until, _) = tlv(rest)?;
    Some((from, time(tag, until)?))
}

fn tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let (bytes, rest) = rest.split_at(n);
        (bytes.iter().fold(0usize, |acc, &b| (acc << 8) | usize::from(b)), rest)
    };
    if rest.len() < len {
        return None;
    }
    let (value, rest) = rest.split_at(len);
    Some((tag, value, rest))
}

fn time(tag: u8, value: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(value).ok()?.strip_suffix('Z')?;
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (year, rest) = match (tag, text.len()) {
        (0x17, 12) => {
            let yy: i16 = text[..2].parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &text[2..])
        }
        (0x18, 14) => (text[..4].parse().ok()?, &text[4..]),
        _ => return None,
    };
    let part = |i: usize| rest[i..i + 2].parse::<i8>().ok();
    let date = jiff::civil::Date::new(year, part(0)?, part(2)?).ok()?;
    let at = jiff::civil::Time::new(part(4)?, part(6)?, part(8)?, 0).ok()?;
    let stamp = jiff::tz::TimeZone::UTC.to_timestamp(date.to_datetime(at)).ok()?;
    Some(stamp.as_millisecond())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn generates_once_and_prefers_user_cert() {
        let dir = tempfile::tempdir().unwrap();
        let first = load(dir.path()).unwrap();
        assert!(!first.user_supplied);
        let pem = std::fs::read(dir.path().join("selfsigned-cert.pem")).unwrap();
        load(dir.path()).unwrap();
        assert_eq!(pem, std::fs::read(dir.path().join("selfsigned-cert.pem")).unwrap());

        std::fs::copy(dir.path().join("selfsigned-cert.pem"), dir.path().join("cert.pem")).unwrap();
        std::fs::copy(dir.path().join("selfsigned-key.pem"), dir.path().join("key.pem")).unwrap();
        assert!(load(dir.path()).unwrap().user_supplied);
    }

    #[test]
    fn reads_validity() {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::new(vec!["a.duckdns.org".to_owned()]).unwrap();
        params.not_before = rcgen::date_time_ymd(2026, 12, 12);
        params.not_after = rcgen::date_time_ymd(2051, 3, 9);
        let pem = params.self_signed(&key).unwrap().pem();
        let (from, until) = validity(pem.as_bytes()).unwrap();
        assert_eq!(
            from,
            "2026-12-12T00:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        );
        assert_eq!(
            until,
            "2051-03-09T00:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        );
        assert_eq!(validity(b"junk"), None);
        let der = CertificateDer::from_pem_slice(pem.as_bytes()).unwrap();
        for cut in 0..der.len() / 2 {
            assert_eq!(der_validity(&der[..cut]), None);
        }
    }

    #[tokio::test]
    async fn sni_picks_the_named_cert_and_swaps_it_live() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let mut ca = rcgen::CertificateParams::default();
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let issuer = rcgen::CertifiedIssuer::self_signed(ca, rcgen::KeyPair::generate().unwrap()).unwrap();
        let leaf = |name: &str| {
            let key = rcgen::KeyPair::generate().unwrap();
            let cert = rcgen::CertificateParams::new(vec![name.to_owned()])
                .unwrap()
                .signed_by(&key, &issuer)
                .unwrap();
            (cert.pem(), key.serialize_pem())
        };
        let (cert, key) = leaf("localhost");
        let certs = Arc::new(Certs::new(cert.as_bytes(), key.as_bytes()).unwrap());
        let config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(certs.clone());
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let _ = acceptor.accept(stream).await;
                });
            }
        });
        let mut roots = rustls::RootCertStore::empty();
        roots.add(issuer.as_ref().der().clone()).unwrap();
        let connector = tokio_rustls::TlsConnector::from(Arc::new(
            rustls::ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        ));
        let connect = |name: &'static str| {
            let connector = connector.clone();
            async move {
                let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
                let name = rustls::pki_types::ServerName::try_from(name).unwrap();
                connector.connect(name, stream).await.is_ok()
            }
        };
        assert!(connect("localhost").await);
        assert!(!connect("a.duckdns.org").await);
        assert!(!certs.serves("a.duckdns.org"));

        let (cert, key) = leaf("a.duckdns.org");
        certs.set("a.duckdns.org", cert.as_bytes(), key.as_bytes()).unwrap();
        assert!(connect("a.duckdns.org").await);
        assert!(connect("localhost").await);
        assert!(certs.serves("A.duckdns.org"));
        assert!(certs.set("b.duckdns.org", cert.as_bytes(), b"junk").is_err());
        assert!(certs.serves("a.duckdns.org"));
    }
}
