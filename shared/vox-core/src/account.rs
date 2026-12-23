//! Signing in, and the account (ARCHITECTURE.md, "Signing in").
//!
//! The flow: [`begin_sign_in`] checks the server (installed, not in maintenance) and starts Login Flow v2; the app
//! opens [`PendingSignIn::login_url`] in the system browser; [`PendingSignIn::wait`] polls until the person has
//! signed in there, then checks that Talk is enabled for them and returns the account with its credential, which the
//! app keeps in its [`CredentialStore`].
//!
//! **A certificate the system does not trust** stops sign-in with its details
//! ([`SignInError::untrusted_certificate`]). Once the person has checked its fingerprint and trusts it, sign-in starts
//! again with it among the trusted certificates, and the account keeps them
//! ([`Account::trusted_certificates`]; ARCHITECTURE.md, "Certificates").

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use talk_api::{Client, Credentials, LoginFlow, PresentedCertificate, Trust, TrustedCertificate};

#[derive(Debug, thiserror::Error)]
pub enum SignInError {
    #[error(transparent)]
    Api(#[from] talk_api::Error),
    #[error("the server is in maintenance; try again later")]
    Maintenance,
    #[error("the server is not set up yet")]
    NotInstalled,
    #[error("Nextcloud Talk is not enabled for this account on the server")]
    TalkNotEnabled,
    #[error("the sign-in in the browser was not finished in time")]
    Expired,
    #[error("the server answered for another address ({0}) than the one signed in to")]
    OtherServer(String),
}

impl SignInError {
    /// What the person is told (`crate::failure`); the technical reason goes to the log.
    pub fn words(&self) -> String {
        use crate::i18n::{fill, tr};
        match self {
            SignInError::Api(error) => crate::failure::say(crate::failure::Action::SignIn, error),
            SignInError::Maintenance => tr("The server is in maintenance. Try again later.").to_string(),
            SignInError::NotInstalled => tr("The server is not set up yet.").to_string(),
            SignInError::TalkNotEnabled => tr("Nextcloud Talk is not enabled for this account on the server.").to_string(),
            SignInError::Expired => tr("The sign-in in the browser was not finished in time. Sign in again.").to_string(),
            // Translators: {server} is the address the server gave for itself.
            SignInError::OtherServer(server) => fill(tr("The server answered for another address ({server}) than the one signed in to."), &[("server", server)]),
        }
    }

    /// The server's certificate, when sign-in stopped because it is not trusted: the app shows it and asks.
    pub fn untrusted_certificate(&self) -> Option<&PresentedCertificate> {
        match self {
            SignInError::Api(error) => error.untrusted_certificate(),
            _ => None,
        }
    }
}

/// A signed-in account: who, on which server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The server's base address, ending in `/`.
    pub server: String,
    pub login_name: String,
    /// The user id, for WebDAV and avatars; may differ from the login name.
    pub user_id: String,
    pub display_name: String,
    /// The certificates the person trusted for this account's servers beyond the system's: one per host, its
    /// fingerprint checked by the person (`talk_api::tls`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trusted_certificates: Vec<TrustedCertificate>,
}

impl Account {
    /// A stable key for the account: its user id at its server, for the key store, drafts and caches.
    pub fn key(&self) -> String {
        let server = self.server.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
        format!("{}@{server}", self.user_id)
    }

    /// A client for the account, signed in with its credential, accepting the certificates it trusts.
    pub fn client(&self, credentials: Credentials, user_agent: &str) -> talk_api::Result<Client> {
        Ok(Client::new_trusting(&self.server, user_agent, Trust::new(self.trusted_certificates.clone()))?.signed_in(credentials))
    }

    /// Trusts a certificate for its host, in place of any trusted for that host before.
    pub fn trust_certificate(&mut self, certificate: TrustedCertificate) {
        let trust = Trust::new(std::mem::take(&mut self.trusted_certificates));
        trust.trust(certificate);
        self.trusted_certificates = trust.certificates();
    }
}

/// Where the account's credential is kept: a platform's own store (ARCHITECTURE.md, "Native first on the Mac"). On
/// Linux the Secret Service through `oo7` (the Secret portal in a Flatpak), or a private file where a session has no
/// keyring; on the Mac the data-protection Keychain, this device only. Errors are the store's own words.
#[async_trait::async_trait]
pub trait CredentialStore: Send + Sync {
    /// Keeps the credential for an account, replacing one kept before.
    async fn save(&self, account_key: &str, credentials: &Credentials) -> Result<(), String>;
    /// The credential kept for an account, if any.
    async fn load(&self, account_key: &str) -> Result<Option<Credentials>, String>;
    /// Forgets it (signing out).
    async fn delete(&self, account_key: &str) -> Result<(), String>;
}

/// Credentials in memory: for tests.
#[derive(Default)]
pub struct MemoryCredentials {
    entries: Mutex<HashMap<String, Credentials>>,
}

#[async_trait::async_trait]
impl CredentialStore for MemoryCredentials {
    async fn save(&self, account_key: &str, credentials: &Credentials) -> Result<(), String> {
        self.entries.lock().map_err(|error| error.to_string())?.insert(account_key.to_string(), credentials.clone());
        Ok(())
    }

    async fn load(&self, account_key: &str) -> Result<Option<Credentials>, String> {
        Ok(self.entries.lock().map_err(|error| error.to_string())?.get(account_key).cloned())
    }

    async fn delete(&self, account_key: &str) -> Result<(), String> {
        self.entries.lock().map_err(|error| error.to_string())?.remove(account_key);
        Ok(())
    }
}

/// A sign-in waiting for the person to finish it in the browser.
pub struct PendingSignIn {
    client: Client,
    flow: LoginFlow,
    user_agent: String,
}

/// Checks the server and starts the browser sign-in, accepting the certificates the person has trusted so far.
pub async fn begin_sign_in(server: &str, user_agent: &str, trusted: &[TrustedCertificate]) -> Result<PendingSignIn, SignInError> {
    let client = Client::new_trusting(server, user_agent, Trust::new(trusted.to_vec()))?;
    let status = client.status().await?;
    if !status.installed {
        return Err(SignInError::NotInstalled);
    }
    if status.maintenance {
        return Err(SignInError::Maintenance);
    }
    let flow = client.login_flow_start().await?;
    Ok(PendingSignIn { client, flow, user_agent: user_agent.to_string() })
}

impl PendingSignIn {
    /// The page to open in the system browser.
    pub fn login_url(&self) -> &str {
        &self.flow.login
    }

    /// Polls every `interval` until the person has signed in, or `timeout` passes (Nextcloud forgets a flow after
    /// 20 minutes). A network error while polling is waited out, as the person may be offline for a moment.
    pub async fn wait(self, interval: Duration, timeout: Duration) -> Result<(Account, Credentials), SignInError> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.client.login_flow_poll(&self.flow.poll).await {
                Ok(Some(password)) => return self.finish_here(&password).await,
                Ok(None) => {}
                Err(error) if error.is_transient() => {}
                Err(error) => return Err(error.into()),
            }
            if Instant::now() + interval > deadline {
                return Err(SignInError::Expired);
            }
            tokio::time::sleep(interval).await;
        }
    }
}

impl PendingSignIn {
    /// The account at the address the person typed, not the one Login Flow names: behind a proxy that does not tell
    /// Nextcloud its scheme, that one is `http://`, and the app password would then travel in the clear. A different
    /// host is refused.
    async fn finish_here(&self, password: &talk_api::AppPassword) -> Result<(Account, Credentials), SignInError> {
        let named = talk_api::base_url(&password.server).map_err(SignInError::Api)?;
        if named.host_str() != self.client.base().host_str() {
            return Err(SignInError::OtherServer(password.server.clone()));
        }
        let credentials = password.credentials();
        let client = Client::new_trusting(self.client.base().as_str(), &self.user_agent, self.client.trust().clone())?.signed_in(credentials.clone());
        sign_in_with(&client, credentials).await
    }
}

/// Makes the account from an app password: the server Nextcloud named, the user, and Talk checked.
pub async fn finish(password: &talk_api::AppPassword, user_agent: &str) -> Result<(Account, Credentials), SignInError> {
    let credentials = password.credentials();
    let client = Client::new(&password.server, user_agent)?.signed_in(credentials.clone());
    sign_in_with(&client, credentials).await
}

/// Checks a signed-in client and makes its account, with the certificates the client trusts: for an app password
/// given by hand, and for tests.
pub async fn sign_in_with(client: &Client, credentials: Credentials) -> Result<(Account, Credentials), SignInError> {
    let capabilities = client.capabilities().await?;
    if capabilities.talk.is_none() {
        return Err(SignInError::TalkNotEnabled);
    }
    let user = client.user().await?;
    let account = Account {
        server: client.base().to_string(),
        login_name: credentials.login_name.clone(),
        user_id: user.id,
        display_name: user.display_name,
        trusted_certificates: client.trust().certificates(),
    };
    Ok((account, credentials))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_keys_name_user_and_server() {
        let account = Account {
            server: "https://cloud.example.com/nc/".into(),
            login_name: "alice@example.com".into(),
            user_id: "alice".into(),
            display_name: "Alice".into(),
            ..Default::default()
        };
        assert_eq!(account.key(), "alice@cloud.example.com/nc");
    }

    #[test]
    fn an_account_keeps_one_trusted_certificate_per_host_and_reads_without_any() {
        let mut account: Account = serde_json::from_str(r#"{"server":"https://nc.home.test/","login_name":"alice","user_id":"alice","display_name":"Alice"}"#).unwrap();
        assert!(account.trusted_certificates.is_empty());
        assert!(!serde_json::to_string(&account).unwrap().contains("trusted"), "nothing written while there are none");
        let certificate = |sha256: &str| TrustedCertificate { host: "nc.home.test".into(), sha256: sha256.repeat(32), subject: "CN=nc.home.test".into(), not_after: 0 };
        account.trust_certificate(certificate("aa"));
        account.trust_certificate(certificate("bb"));
        assert_eq!(account.trusted_certificates, vec![certificate("bb")]);
        let kept: Account = serde_json::from_str(&serde_json::to_string(&account).unwrap()).unwrap();
        assert_eq!(kept, account);
        let client = account.client(Credentials { login_name: "alice".into(), app_password: "p".into() }, "test").unwrap();
        assert_eq!(client.trust().trusted_for("nc.home.test"), Some("bb".repeat(32)));
    }

    #[tokio::test]
    async fn the_memory_store_keeps_and_forgets() {
        let store = MemoryCredentials::default();
        let credentials = Credentials { login_name: "alice".into(), app_password: "p".into() };
        store.save("k", &credentials).await.unwrap();
        assert!(store.load("k").await.unwrap() == Some(credentials));
        store.delete("k").await.unwrap();
        assert!(store.load("k").await.unwrap().is_none());
    }
}
