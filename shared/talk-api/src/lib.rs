//! A client for a Nextcloud server's Talk (spreed) and OCS APIs.
//!
//! What is here so far: the server's status (`status.php`) and sign-in through Login Flow v2, which hands back an app
//! password (ARCHITECTURE.md, "Signing in"). Talk's own endpoints, under `ocs/v2.php/apps/spreed/api/`, come next
//! (ROADMAP.md, M1).

use serde::Deserialize;
use url::Url;

/// What can go wrong talking to the server. Typed, so each platform can tell offline from refused from broken.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a server address: {0}")]
    Address(String),
    #[error("cannot reach the server: {0}")]
    Network(#[from] reqwest::Error),
    #[error("the server answered {status} for {what}")]
    Status { what: &'static str, status: u16 },
    #[error("the server's answer to {what} is not what Nextcloud sends: {detail}")]
    Protocol { what: &'static str, detail: String },
}

pub type Result<T> = std::result::Result<T, Error>;

/// A Nextcloud server, by its address, which may have a path (`https://example.com/nextcloud`).
#[derive(Clone, Debug)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
}

impl Client {
    /// `user_agent` names the client to the server; Nextcloud shows it on the app password it makes, under
    /// Settings, Security, Devices and sessions, so it says which app and which device (`Vox Nubis (Linux)`).
    pub fn new(server: &str, user_agent: &str) -> Result<Self> {
        let base = base_url(server)?;
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .build()
            .map_err(Error::Network)?;
        Ok(Self { base, http })
    }

    /// The server's address, ending in `/`.
    pub fn base(&self) -> &Url {
        &self.base
    }

    /// The server's status: whether it is installed, in maintenance, and its version.
    pub async fn status(&self) -> Result<ServerStatus> {
        let response = self.http.get(self.endpoint("status.php")?).send().await?;
        json(response, "status.php").await
    }

    /// Starts Login Flow v2: the address to open in the browser, and what to poll until the person has signed in.
    pub async fn login_flow_start(&self) -> Result<LoginFlow> {
        let response = self.http.post(self.endpoint("index.php/login/v2")?).send().await?;
        json(response, "login flow").await
    }

    /// Asks once whether the person has finished signing in. `None` until they have; the server forgets the flow
    /// after 20 minutes, after which it stays `None`.
    pub async fn login_flow_poll(&self, poll: &LoginPoll) -> Result<Option<AppPassword>> {
        let response = self
            .http
            .post(poll.endpoint.as_str())
            .form(&[("token", poll.token.as_str())])
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        json(response, "login flow poll").await.map(Some)
    }

    fn endpoint(&self, path: &str) -> Result<Url> {
        self.base.join(path).map_err(|error| Error::Address(error.to_string()))
    }
}

/// A server address as typed, made into a base URL: `https://` assumed when no scheme is given, and a trailing `/`
/// so paths join under it rather than replacing its last segment.
pub fn base_url(server: &str) -> Result<Url> {
    let trimmed = server.trim();
    if trimmed.is_empty() {
        return Err(Error::Address("empty".into()));
    }
    let with_scheme = if trimmed.contains("://") { trimmed.to_string() } else { format!("https://{trimmed}") };
    let mut url = Url::parse(&with_scheme).map_err(|error| Error::Address(format!("{trimmed}: {error}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::Address(format!("{trimmed}: only http and https")));
    }
    url.set_query(None);
    url.set_fragment(None);
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

async fn json<T: serde::de::DeserializeOwned>(response: reqwest::Response, what: &'static str) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Status { what, status: status.as_u16() });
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

// The app password stays out of logs, debug output included.
impl std::fmt::Debug for AppPassword {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AppPassword")
            .field("server", &self.server)
            .field("login_name", &self.login_name)
            .field("app_password", &"<hidden>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_assumes_https_and_keeps_a_path() {
        assert_eq!(base_url("cloud.example.com").unwrap().as_str(), "https://cloud.example.com/");
        assert_eq!(base_url(" https://example.com/nextcloud ").unwrap().as_str(), "https://example.com/nextcloud/");
        assert_eq!(base_url("http://example.com/nc/?a=1#x").unwrap().as_str(), "http://example.com/nc/");
    }

    #[test]
    fn base_url_refuses_what_is_not_a_server() {
        assert!(base_url("").is_err());
        assert!(base_url("ftp://example.com").is_err());
    }

    #[test]
    fn endpoints_join_under_a_server_with_a_path() {
        let client = Client::new("https://example.com/nextcloud", "test").unwrap();
        assert_eq!(client.endpoint("status.php").unwrap().as_str(), "https://example.com/nextcloud/status.php");
        assert_eq!(
            client.endpoint("index.php/login/v2").unwrap().as_str(),
            "https://example.com/nextcloud/index.php/login/v2"
        );
    }

    #[test]
    fn status_parses_what_nextcloud_sends() {
        let body = r#"{"installed":true,"maintenance":false,"needsDbUpgrade":false,"version":"31.0.0.18",
            "versionstring":"31.0.0","edition":"","productname":"Nextcloud","extendedSupport":false}"#;
        let status: ServerStatus = serde_json::from_str(body).unwrap();
        assert!(status.installed && !status.maintenance);
        assert_eq!(status.version_string, "31.0.0");
        assert_eq!(status.product_name, "Nextcloud");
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
