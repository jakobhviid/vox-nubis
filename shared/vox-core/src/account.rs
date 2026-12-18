//! Signing in, and the account (ARCHITECTURE.md, "Signing in").
//!
//! The flow: [`begin_sign_in`] checks the server (installed, not in maintenance) and starts Login Flow v2; the app
//! opens [`PendingSignIn::login_url`] in the system browser; [`PendingSignIn::wait`] polls until the person has
//! signed in there, then checks that Talk is enabled for them and returns the account with its credential, which the
//! app keeps in its [`KeyStore`].

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use talk_api::{Client, Credentials, LoginFlow};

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

/// A signed-in account: who, on which server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The server's base address, ending in `/`.
    pub server: String,
    pub login_name: String,
    /// The user id, for WebDAV and avatars; may differ from the login name.
    pub user_id: String,
    pub display_name: String,
}

impl Account {
    /// A stable key for the account: its user id at its server, for the key store, drafts and caches.
    pub fn key(&self) -> String {
        let server = self.server.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
        format!("{}@{server}", self.user_id)
    }

    /// A client for the account, signed in with its credential.
    pub fn client(&self, credentials: Credentials, user_agent: &str) -> talk_api::Result<Client> {
        Ok(Client::new(&self.server, user_agent)?.signed_in(credentials))
    }
}

/// Where credentials are kept: the keyring on Linux, the Keychain on the Mac.
pub trait KeyStore: Send + Sync {
    fn save(&self, account_key: &str, credentials: &Credentials) -> Result<(), String>;
    fn load(&self, account_key: &str) -> Result<Option<Credentials>, String>;
    fn delete(&self, account_key: &str) -> Result<(), String>;
}

/// Credentials in memory: for tests.
#[derive(Default)]
pub struct MemoryKeyStore {
    entries: Mutex<HashMap<String, Credentials>>,
}

impl KeyStore for MemoryKeyStore {
    fn save(&self, account_key: &str, credentials: &Credentials) -> Result<(), String> {
        self.entries.lock().map_err(|error| error.to_string())?.insert(account_key.to_string(), credentials.clone());
        Ok(())
    }

    fn load(&self, account_key: &str) -> Result<Option<Credentials>, String> {
        Ok(self.entries.lock().map_err(|error| error.to_string())?.get(account_key).cloned())
    }

    fn delete(&self, account_key: &str) -> Result<(), String> {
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

/// Checks the server and starts the browser sign-in.
pub async fn begin_sign_in(server: &str, user_agent: &str) -> Result<PendingSignIn, SignInError> {
    let client = Client::new(server, user_agent)?;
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
        let client = Client::new(self.client.base().as_str(), &self.user_agent)?.signed_in(credentials.clone());
        sign_in_with(&client, credentials).await
    }
}

/// Makes the account from an app password: the server Nextcloud named, the user, and Talk checked.
pub async fn finish(password: &talk_api::AppPassword, user_agent: &str) -> Result<(Account, Credentials), SignInError> {
    let credentials = password.credentials();
    let client = Client::new(&password.server, user_agent)?.signed_in(credentials.clone());
    sign_in_with(&client, credentials).await
}

/// Checks a signed-in client and makes its account: for an app password given by hand, and for tests.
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
        };
        assert_eq!(account.key(), "alice@cloud.example.com/nc");
    }

    #[test]
    fn the_memory_key_store_keeps_and_forgets() {
        let store = MemoryKeyStore::default();
        let credentials = Credentials { login_name: "alice".into(), app_password: "p".into() };
        store.save("k", &credentials).unwrap();
        assert_eq!(store.load("k").unwrap(), Some(credentials));
        store.delete("k").unwrap();
        assert_eq!(store.load("k").unwrap(), None);
    }
}
