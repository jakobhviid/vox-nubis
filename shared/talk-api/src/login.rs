//! The server's status, and sign-in through Login Flow v2 (ARCHITECTURE.md, "Signing in").

use crate::IntentTicket;
use crate::{Client, Error, Result};
use serde::Deserialize;

impl Client {
    /// The server's status: whether it is installed, in maintenance, and its version.
    pub async fn status(&self) -> Result<ServerStatus> {
        let response = self.request(reqwest::Method::GET, "status.php")?.send().await?;
        plain_json(response, "status.php").await
    }

    /// Starts Login Flow v2: the address to open in the browser, and what to poll until the person has signed in.
    pub async fn login_flow_start(&self) -> Result<LoginFlow> {
        let response = self.request(reqwest::Method::POST, "index.php/login/v2")?.send().await?;
        plain_json(response, "login flow").await
    }

    /// Asks once whether the person has finished signing in. `None` until they have; the server forgets the flow
    /// after 20 minutes, after which it stays `None`.
    pub async fn login_flow_poll(&self, poll: &LoginPoll) -> Result<Option<AppPassword>> {
        let url = poll_url(&self.base, &poll.endpoint)?;
        let response = self
            .http
            .client()
            .post(url)
            .timeout(crate::REQUEST_TIMEOUT)
            .form(&[("token", poll.token.as_str())])
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        plain_json(response, "login flow poll").await.map(Some)
    }

    /// Revokes the app password this client signs in with, as signing out does: the server forgets it, and it
    /// leaves Devices and sessions.
    pub async fn revoke_app_password(&self, ticket: &IntentTicket) -> Result<()> {
        self.ticketed(ticket);
        self.require_credentials("revoking the app password")?;
        let request = self.request(reqwest::Method::DELETE, "ocs/v2.php/core/apppassword")?;
        crate::ocs::send::<serde_json::Value>(request, "revoking the app password").await.map(|_| ())
    }
}

/// Where to poll: the endpoint the server named, with the scheme and port of the address the person typed. Behind a
/// proxy that does not tell Nextcloud its scheme, the server names `http://`, and the poll token, which fetches the
/// app password once the person signs in, would travel in the clear. An endpoint on another host gets nothing: the
/// standard endpoint on the typed address is polled instead.
fn poll_url(base: &url::Url, endpoint: &str) -> Result<url::Url> {
    let named = url::Url::parse(endpoint).map_err(|error| Error::Address(error.to_string()))?;
    if named.host_str() == base.host_str() {
        let mut own = named;
        own.set_scheme(base.scheme()).map_err(|()| Error::Address(endpoint.to_string()))?;
        own.set_port(base.port()).map_err(|()| Error::Address(endpoint.to_string()))?;
        return Ok(own);
    }
    base.join("index.php/login/v2/poll").map_err(|error| Error::Address(error.to_string()))
}

async fn plain_json<T: serde::de::DeserializeOwned>(response: reqwest::Response, what: &'static str) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Status { what, status: status.as_u16(), message: None });
    }
    let body = response.bytes().await?;
    serde_json::from_slice(&body).map_err(|error| Error::Protocol { what, detail: error.to_string() })
}

/// `status.php`'s answer.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub installed: bool,
    pub maintenance: bool,
    #[serde(default)]
    pub needs_db_upgrade: bool,
    #[serde(rename = "versionstring")]
    pub version_string: String,
    #[serde(rename = "productname")]
    pub product_name: String,
}

/// Login Flow v2's start: `login` is opened in the browser, `poll` is polled.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct LoginFlow {
    pub poll: LoginPoll,
    pub login: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct LoginPoll {
    pub token: String,
    pub endpoint: String,
}

/// What a finished Login Flow v2 hands back. The app password is the credential: never the person's own password.
#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppPassword {
    pub server: String,
    pub login_name: String,
    pub app_password: String,
}

impl AppPassword {
    pub fn credentials(&self) -> crate::Credentials {
        crate::Credentials { login_name: self.login_name.clone(), app_password: self.app_password.clone() }
    }
}

// The app password stays out of logs, debug output included.
impl std::fmt::Debug for AppPassword {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AppPassword")
            .field("server", &self.server)
            .field("login_name", &self.login_name)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poll_keeps_the_typed_scheme_and_host() {
        let base = url::Url::parse("https://cloud.example.com/nextcloud/").unwrap();
        // Behind a proxy that hides the scheme, the server names http: the poll stays on https.
        assert_eq!(poll_url(&base, "http://cloud.example.com/nextcloud/index.php/login/v2/poll").unwrap().as_str(), "https://cloud.example.com/nextcloud/index.php/login/v2/poll");
        // Another host never gets the token.
        assert_eq!(poll_url(&base, "https://elsewhere.example.net/login/v2/poll").unwrap().as_str(), "https://cloud.example.com/nextcloud/index.php/login/v2/poll");
        let plain = url::Url::parse("http://127.0.0.1:8280/").unwrap();
        assert_eq!(poll_url(&plain, "http://127.0.0.1/login/v2/poll").unwrap().as_str(), "http://127.0.0.1:8280/login/v2/poll");
    }

    #[test]
    fn status_parses_what_nextcloud_sends() {
        let body = r#"{"installed":true,"maintenance":false,"needsDbUpgrade":false,"version":"31.0.0.18",
            "versionstring":"31.0.0","edition":"","productname":"Nextcloud","extendedSupport":false}"#;
        let status: ServerStatus = serde_json::from_str(body).unwrap();
        assert!(status.installed && !status.maintenance);
        assert_eq!(status.version_string, "31.0.0");
    }

    #[test]
    fn login_flow_parses_and_hides_the_app_password() {
        let start = r#"{"poll":{"token":"abc","endpoint":"https://cloud.example.com/login/v2/poll"},
            "login":"https://cloud.example.com/login/v2/flow/xyz"}"#;
        let flow: LoginFlow = serde_json::from_str(start).unwrap();
        assert_eq!(flow.poll.token, "abc");
        let done = r#"{"server":"https://cloud.example.com","loginName":"alice","appPassword":"s3cret"}"#;
        let password: AppPassword = serde_json::from_str(done).unwrap();
        assert_eq!(password.login_name, "alice");
        assert!(!format!("{password:?}").contains("s3cret"));
    }
}
