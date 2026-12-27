//! The Mac's Settings window (ROADMAP.md, M3, step 9; docs/mac-design.md, "Settings"): the app's settings, kept by the
//! core in the same file and fields as Linux's Preferences (`vox_core::settings`), the account's own settings in Talk
//! (Privacy, Unarchive on New Messages), the certificates trusted by hand, forgetting what Go To learned, and the
//! rows' titles from the core's catalog (`vox_core::settings_rows`), so the Mac and Go To name a setting alike.
//!
//! **The app's settings** are one record ([`AppSettings`]): Swift reads it, changes a field and saves it whole; the
//! fields the Mac has no row for (Linux's window size, its spell checking) are kept as they are. The bridge reads the
//! settings it acts on itself: Send Pictures Smaller as a file is queued ([`smaller_picture`]), Look Up Link Previews
//! Here as a conversation opens. What a setting changes in the app beyond that is Swift's, or its step's: Open at Login
//! registers the login item now; Stay in the Dock, the menu bar item, the ring and the devices are kept for steps 10 to
//! 12 (ROADMAP.md, M3).
//!
//! **Pictures sent smaller** follow Linux's rules (`vox_core::pictures::smaller`); a HEIC is decoded by the Mac's
//! ImageIO through [`PictureReader`], at no more than the edge a picture is sent with.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use talk_api::settings::{TalkSetting, Unarchive};
use vox_core::conversation::PreparedFile;
use vox_core::pictures::{self, Decoded, PictureDecoder};
use vox_core::session::FileReferences;
use vox_core::settings::{NoiseSuppression as CoreNoise, Settings};
use vox_core::settings_rows::{rows_on, Page, Platform};
use vox_core::sounds::SoundChoice;

use crate::account::Account;
use crate::details::ready_session;
use crate::{cancellable, BridgeError};

/// The app's settings, kept in the config folder and read by the bridge where it acts on them.
pub(crate) struct SettingsKeeper {
    config: PathBuf,
    settings: Mutex<Settings>,
}

impl SettingsKeeper {
    pub(crate) fn open(config: &Path) -> Arc<Self> {
        let settings = vox_core::settings::read(config, Platform::Mac);
        Arc::new(Self { config: config.to_path_buf(), settings: Mutex::new(settings) })
    }

    /// The settings now.
    pub(crate) fn get(&self) -> Settings {
        self.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Changes the settings and keeps them; false when the file could not be written (they hold for this run).
    pub(crate) fn change(&self, change: impl FnOnce(&mut Settings)) -> bool {
        let mut settings = self.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        change(&mut settings);
        match vox_core::settings::write(&self.config, &settings) {
            Ok(()) => true,
            Err(error) => {
                log::error!("the settings could not be kept: {error}");
                false
            }
        }
    }
}

/// When an incoming call rings (Settings, Notifications, Ring): the core's sound choice, whose "unless Do Not
/// Disturb" counts the Mac's Focus too (docs/mac-design.md, "What the Mac needs from the core").
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Ring {
    Always,
    UnlessFocus,
    Never,
}

impl From<SoundChoice> for Ring {
    fn from(choice: SoundChoice) -> Self {
        match choice {
            SoundChoice::Always => Ring::Always,
            SoundChoice::UnlessDoNotDisturb => Ring::UnlessFocus,
            SoundChoice::Never => Ring::Never,
        }
    }
}

impl From<Ring> for SoundChoice {
    fn from(ring: Ring) -> Self {
        match ring {
            Ring::Always => SoundChoice::Always,
            Ring::UnlessFocus => SoundChoice::UnlessDoNotDisturb,
            Ring::Never => SoundChoice::Never,
        }
    }
}

/// Noise Suppression's choices (Settings, Audio and Video): the system's voice processing, RNNoise, WebRTC's, none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoiseSuppression {
    System,
    RnNoise,
    WebRtc,
    Off,
}

impl From<CoreNoise> for NoiseSuppression {
    fn from(choice: CoreNoise) -> Self {
        match choice {
            CoreNoise::System => NoiseSuppression::System,
            CoreNoise::RnNoise => NoiseSuppression::RnNoise,
            CoreNoise::WebRtc => NoiseSuppression::WebRtc,
            CoreNoise::Off => NoiseSuppression::Off,
        }
    }
}

impl From<NoiseSuppression> for CoreNoise {
    fn from(choice: NoiseSuppression) -> Self {
        match choice {
            NoiseSuppression::System => CoreNoise::System,
            NoiseSuppression::RnNoise => CoreNoise::RnNoise,
            NoiseSuppression::WebRtc => CoreNoise::WebRtc,
            NoiseSuppression::Off => CoreNoise::Off,
        }
    }
}

/// Where a call's strip of people goes (`vox_core::call_layout::StripPlacement`): automatic, at the side, below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PeopleStrip {
    Automatic,
    Side,
    Below,
}

/// The app's settings the Mac's Settings shows, as the core keeps them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AppSettings {
    /// Open at Login, as the person chose it (the login item's own state is the system's).
    pub open_at_login: bool,
    pub stay_in_dock: bool,
    pub send_smaller_pictures: bool,
    pub look_up_link_previews: bool,
    /// Count Every Unread Conversation: the Archived badge counts every unread archived conversation.
    pub count_every_unread: bool,
    pub ring: Ring,
    /// The ringtone, as `vox_core::ringtones::Ringtone::key` writes it: empty for the default (FaceTime's, Opening,
    /// where the system has it), `system:<file>`, `own:<id>` or `imported`.
    pub ringtone: String,
    pub ring_in_panel: bool,
    /// The devices by name; empty for System Default.
    pub microphone: String,
    pub speakers: String,
    pub camera: String,
    pub noise_suppression: NoiseSuppression,
    pub people_strip: PeopleStrip,
    pub show_in_menu_bar: bool,
    pub show_in_color: bool,
    /// Show When the Call Is Hidden (`vox_core::mini_call::wanted`).
    pub mini_window_when_hidden: bool,
    /// Where the mini window was left: its corner, width (0 for the first) and display's name (empty for the screen
    /// with the pointer), kept across launches (`vox_core::mini_call::Place`).
    pub mini_window_corner: MiniCorner,
    pub mini_window_width: i32,
    pub mini_window_display: String,
    /// AI Agents: Let AI Agents Use Vox Nubis, Allow Using the Window and Allow Acting for You (`vox_core::mcp`).
    pub ai_agents: bool,
    pub ai_agents_interface: bool,
    pub ai_agents_act: bool,
    /// Settings, Accounts, In a Call on Every Account (`vox_core::store::in_call`).
    pub in_call_for_all: bool,
}

/// A corner of the screen for the mini window (`vox_core::mini_call::Corner`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MiniCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl From<vox_core::mini_call::Corner> for MiniCorner {
    fn from(corner: vox_core::mini_call::Corner) -> Self {
        use vox_core::mini_call::Corner;
        match corner {
            Corner::TopLeft => MiniCorner::TopLeft,
            Corner::TopRight => MiniCorner::TopRight,
            Corner::BottomLeft => MiniCorner::BottomLeft,
            Corner::BottomRight => MiniCorner::BottomRight,
        }
    }
}

impl From<MiniCorner> for vox_core::mini_call::Corner {
    fn from(corner: MiniCorner) -> Self {
        use vox_core::mini_call::Corner;
        match corner {
            MiniCorner::TopLeft => Corner::TopLeft,
            MiniCorner::TopRight => Corner::TopRight,
            MiniCorner::BottomLeft => Corner::BottomLeft,
            MiniCorner::BottomRight => Corner::BottomRight,
        }
    }
}

impl From<&Settings> for AppSettings {
    fn from(settings: &Settings) -> Self {
        use vox_core::call_layout::StripPlacement;
        Self {
            open_at_login: settings.start_at_login,
            stay_in_dock: settings.stay_in_dock,
            send_smaller_pictures: settings.send_smaller_pictures,
            look_up_link_previews: settings.local_link_previews,
            count_every_unread: settings.archived_badge_all,
            ring: SoundChoice::parse(&settings.call_sound).into(),
            ringtone: settings.ringtone.clone(),
            ring_in_panel: settings.ring_in_panel,
            microphone: settings.microphone.clone(),
            speakers: settings.speakers.clone(),
            camera: settings.camera.clone(),
            noise_suppression: CoreNoise::parse(&settings.noise_suppression).into(),
            people_strip: match StripPlacement::parse(&settings.call_strip) {
                StripPlacement::Auto => PeopleStrip::Automatic,
                StripPlacement::Side => PeopleStrip::Side,
                StripPlacement::Below => PeopleStrip::Below,
            },
            show_in_menu_bar: settings.tray_show,
            show_in_color: settings.tray_colour,
            mini_window_when_hidden: settings.mini_window_when_hidden,
            mini_window_corner: vox_core::mini_call::Corner::parse(&settings.mini_window_corner).unwrap_or_default().into(),
            mini_window_width: settings.mini_window_width,
            mini_window_display: settings.mini_window_display.clone(),
            ai_agents: settings.ai_agents,
            ai_agents_interface: settings.ai_agents_interface,
            ai_agents_act: settings.ai_agents_act,
            in_call_for_all: settings.in_call_for_all,
        }
    }
}

impl AppSettings {
    /// Writes these into the core's settings, leaving the fields the Mac has no row for as they are.
    fn apply(&self, settings: &mut Settings) {
        use vox_core::call_layout::StripPlacement;
        settings.start_at_login = self.open_at_login;
        settings.stay_in_dock = self.stay_in_dock;
        settings.send_smaller_pictures = self.send_smaller_pictures;
        settings.local_link_previews = self.look_up_link_previews;
        settings.archived_badge_all = self.count_every_unread;
        settings.call_sound = SoundChoice::from(self.ring).key().to_string();
        settings.ringtone = self.ringtone.clone();
        settings.ring_in_panel = self.ring_in_panel;
        settings.microphone = self.microphone.clone();
        settings.speakers = self.speakers.clone();
        settings.camera = self.camera.clone();
        settings.noise_suppression = CoreNoise::from(self.noise_suppression).key().to_string();
        settings.call_strip = match self.people_strip {
            PeopleStrip::Automatic => StripPlacement::Auto,
            PeopleStrip::Side => StripPlacement::Side,
            PeopleStrip::Below => StripPlacement::Below,
        }
        .key()
        .to_string();
        if settings.tray_show != self.show_in_menu_bar {
            settings.tray_show_chosen = true;
        }
        settings.tray_show = self.show_in_menu_bar;
        settings.tray_colour = self.show_in_color;
        settings.mini_window_when_hidden = self.mini_window_when_hidden;
        settings.mini_window_corner = vox_core::mini_call::Corner::from(self.mini_window_corner).key().to_string();
        settings.mini_window_width = self.mini_window_width;
        settings.mini_window_display = self.mini_window_display.clone();
        settings.ai_agents = self.ai_agents;
        settings.ai_agents_interface = self.ai_agents_interface;
        settings.ai_agents_act = self.ai_agents_act;
        settings.in_call_for_all = self.in_call_for_all;
    }
}

/// A Settings tab: the catalog's page, as the Mac names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SettingsTab {
    General,
    Accounts,
    Notifications,
    AudioAndVideo,
    Appearance,
    Privacy,
    AiAgents,
}

impl From<Page> for SettingsTab {
    fn from(page: Page) -> Self {
        match page {
            Page::General => SettingsTab::General,
            Page::Account => SettingsTab::Accounts,
            Page::Notifications => SettingsTab::Notifications,
            Page::Calls => SettingsTab::AudioAndVideo,
            Page::Appearance => SettingsTab::Appearance,
            Page::Privacy => SettingsTab::Privacy,
            Page::Agents => SettingsTab::AiAgents,
        }
    }
}

/// A tab's name and its stable key (the catalog page's: `general`, `account`, `calls`...), in the Mac's order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingsTabTitle {
    pub tab: SettingsTab,
    pub key: String,
    pub title: String,
}

/// A row of the Mac's Settings, as the catalog has it: its id (`send-pictures-smaller`), tab, title and the group it
/// is in where the Mac names one.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingsRowTitle {
    pub key: String,
    pub tab: SettingsTab,
    pub title: String,
    pub group: Option<String>,
}

/// The Settings window's tabs, in the Mac's order, by their names on the Mac.
#[uniffi::export]
pub fn settings_tabs() -> Vec<SettingsTabTitle> {
    Page::MAC.iter().map(|page| SettingsTabTitle { tab: (*page).into(), key: page.key().to_string(), title: page.title_on(Platform::Mac).to_string() }).collect()
}

/// Every row the Mac's Settings shows, from the catalog, with the Mac's titles.
#[uniffi::export]
pub fn settings_rows() -> Vec<SettingsRowTitle> {
    rows_on(Platform::Mac)
        .map(|row| SettingsRowTitle { key: row.id.key().to_string(), tab: row.page.into(), title: row.mac().to_string(), group: row.mac_group().map(str::to_string) })
        .collect()
}

/// A ringtone the Ringtone menu lists (Settings, Notifications): its key in the settings, its name, and the file it
/// plays from where the app knows it (the system's file's name, or an own tone's identifier, its bundle resource).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RingtoneChoice {
    pub key: String,
    pub name: String,
    pub file: String,
}

/// Vox Nubis's own tones (`vox_core::ringtones::OwnTone`), in their order, named in the person's language; each plays
/// from the bundle's `<file>.m4a`. The first is the fallback.
#[uniffi::export]
pub fn own_ringtones() -> Vec<RingtoneChoice> {
    use vox_core::ringtones::{OwnTone, Ringtone};
    OwnTone::ALL.iter().map(|tone| RingtoneChoice { key: Ringtone::Own(*tone).key(), name: tone.name().to_string(), file: tone.id().to_string() }).collect()
}

/// The system's ringtones from their files' names without the extension (macOS's tone library), named and ordered by
/// the core (`vox_core::ringtones::system_tones`).
#[uniffi::export]
pub fn system_ringtones(files: Vec<String>) -> Vec<RingtoneChoice> {
    use vox_core::ringtones::{system_tones, Ringtone};
    system_tones(files).into_iter().map(|tone| RingtoneChoice { key: Ringtone::System(tone.file.clone()).key(), name: tone.name, file: tone.file }).collect()
}

/// What a ring plays: a ringtone's key, and whether it stands in for a chosen one that cannot be played.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ResolvedRingtone {
    pub key: String,
    pub fell_back: bool,
}

/// The ringtone a ring plays for the chosen one (`key`), given the keys that can be played now (`playable`: the
/// system's tones found, the imported one if it is there, the own tones): the default is FaceTime's where the system
/// has it, and one that cannot be played falls back to the first own tone (`vox_core::ringtones::resolve`).
#[uniffi::export]
pub fn resolve_ringtone(key: String, playable: Vec<String>) -> ResolvedRingtone {
    use vox_core::ringtones::{resolve, Ringtone};
    let resolved = resolve(&Ringtone::parse(&key), Platform::Mac, |tone| playable.contains(&tone.key()));
    ResolvedRingtone { key: resolved.tone.key(), fell_back: resolved.fell_back }
}

/// Why a sound file cannot be imported as the ringtone, in the person's language; none where it can. `seconds`: how
/// long it plays, none where AVFoundation found no sound to play in it.
#[uniffi::export]
pub fn ringtone_refusal(name: String, seconds: Option<f64>) -> Option<String> {
    let duration = seconds.filter(|seconds| seconds.is_finite() && *seconds >= 0.0).map(std::time::Duration::from_secs_f64);
    vox_core::ringtones::check_import(duration).err().map(|refusal| refusal.message(&name))
}

/// The imported ringtone: where its copy is, and the name it shows by.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImportedRingtone {
    pub path: String,
    pub name: String,
}

impl ImportedRingtone {
    fn of(path: &Path) -> Self {
        Self { path: path.to_string_lossy().into_owned(), name: vox_core::ringtones::imported_name(path) }
    }
}

/// Unarchive on New Messages' choices (`talk_api::settings::Unarchive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UnarchiveChoice {
    Off,
    MentionsOnly,
    AllMessages,
}

impl From<Unarchive> for UnarchiveChoice {
    fn from(choice: Unarchive) -> Self {
        match choice {
            Unarchive::Never => UnarchiveChoice::Off,
            Unarchive::Mention => UnarchiveChoice::MentionsOnly,
            Unarchive::Always => UnarchiveChoice::AllMessages,
        }
    }
}

impl From<UnarchiveChoice> for Unarchive {
    fn from(choice: UnarchiveChoice) -> Self {
        match choice {
            UnarchiveChoice::Off => Unarchive::Never,
            UnarchiveChoice::MentionsOnly => Unarchive::Mention,
            UnarchiveChoice::AllMessages => Unarchive::Always,
        }
    }
}

/// The account's own settings in Talk, the same on every device; each `None` where the server has no such setting.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TalkSettings {
    pub unarchive: Option<UnarchiveChoice>,
    /// Share Read Status: others see when this account has read, and it sees theirs.
    pub share_read_status: Option<bool>,
    pub share_typing: Option<bool>,
    /// Under each row with more than one account: the accounts whose own value differs ("Differs on Work").
    pub unarchive_differs: Option<String>,
    pub share_read_status_differs: Option<String>,
    pub share_typing_differs: Option<String>,
}

impl TalkSettings {
    /// Talk's settings for all (`vox_core::unified`): the app's values, each where any account's server has it, and
    /// the accounts whose own value differs.
    fn for_all(values: &vox_core::unified::TalkValues, labelled: &[(String, vox_core::unified::TalkValues)]) -> Self {
        use vox_core::unified::{differs, differs_line};
        let differ = differs(values, labelled);
        let any = |offered: fn(&vox_core::unified::TalkValues) -> bool| labelled.iter().any(|(_, each)| offered(each));
        Self {
            unarchive: values.unarchive.filter(|_| any(|each| each.unarchive.is_some())).map(UnarchiveChoice::from),
            share_read_status: values.share_read_status.filter(|_| any(|each| each.share_read_status.is_some())),
            share_typing: values.share_typing.filter(|_| any(|each| each.share_typing.is_some())),
            unarchive_differs: differs_line(&differ.unarchive),
            share_read_status_differs: differs_line(&differ.share_read_status),
            share_typing_differs: differs_line(&differ.share_typing),
        }
    }
}

/// A server certificate trusted by hand (Settings, Accounts, Trusted Certificates).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrustedCertificateRow {
    pub host: String,
    pub subject: String,
    /// When it expires, in seconds since 1970; 0 where it was trusted before that was kept.
    pub expires: i64,
    /// Its SHA-256 fingerprint, grouped (`AB:CD:...`).
    pub fingerprint: String,
}

impl From<&talk_api::TrustedCertificate> for TrustedCertificateRow {
    fn from(certificate: &talk_api::TrustedCertificate) -> Self {
        Self {
            host: certificate.host.clone(),
            subject: certificate.subject.clone(),
            expires: certificate.not_after,
            fingerprint: talk_api::tls::grouped_fingerprint(&certificate.sha256),
        }
    }
}

#[uniffi::export]
impl Account {
    /// The app's settings, as kept.
    pub fn settings(&self) -> AppSettings {
        AppSettings::from(&self.settings.get())
    }

    /// Keeps the app's settings; false when they could not be written (they hold until the app quits).
    pub fn save_settings(&self, settings: AppSettings) -> bool {
        self.driver.app().set_in_call_for_all(settings.in_call_for_all);
        self.settings.change(|kept| settings.apply(kept))
    }

    /// Talk's settings for all accounts (`vox_core::unified`): the app's values and where an account differs; none
    /// while no account is connected.
    pub fn talk_settings(&self) -> Option<TalkSettings> {
        self.driver.session()?;
        Some(self.talk_for_all())
    }

    /// [`Account::talk_settings`] as the servers have them now: every account's capabilities fetched again first, so
    /// a value changed elsewhere (Talk Web, a phone) shows, as Settings opens.
    pub async fn talk_settings_now(&self) -> Option<TalkSettings> {
        let driver = self.driver.clone();
        let _ = cancellable(None, async move {
            for (_, account) in driver.app().drivers() {
                account.capabilities_now().await;
            }
            Ok(())
        })
        .await;
        self.talk_settings()
    }

    /// Sets Unarchive on New Messages; the settings as the server then has them. Chosen here, the first archive leaves
    /// it as it is, as on Linux.
    pub async fn set_unarchive(&self, choice: UnarchiveChoice) -> Result<TalkSettings, BridgeError> {
        // Chosen for every account, as it goes to all.
        let keys: Vec<String> = self.driver.app().accounts().iter().map(ToString::to_string).collect();
        if !keys.is_empty() {
            self.settings.change(|settings| {
                for key in keys {
                    if !settings.unarchive_chosen.contains(&key) {
                        settings.unarchive_chosen.push(key);
                    }
                }
            });
        }
        self.set_talk_setting(TalkSetting::Unarchive(choice.into())).await
    }

    /// Share Read Status, on or off; the settings as the server then has them.
    pub async fn set_share_read_status(&self, share: bool) -> Result<TalkSettings, BridgeError> {
        self.set_talk_setting(TalkSetting::ReadPrivacyPrivate(!share)).await
    }

    /// Share When You Are Typing, on or off; the settings as the server then has them.
    pub async fn set_share_typing(&self, share: bool) -> Result<TalkSettings, BridgeError> {
        self.set_talk_setting(TalkSetting::TypingPrivacyPrivate(!share)).await
    }

    /// The certificates trusted by hand for the account, by host.
    pub fn trusted_certificates(&self) -> Vec<TrustedCertificateRow> {
        let certificates = match self.driver.session() {
            Some(session) => session.client.trust().certificates(),
            None => self.own_kept().map(|account| account.trusted_certificates).unwrap_or_default(),
        };
        certificates.iter().map(TrustedCertificateRow::from).collect()
    }

    /// Removes the certificate trusted for `host`: the next connection to it asks again. The certificates left.
    pub fn remove_trusted_certificate(&self, host: String) -> Vec<TrustedCertificateRow> {
        let Some(mut account) = self.own_kept() else { return Vec::new() };
        match self.driver.session() {
            Some(session) => {
                session.client.trust().forget(&host);
                account.trusted_certificates = session.client.trust().certificates();
            }
            None => account.trusted_certificates.retain(|certificate| certificate.host != host),
        }
        if let Err(error) = self.files.save_account(&account) {
            log::error!("the trusted certificates could not be kept: {error}");
        }
        log::info!("removed the certificate trusted for {host}");
        account.trusted_certificates.iter().map(TrustedCertificateRow::from).collect()
    }

    /// The account's own settings page on its server (Open Account Settings in Browser); none before signing in.
    pub fn account_settings_page(&self) -> Option<String> {
        self.details().map(|details| format!("{}index.php/settings/user", details.server))
    }

    /// The imported ringtone, kept in the app's data folder; none before one is imported.
    pub fn imported_ringtone(&self) -> Option<ImportedRingtone> {
        vox_core::ringtones::imported(&self.files.paths().data).as_deref().map(ImportedRingtone::of)
    }

    /// Keeps a copy of the sound file at `source` (checked by the app first) as the imported ringtone, in place of the
    /// one before; none, logged, where it could not be copied.
    pub fn keep_imported_ringtone(&self, source: String) -> Option<ImportedRingtone> {
        match vox_core::ringtones::keep_imported(&self.files.paths().data, Path::new(&source)) {
            Ok(kept) => {
                log::info!("the imported ringtone: kept");
                Some(ImportedRingtone::of(&kept))
            }
            Err(error) => {
                log::error!("the imported ringtone could not be copied: {error}");
                None
            }
        }
    }

    /// Removes the imported ringtone; a choice of it falls back to the default.
    pub fn remove_imported_ringtone(&self) {
        if let Err(error) = vox_core::ringtones::remove_imported(&self.files.paths().data) {
            log::error!("the imported ringtone could not be removed: {error}");
        }
        self.settings.change(|settings| {
            if vox_core::ringtones::Ringtone::parse(&settings.ringtone) == vox_core::ringtones::Ringtone::Imported {
                settings.ringtone.clear();
            }
        });
        log::info!("the imported ringtone: removed");
    }

    /// Forget What Go To Has Learned (Settings, Privacy): Go To shows the conversations as on its first run again.
    pub fn forget_go_to(&self) {
        self.palette.forget_all();
        log::info!("Go To forgot what it learned");
    }
}

impl Account {
    /// One of Talk's settings for all accounts, in each one's lane (`vox_core::store::app::AppStore::set_talk_setting`),
    /// and the app's value from now on, which an added account takes (`vox_core::unified`).
    async fn set_talk_setting(&self, setting: TalkSetting) -> Result<TalkSettings, BridgeError> {
        ready_session(&self.driver).await?;
        self.settings.change(|settings| settings.talk.remember(&setting));
        let driver = self.driver.clone();
        let labels = self.labels();
        cancellable(None, async move {
            let origin = vox_core::store::Origin::Person(vox_core::store::Gesture::Menu);
            let outcome = driver.app().set_talk_setting(origin, setting, None).await;
            // The accounts it failed for are named, with more than one (Swift shows the reason as given).
            if let (Some(reason), Some((_, error))) = (outcome.say(vox_core::failure::Action::ChangePreference, &labels), outcome.failed.first()) {
                return Err(BridgeError::Failed { kind: vox_core::failure::Kind::of(error).into(), reason });
            }
            // The capabilities carry the setting: every account's fetched again, so the rows follow them.
            for (_, account) in driver.app().drivers() {
                account.capabilities_now().await;
            }
            Ok(())
        })
        .await?;
        Ok(self.talk_for_all())
    }

    /// This account as kept in `accounts.json` (each account's own trusted certificates are kept with it).
    fn own_kept(&self) -> Option<vox_core::account::Account> {
        let key = self.driver.account_key().map(|key| key.to_string()).or_else(|| self.kept_key.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())?;
        self.files.accounts().into_iter().find(|account| account.key() == key)
    }

    /// Every account's label, as the core words them (`vox_core::accounts::labels`).
    pub(crate) fn labels(&self) -> vox_core::accounts::Labels {
        vox_core::accounts::labels(&self.files.accounts(), &self.settings.get().accounts)
    }

    /// Talk's settings for all, with each account by its label (else its name).
    fn talk_for_all(&self) -> TalkSettings {
        let values = self.driver.app().talk_values();
        let app = vox_core::unified::app_values(&self.settings.get().talk, values.first().map(|(_, values)| values));
        let accounts = self.files.accounts();
        let labels = vox_core::accounts::labels(&accounts, &self.settings.get().accounts);
        let labelled: Vec<(String, vox_core::unified::TalkValues)> = values
            .into_iter()
            .map(|(key, values)| {
                let label = labels.of(&key).text;
                let name = if label.is_empty() { accounts.iter().find(|kept| kept.key() == key.as_str()).map(|kept| kept.display_name.clone()).unwrap_or_default() } else { label };
                (name, values)
            })
            .collect();
        TalkSettings::for_all(&app, &labelled)
    }
}

/// A picture's pixels as the Mac's ImageIO decoded them: 8-bit RGBA, not premultiplied, rows packed, upright.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DecodedPicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The Mac's picture decoding (ImageIO), for what the core does not read itself: HEIF.
#[uniffi::export(with_foreign)]
pub trait PictureReader: Send + Sync {
    /// The picture in `bytes`, upright, scaled down to fit `longest_edge` pixels if larger; none where it cannot be read.
    fn decode(&self, bytes: Vec<u8>, longest_edge: u32) -> Option<DecodedPicture>;
}

static READER: OnceLock<Arc<dyn PictureReader>> = OnceLock::new();

/// The app's picture reader, given once as it starts; without one a HEIC is sent as it is.
#[uniffi::export]
pub fn set_picture_reader(reader: Arc<dyn PictureReader>) {
    let _ = READER.set(reader);
}

/// Whether the app gave a picture reader, so a HEIF picture without the server's preview is decoded here.
pub(crate) fn reads_heif() -> bool {
    READER.get().is_some()
}

/// The core's decoder over Swift's reader.
struct ForeignDecoder;

impl PictureDecoder for ForeignDecoder {
    fn decode(&self, bytes: &[u8]) -> Option<Decoded> {
        let decoded = READER.get()?.decode(bytes.to_vec(), pictures::LONGEST_EDGE)?;
        Some(Decoded { width: decoded.width, height: decoded.height, rgba: decoded.rgba })
    }
}

/// Files larger than this are not read whole to try making them smaller.
const LARGEST: u64 = 100 * 1024 * 1024;

/// A reference to a smaller copy the bridge made, as the outbox keeps it: the app's own file (`own:`), which Swift's
/// keeper opens by its path.
const OWN: &str = "own:";

/// Where the smaller copies wait to be sent: in the data folder, which the outbox survives in (a cache may be emptied
/// by the system before the outbox sends).
pub(crate) fn outgoing_folder(data: &Path) -> PathBuf {
    data.join("outgoing")
}

/// A large picture queued to send, made smaller (`vox_core::pictures::smaller`) into a folder of its own under
/// `folder` (mode 0700, the file 0600): what to queue in its place, or none to send the original. Blocks.
pub(crate) fn smaller_picture(source: &str, name: &str, files: &dyn FileReferences, folder: &Path) -> Option<PreparedFile> {
    let path = files.open(source).ok()?;
    let read = std::fs::metadata(&path).ok().filter(|metadata| metadata.len() <= LARGEST).and_then(|_| std::fs::read(&path).ok());
    files.release(source);
    let smaller = pictures::smaller(&read?, name, &ForeignDecoder)?;
    let target = write_private(folder, &smaller.name, &smaller.bytes)?;
    let size = smaller.bytes.len() as u64;
    Some(PreparedFile { source: format!("{OWN}{}", target.display()), name: smaller.name, size: Some(size) })
}

fn write_private(folder: &Path, name: &str, bytes: &[u8]) -> Option<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let own = folder.join(vox_core::new_reference_id());
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&own).ok()?;
    let target = own.join(name);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target).ok()?;
    file.write_all(bytes).ok()?;
    Some(target)
}

/// A queued file was sent: a smaller copy the bridge made goes, with its folder. True where it was one.
pub(crate) fn sent_copy_removed(source: &str, folder: &Path) -> bool {
    let Some(path) = source.strip_prefix(OWN).map(Path::new) else { return false };
    if !path.starts_with(folder) {
        return false;
    }
    let _ = std::fs::remove_file(path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vox-bridge-settings-{}", vox_core::new_reference_id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_record_round_trips_and_leaves_linuxs_own_fields() {
        let config = folder();
        let keeper = SettingsKeeper::open(&config);
        let mut chosen = AppSettings::from(&keeper.get());
        assert!(chosen.show_in_menu_bar, "on by default on the Mac");
        assert_eq!(chosen.noise_suppression, NoiseSuppression::System);
        assert_eq!((chosen.ring, chosen.people_strip), (Ring::UnlessFocus, PeopleStrip::Automatic));
        assert!(chosen.send_smaller_pictures && chosen.stay_in_dock && chosen.ring_in_panel && !chosen.open_at_login);
        keeper.change(|settings| settings.window_width = 1000);
        chosen.send_smaller_pictures = false;
        chosen.ring = Ring::Never;
        chosen.noise_suppression = NoiseSuppression::WebRtc;
        chosen.people_strip = PeopleStrip::Below;
        chosen.speakers = "AirPods".into();
        assert!(keeper.change(|settings| chosen.apply(settings)));
        let again = SettingsKeeper::open(&config).get();
        assert_eq!(AppSettings::from(&again), chosen);
        assert_eq!((again.window_width, again.call_sound.as_str(), again.call_strip.as_str()), (1000, "never", "below"));
    }

    #[test]
    fn the_tabs_and_rows_carry_the_macs_titles() {
        let tabs: Vec<(SettingsTab, String)> = settings_tabs().into_iter().map(|tab| (tab.tab, tab.title)).collect();
        assert_eq!(tabs[0], (SettingsTab::General, "General".to_string()));
        assert_eq!(tabs[3], (SettingsTab::AudioAndVideo, "Audio and Video".to_string()));
        let rows = settings_rows();
        let row = |key: &str| rows.iter().find(|row| row.key == key).cloned();
        assert_eq!(row("start-at-login").map(|row| (row.tab, row.title)), Some((SettingsTab::General, "Open at Login".into())));
        assert_eq!(row("top-bar-icon-colour").and_then(|row| row.group), Some("Menu Bar Icon".into()));
        assert!(row("run-in-background").is_none() && row("stay-in-dock").is_some());
    }

    #[test]
    fn a_large_photo_is_sent_smaller_and_its_copy_goes_once_sent() {
        struct Paths;
        impl FileReferences for Paths {
            fn open(&self, reference: &str) -> std::io::Result<PathBuf> {
                Ok(PathBuf::from(reference))
            }
            fn release(&self, _reference: &str) {}
        }
        let root = folder();
        let original = root.join("holiday.png");
        let photo = image::RgbImage::from_fn(3000, 2000, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x * y) % 239) as u8]));
        photo.save(&original).unwrap();
        let outgoing = outgoing_folder(&root);
        let prepared = smaller_picture(original.to_str().unwrap(), "holiday.png", &Paths, &outgoing).expect("made smaller");
        assert_eq!(prepared.name, "holiday.jpg");
        let copy = PathBuf::from(prepared.source.strip_prefix(OWN).unwrap());
        assert!(copy.starts_with(&outgoing) && copy.is_file());
        assert_eq!(prepared.size, Some(std::fs::metadata(&copy).unwrap().len()));
        assert!(!sent_copy_removed(original.to_str().unwrap(), &outgoing), "the person's own file is not the bridge's");
        assert!(sent_copy_removed(&prepared.source, &outgoing));
        assert!(!copy.exists() && !copy.parent().unwrap().exists());
        // A small picture, and what is no picture, are sent as they are.
        let small = root.join("small.png");
        image::RgbImage::new(200, 100).save(&small).unwrap();
        assert!(smaller_picture(small.to_str().unwrap(), "small.png", &Paths, &outgoing).is_none());
    }

    #[test]
    fn ringtones_for_the_mac() {
        let own = own_ringtones();
        assert_eq!(own.iter().map(|tone| (tone.key.as_str(), tone.file.as_str())).collect::<Vec<_>>()[0], ("own:driftwood", "driftwood"));
        assert_eq!(own.len(), 4);
        let system = system_ringtones(vec!["Opening".into(), "Arpeggio-EncoreInfinitum".into()]);
        assert_eq!(system.iter().map(|tone| (tone.key.as_str(), tone.name.as_str())).collect::<Vec<_>>(), [("system:Arpeggio-EncoreInfinitum", "Arpeggio"), ("system:Opening", "Opening")]);
        let playable: Vec<String> = system.iter().chain(&own).map(|tone| tone.key.clone()).collect();
        assert_eq!(resolve_ringtone(String::new(), playable.clone()), ResolvedRingtone { key: "system:Opening".into(), fell_back: false });
        assert_eq!(resolve_ringtone("imported".into(), playable), ResolvedRingtone { key: "own:driftwood".into(), fell_back: true });
        assert_eq!(ringtone_refusal("Tone.m4a".into(), Some(12.0)), None);
        assert_eq!(ringtone_refusal("Song.mp3".into(), Some(200.2)).as_deref(), Some("“Song.mp3” plays for 201 seconds. A ringtone can be at most 30 seconds long."));
        assert!(ringtone_refusal("notes.txt".into(), None).is_some());
        assert!(ringtone_refusal("odd.wav".into(), Some(f64::NAN)).is_some());

        let config = folder();
        let keeper = SettingsKeeper::open(&config);
        let mut chosen = AppSettings::from(&keeper.get());
        assert_eq!(chosen.ringtone, "", "the default");
        chosen.ringtone = "system:Silk".into();
        assert!(keeper.change(|settings| chosen.apply(settings)));
        assert_eq!(SettingsKeeper::open(&config).get().ringtone, "system:Silk");
    }

    #[test]
    fn talk_settings_follow_the_servers_features_and_name_the_accounts_that_differ() {
        use vox_core::unified::TalkValues;
        let one = |talk: &talk_api::capabilities::TalkCapabilities| TalkSettings::for_all(&TalkValues::of(talk), &[("Home".to_owned(), TalkValues::of(talk))]);
        let mut talk = crate::allowed::nothing_known();
        let none = TalkSettings { unarchive: None, share_read_status: None, share_typing: None, unarchive_differs: None, share_read_status_differs: None, share_typing_differs: None };
        assert_eq!(one(&talk), none);
        talk.features.insert("chat-read-status".into());
        talk.chat.read_privacy_private = true;
        let settings = one(&talk);
        assert_eq!((settings.share_read_status, settings.share_typing), (Some(false), None));
        // Another account sharing it: the app's value stays, and the row names it.
        let mut work = talk.clone();
        work.chat.read_privacy_private = false;
        let both = TalkSettings::for_all(&TalkValues::of(&talk), &[("Home".to_owned(), TalkValues::of(&talk)), ("Work".to_owned(), TalkValues::of(&work))]);
        assert_eq!((both.share_read_status, both.share_read_status_differs.as_deref()), (Some(false), Some("Differs on Work")));
    }
}
