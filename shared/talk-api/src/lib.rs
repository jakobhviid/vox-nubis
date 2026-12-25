//! A client for a Nextcloud server's Talk (spreed), OCS and WebDAV APIs.
//!
//! The protocol layer only: requests, answers and their models, typed as Nextcloud sends them. What the apps make of
//! them (the timeline, the send queue, drafts, the cache) is `vox-core`'s (ARCHITECTURE.md, "Chat").
//!
//! - [`Client`]: a server, signed in or not; sign-in through Login Flow v2 ([`login`]).
//! - [`capabilities`]: what the server and Talk support, which decides what the apps offer.
//! - [`conversations`]: the conversation list, open conversations, one conversation, a file's conversation.
//! - [`settings`]: a conversation's settings, the account's own in it (notifications, archive, tags), and its Talk
//!   settings.
//! - [`participants`]: who is in a conversation, adding and removing them, roles, permissions, bans.
//! - [`breakout`]: breakout rooms: configuring, starting and stopping them, who goes where, asking for help.
//! - [`chat`]: history, waiting for new messages, sending, editing, deleting, read markers, mentions, shared items,
//!   pinned messages, clearing the history, sharing a location.
//! - [`threads`], [`polls`], [`reminders`], [`scheduled`]: threads, polls, reminders for a message, and messages
//!   sent later.
//! - [`reactions`]: emoji reactions on a message.
//! - [`rich`]: a message's text with its placeholders (mentions, files, polls) made into segments.
//! - [`files`]: attaching a file (upload, then share into the conversation), chunked and streamed when large,
//!   downloading one, and its preview.
//! - [`references`]: link previews, resolved by the server; [`pages`]: looked up from this computer, where the
//!   person turned that on.
//! - [`search`]: finding messages through Nextcloud's unified search.
//! - [`notifications`], [`user_status`]: Nextcloud's notifications, and users' statuses.
//! - [`push`]: Client Push (`notify_push`), the WebSocket on which the server says that something changed.
//! - [`ringing`]: whether an incoming call should still ring, as answered or ended elsewhere.
//! - [`signaling`]: calls: the conversation session, the call API, signaling settings, the internal signaling and
//!   the messages participants exchange; [`hpb`]: the High Performance Backend's WebSocket.
//! - [`tls`]: which server certificates a client accepts: the system's, and those the person trusted by their
//!   fingerprint.
//! - [`ticket`]: the leave every write takes ([`IntentTicket`]), saying why it is sent.

pub mod breakout;
pub mod capabilities;
pub mod chat;
pub mod conversations;
pub mod files;
pub mod hpb;
pub mod login;
pub mod notifications;
mod ocs;
pub mod pages;
pub mod participants;
pub mod polls;
pub mod push;
pub mod reactions;
pub mod references;
pub mod reminders;
pub mod rich;
pub mod ringing;
pub mod scheduled;
pub mod search;
mod serde_lenient;
pub mod settings;
pub mod signaling;
pub mod threads;
pub mod ticket;
pub mod tls;
pub mod user_status;

use std::time::Duration;
use url::Url;

pub use login::{AppPassword, LoginFlow, LoginPoll, ServerStatus};
pub use ticket::{ConsequenceRule, IntentTicket, ProtocolWrite, Why};
pub use tls::{PresentedCertificate, Trust, TrustedCertificate};

/// What can go wrong talking to the server. Typed, so each platform can tell offline from signed out from refused
/// from broken.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a server address: {0}")]
    Address(String),
    #[error("cannot reach the server: {0}")]
    Network(reqwest::Error),
    /// The server's certificate is not one the system trusts, nor the one trusted for its host ([`tls`]): nothing
    /// was sent. The app shows it, and may trust it once the person has checked its fingerprint.
    #[error("{}", untrusted_message(.0))]
    UntrustedCertificate(Box<PresentedCertificate>),
    /// 401: the app password is wrong or was revoked. The account needs signing in again.
    #[error("the server refused the credential for {what}")]
    Unauthorized { what: &'static str },
    /// Any other status the request does not expect. `message` is the OCS envelope's, when it has one.
    #[error("the server answered {status} for {what}{}", message.as_deref().map(|text| format!(": {text}")).unwrap_or_default())]
    Status { what: &'static str, status: u16, message: Option<String> },
    /// 400: the server forces passwords on conversations open to guests (`config => conversations =>
    /// force-passwords`), and none was given ([`Client::set_public`]). A client that read the capability before an
    /// admin turned it on learns it here, as the Talk hash does not change with it. `message` is Talk's words.
    #[error("the server needs a password for {what}")]
    PasswordNeeded { what: &'static str, message: Option<String> },
    /// 404 with OCS status 998: the server has no such endpoint, as the app that serves it is off or older (a
    /// server whose user_status app is disabled answers every status request so). Not "gone": nothing was there.
    #[error("the server does not offer {what}: its app is off or too old")]
    NotOffered { what: &'static str },
    #[error("the server's answer to {what} is not what Nextcloud sends: {detail}")]
    Protocol { what: &'static str, detail: String },
    /// A request this client needs credentials for, made on a client without them.
    #[error("{what} needs a signed-in client")]
    SignedOut { what: &'static str },
    /// Reading what is uploaded, or writing what is downloaded, failed on this side (`files`' streams).
    #[error("{what}: {source}")]
    Local { what: &'static str, source: std::io::Error },
}

/// A refused connection's error is the refused certificate where rustls says so, and the network otherwise.
impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        match tls::find_untrusted(&error) {
            Some(certificate) => Error::UntrustedCertificate(Box::new(certificate)),
            None => Error::Network(error),
        }
    }
}

fn untrusted_message(certificate: &PresentedCertificate) -> String {
    match &certificate.trusted_before {
        Some(_) => format!("the certificate of {} is not the one trusted for it: it changed (SHA-256 {})", certificate.host, certificate.fingerprint()),
        None => format!(
            "the certificate of {} is not trusted{} (SHA-256 {})",
            certificate.host,
            certificate.problem.map(|problem| format!(": {}", problem.english(&certificate.host))).unwrap_or_default(),
            certificate.fingerprint()
        ),
    }
}

impl Error {
    /// The refused certificate, when the server's certificate is why this failed.
    pub fn untrusted_certificate(&self) -> Option<&PresentedCertificate> {
        match self {
            Error::UntrustedCertificate(certificate) => Some(certificate),
            _ => None,
        }
    }

    /// The HTTP status, for errors that have one.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::Status { status, .. } => Some(*status),
            Error::PasswordNeeded { .. } => Some(400),
            Error::Unauthorized { .. } => Some(401),
            _ => None,
        }
    }

    /// The server's own words for why it refused, when it gave some ([`Error::Status`]'s message): what to show a
    /// person where the request is already clear from what they did (a password the policy refuses).
    pub fn server_message(&self) -> Option<&str> {
        match self {
            Error::Status { message, .. } | Error::PasswordNeeded { message, .. } => message.as_deref(),
            _ => None,
        }
    }

    /// Whether nothing of the request reached the server, so sending it again cannot do it twice: the connection
    /// itself failed (the name did not resolve, the connection was refused or timed out, TLS failed before the
    /// request went), or the request was never made. A request that failed once it was written (a timeout waiting
    /// for the answer, a connection reset while it came) may have been done, and is not this.
    pub fn nothing_sent(&self) -> bool {
        match self {
            Error::Network(error) => error.is_connect(),
            Error::Address(_) | Error::UntrustedCertificate(_) | Error::SignedOut { .. } => true,
            _ => false,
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
    http: std::sync::Arc<Http>,
    credentials: Option<Credentials>,
    // Shared, as a client is cloned into every task (and kept small, inside the call stack's enums).
    fixed: std::sync::Arc<Fixed>,
    trust: Trust,
}

/// What a client and its clones share and never change: its name to the server, the watcher told what it writes
/// into conversations ([`Client::on_writing`]), and the one told each write's ticket ([`Client::on_tickets`]).
struct Fixed {
    user_agent: String,
    writing: Option<Watcher>,
    tickets: Option<TicketWatcher>,
}

/// The watcher of what a client writes ([`Writing`]).
type Watcher = std::sync::Arc<dyn Fn(Writing<'_>) + Send + Sync>;

/// The watcher of the tickets a client's writes carry ([`IntentTicket`]).
type TicketWatcher = std::sync::Arc<dyn Fn(&IntentTicket) + Send + Sync>;

impl std::fmt::Debug for Fixed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Fixed")
            .field("user_agent", &self.user_agent)
            .field("watched", &self.writing.is_some())
            .field("tickets_watched", &self.tickets.is_some())
            .finish()
    }
}

/// What a client wrote into a conversation, as the server took it: told to the watcher [`Client::on_writing`] gives
/// it, after the server's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writing<'a> {
    /// A message posted into the conversation `token`: text (a reply, a thread's first message or reply), a file
    /// (shared, attached or passed on), a rich object (a location, a contact), or a poll.
    Posted { token: &'a str },
    /// A message scheduled, or its time changed: Talk posts it itself at `send_at` (seconds since the epoch).
    Scheduled { token: &'a str, id: &'a str, send_at: i64 },
    /// A scheduled message deleted before Talk posted it.
    Unscheduled { token: &'a str, id: &'a str },
}

/// A client's connections and cookies, shared by its clones. The connections can be replaced ([`Client::reconnect`])
/// while the cookies stay.
struct Http {
    pool: std::sync::RwLock<reqwest::Client>,
    cookies: std::sync::Arc<reqwest::cookie::Jar>,
}

impl std::fmt::Debug for Http {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Http").finish_non_exhaustive()
    }
}

impl Http {
    fn new(user_agent: &str, trust: &Trust) -> Result<Self> {
        let cookies = std::sync::Arc::new(reqwest::cookie::Jar::default());
        let pool = std::sync::RwLock::new(http_client(user_agent, trust, &cookies)?);
        Ok(Self { pool, cookies })
    }

    fn client(&self) -> reqwest::Client {
        self.pool.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

/// No overall timeout: each request sets its own, as a long poll outlives an ordinary one. Cookies are kept, as
/// Nextcloud's session cookie carries Talk's conversation session. TLS accepts what the trust accepts.
fn http_client(user_agent: &str, trust: &Trust, cookies: &std::sync::Arc<reqwest::cookie::Jar>) -> Result<reqwest::Client> {
    let builder = reqwest::Client::builder().user_agent(user_agent).connect_timeout(Duration::from_secs(10)).cookie_provider(cookies.clone());
    #[cfg(feature = "tls")]
    let builder = builder.use_preconfigured_tls(trust.http_config());
    #[cfg(not(feature = "tls"))]
    let _ = trust;
    builder.build().map_err(Error::Network)
}

impl Client {
    /// `user_agent` names the client to the server; Nextcloud shows it on the app password it makes, under
    /// Settings, Security, Devices and sessions, so it says which app and which device (`Vox Nubis (Linux)`).
    pub fn new(server: &str, user_agent: &str) -> Result<Self> {
        Self::new_trusting(server, user_agent, Trust::default())
    }

    /// A client that also accepts the certificates the person trusted ([`tls`]). The trust is shared: this client,
    /// its clones and the clients made from it see a certificate trusted or forgotten through any of them.
    pub fn new_trusting(server: &str, user_agent: &str, trust: Trust) -> Result<Self> {
        let base = base_url(server)?;
        let http = std::sync::Arc::new(Http::new(user_agent, &trust)?);
        let fixed = std::sync::Arc::new(Fixed { user_agent: user_agent.into(), writing: None, tickets: None });
        Ok(Self { base, http, credentials: None, fixed, trust })
    }

    /// The same client, telling `watcher` what it and its clones write into conversations ([`Writing`]), once the
    /// server took it: how the app follows what the person sends from it, whatever sends it, apart from what other
    /// clients of the account send. A failed request tells nothing.
    pub fn on_writing(&self, watcher: impl Fn(Writing<'_>) + Send + Sync + 'static) -> Self {
        let fixed = Fixed { user_agent: self.fixed.user_agent.clone(), writing: Some(std::sync::Arc::new(watcher)), tickets: self.fixed.tickets.clone() };
        Self { fixed: std::sync::Arc::new(fixed), ..self.clone() }
    }

    /// The same client, telling `watcher` the ticket of each write it and its clones make, as the write starts
    /// ([`ticket`]): what a test of what may write watches.
    pub fn on_tickets(&self, watcher: impl Fn(&IntentTicket) + Send + Sync + 'static) -> Self {
        let fixed = Fixed { user_agent: self.fixed.user_agent.clone(), writing: self.fixed.writing.clone(), tickets: Some(std::sync::Arc::new(watcher)) };
        Self { fixed: std::sync::Arc::new(fixed), ..self.clone() }
    }

    /// Tells the ticket watcher ([`Client::on_tickets`]) of a write about to start.
    fn ticketed(&self, ticket: &IntentTicket) {
        if let Some(watcher) = &self.fixed.tickets {
            watcher(ticket);
        }
    }

    /// Tells the watcher ([`Client::on_writing`]), where there is one. Public for what learns later that a message
    /// went (an unconfirmed message found among the server's).
    pub fn wrote(&self, writing: Writing<'_>) {
        if let Some(watcher) = &self.fixed.writing {
            watcher(writing);
        }
    }

    /// The certificates this client accepts beyond the system's.
    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    /// The certificate the server presents, without trusting it (`https://` servers only).
    #[cfg(feature = "tls")]
    pub async fn presented_certificate(&self) -> Result<PresentedCertificate> {
        tls::presented_certificate(&self.base, &self.trust).await
    }

    /// The same server, signed in as an account.
    ///
    /// Each signed-in client keeps its own cookies: Talk holds the conversation session a call needs in Nextcloud's
    /// session cookie, so two accounts must never share one. Clones of a signed-in client share its cookies.
    pub fn signed_in(&self, credentials: Credentials) -> Self {
        let http = Http::new(&self.fixed.user_agent, &self.trust).map(std::sync::Arc::new).unwrap_or_else(|_| self.http.clone());
        Self { credentials: Some(credentials), http, ..self.clone() }
    }

    /// The same account with cookies of its own: a separate Nextcloud session, and so a separate Talk session in a
    /// conversation. A call and the chat's typing signaling each need one, or they would share (and steal) one
    /// conversation session's signaling.
    pub fn fresh_session(&self) -> Self {
        let http = Http::new(&self.fixed.user_agent, &self.trust).map(std::sync::Arc::new).unwrap_or_else(|_| self.http.clone());
        Self { http, ..self.clone() }
    }

    /// New connections from now on, for this client and its clones, the cookies kept: for when the network has come
    /// back. A connection kept open from before may be gone without a word (its peer or a router forgot it while the
    /// network was down), and a request sent on it would wait out its whole deadline. Requests on their way keep
    /// theirs.
    pub fn reconnect(&self) {
        if let Ok(fresh) = http_client(&self.fixed.user_agent, &self.trust, &self.http.cookies) {
            *self.http.pool.write().unwrap_or_else(std::sync::PoisonError::into_inner) = fresh;
        }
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
        let mut builder = self.http.client().request(method, url).timeout(REQUEST_TIMEOUT);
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

    /// A server answering each request, one per connection, by its method and path: `answers` gives the status and
    /// the OCS data.
    async fn canned(answers: fn(&str) -> (u16, serde_json::Value)) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head = loop {
                        let Ok(read) = stream.read(&mut chunk).await else { return };
                        if read == 0 {
                            return;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                            break String::from_utf8_lossy(&buffer[..end]).to_string();
                        }
                    };
                    let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                    let (status, data) = answers(&line);
                    let body = serde_json::json!({ "ocs": { "meta": { "status": "ok", "statuscode": status }, "data": data } }).to_string();
                    let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        address
    }

    #[tokio::test]
    async fn what_a_client_writes_is_told_once_the_server_took_it() {
        let address = canned(|line| {
            let message = serde_json::json!({ "id": 7, "token": "t", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 1, "message": "Hi", "systemMessage": "", "messageType": "comment" });
            let scheduled = serde_json::json!({ "id": "99", "actorType": "users", "actorId": "ann", "message": "Later", "createdAt": 1, "sendAt": 500 });
            let poll = serde_json::json!({ "id": 3, "question": "Q?", "options": ["A", "B"], "status": 0, "resultMode": 0, "maxVotes": 1, "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "numVoters": 0, "votes": [] });
            match line {
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/t" => (201, message),
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/refused" => (400, serde_json::json!({ "error": "message" })),
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/t/schedule" => (201, scheduled),
                "DELETE /ocs/v2.php/apps/spreed/api/v1/chat/t/schedule/99" => (200, serde_json::json!({})),
                "POST /ocs/v2.php/apps/spreed/api/v1/poll/t" => (201, poll),
                _ => (404, serde_json::json!({})),
            }
        })
        .await;
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let noted = told.clone();
        let credentials = Credentials { login_name: "ann".into(), app_password: "none".into() };
        let client = Client::new(&address, "test").unwrap().signed_in(credentials).on_writing(move |writing| noted.lock().unwrap().push(format!("{writing:?}")));
        let clone = client.fresh_session();
        clone.send_message(&crate::IntentTicket::person(), "t", &chat::SendMessage { message: "Hi".into(), ..Default::default() }).await.unwrap();
        assert!(client.send_message(&crate::IntentTicket::person(), "refused", &chat::SendMessage { message: "No".into(), ..Default::default() }).await.is_err());
        let poll = polls::NewPoll { question: "Q?".into(), options: vec!["A".into(), "B".into()], max_votes: 1, ..Default::default() };
        client.create_poll(&crate::IntentTicket::person(), "t", &poll).await.unwrap();
        client.create_poll(&crate::IntentTicket::person(), "t", &polls::NewPoll { draft: true, ..poll }).await.unwrap();
        client.schedule_message(&crate::IntentTicket::person(), "t", &scheduled::NewScheduledMessage { message: "Later".into(), send_at: 500, ..Default::default() }).await.unwrap();
        client.delete_scheduled_message(&crate::IntentTicket::person(), "t", "99").await.unwrap();
        assert_eq!(
            *told.lock().unwrap(),
            [
                "Posted { token: \"t\" }",
                "Posted { token: \"t\" }",
                "Scheduled { token: \"t\", id: \"99\", send_at: 500 }",
                "Unscheduled { token: \"t\", id: \"99\" }"
            ],
            "a clone tells too; a refused message and a draft poll tell nothing"
        );
    }

    #[tokio::test]
    async fn reconnecting_takes_a_new_connection_and_keeps_the_cookies() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // A server that keeps connections open, sets a cookie, and notes each connection and each request's cookie.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new((0usize, Vec::<String>::new())));
        let noted = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                noted.lock().unwrap().0 += 1;
                let noted = noted.clone();
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while let Ok(read) = stream.read(&mut chunk).await {
                        if read == 0 {
                            return;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        while let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                            let request = String::from_utf8_lossy(&buffer[..end]).to_lowercase();
                            buffer.drain(..end + 4);
                            let cookie = request.lines().find_map(|line| line.strip_prefix("cookie: ")).unwrap_or("").to_string();
                            noted.lock().unwrap().1.push(cookie);
                            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nSet-Cookie: session=one; Path=/\r\n\r\nok";
                            if stream.write_all(answer).await.is_err() {
                                return;
                            }
                        }
                    }
                });
            }
        });
        let client = Client::new(&format!("http://127.0.0.1:{port}"), "test").unwrap();
        let clone = client.clone();
        let ask = |client: &Client| client.request(reqwest::Method::GET, "status.php").unwrap().send();
        ask(&client).await.unwrap().bytes().await.unwrap();
        ask(&client).await.unwrap().bytes().await.unwrap();
        assert_eq!(seen.lock().unwrap().0, 1, "kept open and used again");
        clone.reconnect();
        ask(&client).await.unwrap().bytes().await.unwrap();
        let (connections, cookies) = seen.lock().unwrap().clone();
        assert_eq!(connections, 2, "a clone's reconnect gives every clone a new connection");
        assert_eq!(cookies, ["", "session=one", "session=one"]);
    }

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

    #[tokio::test]
    async fn a_refused_connection_sent_nothing_and_a_dropped_answer_may_have() {
        // A port nothing listens on: refused before anything went.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let refused = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let client = Client::new(&refused, "test").unwrap();
        let error = client.fetch_own(&client.base().join("status.php").unwrap()).await.unwrap_err();
        assert!(error.nothing_sent() && error.is_transient(), "{error:?}");

        // A server that reads the request and hangs up without answering: the request reached it.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request).await;
        });
        let client = Client::new(&format!("http://{address}/"), "test").unwrap();
        let error = client.fetch_own(&client.base().join("status.php").unwrap()).await.unwrap_err();
        assert!(!error.nothing_sent() && error.is_transient(), "{error:?}");
        server.await.unwrap();

        let refused = Error::Status { what: "sending", status: 403, message: None };
        assert!(!refused.nothing_sent(), "the server answered: it had the request");
        assert!(Error::SignedOut { what: "sending" }.nothing_sent());
    }
}
