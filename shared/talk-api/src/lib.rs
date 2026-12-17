//! A client for a Nextcloud server's Talk (spreed), OCS and WebDAV APIs.
//!
//! The protocol layer only: requests, answers and their models, typed as Nextcloud sends them. What the apps make of
//! them (the timeline, the send queue, drafts, the cache) is `vox-core`'s (ARCHITECTURE.md, "Chat").
//!
//! - [`Client`]: a server, signed in or not; sign-in through Login Flow v2 ([`login`]).
//! - [`capabilities`]: what the server and Talk support, which decides what the apps offer.
//! - [`conversations`]: the conversation list and one conversation.
//! - [`chat`]: history, waiting for new messages, sending, editing, deleting, read markers, mentions, shared items.
//! - [`reactions`]: emoji reactions on a message.
//! - [`rich`]: a message's text with its placeholders (mentions, files, polls) made into segments.
//! - [`files`]: attaching a file (upload, then share into the conversation), downloading one, and its preview.
//! - [`references`]: link previews, resolved by the server.

pub mod capabilities;
pub mod chat;
pub mod conversations;
pub mod files;
pub mod login;
mod ocs;
pub mod reactions;
pub mod references;
pub mod rich;
mod serde_lenient;

use std::time::Duration;
use url::Url;

pub use login::{AppPassword, LoginFlow, LoginPoll, ServerStatus};

/// What can go wrong talking to the server. Typed, so each platform can tell offline from signed out from refused
/// from broken.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a server address: {0}")]
    Address(String),
    #[error("cannot reach the server: {0}")]
    Network(#[from] reqwest::Error),
    /// 401: the app password is wrong or was revoked. The account needs signing in again.
    #[error("the server refused the credential for {what}")]
    Unauthorized { what: &'static str },
    /// Any other status the request does not expect. `message` is the OCS envelope's, when it has one.
    #[error("the server answered {status} for {what}{}", message.as_deref().map(|text| format!(": {text}")).unwrap_or_default())]
    Status { what: &'static str, status: u16, message: Option<String> },
    #[error("the server's answer to {what} is not what Nextcloud sends: {detail}")]
    Protocol { what: &'static str, detail: String },
    /// A request this client needs credentials for, made on a client without them.
    #[error("{what} needs a signed-in client")]
    SignedOut { what: &'static str },
}

impl Error {
    /// The HTTP status, for errors that have one.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Status { status, .. } => Some(*status),
            Error::Unauthorized { .. } => Some(401),
            _ => None,
        }
    }

    /// Whether trying again later could succeed: the network, a timeout, or the server busy or in maintenance.
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Network(_) => true,
            Error::Status { status, .. } => matches!(status, 408 | 425 | 429 | 500 | 502 | 503 | 504),
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The account a signed-in client acts as: its login name and app password. The password stays out of `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub login_name: String,
    pub app_password: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Credentials").field("login_name", &self.login_name).finish_non_exhaustive()
    }
}

/// How long an ordinary request may take. Waiting for new messages sets its own, longer, deadline ([`chat`]).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// A Nextcloud server, by its address, which may have a path (`https://example.com/nextcloud`), signed in or not.
#[derive(Clone, Debug)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
    credentials: Option<Credentials>,
}

impl Client {
    /// `user_agent` names the client to the server; Nextcloud shows it on the app password it makes, under
    /// Settings, Security, Devices and sessions, so it says which app and which device (`Vox Nubis (Linux)`).
    pub fn new(server: &str, user_agent: &str) -> Result<Self> {
        let base = base_url(server)?;
        // No overall timeout on the client: each request sets its own, as a long poll outlives an ordinary one.
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(Error::Network)?;
        Ok(Self { base, http, credentials: None })
    }

    /// The same server, signed in as an account.
    pub fn signed_in(&self, credentials: Credentials) -> Self {
        Self { credentials: Some(credentials), ..self.clone() }
    }

    /// The server's address, ending in `/`.
    pub fn base(&self) -> &Url {
        &self.base
    }

    /// The signed-in account's login name.
    pub fn login_name(&self) -> Option<&str> {
        self.credentials.as_ref().map(|credentials| credentials.login_name.as_str())
    }

    fn endpoint(&self, path: &str) -> Result<Url> {
        self.base.join(path).map_err(|error| Error::Address(error.to_string()))
    }

    /// A request under the base, authenticated when signed in, with an ordinary deadline.
    fn request(&self, method: reqwest::Method, path: &str) -> Result<reqwest::RequestBuilder> {
        let url = self.endpoint(path)?;
        Ok(self.request_url(method, url))
    }

    fn request_url(&self, method: reqwest::Method, url: Url) -> reqwest::RequestBuilder {
        let mut builder = self.http.request(method, url).timeout(REQUEST_TIMEOUT);
        if let Some(credentials) = &self.credentials {
            builder = builder.basic_auth(&credentials.login_name, Some(&credentials.app_password));
        }
        builder
    }

    fn require_credentials(&self, what: &'static str) -> Result<&Credentials> {
        self.credentials.as_ref().ok_or(Error::SignedOut { what })
    }

    /// Whether a URL is on this server, so it may be fetched with the account's credentials (a preview's address
    /// from a message, say). Anything elsewhere is fetched without them, or not at all.
    pub fn is_own_url(&self, url: &Url) -> bool {
        url.scheme() == self.base.scheme()
            && url.host_str() == self.base.host_str()
            && url.port_or_known_default() == self.base.port_or_known_default()
            && url.path().starts_with(self.base.path())
    }

    /// Fetches a URL on this server with the account's credentials: an avatar, a file's preview, a link preview's
    /// picture. Refuses a URL elsewhere, so the app password never leaves for another host.
    pub async fn fetch_own(&self, url: &Url) -> Result<Vec<u8>> {
        if !self.is_own_url(url) {
            return Err(Error::Address(format!("{url} is not on {}", self.base)));
        }
        let response = self.request_url(reqwest::Method::GET, url.clone()).send().await?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized { what: "fetch" });
        }
        if !status.is_success() {
            return Err(Error::Status { what: "fetch", status: status.as_u16(), message: None });
        }
        Ok(response.bytes().await?.to_vec())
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
    }

    #[test]
    fn own_urls_are_the_servers_alone() {
        let client = Client::new("https://example.com/nextcloud", "test").unwrap();
        let own = Url::parse("https://example.com/nextcloud/index.php/core/preview?fileId=1").unwrap();
        let elsewhere = Url::parse("https://evil.example.org/nextcloud/x").unwrap();
        let other_path = Url::parse("https://example.com/other/x").unwrap();
        let other_port = Url::parse("https://example.com:8443/nextcloud/x").unwrap();
        assert!(client.is_own_url(&own));
        assert!(!client.is_own_url(&elsewhere));
        assert!(!client.is_own_url(&other_path));
        assert!(!client.is_own_url(&other_port));
    }

    #[test]
    fn credentials_hide_the_password() {
        let credentials = Credentials { login_name: "alice".into(), app_password: "s3cret".into() };
        assert!(!format!("{credentials:?}").contains("s3cret"));
    }
}
