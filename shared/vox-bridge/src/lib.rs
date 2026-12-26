//! The bridge between Vox Nubis's Swift code on the Mac and the shared core (ARCHITECTURE.md, "The Mac").
//!
//! The Mac app calls it through uniffi. It hands Swift the core's answers as plain records, and takes what only the
//! platform knows through calls and, later, callbacks. What macOS does well itself (the Keychain, notifications, the
//! camera and the microphone with their effects, the screen picker, login items) stays on the Swift side, so nothing
//! of Linux's crosses here: the bridge depends on the portable crates alone. Nothing here needs a Mac: it builds and
//! is tested on Linux too, and only the Swift side needs Xcode.
//!
//! The first slice (ROADMAP.md, M3, step 1) proved the path: the product's names and version, a server address as the
//! core reads it, and the server's status, an async call over the core's TLS from inside the sandbox. Sign-in and the
//! account while it runs are [`account`] (step 3); the conversation list, its search and its actions are
//! [`conversations`] (step 4); the open conversation's timeline is [`timeline`] (step 5); its composer is [`composer`] (step 6); Go To, the
//! palette, is [`palette`] (step 5b); the details inspector is [`details`] (step 8), with New Conversation in [`starting`], Forward… in [`forward`], Send Later's times and Scheduled Messages in [`scheduled`], polls in [`polls`], threads in [`threads`], breakout rooms in [`breakout`], and the place a conversation opens at again in [`reading`]; videos and sound files played, streamed in ranges, are [`playing`] (step 16); the Settings window's settings are [`settings`] (step 9); the menu bar item and the Dock badge are [`background`] (step 10); calls, audio first, are [`calls`] (step 12); the core's texts in the Mac's language come through [`translations`]; AI agents' server is [`mcp`].

// A refused certificate travels in `BridgeError` by value, as uniffi hands Swift its errors: the size of an error
// on its way to Swift does not matter.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use vox_core::product;

pub mod account;
pub mod app;
pub mod allowed;
pub mod background;
pub mod breakout;
pub mod calls;
pub mod composer;
pub mod conversations;
pub mod details;
pub mod failure;
pub mod forward;
pub mod mcp;
pub mod mini_call;
pub mod notifications;
pub mod palette;
pub mod playing;
pub mod polls;
pub mod reading;
pub mod scheduled;
pub mod settings;
pub mod starting;
pub mod threads;
pub mod timeline;
pub mod translations;
pub mod update_restart;
pub mod video;
pub mod voice_recording;

uniffi::setup_scaffolding!();

/// The platform the bridge runs on, as the user agent names it.
pub(crate) const PLATFORM: &str = "macOS";

/// How long the server's status may take before it counts as unreachable.
const STATUS_DEADLINE: Duration = Duration::from_secs(20);

/// The product's names, version and notice, as every platform shows them (SPEC.md, "Names").
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Product {
    pub name: String,
    pub full_name: String,
    /// The release's bundle identifier; a Dev build's adds `.Dev`.
    pub app_id: String,
    /// This build's version (`VOX_NUBIS_VERSION`, which `mac/build-rust.sh` sets from `ci/version.sh`).
    pub version: String,
    /// The non-affiliation notice, word for word, in the Mac's language.
    pub notice: String,
    /// What the app calls itself to the server, which Nextcloud names its app password after.
    pub user_agent: String,
    /// Where an issue is reported (Help > Report an Issue…), as Linux's About window has it.
    pub issues: String,
}

/// A server's `status.php`: whether it is a Nextcloud that can be signed in to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerStatus {
    /// The base address the status was read from, as the core keeps it (`https://cloud.example.com/`).
    pub address: String,
    pub product_name: String,
    pub version: String,
    pub installed: bool,
    pub maintenance: bool,
    pub needs_db_upgrade: bool,
}

/// Why a call failed, in the kinds the app tells apart. The app words it with the core ([`failure::failure_words`],
/// with what the person tried, or [`failure::error_words`]), so the Mac says what Linux says. The English texts
/// (`Display`) are for logs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    /// What was typed is not a server address: `reason` says why, in English.
    #[error("not a server address: {reason}")]
    NotAnAddress { reason: String },
    /// The server cannot be reached: the system's own words on why, or empty when it did not answer in time.
    #[error("the server cannot be reached: {reason}")]
    Unreachable { reason: String },
    /// The server's certificate is not one the system trusts. The app shows it, and trusts it by its fingerprint only
    /// if the person says so (`Account::trust`).
    #[error("the certificate of {} is not trusted (SHA-256 {})", certificate.host, certificate.fingerprint)]
    UntrustedCertificate { certificate: account::Certificate },
    /// The server answered with a status the call does not expect.
    #[error("the server answered {status}")]
    Refused { status: u16 },
    /// The server is in maintenance: try again later.
    #[error("the server is in maintenance")]
    Maintenance,
    /// The server is not set up yet.
    #[error("the server is not set up yet")]
    NotInstalled,
    /// Nextcloud Talk is not enabled for the account on the server.
    #[error("Nextcloud Talk is not enabled for this account")]
    TalkNotEnabled,
    /// The sign-in in the browser was not finished in time (Nextcloud forgets it after 20 minutes).
    #[error("the sign-in in the browser was not finished in time")]
    Expired,
    /// The server answered the sign-in for another host than the one typed.
    #[error("the server answered for another address ({server})")]
    OtherServer { server: String },
    /// The app cancelled the call (`Cancel`).
    #[error("cancelled")]
    Cancelled,
    /// Anything else: a refusal, an answer that is not Nextcloud's, a call the app should not have made. `reason` is
    /// why in the person's words (`vox_core::failure::briefly`); `kind` makes the sentence with what was tried.
    #[error("{reason}")]
    Failed { reason: String, kind: failure::FailureKind },
}

impl BridgeError {
    /// A request's error, as `From` makes it: for `map_err`.
    pub(crate) fn of(error: talk_api::Error) -> Self {
        BridgeError::from(error)
    }
}

impl From<talk_api::Error> for BridgeError {
    fn from(error: talk_api::Error) -> Self {
        match error {
            talk_api::Error::Address(reason) => BridgeError::NotAnAddress { reason },
            // The system's words, for the log: Swift says "The server cannot be reached." (with its address cut to
            // its host, as a request's URL carries the conversation's token).
            talk_api::Error::Network(error) if error.is_timeout() => BridgeError::Unreachable { reason: String::new() },
            talk_api::Error::Network(error) => BridgeError::Unreachable { reason: vox_core::failure::redact(&error.to_string()) },
            talk_api::Error::UntrustedCertificate(certificate) => {
                BridgeError::UntrustedCertificate { certificate: account::Certificate::from(certificate.as_ref()) }
            }
            talk_api::Error::Status { status: 503, .. } => BridgeError::Maintenance,
            // The person's words for why (`vox_core::failure::briefly`); the technical reason goes to the log.
            other => BridgeError::Failed { reason: vox_core::failure::briefly(&other), kind: vox_core::failure::Kind::of(&other).into() },
        }
    }
}

/// The product's names, version and notice, with the Mac's user agent.
#[uniffi::export]
pub fn product() -> Product {
    Product {
        name: product::NAME.into(),
        full_name: product::FULL_NAME.into(),
        app_id: product::APP_ID.into(),
        version: product::VERSION.into(),
        notice: vox_core::i18n::tr(product::NOTICE).into(),
        user_agent: product::user_agent(PLATFORM),
        issues: concat!(env!("CARGO_PKG_REPOSITORY"), "/issues").into(),
    }
}

/// A server address as typed, made into the base address the core keeps: `https://` assumed without a scheme, a
/// trailing `/`, no query or fragment.
#[uniffi::export]
pub fn server_address(typed: String) -> Result<String, BridgeError> {
    Ok(talk_api::base_url(&typed)?.to_string())
}

/// The server's `status.php`, read with the core's client: whether the address is a Nextcloud, its version, and
/// whether it is ready to sign in to.
#[uniffi::export]
pub async fn server_status(typed: String) -> Result<ServerStatus, BridgeError> {
    status_trusting(typed, Vec::new()).await
}

/// [`server_status`], accepting the certificates the person trusted (`Account::server_status`).
pub(crate) async fn status_trusting(
    typed: String,
    trusted: Vec<talk_api::TrustedCertificate>,
) -> Result<ServerStatus, BridgeError> {
    on_runtime(async move {
        let client = talk_api::Client::new_trusting(&typed, &product::user_agent(PLATFORM), talk_api::Trust::new(trusted))?;
        let status = tokio::time::timeout(STATUS_DEADLINE, client.status())
            .await
            .map_err(|_| BridgeError::Unreachable { reason: String::new() })??;
        log::info!("status of {}: {} {}", client.base(), status.product_name, status.version_string);
        Ok(ServerStatus {
            address: client.base().to_string(),
            product_name: status.product_name,
            version: status.version_string,
            installed: status.installed,
            maintenance: status.maintenance,
            needs_db_upgrade: status.needs_db_upgrade,
        })
    })
    .await
}

/// Sends this process's log lines to the unified log of macOS, under the release's identifier as the subsystem
/// (`dev.hviid.VoxNubis`, a Dev build's too), each line's category its module (`vox_bridge`). Elsewhere it does nothing. Called once, as the app
/// starts.
#[uniffi::export]
pub fn start_logging() {
    #[cfg(target_vendor = "apple")]
    {
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| {
            let _ = oslog::OsLogger::new(product::APP_ID).level_filter(log::LevelFilter::Info).init();
        });
    }
}

/// The bridge's tokio runtime, which the core's client needs; Swift's executor only polls the results.
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("vox-bridge")
            .enable_all()
            .build()
            .expect("the bridge's tokio runtime starts")
    })
}

/// A way to stop a call the app no longer wants, as Verso's bridge has: uniffi's Swift does not pass a task's
/// cancellation on to the Rust future, so a call that may wait long (signing in) takes one of these, and the app
/// cancels it when the person does. The call then ends with [`BridgeError::Cancelled`].
#[derive(Default, uniffi::Object)]
pub struct Cancel {
    state: Mutex<(bool, Option<tokio::task::AbortHandle>)>,
}

#[uniffi::export]
impl Cancel {
    #[uniffi::constructor]
    pub fn new() -> Arc<Cancel> {
        Arc::new(Cancel::default())
    }

    /// Stops the call's work, now or as soon as it starts.
    pub fn cancel(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.0 = true;
        if let Some(work) = state.1.take() {
            work.abort();
        }
    }
}

/// Runs `work` on the bridge's runtime, from whatever executor polls the result. Dropping the future before it ends
/// stops the work.
async fn on_runtime<Output: Send + 'static>(
    work: impl Future<Output = Result<Output, BridgeError>> + Send + 'static,
) -> Result<Output, BridgeError> {
    cancellable(None, work).await
}

/// [`on_runtime`], stopped too by `cancel`.
pub(crate) async fn cancellable<Output: Send + 'static>(
    cancel: Option<Arc<Cancel>>,
    work: impl Future<Output = Result<Output, BridgeError>> + Send + 'static,
) -> Result<Output, BridgeError> {
    let task = runtime().spawn(work);
    let abort = task.abort_handle();
    if let Some(cancel) = &cancel {
        let mut state = cancel.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.0 {
            abort.abort();
        } else {
            state.1 = Some(abort.clone());
        }
    }
    struct AbortOnDrop(tokio::task::AbortHandle);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _guard = AbortOnDrop(abort);
    match task.await {
        Ok(result) => result,
        Err(error) if error.is_cancelled() => Err(BridgeError::Cancelled),
        Err(error) => {
            log::error!("the bridge's task ended: {error}");
            Err(BridgeError::Failed { reason: String::new(), kind: failure::FailureKind::Local })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn the_product_is_the_cores_with_the_macs_user_agent() {
        let product = product();
        assert_eq!(product.name, "Vox Nubis");
        assert_eq!(product.app_id, "dev.hviid.VoxNubis");
        assert_eq!(product.version, vox_core::product::VERSION);
        assert_eq!(product.user_agent, "Vox Nubis (macOS)");
        assert!(product.notice.contains("unofficial"));
    }

    #[test]
    fn an_address_is_read_as_the_core_reads_it() {
        assert_eq!(server_address("cloud.example.com".into()).unwrap(), "https://cloud.example.com/");
        assert_eq!(server_address(" http://example.com/nc?x=1 ".into()).unwrap(), "http://example.com/nc/");
    }

    #[test]
    fn what_is_not_a_server_address_says_so() {
        assert!(matches!(server_address(String::new()), Err(BridgeError::NotAnAddress { .. })));
        assert!(matches!(server_address("ftp://example.com".into()), Err(BridgeError::NotAnAddress { .. })));
    }

    /// One HTTP answer from a server on loopback, whatever was asked.
    async fn answer_once(body: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await.unwrap();
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        });
        address
    }

    #[tokio::test]
    async fn the_status_comes_from_status_php_through_the_bridges_runtime() {
        let address = answer_once(
            r#"{"installed":true,"maintenance":false,"needsDbUpgrade":false,"version":"32.0.0.1","versionstring":"32.0.0","edition":"","productname":"Nextcloud","extendedSupport":false}"#,
        )
        .await;
        let status = server_status(address.clone()).await.unwrap();
        assert_eq!(status.address, format!("{address}/"));
        assert_eq!(status.product_name, "Nextcloud");
        assert_eq!(status.version, "32.0.0");
        assert!(status.installed && !status.maintenance && !status.needs_db_upgrade);
    }

    #[tokio::test]
    async fn an_answer_that_is_not_nextclouds_fails_as_such() {
        let address = answer_once("<html>not Nextcloud</html>").await;
        assert!(matches!(server_status(address).await, Err(BridgeError::Failed { .. })));
    }

    #[tokio::test]
    async fn a_server_that_is_not_there_is_unreachable() {
        // A port nothing listens on: bound, then let go.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        assert!(matches!(server_status(address).await, Err(BridgeError::Unreachable { .. })));
    }
}
