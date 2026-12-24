//! Nextcloud's Client Push (the `notify_push` app): a WebSocket on which the server says that something changed for
//! the account, so a client fetches then rather than on a timer.
//!
//! The server names it in its capabilities, `notify_push => endpoints`: `websocket`, and for a signed-in account
//! `pre_auth`. A server without Client Push has no such capability, and its clients poll
//! ([`Capabilities::push`] is `None`).
//!
//! **The handshake** is two text frames, a user name and a password, answered `authenticated` or `err: <reason>`.
//! Vox Nubis sends an empty name and a pre-authentication token: a POST to `pre_auth` with the account's credentials
//! answers one, single use and valid for 15 seconds, so the app password never goes to the push server, which may run
//! on another host. Where the server offers no `pre_auth` endpoint on its own address, the login name and app password
//! are sent instead, and only to a push server on the server's own host.
//!
//! **The events** are one text frame each: `notify_file` (a file of the account's changed), `notify_activity` (a new
//! activity, not for files), `notify_notification` (a notification was created, processed or dismissed), and an
//! app's own messages as `<type>` or `<type> <json>`. Sending `listen notify_file_id` opts in to `notify_file_id
//! [ids]` in place of `notify_file`; Vox Nubis does not, as it shows no files. Delivery is best effort: an event may be
//! missed, or sent with nothing changed, so a client still checks now and then. The push server debounces (a
//! notification event at most once a second), pings after 30 seconds of silence, and closes a connection that does
//! not answer its ping.
//!
//! [`connect`] opens one connection; [`PushListener`] keeps one open, connecting again with [`Backoff`] when it drops.

use crate::capabilities::Capabilities;
use crate::{Client, Error, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use url::Url;

type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long connecting, the pre-authentication and the handshake may take (PRINCIPLES.md, 3).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the connection may stay silent before it counts as dead: the push server pings after 30 seconds without
/// a message, so three times that without anything at all means the connection is gone.
pub const READ_DEADLINE: Duration = Duration::from_secs(90);

/// How long a connection must have lasted for its loss to start the backoff over: one the server closes at once,
/// again and again, keeps backing off.
pub const STABLE_AFTER: Duration = Duration::from_secs(60);

/// Where the server's push server is (`notify_push => endpoints`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushEndpoints {
    /// The WebSocket, `ws://` or `wss://`.
    pub websocket: Url,
    /// Where a signed-in account gets a pre-authentication token. Capabilities asked for without credentials have
    /// none.
    pub pre_auth: Option<Url>,
}

impl PushEndpoints {
    /// The `notify_push` capability's endpoints; `None` when it has no WebSocket that reads as one.
    pub(crate) fn from_capability(value: &Value) -> Option<Self> {
        let endpoints = value.get("endpoints")?;
        let websocket = Url::parse(endpoints.get("websocket")?.as_str()?).ok().filter(|url| matches!(url.scheme(), "ws" | "wss"))?;
        let pre_auth = endpoints
            .get("pre_auth")
            .and_then(Value::as_str)
            .and_then(|text| Url::parse(text).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"));
        Some(Self { websocket, pre_auth })
    }

    /// Whether a client can authenticate without sending its app password elsewhere: the server has its own
    /// pre-authentication endpoint, or the push server is on the server's own host.
    pub fn usable_by(&self, client: &Client) -> bool {
        self.pre_auth.as_ref().and_then(|url| own_url(client.base(), url)).is_some() || on_own_host(client.base(), &self.websocket)
    }

    /// Why a client cannot use this push server, or `None` when it can. A WebSocket on a loopback address
    /// (`127.0.0.1`, `localhost`) named by a server that is not on one is the server's own view of where the push server
    /// is (Client Push set up for clients on the same machine): from anywhere else it is the client's own machine,
    /// where nothing would answer, so it is not tried.
    pub fn refusal(&self, client: &Client) -> Option<&'static str> {
        if is_loopback(&self.websocket) && !is_loopback(client.base()) {
            return Some("its WebSocket is on a loopback address, which is this computer from here");
        }
        if !self.usable_by(client) {
            return Some("it is on another host, and the server offers no pre-authentication of its own");
        }
        None
    }
}

/// Whether a URL's host is a loopback address or `localhost`.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost") || name.to_ascii_lowercase().ends_with(".localhost"),
        None => false,
    }
}

/// What the push server says changed.
#[derive(Clone, Debug, PartialEq)]
pub enum PushEvent {
    /// A file of the account's changed (`notify_file`); with the `notify_file_id` opt-in, which files, by id.
    Files(Option<Vec<i64>>),
    /// A new activity (`notify_activity`). File activities do not send it.
    Activity,
    /// A notification was created, processed or dismissed (`notify_notification`).
    Notification,
    /// An app's own message: its type, and its body when it has one.
    Custom { kind: String, body: Option<Value> },
}

/// A text frame from the push server, after the handshake, made into an event.
pub fn parse_message(text: &str) -> PushEvent {
    let text = text.trim();
    let (kind, body) = match text.split_once(' ') {
        Some((kind, body)) => (kind, Some(body.trim())),
        None => (text, None),
    };
    match (kind, body) {
        ("notify_file", None) => PushEvent::Files(None),
        ("notify_file_id", body) => PushEvent::Files(body.and_then(|body| serde_json::from_str(body).ok())),
        ("notify_activity", None) => PushEvent::Activity,
        ("notify_notification", None) => PushEvent::Notification,
        (kind, body) => PushEvent::Custom { kind: kind.to_string(), body: body.and_then(|body| serde_json::from_str(body).ok()) },
    }
}

/// An open, authenticated connection to the push server.
pub struct PushConnection {
    stream: Stream,
}

/// Connects to the push server and authenticates as the client's account.
pub async fn connect(client: &Client, endpoints: &PushEndpoints) -> Result<PushConnection> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, connect_unbounded(client, endpoints))
        .await
        .map_err(|_| Error::Protocol { what: "connecting to Client Push", detail: "no answer in time".into() })?
}

async fn connect_unbounded(client: &Client, endpoints: &PushEndpoints) -> Result<PushConnection> {
    let (user, password) = login(client, endpoints).await?;
    let mut stream = crate::tls::connect_websocket(client.trust(), endpoints.websocket.as_str())
        .await
        .map_err(|error| crate::tls::websocket_error("connecting to Client Push", error))?;
    let failed = |error: tokio_tungstenite::tungstenite::Error| Error::Protocol { what: "connecting to Client Push", detail: error.to_string() };
    stream.send(WsMessage::text(user)).await.map_err(failed)?;
    stream.send(WsMessage::text(password)).await.map_err(failed)?;
    loop {
        match stream.next().await {
            Some(Ok(WsMessage::Text(text))) => {
                let text = text.trim();
                if text == "authenticated" {
                    return Ok(PushConnection { stream });
                }
                let detail = match text.strip_prefix("err:") {
                    Some(reason) => format!("refused: {}", reason.trim()),
                    None => format!("refused: {text}"),
                };
                return Err(Error::Protocol { what: "Client Push", detail });
            }
            Some(Ok(WsMessage::Close(frame))) => {
                let reason = frame.map(|frame| frame.reason.to_string()).unwrap_or_default();
                return Err(Error::Protocol { what: "Client Push", detail: format!("closed: {reason}") });
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => return Err(failed(error)),
            None => return Err(Error::Protocol { what: "Client Push", detail: "closed".into() }),
        }
    }
}

/// The user name and password to send: an empty name and a pre-authentication token where the server has its own
/// `pre_auth` endpoint, else the account's credentials, if the push server is on the server's own host.
async fn login(client: &Client, endpoints: &PushEndpoints) -> Result<(String, String)> {
    let credentials = client.require_credentials("Client Push")?.clone();
    if let Some(pre_auth) = endpoints.pre_auth.as_ref().and_then(|url| own_url(client.base(), url)) {
        let response = client.request_url(reqwest::Method::POST, pre_auth).header("OCS-APIRequest", "true").send().await?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized { what: "Client Push" });
        }
        if !status.is_success() {
            return Err(Error::Status { what: "Client Push", status: status.as_u16(), message: None });
        }
        let token = response.text().await?.trim().to_string();
        if token.is_empty() {
            return Err(Error::Protocol { what: "Client Push", detail: "an empty pre-authentication token".into() });
        }
        return Ok((String::new(), token));
    }
    if on_own_host(client.base(), &endpoints.websocket) {
        return Ok((credentials.login_name, credentials.app_password));
    }
    Err(Error::Protocol { what: "Client Push", detail: "the push server is on another host, and the server offers no pre-authentication".into() })
}

/// The pre-authentication endpoint at the server's own address: as it is when it is under the base, or with the
/// base's scheme and port when only those differ (Nextcloud behind a proxy may name itself `http://`, as the account
/// keeps the address typed). Anything else is not the server's, and gets no credentials.
fn own_url(base: &Url, url: &Url) -> Option<Url> {
    if url.host_str() != base.host_str() || !url.path().starts_with(base.path()) {
        return None;
    }
    let mut own = url.clone();
    own.set_scheme(base.scheme()).ok()?;
    own.set_port(base.port()).ok()?;
    Some(own)
}

/// Whether a WebSocket is on the server's host, and encrypted when the server is.
fn on_own_host(base: &Url, websocket: &Url) -> bool {
    websocket.host_str() == base.host_str() && (base.scheme() == "http" || websocket.scheme() == "wss")
}

impl PushConnection {
    /// The next event. A closed or silent connection is an error; the connection is done after it.
    pub async fn next(&mut self) -> Result<PushEvent> {
        loop {
            let Ok(next) = tokio::time::timeout(READ_DEADLINE, self.stream.next()).await else {
                return Err(Error::Protocol { what: "Client Push", detail: "closed: nothing heard for 90 seconds".into() });
            };
            match next {
                Some(Ok(WsMessage::Text(text))) => return Ok(parse_message(&text)),
                Some(Ok(WsMessage::Close(frame))) => {
                    let reason = frame.map(|frame| frame.reason.to_string()).unwrap_or_default();
                    return Err(Error::Protocol { what: "Client Push", detail: format!("closed: {reason}") });
                }
                // Pings are answered by the WebSocket itself, on the next read.
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(Error::Protocol { what: "Client Push", detail: error.to_string() }),
                None => return Err(Error::Protocol { what: "Client Push", detail: "closed".into() }),
            }
        }
    }

    pub async fn close(mut self) {
        let _ = self.stream.close(None).await;
    }
}

/// How long to wait before connecting again: from a second, doubling with each failure, to five minutes at most.
#[derive(Clone, Debug, Default)]
pub struct Backoff {
    failures: u32,
}

impl Backoff {
    pub const FIRST: Duration = Duration::from_secs(1);
    pub const LONGEST: Duration = Duration::from_secs(300);

    /// The wait after one more failure.
    pub fn next_delay(&mut self) -> Duration {
        let delay = Self::FIRST.saturating_mul(1 << self.failures.min(16)).min(Self::LONGEST);
        self.failures = self.failures.saturating_add(1);
        delay
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }
}

/// A delay made a little random, between three quarters and five quarters of it, so clients that lost the push server
/// together do not come back together.
fn jittered(delay: Duration) -> Duration {
    use std::hash::BuildHasher;
    // A fresh `RandomState` is seeded from the system's random source: random enough to spread reconnections.
    let random = std::collections::hash_map::RandomState::new().hash_one(0u8);
    delay.mul_f64(0.75 + (random % 1000) as f64 / 2000.0)
}

/// What a [`PushListener`] heard.
#[derive(Debug)]
pub enum ListenerEvent {
    /// Connected and authenticated. Events may have been missed before it.
    Connected,
    Event(PushEvent),
    /// Connecting failed, or the connection was lost: it is tried again after `retry_in`. `None` when the account's
    /// credentials were refused: the listener stops there, as trying again would only feed Nextcloud's brute-force
    /// throttle.
    Lost { error: Error, retry_in: Option<Duration> },
}

/// Keeps a connection to the push server: connects, and connects again with [`Backoff`] when it fails or drops.
/// [`PushListener::next`] may be cancelled (by a timeout, say) and called again: it carries on where it was.
pub struct PushListener {
    client: Client,
    endpoints: PushEndpoints,
    connection: Option<(PushConnection, Instant)>,
    backoff: Backoff,
    retry_at: Option<Instant>,
    /// The server refused the credentials: nothing more is tried.
    refused: bool,
}

impl PushListener {
    /// A listener for the account's events; `None` when the server has no Client Push, or only one this client
    /// cannot use ([`PushEndpoints::refusal`]), and its clients poll.
    pub fn new(client: Client, capabilities: &Capabilities) -> Option<Self> {
        let endpoints = capabilities.push.clone().filter(|endpoints| endpoints.refusal(&client).is_none())?;
        Some(Self::with_endpoints(client, endpoints))
    }

    pub fn with_endpoints(client: Client, endpoints: PushEndpoints) -> Self {
        Self { client, endpoints, connection: None, backoff: Backoff::default(), retry_at: None, refused: false }
    }

    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    /// Connects at the next call, without waiting out the backoff: for when the network has come back.
    pub fn retry_now(&mut self) {
        self.backoff.reset();
        self.retry_at = None;
    }

    /// The next thing heard: an event, a connection made, or one lost. After the server refused the credentials,
    /// nothing more.
    pub async fn next(&mut self) -> ListenerEvent {
        if self.refused {
            return std::future::pending().await;
        }
        if let Some((connection, since)) = self.connection.as_mut() {
            match connection.next().await {
                Ok(event) => return ListenerEvent::Event(event),
                Err(error) => {
                    if since.elapsed() >= STABLE_AFTER {
                        self.backoff.reset();
                    }
                    self.connection = None;
                    return self.lost(error);
                }
            }
        }
        if let Some(at) = self.retry_at {
            tokio::time::sleep_until(at).await;
        }
        match connect(&self.client, &self.endpoints).await {
            Ok(connection) => {
                self.retry_at = None;
                self.connection = Some((connection, Instant::now()));
                ListenerEvent::Connected
            }
            Err(error) => self.lost(error),
        }
    }

    fn lost(&mut self, error: Error) -> ListenerEvent {
        // The server refused the app password, or the push server refused it where it went there itself (no token):
        // each try again would be another failed login.
        let sent_credentials = self.endpoints.pre_auth.as_ref().and_then(|url| own_url(self.client.base(), url)).is_none();
        let refused = match &error {
            Error::Unauthorized { .. } => true,
            Error::Protocol { what: "Client Push", detail } => sent_credentials && detail.starts_with("refused"),
            _ => false,
        };
        if refused {
            self.refused = true;
            return ListenerEvent::Lost { error, retry_in: None };
        }
        let retry_in = jittered(self.backoff.next_delay());
        self.retry_at = Some(Instant::now() + retry_in);
        ListenerEvent::Lost { error, retry_in: Some(retry_in) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_capability_names_the_websocket_and_pre_auth() {
        let endpoints = PushEndpoints::from_capability(&json!({"type":["files","activities","notifications"],
            "endpoints":{"websocket":"wss://cloud.example.com/push/ws","anon_pre_auth":"https://cloud.example.com/apps/notify_push/anon_pre_auth",
            "pre_auth":"https://cloud.example.com/apps/notify_push/pre_auth"}}))
        .unwrap();
        assert_eq!(endpoints.websocket.as_str(), "wss://cloud.example.com/push/ws");
        assert_eq!(endpoints.pre_auth.unwrap().as_str(), "https://cloud.example.com/apps/notify_push/pre_auth");
        let anonymous = PushEndpoints::from_capability(&json!({"endpoints":{"websocket":"ws://127.0.0.1:8282/ws"}})).unwrap();
        assert!(anonymous.pre_auth.is_none());
        assert!(PushEndpoints::from_capability(&json!({"endpoints":{"websocket":"https://not-a-websocket"}})).is_none());
        assert!(PushEndpoints::from_capability(&json!([])).is_none());
    }

    #[test]
    fn messages_become_events() {
        assert_eq!(parse_message("notify_file"), PushEvent::Files(None));
        assert_eq!(parse_message("notify_file_id [12, 34]"), PushEvent::Files(Some(vec![12, 34])));
        assert_eq!(parse_message("notify_activity"), PushEvent::Activity);
        assert_eq!(parse_message("notify_notification\n"), PushEvent::Notification);
        assert_eq!(parse_message("my_type {\"foo\":\"bar\"}"), PushEvent::Custom { kind: "my_type".into(), body: Some(json!({"foo":"bar"})) });
        assert_eq!(parse_message("bare_type"), PushEvent::Custom { kind: "bare_type".into(), body: None });
    }

    #[test]
    fn credentials_go_only_to_the_servers_own_address() {
        let base = Url::parse("https://cloud.example.com/nextcloud/").unwrap();
        let own = Url::parse("https://cloud.example.com/nextcloud/index.php/apps/notify_push/pre_auth").unwrap();
        assert_eq!(own_url(&base, &own), Some(own.clone()));
        // Behind a proxy that names the server http://, the address typed is used.
        let named_http = Url::parse("http://cloud.example.com/nextcloud/apps/notify_push/pre_auth").unwrap();
        assert_eq!(own_url(&base, &named_http).unwrap().as_str(), "https://cloud.example.com/nextcloud/apps/notify_push/pre_auth");
        assert!(own_url(&base, &Url::parse("https://evil.example.org/nextcloud/pre_auth").unwrap()).is_none());
        assert!(own_url(&base, &Url::parse("https://cloud.example.com/other/pre_auth").unwrap()).is_none());

        assert!(on_own_host(&base, &Url::parse("wss://cloud.example.com/push/ws").unwrap()));
        assert!(!on_own_host(&base, &Url::parse("ws://cloud.example.com/push/ws").unwrap()), "not in the clear from an https server");
        assert!(!on_own_host(&base, &Url::parse("wss://push.example.org/ws").unwrap()));
        assert!(on_own_host(&Url::parse("http://127.0.0.1:8280/").unwrap(), &Url::parse("ws://127.0.0.1:8282/ws").unwrap()));

        let client = Client::new("https://cloud.example.com/nextcloud", "test").unwrap();
        let elsewhere = Url::parse("wss://push.example.org/ws").unwrap();
        assert!(PushEndpoints { websocket: elsewhere.clone(), pre_auth: Some(own) }.usable_by(&client), "a token for a push server elsewhere");
        assert!(!PushEndpoints { websocket: elsewhere, pre_auth: None }.usable_by(&client), "no token, and elsewhere: poll");
    }

    #[test]
    fn a_loopback_websocket_is_used_only_by_a_client_on_the_same_machine() {
        let loopback = Url::parse("ws://127.0.0.1:8282/ws").unwrap();
        // The lab's: Nextcloud makes the pre-authentication address from the request's host, but the WebSocket's is
        // the one set up on the server, so a client reaching it by name would dial itself.
        let named = Client::new("http://ind-vox-nc-1.incus:8280", "test").unwrap();
        let endpoints = PushEndpoints { websocket: loopback.clone(), pre_auth: Some(Url::parse("http://ind-vox-nc-1.incus:8280/apps/notify_push/pre_auth").unwrap()) };
        assert!(endpoints.usable_by(&named));
        assert!(endpoints.refusal(&named).is_some_and(|why| why.contains("loopback")));
        let same_machine = Client::new("http://127.0.0.1:8280", "test").unwrap();
        let endpoints = PushEndpoints { websocket: loopback, pre_auth: Some(Url::parse("http://127.0.0.1:8280/apps/notify_push/pre_auth").unwrap()) };
        assert_eq!(endpoints.refusal(&same_machine), None);
        let local_name = Client::new("http://localhost:8280", "test").unwrap();
        assert_eq!(PushEndpoints { websocket: Url::parse("ws://[::1]:8282/ws").unwrap(), pre_auth: None }.refusal(&local_name), Some("it is on another host, and the server offers no pre-authentication of its own"));
        let public = Client::new("https://cloud.example.com", "test").unwrap();
        assert_eq!(PushEndpoints { websocket: Url::parse("wss://cloud.example.com/push/ws").unwrap(), pre_auth: None }.refusal(&public), None);
        assert!(PushEndpoints { websocket: Url::parse("wss://localhost/push/ws").unwrap(), pre_auth: None }.refusal(&public).is_some());
    }

    #[test]
    fn the_backoff_doubles_to_its_longest_and_starts_over() {
        let mut backoff = Backoff::default();
        let delays: Vec<u64> = (0..12).map(|_| backoff.next_delay().as_secs()).collect();
        assert_eq!(delays, vec![1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
        backoff.reset();
        assert_eq!(backoff.next_delay(), Backoff::FIRST);
    }

    #[test]
    fn jitter_stays_within_a_quarter() {
        for _ in 0..100 {
            let delay = jittered(Duration::from_secs(100));
            assert!(delay >= Duration::from_secs(75) && delay <= Duration::from_secs(125), "{delay:?}");
        }
    }
}
