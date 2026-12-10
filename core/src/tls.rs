use std::path::{Path, PathBuf};

use axum_server::tls_rustls::RustlsConfig;

pub struct Tls {
    pub config: RustlsConfig,
    pub user_supplied: bool,
}

pub async fn load(dir: &Path) -> anyhow::Result<Tls> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    if cert.exists() && key.exists() {
        let config = RustlsConfig::from_pem_file(cert, key).await?;
        return Ok(Tls {
            config,
            user_supplied: true,
        });
    }
    let (cert, key) = self_signed(dir)?;
    let config = RustlsConfig::from_pem_file(cert, key).await?;
    Ok(Tls {
        config,
        user_supplied: false,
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

fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn generates_once_and_prefers_user_cert() {
        let dir = tempfile::tempdir().unwrap();
        let first = load(dir.path()).await.unwrap();
        assert!(!first.user_supplied);
        let pem = std::fs::read(dir.path().join("selfsigned-cert.pem")).unwrap();
        load(dir.path()).await.unwrap();
        assert_eq!(pem, std::fs::read(dir.path().join("selfsigned-cert.pem")).unwrap());

        std::fs::copy(dir.path().join("selfsigned-cert.pem"), dir.path().join("cert.pem")).unwrap();
        std::fs::copy(dir.path().join("selfsigned-key.pem"), dir.path().join("key.pem")).unwrap();
        assert!(load(dir.path()).await.unwrap().user_supplied);
    }
}
