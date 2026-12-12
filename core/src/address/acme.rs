use std::path::PathBuf;
use std::time::Duration;

use futures_util::future::BoxFuture;
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, NewAccount, NewOrder, OrderStatus,
    RetryPolicy,
};
use sha2::{Digest, Sha256};

use super::{Challenge, Issued, Issuer};
use crate::tls::replace;

pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

pub struct Acme {
    pub directory: String,
    pub dir: PathBuf,
    pub root: Option<PathBuf>,
    pub propagation: Duration,
}

impl Acme {
    async fn account(&self) -> anyhow::Result<Account> {
        let digest = Sha256::digest(self.directory.as_bytes());
        let id: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
        let path = self.dir.join(format!("acme-account-{id}.json"));
        let builder = match &self.root {
            Some(root) => Account::builder_with_root(root)?,
            None => Account::builder()?,
        };
        if let Ok(text) = std::fs::read(&path) {
            match serde_json::from_slice::<AccountCredentials>(&text) {
                Ok(credentials) => return Ok(builder.from_credentials(credentials).await?),
                Err(e) => tracing::warn!(error = %e, "unreadable ACME account; creating a new one"),
            }
        }
        let (account, credentials) = builder
            .create(
                &NewAccount {
                    contact: &[],
                    terms_of_service_agreed: true,
                    only_return_existing: false,
                },
                self.directory.clone(),
                None,
            )
            .await?;
        std::fs::create_dir_all(&self.dir)?;
        replace(&path, &serde_json::to_vec(&credentials)?)?;
        Ok(account)
    }

    async fn run(&self, host: &str, dns: Challenge<'_>) -> anyhow::Result<Issued> {
        let account = self.account().await?;
        let identifiers = [Identifier::Dns(host.to_owned())];
        let mut order = account.new_order(&NewOrder::new(&identifiers)).await?;
        let retry = RetryPolicy::new().timeout(Duration::from_secs(120));
        let ready = async {
            {
                let mut authorizations = order.authorizations();
                while let Some(authorization) = authorizations.next().await {
                    let mut authorization = authorization?;
                    match authorization.status {
                        AuthorizationStatus::Pending => {}
                        AuthorizationStatus::Valid => continue,
                        status => anyhow::bail!("authorization {status:?}"),
                    }
                    let mut challenge = authorization
                        .challenge(ChallengeType::Dns01)
                        .ok_or_else(|| anyhow::anyhow!("no dns-01 challenge"))?;
                    dns.set(&challenge.key_authorization().dns_value()).await?;
                    tokio::time::sleep(self.propagation).await;
                    challenge.set_ready().await?;
                }
            }
            Ok(order.poll_ready(&retry).await?)
        }
        .await;
        let _ = dns.clear().await;
        let status = ready?;
        anyhow::ensure!(status == OrderStatus::Ready, "order {status:?}");
        let key = rcgen::KeyPair::generate()?;
        let csr = rcgen::CertificateParams::new(vec![host.to_owned()])?.serialize_request(&key)?;
        order.finalize_csr(csr.der()).await?;
        let chain = order.poll_certificate(&retry).await?;
        Ok(Issued {
            chain,
            key: key.serialize_pem(),
        })
    }
}

impl Issuer for Acme {
    fn issue<'a>(&'a self, host: &'a str, dns: Challenge<'a>) -> BoxFuture<'a, anyhow::Result<Issued>> {
        Box::pin(self.run(host, dns))
    }
}
