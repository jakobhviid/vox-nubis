//! The account on the Mac (ROADMAP.md, M3, step 3): signing in with Login Flow v2, the account while it runs
//! (`vox_core::driver::AccountDriver`), certificates trusted by their fingerprint, and signing out.
//!
//! **The shape, for Swift's concurrency.** [`Account`] is one object the app makes once and keeps. Its calls that
//! wait on the server are async and run on the bridge's runtime; the rest return at once. What changes is told
//! through [`AccountListener::event`], from the runtime's threads, in order: the app yields each event into an
//! `AsyncStream` and reads them on the main actor. The platform's parts are foreign traits Swift implements:
//! [`AccountListener`] and [`CredentialKeeper`] (the Keychain). Where the account's files go is a record of paths
//! ([`AccountPaths`], the app's container).
//!
//! **Certificates** are trusted by the fingerprint the person was shown: every refused certificate the bridge hands
//! Swift is kept here, by its fingerprint, with where it was refused (signing in, connecting, a request while signed
//! in, Client Push), and [`Account::trust`] trusts the one with that fingerprint as Linux does for each case.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use talk_api::user_status::StatusType;
use talk_api::{Credentials, PresentedCertificate};
use vox_core::account::{self as core_account, CredentialStore, PendingSignIn, SignInError};
use vox_core::connection::Banner as CoreBanner;
use vox_core::driver::{AccountDriver, AccountEvent as CoreEvent, AccountPlatform};
use vox_core::files::AccountFiles;
use vox_core::notifications::Alerting;
use vox_core::product;
use vox_core::sounds::SoundChoice;

use crate::{cancellable, runtime, BridgeError, Cancel, PLATFORM};

/// How often the sign-in in the browser is asked about, and how long it may take (Nextcloud forgets a flow after 20
/// minutes), as on Linux.
const POLL_EVERY: Duration = Duration::from_secs(2);
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Where the account's files go (`vox_core::files::Paths`): on the Mac, folders in the app's container.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountPaths {
    /// The account itself (`account.json`, never its credential).
    pub config: String,
    /// What must survive: drafts, the outbox.
    pub data: String,
    /// What may go: cached messages.
    pub cache: String,
}

/// The account signed in to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountDetails {
    /// The server's base address, ending in `/`.
    pub server: String,
    pub login_name: String,
    pub user_id: String,
    pub display_name: String,
    /// The key its credential is kept under: its user id at its server.
    pub key: String,
}

impl From<&core_account::Account> for AccountDetails {
    fn from(account: &core_account::Account) -> Self {
        Self {
            server: account.server.clone(),
            login_name: account.login_name.clone(),
            user_id: account.user_id.clone(),
            display_name: account.display_name.clone(),
            key: account.key(),
        }
    }
}

/// The app password the account signs in with, as the Keychain keeps it.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct Credential {
    pub login_name: String,
    pub app_password: String,
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Credential").field("login_name", &self.login_name).finish_non_exhaustive()
    }
}

/// A certificate the system does not trust, as the person is shown it before trusting it (ARCHITECTURE.md,
/// "Certificates").
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Certificate {
    /// The host it was presented for.
    pub host: String,
    pub subject: String,
    pub issuer: String,
    /// When it is valid from and until, in seconds since the epoch.
    pub not_before: i64,
    pub not_after: i64,
    /// The names it is made for.
    pub names: Vec<String>,
    /// Its SHA-256, as people compare it (`AB:CD:...`): what [`Account::trust`] takes.
    pub fingerprint: String,
    /// Why the system does not trust it, in the person's words (`vox_core::failure::distrust`), as a fragment after
    /// "This system does not trust the certificate of {host}:".
    pub problem: Option<String>,
    /// The fingerprint trusted for this host before, when that is another: the server's certificate changed.
    pub trusted_before: Option<String>,
    pub self_signed: bool,
    /// One of its names is the host.
    pub for_host: bool,
    /// It is not valid today.
    pub out_of_date: bool,
    /// What the host is used for where it is not the server signed in to (Client Push on another host).
    pub used_for: Option<CertificateUse>,
    /// The certificate, DER-encoded, for the system's certificate panel (`SecCertificateCreateWithData`).
    pub der: Vec<u8>,
}

/// What a host other than the server is used for, when its certificate is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CertificateUse {
    /// Client Push: updates as they happen.
    ClientPush,
}

impl Certificate {
    fn of(certificate: &PresentedCertificate, used_for: Option<CertificateUse>) -> Self {
        Self {
            host: certificate.host.clone(),
            subject: certificate.subject.clone(),
            issuer: certificate.issuer.clone(),
            not_before: certificate.not_before,
            not_after: certificate.not_after,
            names: certificate.names.clone(),
            fingerprint: certificate.fingerprint(),
            problem: certificate.problem.map(|problem| vox_core::failure::distrust(problem, &certificate.host)),
            trusted_before: certificate.trusted_before.as_deref().map(talk_api::tls::grouped_fingerprint),
            self_signed: certificate.is_self_signed(),
            for_host: certificate.is_for_host(),
            out_of_date: certificate.is_out_of_date(vox_core::now_seconds()),
            used_for,
            der: certificate.der.clone(),
        }
    }
}

impl From<&PresentedCertificate> for Certificate {
    fn from(certificate: &PresentedCertificate) -> Self {
        Self::of(certificate, None)
    }
}

/// The connection's banner (`vox_core::connection::Banner`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Banner {
    /// The network is down.
    Offline,
    /// The server cannot be reached.
    Unreachable,
    /// The server says it is in maintenance.
    Maintenance,
}

impl From<CoreBanner> for Banner {
    fn from(banner: CoreBanner) -> Self {
        match banner {
            CoreBanner::Offline => Banner::Offline,
            CoreBanner::Unreachable => Banner::Unreachable,
            CoreBanner::Maintenance => Banner::Maintenance,
        }
    }
}

/// The account's status, as the server has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Status {
    Online,
    Away,
    Busy,
    DoNotDisturb,
    /// Shown to others as offline.
    Invisible,
    Offline,
    /// One this version does not know.
    Other,
}

impl From<StatusType> for Status {
    fn from(status: StatusType) -> Self {
        match status {
            StatusType::Online => Status::Online,
            StatusType::Away => Status::Away,
            StatusType::Busy => Status::Busy,
            StatusType::Dnd => Status::DoNotDisturb,
            StatusType::Invisible => Status::Invisible,
            StatusType::Offline => Status::Offline,
            StatusType::Other => Status::Other,
        }
    }
}

/// A status dot's colour role (`vox_core::statuses::Colour`), drawn in the core's palette ([`status_look`]): busy
/// and do not disturb both red, do not disturb with a white bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StatusColour {
    Online,
    Away,
    Busy,
    DoNotDisturb,
    /// One's own invisible status: grey.
    Invisible,
}

impl From<vox_core::statuses::Colour> for StatusColour {
    fn from(colour: vox_core::statuses::Colour) -> Self {
        use vox_core::statuses::Colour;
        match colour {
            Colour::Online => StatusColour::Online,
            Colour::Away => StatusColour::Away,
            Colour::Busy => StatusColour::Busy,
            Colour::DoNotDisturb => StatusColour::DoNotDisturb,
            Colour::Invisible => StatusColour::Invisible,
        }
    }
}

impl From<StatusColour> for vox_core::statuses::Colour {
    fn from(colour: StatusColour) -> Self {
        use vox_core::statuses::Colour;
        match colour {
            StatusColour::Online => Colour::Online,
            StatusColour::Away => Colour::Away,
            StatusColour::Busy => Colour::Busy,
            StatusColour::DoNotDisturb => Colour::DoNotDisturb,
            StatusColour::Invisible => Colour::Invisible,
        }
    }
}

/// The mark inside a status dot (`vox_core::statuses::Mark`), for those who do not tell its colours apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StatusMark {
    Check,
    Clock,
    Handset,
    Bar,
}

/// How to draw a status dot: its colour and its mark's, as six hex digits, and the mark at that size.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusLook {
    pub fill: String,
    pub glyph: String,
    pub mark: Option<StatusMark>,
}

/// A status dot of `size` points in the light or dark appearance, in the core's palette, the same as Linux's: every
/// mark from 14 points (the favourites), only do not disturb's bar below (`vox_core::statuses::Colour`).
#[uniffi::export]
pub fn status_look(colour: StatusColour, dark: bool, size: f64) -> StatusLook {
    use vox_core::statuses::{Colour, Mark};
    let colour = Colour::from(colour);
    let mark = colour.mark(size).map(|mark| match mark {
        Mark::Check => StatusMark::Check,
        Mark::Clock => StatusMark::Clock,
        Mark::Handset => StatusMark::Handset,
        Mark::Bar => StatusMark::Bar,
    });
    StatusLook { fill: colour.fill(dark).to_string(), glyph: colour.glyph(dark).to_string(), mark }
}

/// What a status dot says, for VoiceOver: "Online", "Away", "Busy", "Do Not Disturb", "Invisible".
#[uniffi::export]
pub fn status_colour_words(colour: StatusColour) -> String {
    vox_core::statuses::Colour::from(colour).words().to_string()
}

/// A status in words, translated: "Online" ... "Do Not Disturb", "Invisible", "Offline", "Another status"
/// (`vox_core::statuses::words`).
#[uniffi::export]
pub fn status_words(status: Status) -> String {
    vox_core::statuses::words(status.into()).to_string()
}

/// The dot on someone else's avatar for their status: none for offline, invisible and one not known.
#[uniffi::export]
pub fn status_dot(status: Status) -> Option<StatusColour> {
    let word = vox_core::statuses::key(status.into());
    vox_core::statuses::dot(word).map(StatusColour::from)
}

/// The dot on one's own avatar: none until the status is known (`connected` and `status`), grey for invisible.
#[uniffi::export]
pub fn own_status_dot(connected: bool, status: Option<Status>) -> Option<StatusColour> {
    vox_core::statuses::Own::new(connected, true, status.map(StatusType::from), None).dot().map(StatusColour::from)
}

/// The line beneath one's name: "Connecting…" before the first connection, "No statuses on this server" where its
/// user_status app is off (`offered`, from [`AccountEvent::OwnStatus`]), "No status yet" until the server tells it,
/// else "Away" or "Away · message" (`vox_core::statuses::Own::line`).
#[uniffi::export]
pub fn own_status_line(connected: bool, offered: bool, status: Option<Status>, message: Option<String>) -> String {
    vox_core::statuses::Own::new(connected, offered, status.map(StatusType::from), message.as_deref()).line()
}

/// One account's status for the sidebar's foot with more than one account (`vox_core::statuses::Part`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusPart {
    /// Its label, or its user's name where its label is empty.
    pub label: String,
    /// It takes the status for all: its server has statuses and it keeps no status of its own.
    pub takes_part: bool,
    pub connected: bool,
    pub offered: bool,
    pub status: Option<Status>,
    pub message: Option<String>,
    /// The server no longer takes its sign-in: it is named as needing signing in again, and takes no part.
    pub needs_sign_in: bool,
}

/// The foot with more than one account: which account it speaks for (`shown`, an index into the parts: its status is
/// the dot and the menu's mark) and the line beneath one's name, naming the accounts whose status differs ("Online ·
/// Work: Away"; `vox_core::statuses::line_for_all`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusForAll {
    pub shown: u32,
    pub line: String,
}

#[uniffi::export]
pub fn own_status_for_all(parts: Vec<StatusPart>) -> StatusForAll {
    let parts: Vec<vox_core::statuses::Part> = parts
        .into_iter()
        .map(|part| vox_core::statuses::Part {
            label: part.label,
            takes_part: part.takes_part,
            own: if part.needs_sign_in {
                vox_core::statuses::Own::SignInNeeded
            } else {
                vox_core::statuses::Own::new(part.connected, part.offered, part.status.map(StatusType::from), part.message.as_deref())
            },
        })
        .collect();
    StatusForAll { shown: vox_core::statuses::shown(&parts) as u32, line: vox_core::statuses::line_for_all(&parts) }
}

/// What the account tells the app (`vox_core::driver::AccountEvent`): what sign-in, the account, the list and the
/// notifications need, and what this client's own call needs beside its own updates (`crate::calls`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AccountEvent {
    /// Connected: [`Account::details`] is the session's account. The list and the status follow.
    Connected,
    /// No credential is kept for the account, or the Keychain could not give it: the person signs in.
    SignInNeeded,
    /// The credential could not be kept (the Keychain's words): signed in for now, and asked again at the next start.
    CredentialNotKept { reason: String },
    /// Connecting failed; the banner says why, and it is tried again by itself.
    ConnectFailed,
    /// A certificate the system does not trust stopped connecting, a request while signed in, or Client Push: ask
    /// the person, and [`Account::trust`] its fingerprint if they trust it. Connecting is not tried again until then.
    UntrustedCertificate { certificate: Certificate },
    /// The connection's banner changed: what it says, or none to hide it.
    BannerChanged { banner: Option<Banner> },
    /// The conversation list changed: read it again ([`Account::conversations`]). `removed`: conversations gone (left,
    /// removed, deleted), by token, to close where they are open.
    ListUpdated { removed: Vec<String> },
    /// The server no longer accepts the app password: everything stopped, and the account needs signing in again.
    SignedOutByServer,
    /// The account's status, as the server has it now (after each heartbeat), with its message's emoji (`icon`).
    OwnStatus { status: Option<Status>, message: Option<String>, icon: Option<String>, offered: bool },
    /// Notifications to post, oldest first (`crate::notifications`).
    Notify { notifications: Vec<crate::notifications::PostedNotification> },
    /// Notifications to take off the screen, by the server's ids: read here or elsewhere, or dismissed elsewhere.
    Withdraw { ids: Vec<i64> },
    /// The calls ringing here or their missed calls changed: take what changed ([`Account::take_calls`]) and draw it.
    /// One is outstanding until the take.
    Calls,
    /// About this client's call, once: a leave the server did not confirm, tried again by itself (`crate::calls`).
    CallNotice { text: String },
    /// Vox Nubis's default for Talk's Unarchive on New Messages, All Messages, was just given on the account as its
    /// first list came in with nothing archived: the app says so once, with the way to the setting (SPEC.md,
    /// "Archived conversations").
    UnarchiveDefaultGiven,
    /// The default is due but the account has archived conversations: nothing was changed, and the app asks once,
    /// All Messages or Off (Settings' own way of choosing it, `Account::set_unarchive`).
    UnarchiveDefaultAsk,
    /// Intents sent without waiting for them ended (the feed, docs/store.md 7.1): take them
    /// ([`Account::take_outcomes`]) and say the failures. One is outstanding until the take.
    Intents,
}

/// How an intent sent without waiting ended ([`Account::take_outcomes`]): its number as [`Account::act`] gave it, its
/// conversation, and, where it failed, the sentence to show.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct IntentOutcome {
    pub intent: u64,
    pub token: Option<String>,
    pub failed: Option<String>,
}

/// Where the account's events go: Swift's, which takes each to the main actor in order.
#[uniffi::export(with_foreign)]
pub trait AccountListener: Send + Sync {
    /// Something changed. Called on the bridge's runtime, never from inside a call of the app's; the app may call
    /// the account back from here.
    fn event(&self, event: AccountEvent);
}

/// Where the app password is kept: the Mac's data-protection Keychain, this device only (Swift's `Keychain`). Called
/// off the main thread, on a thread that may wait.
#[uniffi::export(with_foreign)]
pub trait CredentialKeeper: Send + Sync {
    /// Keeps the credential for an account, replacing one kept before.
    fn save(&self, account_key: String, credential: Credential) -> Result<(), KeeperError>;
    /// The credential kept for an account, if any.
    fn load(&self, account_key: String) -> Result<Option<Credential>, KeeperError>;
    /// Forgets it (signing out). Forgetting one that is not there is not an error.
    fn delete(&self, account_key: String) -> Result<(), KeeperError>;
}

/// Why the Keychain refused: its own words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum KeeperError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for KeeperError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        KeeperError::Failed { reason: error.reason }
    }
}

/// The Keychain as the core's credential store: each call on a thread that may wait.
struct Keeper(Arc<dyn CredentialKeeper>);

impl Keeper {
    async fn blocking<Answer: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn CredentialKeeper) -> Result<Answer, KeeperError> + Send + 'static,
    ) -> Result<Answer, String> {
        let keeper = self.0.clone();
        match tokio::task::spawn_blocking(move || work(keeper.as_ref())).await {
            Ok(answer) => answer.map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[async_trait::async_trait]
impl CredentialStore for Keeper {
    async fn save(&self, account_key: &str, credentials: &Credentials) -> Result<(), String> {
        let key = account_key.to_string();
        let credential = Credential { login_name: credentials.login_name.clone(), app_password: credentials.app_password.clone() };
        self.blocking(move |keeper| keeper.save(key, credential)).await
    }

    async fn load(&self, account_key: &str) -> Result<Option<Credentials>, String> {
        let key = account_key.to_string();
        let credential = self.blocking(move |keeper| keeper.load(key)).await?;
        Ok(credential.map(|credential| Credentials { login_name: credential.login_name, app_password: credential.app_password }))
    }

    async fn delete(&self, account_key: &str) -> Result<(), String> {
        let key = account_key.to_string();
        self.blocking(move |keeper| keeper.delete(key)).await
    }
}

/// Where a refused certificate was refused, for [`Account::trust`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    /// Signing in: trusted, sign-in starts again with it.
    SigningIn,
    /// Connecting: trusted, the account keeps it and connects.
    Connecting,
    /// A request while signed in (the certificate changed): trusted, the session's client and the account keep it.
    SignedIn,
    /// Client Push on another host: trusted, as signed in, and Client Push connects at once.
    Push,
}

/// What the account shares with its listener: the certificates refused so far, by fingerprint.
#[derive(Default)]
struct Shared {
    refused: Mutex<HashMap<String, (PresentedCertificate, Refused)>>,
}

impl Shared {
    fn refused(&self) -> MutexGuard<'_, HashMap<String, (PresentedCertificate, Refused)>> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps a refused certificate to trust by its fingerprint, and gives it as Swift shows it.
    fn remember(&self, certificate: &PresentedCertificate, refused: Refused) -> Certificate {
        let used_for = (refused == Refused::Push).then_some(CertificateUse::ClientPush);
        self.refused().insert(certificate.fingerprint(), (certificate.clone(), refused));
        Certificate::of(certificate, used_for)
    }
}

/// The driver's platform: its events, as the bridge's, to Swift's listener, and the person's choices about alerts.
struct Platform {
    listener: Arc<dyn AccountListener>,
    /// The app it is in, which names its conversations for Swift (`crate::app`).
    app: std::sync::Weak<crate::app::VoxApp>,
    /// The account's key once known (kept, or signed in): its own line in `accounts.json`.
    kept_key: Arc<Mutex<Option<String>>>,
    shared: Arc<Shared>,
    settings: Arc<crate::settings::SettingsKeeper>,
    focused: Arc<AtomicBool>,
    calls: Arc<crate::calls::CallsShared>,
    files: AccountFiles,
    reading_places: Arc<Mutex<vox_core::reading_place::ReadingPlaces>>,
}

impl Platform {
    /// The server's own name (its theming's), kept with the account's settings for its label (`vox_core::accounts`).
    fn keep_server_name(&self, key: &str) {
        let Some(app) = self.app.upgrade() else { return };
        let Some(name) = app.store.account(&vox_core::store::AccountKey::from_kept(key)).and_then(|driver| driver.server_name()) else { return };
        if self.settings.get().account(key).server_name.as_deref() != Some(name.as_str()) {
            self.settings.change(|settings| settings.change_account(key, |account| account.server_name = Some(name)));
            app.store.wake_lists();
        }
    }

    /// How Swift names this account's conversation `token` (`crate::app`).
    fn named(&self, token: &str) -> String {
        let (Some(app), Some(key)) = (self.app.upgrade(), locked(&self.kept_key).clone()) else { return token.to_string() };
        app.named(&vox_core::store::AccountKey::from_kept(key).conversation(token))
    }

    /// [`Platform::named`] of what opens for `token`: its federated pair's shown copy where it is a quiet one.
    fn named_opening(&self, token: &str) -> String {
        let (Some(app), Some(key)) = (self.app.upgrade(), locked(&self.kept_key).clone()) else { return token.to_string() };
        app.named(&app.store.opens(&vox_core::store::AccountKey::from_kept(key).conversation(token)))
    }
}

impl AccountPlatform for Platform {
    fn event(&self, event: CoreEvent) {
        match &event {
            CoreEvent::Post(posting) => log::info!("notifications: {} to post, sound {}", posting.posted.len(), posting.sound),
            CoreEvent::Withdraw(ids) => log::info!("notifications: {} to withdraw", ids.len()),
            _ => {}
        }
        let event = match event {
            CoreEvent::Connected => {
                // Places conversations were left at outlive the app, kept with the account's cache, as on Linux
                // (`vox_core::reading_place`). Connected means the account is kept.
                if let Some(key) = locked(&self.kept_key).clone() {
                    locked(&self.reading_places).keep_in(self.files.clone(), &key);
                    self.keep_server_name(&key);
                }
                AccountEvent::Connected
            }
            CoreEvent::SignInNeeded => AccountEvent::SignInNeeded,
            CoreEvent::CredentialNotKept { reason } => AccountEvent::CredentialNotKept { reason },
            CoreEvent::ConnectFailed => AccountEvent::ConnectFailed,
            CoreEvent::UntrustedCertificate(certificate) => {
                AccountEvent::UntrustedCertificate { certificate: self.shared.remember(&certificate, Refused::Connecting) }
            }
            CoreEvent::ListCertificateUntrusted(certificate) => {
                AccountEvent::UntrustedCertificate { certificate: self.shared.remember(&certificate, Refused::SignedIn) }
            }
            CoreEvent::PushCertificateUntrusted(certificate) => {
                AccountEvent::UntrustedCertificate { certificate: self.shared.remember(&certificate, Refused::Push) }
            }
            CoreEvent::Banner(banner) => AccountEvent::BannerChanged { banner: banner.map(Banner::from) },
            CoreEvent::ListUpdated { removed, call_over } => {
                // The list says this client's call is over: a moderator ended it, which the internal signaling does
                // not tell.
                if let Some(generation) = call_over {
                    self.calls.over(generation);
                }
                AccountEvent::ListUpdated { removed: removed.iter().map(|token| self.named(token)).collect() }
            }
            CoreEvent::SignedOutByServer => AccountEvent::SignedOutByServer,
            CoreEvent::OwnStatus { status, message, icon, offered } => AccountEvent::OwnStatus { status: status.map(Status::from), message, icon, offered },
            CoreEvent::Post(posting) => match AccountEvent::notify(posting) {
                Some(AccountEvent::Notify { mut notifications }) => {
                    // A federated pair's quiet copy's alert opens the copy shown (`AppStore::opens`).
                    for notification in &mut notifications {
                        notification.token = notification.token.as_deref().map(|token| self.named_opening(token));
                    }
                    AccountEvent::Notify { notifications }
                }
                Some(event) => event,
                None => return,
            },
            CoreEvent::Withdraw(ids) => AccountEvent::Withdraw { ids },
            CoreEvent::Calls => AccountEvent::Calls,
            // A leave told again at a refresh: the person hears of a failure once.
            CoreEvent::LeaveAnswered { notice, .. } => match notice {
                Some(notice) => AccountEvent::CallNotice { text: notice.to_string() },
                None => return,
            },
            CoreEvent::UnarchiveDefaultGiven => {
                log::info!("the default for Unarchive on New Messages was given");
                AccountEvent::UnarchiveDefaultGiven
            }
            CoreEvent::UnarchiveDefaultAsk => {
                log::info!("the default for Unarchive on New Messages is asked about: the account has archived conversations");
                AccountEvent::UnarchiveDefaultAsk
            }
            CoreEvent::Intents => AccountEvent::Intents,
        };
        self.listener.event(event);
    }

    /// What the person chose (Settings, Notifications): whether macOS shows notifications is the system's, so they
    /// are always posted; a message's sound follows the core's rule (the account's status, an important
    /// conversation) and then the system's switches; the ring follows Ring, with the Focus where the app may read it.
    fn alerting(&self) -> Alerting {
        let settings = self.settings.get();
        Alerting {
            show: true,
            message_sound: SoundChoice::parse(&settings.message_sound),
            call_sound: SoundChoice::parse(&settings.call_sound),
            focused: self.focused.load(Ordering::Relaxed),
        }
    }

    fn unarchive_default_due(&self, key: &str, unarchive: Option<talk_api::settings::Unarchive>) -> bool {
        self.settings.get().unarchive_default_due(key, unarchive)
    }

    fn unarchive_default_given(&self, key: &str) {
        self.settings.change(|settings| {
            settings.unarchive_default_given(key);
        });
    }
}

/// The account: signing in, the account while it runs, and signing out. One for the app, made once and kept.
#[derive(uniffi::Object)]
pub struct Account {
    /// The app it is in (`crate::app`): the other accounts, routed to, and what they share.
    pub(crate) app: Arc<crate::app::VoxApp>,
    /// Its key once known: kept, or signed in.
    pub(crate) kept_key: Arc<Mutex<Option<String>>>,
    pub(crate) driver: AccountDriver,
    pub(crate) files: AccountFiles,
    /// Swift's listener, told by the list's own calls too ([`Account::conversations`]'s module).
    pub(crate) listener: Arc<dyn AccountListener>,
    /// What Go To learned, for every palette of the app (`crate::palette`).
    pub(crate) palette: Arc<crate::palette::PaletteShared>,
    /// Where each conversation was left, kept with the account's cache once connected (`crate::reading`).
    pub(crate) reading_places: Arc<Mutex<vox_core::reading_place::ReadingPlaces>>,
    /// The app's settings (`crate::settings`), which the timeline reads too.
    pub(crate) settings: Arc<crate::settings::SettingsKeeper>,
    /// The conversations' drivers, one each however many views show it (the main window's timeline and the call
    /// window's Chat inspector; ARCHITECTURE.md, "One conversation in two places").
    pub(crate) views: vox_core::conversation::OpenConversations,
    /// The system's Focus, as Swift last told it (`Account::set_focused`).
    pub(crate) focused: Arc<AtomicBool>,
    /// This client's call while it runs (`crate::calls`).
    pub(crate) calls: Arc<crate::calls::CallsShared>,
    keeper: Arc<dyn CredentialKeeper>,
    shared: Arc<Shared>,
    /// The sign-in waiting for the browser, between [`Account::begin_sign_in`] and [`Account::finish_sign_in`].
    pending: Mutex<Option<PendingSignIn>>,
    /// Certificates the person trusted while signing in; the account keeps them once signed in.
    trusted_signing_in: Mutex<Vec<talk_api::TrustedCertificate>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a sign-in failed, in the bridge's kinds.
fn sign_in_error(error: SignInError, shared: &Shared) -> BridgeError {
    if let Some(certificate) = error.untrusted_certificate() {
        return BridgeError::UntrustedCertificate { certificate: shared.remember(certificate, Refused::SigningIn) };
    }
    match error {
        SignInError::Api(error) => error.into(),
        SignInError::Maintenance => BridgeError::Maintenance,
        SignInError::NotInstalled => BridgeError::NotInstalled,
        SignInError::TalkNotEnabled => BridgeError::TalkNotEnabled,
        SignInError::Expired => BridgeError::Expired,
        SignInError::OtherServer(server) => BridgeError::OtherServer { server },
    }
}

#[uniffi::export]
impl Account {
    /// The account, its files under `paths`, telling `listener` what changes and keeping the credential with
    /// `keeper`, in an app of its own (one account). Not started: [`Account::start`] connects with what was kept.
    #[uniffi::constructor]
    pub fn new(paths: AccountPaths, listener: Arc<dyn AccountListener>, keeper: Arc<dyn CredentialKeeper>) -> Arc<Self> {
        Self::in_app(crate::app::VoxApp::new(paths), listener, keeper)
    }

    /// An account in `app`, beside the others made in it (`crate::app`): the first for the primary, then one for each
    /// account kept after it, and one for each added. Not started.
    #[uniffi::constructor]
    pub fn in_app(app: Arc<crate::app::VoxApp>, listener: Arc<dyn AccountListener>, keeper: Arc<dyn CredentialKeeper>) -> Arc<Self> {
        let shared = Arc::new(Shared::default());
        let files = app.files.clone();
        let settings = app.settings.clone();
        let focused = app.focused.clone();
        let calls = app.calls.clone();
        let reading_places: Arc<Mutex<vox_core::reading_place::ReadingPlaces>> = Arc::default();
        let kept_key: Arc<Mutex<Option<String>>> = Arc::default();
        let platform = Arc::new(Platform {
            listener: listener.clone(),
            app: Arc::downgrade(&app),
            kept_key: kept_key.clone(),
            shared: shared.clone(),
            settings: settings.clone(),
            focused: focused.clone(),
            calls: calls.clone(),
            files: files.clone(),
            reading_places: reading_places.clone(),
        });
        let store = Arc::new(Keeper(keeper.clone()));
        let driver = AccountDriver::in_app(app.store.clone(), runtime().handle().clone(), platform, store, &product::user_agent(PLATFORM));
        // The open conversations' views hear the store's read state as it changes (`ConversationEvent::ReadChanged`).
        let views = vox_core::conversation::OpenConversations::default();
        driver.watch_views(views.clone());
        // The cached list and the messages scheduled here, kept with the account's files (docs/store.md, 6).
        driver.keep_with(files.clone());
        let palette = app.palette.clone();
        let account = Arc::new(Self {
            app: app.clone(),
            kept_key,
            driver,
            files,
            listener,
            palette,
            reading_places,
            settings,
            views,
            focused,
            calls,
            keeper,
            shared,
            pending: Mutex::new(None),
            trusted_signing_in: Mutex::new(Vec::new()),
        });
        app.join(&account);
        account
    }

    /// Starts with the account kept from an earlier sign-in, if there is one: it connects with the credential the
    /// Keychain keeps, or says [`AccountEvent::SignInNeeded`]. None when no account is kept: the person signs in.
    pub fn start(&self) -> Option<AccountDetails> {
        let account = self.files.account()?;
        *locked(&self.kept_key) = Some(account.key());
        self.apply_status_override(&account.key());
        let details = AccountDetails::from(&account);
        log::info!("starting with the account kept for {}", account.server);
        self.driver.start(account);
        Some(details)
    }

    /// Starts with the account kept under `key`, one kept after the first (`VoxApp::kept_accounts`), as [`Account::start`]
    /// does for the first. None when no such account is kept.
    pub fn start_kept(&self, key: String) -> Option<AccountDetails> {
        let account = self.files.accounts().into_iter().find(|account| account.key() == key)?;
        *locked(&self.kept_key) = Some(key.clone());
        self.apply_status_override(&key);
        let details = AccountDetails::from(&account);
        log::info!("starting with another account kept, on {}", account.server);
        self.driver.start(account);
        Some(details)
    }

    /// The account's key: kept or signed in; none before.
    pub fn key(&self) -> Option<String> {
        self.account_key().map(|key| key.to_string())
    }

    /// Removes the account, one of several (Settings, Accounts, −): out of the app, signed out (its app password
    /// revoked on the server and its Keychain item deleted, or the item alone while not connected), and its files
    /// deleted; the others stay. Removing the last account is signing out ([`Account::sign_out`]).
    pub fn remove(&self) -> bool {
        let Some(key) = self.key() else { return false };
        self.palette.forget_account(&key);
        let told_server = self.driver.remove(&self.files, &[vox_core::palette::STORE_FILE, vox_core::ringtones::IMPORTED_FOLDER]);
        if !told_server {
            let keeper = self.keeper.clone();
            let forgotten = key.clone();
            runtime().spawn_blocking(move || {
                if let Err(error) = keeper.delete(forgotten) {
                    log::error!("the credential could not be forgotten: {error}");
                }
            });
        }
        self.settings.change(|settings| settings.forget_account(&key));
        self.app.store.wake_lists();
        self.shared.refused().clear();
        locked(&self.reading_places).clear();
        log::info!("removed an account (the server told: {told_server})");
        told_server
    }

    /// Intents sent without waiting that ended since the last take, after [`AccountEvent::Intents`].
    pub fn take_outcomes(&self) -> Vec<IntentOutcome> {
        self.driver
            .take_outcomes()
            .into_iter()
            .map(|outcome| IntentOutcome { intent: outcome.intent.0, token: outcome.token.map(|token| self.named_token(&token)), failed: outcome.failed })
            .collect()
    }

    /// Where the outbox's files are read from (the app's keeper of security-scoped bookmarks): given as the app
    /// starts, so a file kept in the outbox goes after a restart whether its conversation is open or not.
    pub fn keep_files(&self, keeper: Arc<dyn crate::composer::FileKeeper>) {
        self.driver.read_files_with(Arc::new(self.foreign_references(keeper)));
    }

    /// The account signed in to, connected or not; none before signing in.
    pub fn details(&self) -> Option<AccountDetails> {
        match self.driver.session() {
            Some(session) => Some(AccountDetails::from(&session.account)),
            None => self.kept().as_ref().map(AccountDetails::from),
        }
    }

    /// Whether the account is connected now.
    pub fn connected(&self) -> bool {
        self.driver.session().is_some()
    }

    /// What the connection's banner says now.
    pub fn banner(&self) -> Option<Banner> {
        self.driver.banner().map(Banner::from)
    }

    /// The account's status as last fetched.
    pub fn own_status(&self) -> Option<Status> {
        self.driver.own_status().map(Status::from)
    }

    /// Whether the server has statuses (its user_status app is on); assumed while not connected.
    pub fn statuses_offered(&self) -> bool {
        self.driver.statuses_offered()
    }

    /// The server's `status.php` at the typed address, as [`crate::server_status`] reads it, accepting the
    /// certificates trusted while signing in.
    pub async fn server_status(&self, typed: String) -> Result<crate::ServerStatus, BridgeError> {
        let trusted = locked(&self.trusted_signing_in).clone();
        crate::status_trusting(typed, trusted).await
    }

    /// Starts signing in at the typed address: checks the server and starts Login Flow v2. The answer is the page to
    /// open in the default browser; then [`Account::finish_sign_in`] waits for the person there. A certificate the
    /// system does not trust stops it ([`BridgeError::UntrustedCertificate`]); once trusted, start again.
    pub async fn begin_sign_in(&self, typed: String, cancel: Arc<Cancel>) -> Result<String, BridgeError> {
        let trusted = locked(&self.trusted_signing_in).clone();
        let shared = self.shared.clone();
        let pending = cancellable(Some(cancel), async move {
            core_account::begin_sign_in(&typed, &product::user_agent(PLATFORM), &trusted)
                .await
                .map_err(|error| sign_in_error(error, &shared))
        })
        .await?;
        let login = pending.login_url().to_string();
        *locked(&self.pending) = Some(pending);
        Ok(login)
    }

    /// Waits until the person has signed in in the browser (polling, for up to 20 minutes), then keeps the account
    /// and its credential and connects. [`Cancel`] stops waiting.
    pub async fn finish_sign_in(&self, cancel: Arc<Cancel>) -> Result<AccountDetails, BridgeError> {
        let pending = locked(&self.pending).take().ok_or(BridgeError::Failed { reason: String::new(), kind: crate::failure::FailureKind::Local })?;
        let shared = self.shared.clone();
        let (account, credentials) = cancellable(Some(cancel), async move {
            pending.wait(POLL_EVERY, SIGN_IN_TIMEOUT).await.map_err(|error| sign_in_error(error, &shared))
        })
        .await?;
        if let Err(error) = self.files.save_account(&account) {
            log::error!("the account could not be kept: {error}");
        }
        // Signed in again to an account already in the app (Add Account with one that is there, signed in or not):
        // its own account takes the new credential, so it keeps one driver (SPEC.md, "More than one account"). Swift
        // drops the model that signed in (`AppModel.added`).
        let key = vox_core::store::AccountKey::of(&account);
        if let Some(existing) = self.app.account(&key).filter(|existing| !std::ptr::eq(existing.as_ref(), self)) {
            locked(&self.trusted_signing_in).clear();
            log::info!("signed in again to {}, an account already here", account.server);
            let details = AccountDetails::from(&account);
            existing.apply_status_override(&account.key());
            existing.driver.signed_in(account, credentials);
            return Ok(details);
        }
        *locked(&self.kept_key) = Some(account.key());
        self.apply_status_override(&account.key());
        locked(&self.trusted_signing_in).clear();
        log::info!("signed in to {}", account.server);
        let details = AccountDetails::from(&account);
        self.driver.signed_in(account, credentials);
        Ok(details)
    }

    /// Trusts the certificate with this fingerprint (`AB:CD:...`, as [`Certificate::fingerprint`] gives it), the one
    /// the person was shown: for signing in (start again), connecting (it connects), or the signed-in account (its
    /// requests, and Client Push at once). The account keeps it. False when no such certificate was refused.
    pub fn trust(&self, fingerprint: String) -> bool {
        let Some((certificate, refused)) = self.shared.refused().remove(&fingerprint) else { return false };
        let trusted = certificate.to_trusted();
        log::info!("trusted the certificate of {} ({:?})", trusted.host, refused);
        match refused {
            Refused::SigningIn => {
                let mut list = locked(&self.trusted_signing_in);
                list.retain(|known| known.host != trusted.host);
                list.push(trusted);
            }
            Refused::Connecting => {
                if let Some(account) = self.driver.trust_certificate(trusted) {
                    self.keep(&account);
                }
            }
            Refused::SignedIn | Refused::Push => {
                let Some(session) = self.driver.session() else { return false };
                session.client.trust().trust(trusted);
                if let Some(mut account) = self.kept() {
                    account.trusted_certificates = session.client.trust().certificates();
                    self.keep(&account);
                }
                if refused == Refused::Push {
                    self.driver.connect_push_again();
                } else {
                    self.driver.refresh();
                }
            }
        }
        true
    }

    /// The network came or went (`NWPathMonitor`): the banner says so at once, and coming back connects at once where
    /// connecting had failed.
    pub fn network_changed(&self, available: bool) {
        self.driver.network_changed(available);
    }

    /// Whether the app is in use (active): the heartbeat's online or away.
    pub fn set_in_use(&self, in_use: bool) {
        self.driver.set_in_use(in_use);
    }

    /// Try Again, on the banner.
    pub fn retry(&self) {
        self.driver.retry();
    }

    /// The account's own order for Manual, by token, kept with the account (`AccountFiles::manual_order`). Before it
    /// was ever kept there, `handed_over` (the order the Mac kept in its defaults) is kept and given back; the
    /// defaults are left as they are, for a version before the database to find.
    pub fn manual_order(&self, handed_over: Vec<String>) -> Vec<String> {
        let Some(key) = self.details().map(|details| details.key) else { return Vec::new() };
        let mut order = match self.files.manual_order(&key) {
            Some(order) => order,
            None => {
                if !handed_over.is_empty() {
                    if let Err(error) = self.files.set_manual_order(&key, &handed_over) {
                        log::warn!("the manual order was not kept: {error}");
                    }
                }
                handed_over
            }
        };
        // The other accounts' own orders after it, their conversations named as Swift names them (`crate::app`).
        for other in self.files.accounts().into_iter().filter(|other| other.key() != key) {
            let account = vox_core::store::AccountKey::of(&other);
            let theirs = self.files.manual_order(account.as_str()).unwrap_or_default();
            order.extend(theirs.iter().map(|token| self.app.named(&account.conversation(token))));
        }
        order
    }

    /// Keeps the order for Manual, each account's part with its account.
    pub fn set_manual_order(&self, order: Vec<String>) {
        let Some(key) = self.details().map(|details| details.key) else { return };
        let mut parts: Vec<(String, Vec<String>)> = vec![(key.clone(), Vec::new())];
        for named in order {
            let (account, token) = match vox_core::store::ConversationKey::from_id(&named) {
                Some(found) => (found.account.to_string(), found.token),
                None => (key.clone(), named),
            };
            match parts.iter_mut().find(|(known, _)| *known == account) {
                Some((_, tokens)) => tokens.push(token),
                None => parts.push((account, vec![token])),
            }
        }
        for (account, tokens) in parts {
            if let Err(error) = self.files.set_manual_order(&account, &tokens) {
                log::warn!("the manual order was not kept: {error}");
            }
        }
    }

    /// Signs out: everything stops, the app password is revoked on the server, the Keychain item and the account's
    /// files go. True when the server was asked to revoke it; false when not connected, when only this Mac forgets.
    pub fn sign_out(&self) -> bool {
        let key = self.details().map(|details| details.key);
        let told_server = self.driver.sign_out().is_some();
        // What Go To learned is the device's: the account's places go, the rest stays.
        if let Some(key) = &key {
            self.palette.forget_account(key);
        }
        if !told_server {
            // Not connected: the driver had no session to revoke the password with, nor forgot the credential.
            if let Some(key) = key {
                let keeper = self.keeper.clone();
                runtime().spawn_blocking(move || {
                    if let Err(error) = keeper.delete(key) {
                        log::error!("the credential could not be forgotten: {error}");
                    }
                });
            }
        }
        if let Err(error) = self.files.forget_account(&[vox_core::palette::STORE_FILE, vox_core::ringtones::IMPORTED_FOLDER]) {
            log::error!("the account's files could not all be removed: {error}");
        }
        self.shared.refused().clear();
        locked(&self.reading_places).clear();
        log::info!("signed out (the server told: {told_server})");
        told_server
    }
}

impl Account {
    /// The account's key in the app store: its session's, else the one kept.
    pub(crate) fn account_key(&self) -> Option<vox_core::store::AccountKey> {
        self.driver.account_key().or_else(|| locked(&self.kept_key).clone().map(vox_core::store::AccountKey::from_kept))
    }

    /// The account as kept in `accounts.json`: its own line.
    pub(crate) fn kept(&self) -> Option<core_account::Account> {
        // Not started yet: the first kept, as with one account.
        let Some(key) = locked(&self.kept_key).clone() else { return self.files.account() };
        self.files.accounts().into_iter().find(|account| account.key() == key)
    }

    /// Its lasting status, held by the app store's fan-out (docs/store.md, D16).
    fn apply_status_override(&self, key: &str) {
        let status = self.settings.get().account(key).status_override();
        self.app.store.set_status_override(&vox_core::store::AccountKey::from_kept(key), status);
    }

    /// Where a call naming conversation `named` goes (`crate::app`): here with its token, or to its account.
    pub(crate) fn route(&self, named: String) -> crate::app::Routed {
        let Some(key) = vox_core::store::ConversationKey::from_id(&named) else { return crate::app::Routed::Here(named) };
        if self.account_key().as_ref() == Some(&key.account) {
            return crate::app::Routed::Here(key.token);
        }
        match self.app.account(&key.account) {
            Some(account) => crate::app::Routed::There(account, key.token),
            // An account not made yet (a notification's action as the app starts): the whole id, which no
            // conversation of this account is, so nothing goes to this account's server in its name
            // (`AccountDriver::key`).
            None => crate::app::Routed::Here(named),
        }
    }

    /// How Swift names this account's conversation `token` (`crate::app`).
    pub(crate) fn named_token(&self, token: &str) -> String {
        match self.account_key() {
            Some(key) => self.app.named(&key.conversation(token)),
            None => token.to_string(),
        }
    }

    /// The core's file references over Swift's keeper, with the bridge's own smaller copies.
    pub(crate) fn foreign_references(&self, keeper: Arc<dyn crate::composer::FileKeeper>) -> crate::composer::ForeignReferences {
        crate::composer::ForeignReferences { keeper, outgoing: crate::settings::outgoing_folder(&self.files.paths().data) }
    }

    fn keep(&self, account: &core_account::Account) {
        if let Err(error) = self.files.save_account(account) {
            log::error!("the trusted certificates could not be kept: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Status;

    #[test]
    fn statuses_come_from_the_core() {
        assert_eq!(super::status_words(Status::DoNotDisturb), "Do Not Disturb");
        assert_eq!(super::status_words(Status::Other), "Another status");
        assert_eq!(super::status_dot(Status::Busy), Some(super::StatusColour::Busy));
        assert_eq!(super::status_dot(Status::Invisible), None);
        assert_eq!(super::own_status_dot(true, Some(Status::Invisible)), Some(super::StatusColour::Invisible));
        let dnd = super::status_look(super::StatusColour::DoNotDisturb, false, 9.0);
        assert_eq!((dnd.fill.as_str(), dnd.glyph.as_str(), dnd.mark), ("e01b24", "ffffff", Some(super::StatusMark::Bar)));
        assert_eq!(super::status_look(super::StatusColour::Busy, true, 18.0).mark, Some(super::StatusMark::Handset));
        assert_eq!(super::status_look(super::StatusColour::Online, false, 12.0).mark, None);
        assert_eq!(super::status_colour_words(super::StatusColour::Away), "Away");
        assert_eq!(super::own_status_line(false, true, Some(Status::Online), None), "Connecting…");
        assert_eq!(super::own_status_line(true, true, None, None), "No status yet");
        assert_eq!(super::own_status_line(true, false, None, None), "No statuses on this server");
        assert_eq!(super::own_status_line(true, true, Some(Status::Away), Some("Lunch".into())), "Away · Lunch");
    }
    use super::*;
    use vox_core::files::Paths;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<AccountEvent>>);

    impl AccountListener for Recorder {
        fn event(&self, event: AccountEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    #[derive(Default)]
    struct MemoryKeeper(Mutex<HashMap<String, Credential>>);

    impl CredentialKeeper for MemoryKeeper {
        fn save(&self, account_key: String, credential: Credential) -> Result<(), KeeperError> {
            self.0.lock().unwrap().insert(account_key, credential);
            Ok(())
        }
        fn load(&self, account_key: String) -> Result<Option<Credential>, KeeperError> {
            Ok(self.0.lock().unwrap().get(&account_key).cloned())
        }
        fn delete(&self, account_key: String) -> Result<(), KeeperError> {
            self.0.lock().unwrap().remove(&account_key);
            Ok(())
        }
    }

    fn paths(root: &std::path::Path) -> AccountPaths {
        let paths = Paths::under(root);
        let text = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
        AccountPaths { config: text(paths.config), data: text(paths.data), cache: text(paths.cache) }
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("vox-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    async fn wait_for(recorder: &Recorder, count: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while recorder.0.lock().unwrap().len() < count && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn without_a_kept_account_there_is_nothing_to_start() {
        let root = folder("nothing");
        let account = Account::new(paths(&root), Arc::new(Recorder::default()), Arc::new(MemoryKeeper::default()));
        assert_eq!(account.start(), None);
        assert_eq!(account.details(), None);
        assert!(!account.connected() && !account.sign_out());
    }

    #[tokio::test]
    async fn two_kept_accounts_in_one_app_name_route_label_and_remove_apart() {
        let root = folder("two-accounts");
        let work = core_account::Account { server: "http://127.0.0.1:9/".into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), ..Default::default() };
        let home = core_account::Account { server: "http://127.0.0.2:9/".into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), ..Default::default() };
        let files = AccountFiles::new(Paths::under(&root));
        files.save_account(&work).unwrap();
        files.save_account(&home).unwrap();
        let app = crate::app::VoxApp::new(paths(&root));
        let keeper = Arc::new(MemoryKeeper::default());
        let (first_heard, second_heard) = (Arc::new(Recorder::default()), Arc::new(Recorder::default()));
        let first = Account::in_app(app.clone(), first_heard.clone(), keeper.clone());
        let second = Account::in_app(app.clone(), second_heard.clone(), keeper.clone());
        assert_eq!(first.start().map(|details| details.key), Some(work.key()));
        assert_eq!(second.start_kept(home.key()).map(|details| details.key), Some(home.key()));
        wait_for(&first_heard, 1).await;
        wait_for(&second_heard, 1).await;
        assert_eq!(*second_heard.0.lock().unwrap(), [AccountEvent::SignInNeeded], "each account hears its own");
        // The primary's conversations by their token, the other's with its key after it; a call naming the other's
        // goes to it.
        let key = vox_core::store::AccountKey::of(&home);
        assert_eq!(second.named_token("abc"), format!("abc {}", home.key()));
        assert_eq!(first.named_token("abc"), "abc");
        assert!(matches!(first.route(format!("abc {}", home.key())), crate::app::Routed::There(account, token) if account.account_key() == Some(key.clone()) && token == "abc"));
        assert!(matches!(first.route("abc".into()), crate::app::Routed::Here(token) if token == "abc"));
        // Two servers, both theming as Nextcloud: labelled by their hosts, both shown; a colour chosen shows.
        let labels = app.labels();
        assert_eq!(labels.len(), 2);
        assert!(labels.iter().all(|label| !label.text.is_empty()), "{labels:?}");
        app.set_account_label(home.key(), Some("Home".into()));
        app.set_account_colour(home.key(), Some(app.offered_colour(home.key())));
        let home_label = app.labels().into_iter().find(|label| label.key == home.key()).unwrap();
        assert_eq!((home_label.text.as_str(), home_label.colour.as_deref()), ("Home", Some("blue")));
        app.set_account_filter(Some(home.key()));
        assert_eq!(app.account_filter(), Some(home.key()));
        assert_eq!(app.starting_account(), Some(home.key()), "New Conversation takes the filter's account");
        // A Focus filter keeping the first: the list, the count and New Conversation are the first's until it ends,
        // and the filter chosen by hand comes back; an account not kept is left out of it.
        app.set_focus_accounts(Some(vec![work.key(), "nobody@http://127.0.0.3:9/".into()]));
        assert_eq!(app.focus_accounts(), Some(vec![work.key()]));
        assert_eq!(app.shown_accounts(), vox_core::list_filter::Accounts::One(vox_core::store::AccountKey::of(&work)));
        assert_eq!(app.starting_account(), Some(work.key()));
        app.set_focus_accounts(Some(vec!["nobody@http://127.0.0.3:9/".into()]));
        assert_eq!(app.focus_accounts(), None, "a Focus keeping no account signed in is none");
        assert_eq!(app.shown_accounts(), vox_core::list_filter::Accounts::One(key.clone()));
        // Go To names another account's conversations and people as Swift does, and asks every account.
        let palette = first.clone().palette();
        assert_eq!(palette.every_account().iter().map(|(key, label, _)| (key.clone(), label.clone())).collect::<Vec<_>>()[1], (home.key(), "Home".to_string()));
        assert_eq!(palette.named(&home.key(), "abc"), format!("abc {}", home.key()));
        assert_eq!(palette.named(&work.key(), "abc"), "abc");
        assert_eq!(palette.owner(&format!("abc {}", home.key())), (home.key(), "abc".to_string()));
        assert_eq!(palette.owner("abc"), (work.key(), "abc".to_string()));
        // Removing the second leaves the first, its label gone with one account left.
        second.remove();
        assert_eq!(app.kept_accounts().iter().map(|details| details.key.clone()).collect::<Vec<_>>(), [work.key()]);
        assert!(app.labels().iter().all(|label| label.text.is_empty()));
        assert_eq!(app.account_filter(), None, "the filter on a removed account is let go");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_kept_account_without_its_credential_asks_to_sign_in() {
        let root = folder("no-credential");
        let kept = core_account::Account {
            server: "http://127.0.0.1:9/".into(),
            login_name: "alice".into(),
            user_id: "alice".into(),
            display_name: "Alice".into(),
            ..Default::default()
        };
        AccountFiles::new(Paths::under(&root)).save_account(&kept).unwrap();
        let recorder = Arc::new(Recorder::default());
        let account = Account::new(paths(&root), recorder.clone(), Arc::new(MemoryKeeper::default()));
        let details = account.start().unwrap();
        assert_eq!((details.display_name.as_str(), details.key.as_str()), ("Alice", "alice@127.0.0.1:9"));
        wait_for(&recorder, 1).await;
        assert_eq!(*recorder.0.lock().unwrap(), [AccountEvent::SignInNeeded]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signing_out_keeps_what_go_to_learned_but_the_accounts_places() {
        use vox_core::palette::quickpick::FileStore;
        let root = folder("palette-sign-out");
        let kept = core_account::Account { server: "http://127.0.0.1:9/".into(), login_name: "alice".into(), user_id: "alice".into(), ..Default::default() };
        let files = AccountFiles::new(Paths::under(&root));
        files.save_account(&kept).unwrap();
        let store_path = vox_core::palette::store_path(&files.paths().data);
        let now = std::time::SystemTime::now();
        let mine = vox_core::palette::conversation_id(&kept.key(), "abc");
        let other = vox_core::palette::conversation_id("bob@cloud", "xyz");
        let mut store = FileStore::open(&store_path);
        store.change(|store| {
            for id in [mine.as_str(), other.as_str(), "cmd:archive"] {
                store.used(id, now);
            }
        });
        store.save().unwrap();
        std::fs::write(files.paths().data.join("drafts.json"), "{}").unwrap();

        let account = Account::new(paths(&root), Arc::new(Recorder::default()), Arc::new(MemoryKeeper::default()));
        assert!(!account.sign_out(), "not connected: only this Mac forgets");
        let learned = FileStore::open(&store_path);
        assert_eq!(learned.store().last_used(&mine), None, "the account's places go");
        assert!(learned.store().last_used(&other).is_some() && learned.store().last_used("cmd:archive").is_some(), "the rest stays");
        assert!(!files.paths().data.join("drafts.json").exists() && files.account().is_none(), "the account's own files go");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn go_to_signed_out_finds_nothing_and_asks_nobody() {
        use crate::palette::{MessageFilter, PaletteContext, PaletteRowKind, PaletteWindow};
        let root = folder("palette-signed-out");
        let account = Account::new(paths(&root), Arc::new(Recorder::default()), Arc::new(MemoryKeeper::default()));
        let palette = account.clone().palette();
        palette.open(PaletteContext { open: None, window: PaletteWindow::Main, commands: vec!["archive".into()], call: None });
        let results = palette.query("design".into());
        assert!(results.rows.is_empty() && !results.ask_server);
        assert!(palette.server_people("design".into(), results.generation, Cancel::new()).await.unwrap().is_empty());
        let page = palette.messages("b".into(), MessageFilter::Everywhere, None, true);
        assert_eq!(page.note.map(|note| (note.kind, note.title)), Some((PaletteRowKind::Note, "Type two letters to search".to_string())));
        assert!(!page.ask_server);
        let page = palette.messages("budget".into(), MessageFilter::Everywhere, None, false);
        assert_eq!(page.note.map(|note| note.title).as_deref(), Some("Not connected: only messages already loaded are searched"));
        let more = palette.more_messages("budget".into(), MessageFilter::Everywhere, page.generation, Cancel::new()).await.unwrap();
        assert!(more.rows.is_empty() && more.note.is_none());
    }

    #[tokio::test]
    async fn the_network_and_the_banner_reach_the_listener() {
        let root = folder("network");
        let recorder = Arc::new(Recorder::default());
        let account = Account::new(paths(&root), recorder.clone(), Arc::new(MemoryKeeper::default()));
        account.network_changed(false);
        assert_eq!(account.banner(), Some(Banner::Offline));
        account.network_changed(true);
        assert_eq!(account.banner(), None);
        assert_eq!(
            *recorder.0.lock().unwrap(),
            [AccountEvent::BannerChanged { banner: Some(Banner::Offline) }, AccountEvent::BannerChanged { banner: None }]
        );
    }

    #[tokio::test]
    async fn signing_in_where_nothing_answers_is_unreachable_and_cancel_stops_it() {
        let root = folder("unreachable");
        let account = Account::new(paths(&root), Arc::new(Recorder::default()), Arc::new(MemoryKeeper::default()));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        assert!(matches!(account.begin_sign_in(address, Cancel::new()).await, Err(BridgeError::Unreachable { .. })));
        assert!(matches!(account.finish_sign_in(Cancel::new()).await, Err(BridgeError::Failed { .. })), "nothing started");

        // A server that never answers: cancelled, the call ends at once.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", silent.local_addr().unwrap());
        let cancel = Cancel::new();
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.cancel();
        });
        let started = std::time::Instant::now();
        assert_eq!(account.begin_sign_in(address, cancel).await, Err(BridgeError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn the_keychain_is_the_cores_credential_store() {
        let keeper = Arc::new(MemoryKeeper::default());
        let store = Keeper(keeper.clone());
        let credentials = Credentials { login_name: "alice".into(), app_password: "secret".into() };
        store.save("alice@cloud.example.com", &credentials).await.unwrap();
        assert!(store.load("alice@cloud.example.com").await.unwrap() == Some(credentials));
        store.delete("alice@cloud.example.com").await.unwrap();
        assert!(store.load("alice@cloud.example.com").await.unwrap().is_none());
        assert!(!format!("{:?}", Credential { login_name: "alice".into(), app_password: "secret".into() }).contains("secret"));
    }

    #[test]
    fn a_fingerprint_not_refused_is_not_trusted() {
        let root = folder("trust");
        let account = Account::new(paths(&root), Arc::new(Recorder::default()), Arc::new(MemoryKeeper::default()));
        assert!(!account.trust("AB:CD".into()));
    }
}
