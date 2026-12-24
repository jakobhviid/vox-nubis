//! The files Vox Nubis keeps, under the XDG folders (`$XDG_CONFIG_HOME/vox-nubis`, `$XDG_DATA_HOME/vox-nubis`,
//! `$XDG_CACHE_HOME/vox-nubis`): the account's, which the core keeps in the folders Linux gives it
//! (`vox_core::files`), and the app's own settings, the app icon's copy and the folders the window uses.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vox_core::account::Account;
use vox_core::drafts::{Draft, DraftStore};
use vox_core::files::{read_json, write_json, AccountFiles, Paths};
use vox_core::product::AppIcon;
use vox_core::timeline::Outgoing;

/// Where the files are: the real XDG folders, or a test's own.
#[derive(Clone, Debug)]
pub struct Store {
    files: AccountFiles,
    /// The drafts, by account key and conversation, read from their folder once per account and kept as they are
    /// saved: the conversation list shows them without reading a file per row.
    drafts: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, std::collections::HashMap<String, Draft>>>>,
}

/// The folder in the app's data that signing out leaves (`Store::icons_folder`).
const ICONS: &str = "icons";

pub use vox_core::files::CACHED_MESSAGES;

fn xdg(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback))
}

/// The app's settings, as the Preferences show them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Noise suppression (RNNoise): `rnnoise`, on by default, or `off` (`platform`, an older name, reads as off, and
    /// `webrtc`, an older name, as on). It says nothing of echo cancellation, which has its own key.
    pub noise_suppression: String,
    /// Echo cancellation (AEC3, `vox_call::audio::Processing`): on by default. A settings file written before there
    /// was a choice has no key, and reads as on, whatever its noise suppression says.
    pub echo_cancellation: bool,
    pub notifications: bool,
    pub send_typing: bool,
    pub window_width: i32,
    pub window_height: i32,
    pub window_maximized: bool,
    /// Closing the window keeps Vox Nubis running for notifications and calls; on by default. Kept under a key of its
    /// own: `runInBackground`, its earlier key, was written `false` into every settings file whether or not anyone
    /// chose it, so it is not read.
    #[serde(rename = "keepRunning")]
    pub run_in_background: bool,
    /// The one-time notification that closing the window left the app running has been shown.
    pub told_running_in_background: bool,
    /// The top bar icon (`tray`): shown, and in colour rather than symbolic.
    pub tray_show: bool,
    pub tray_colour: bool,
    /// Devices by name; empty for the system's default.
    pub microphone: String,
    pub speakers: String,
    pub camera: String,
    /// Large pictures are made smaller before they are sent (`vox_core::pictures`).
    pub send_smaller_pictures: bool,
    /// When new messages play a sound, and incoming calls ring (`vox_core::sounds::SoundChoice::key`).
    pub message_sound: String,
    pub call_sound: String,
    /// Starts at login with the window hidden (`autostart`); it needs `run_in_background`.
    pub start_at_login: bool,
    /// The conversation list's order (`vox_core::conversations::SortOrder::key`), and each account's own order for
    /// Manual, by account key, as tokens.
    pub conversation_order: String,
    pub manual_order: std::collections::HashMap<String, Vec<String>>,
    /// Link previews the server does not give are looked up from this computer (`talk_api::pages`).
    pub local_link_previews: bool,
    /// The app icon in the desktop's light style (`vox_core::product::AppIcon::key`, the tile by day by default),
    /// and in its dark style (the tile by night by default), named in the launcher entry by style (`app_icon`).
    pub app_icon: String,
    /// Empty in settings written before there was one for each style: read as the light style's drawing by night
    /// (`Store::settings`), so the cloud chosen then stays the cloud.
    #[serde(default)]
    pub app_icon_dark: String,
    /// The Archived row's badge counts every unread archived conversation, rather than only those that need the
    /// person (`vox_core::conversations::archived_attention`).
    pub archived_badge_all: bool,
    /// Conversations have been archived in Vox Nubis before, by account key: the first archive may turn on Talk's
    /// Unarchive on New Messages and says so.
    pub archived_before: Vec<String>,
    /// The person chose Unarchive on New Messages in Preferences, by account key: the first archive leaves it be.
    pub unarchive_chosen: Vec<String>,
    /// Where a call's strip of people goes (`vox_core::call_layout::StripPlacement::key`): `auto`, `side` or `below`.
    pub call_strip: String,
    /// Holding Space in the call's window unmutes the microphone (`vox_core::call_basics::PushToTalk`); on by default.
    pub push_to_talk: bool,
    /// Misspelt words in the composer are underlined (libspelling, where the system has it); on by default.
    pub check_spelling: bool,
    /// The language spelling is checked in, as libspelling names it (`da_DK`), chosen in the composer's menu; empty
    /// for libspelling's own choice, which follows the system's language.
    pub spelling_language: String,
}

impl Settings {
    /// Whether noise suppression is on (Preferences: on by default). Settings written before echo cancellation was
    /// always on keep their choice: `rnnoise` and `webrtc` are on, `off` and `platform` off.
    pub fn noise_suppression_on(&self) -> bool {
        !matches!(self.noise_suppression.as_str(), "off" | "platform")
    }

    /// The app icon chosen for the desktop's dark style (`dark`) or its light style; the default for anything else.
    pub fn app_icon(&self, dark: bool) -> AppIcon {
        if dark {
            AppIcon::parse(&self.app_icon_dark).unwrap_or(AppIcon::DEFAULT_DARK)
        } else {
            AppIcon::parse(&self.app_icon).unwrap_or(AppIcon::DEFAULT_LIGHT)
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self { noise_suppression: "rnnoise".into(), echo_cancellation: true, notifications: true, send_typing: true, window_width: 0, window_height: 0, window_maximized: false, run_in_background: true, told_running_in_background: false, tray_show: true, tray_colour: false, microphone: String::new(), speakers: String::new(), camera: String::new(), send_smaller_pictures: true, message_sound: "unless-dnd".into(), call_sound: "unless-dnd".into(), start_at_login: false, conversation_order: "latest".into(), manual_order: Default::default(), local_link_previews: false, app_icon: AppIcon::DEFAULT_LIGHT.key().into(), app_icon_dark: AppIcon::DEFAULT_DARK.key().into(), archived_badge_all: false, archived_before: Vec::new(), unarchive_chosen: Vec::new(), call_strip: "auto".into(), push_to_talk: true, check_spelling: true, spelling_language: String::new() }
    }
}

impl Store {
    pub fn new() -> Self {
        Self::with_paths(Self::xdg_paths())
    }

    /// The account's folders on Linux: the XDG ones, for the core's files (`vox_core::files::Paths`).
    pub fn xdg_paths() -> Paths {
        Paths {
            config: xdg("XDG_CONFIG_HOME", ".config").join("vox-nubis"),
            data: xdg("XDG_DATA_HOME", ".local/share").join("vox-nubis"),
            cache: xdg("XDG_CACHE_HOME", ".cache").join("vox-nubis"),
        }
    }

    pub fn at(root: &Path) -> Self {
        Self::with_paths(Paths::under(root))
    }

    fn with_paths(paths: Paths) -> Self {
        Self { files: AccountFiles::new(paths), drafts: Default::default() }
    }

    fn paths(&self) -> &Paths {
        self.files.paths()
    }

    /// The account's files, as the core keeps them.
    pub fn files(&self) -> &AccountFiles {
        &self.files
    }

    pub fn account(&self) -> Option<Account> {
        self.files.account()
    }

    pub fn save_account(&self, account: &Account) -> std::io::Result<()> {
        self.files.save_account(account)
    }

    /// Signing out: the account and everything kept for it go. The app icon's copy (`icons_folder`) is the settings',
    /// not the account's, and stays, as the launcher entry may name it; so does what Go To learned, which is the
    /// device's (`vox_core::palette`), and from which the window drops the account's places.
    pub fn forget_account(&self) -> std::io::Result<()> {
        self.drafts.lock().expect("not poisoned").clear();
        self.files.forget_account(&[ICONS, vox_core::palette::STORE_FILE])
    }

    /// Where what Go To learned is kept: the app's data folder, beside the account's files.
    pub fn palette_path(&self) -> PathBuf {
        vox_core::palette::store_path(&self.paths().data)
    }

    /// A conversation's draft as kept, from memory (`drafts`).
    pub fn draft(&self, account: &str, token: &str) -> Option<Draft> {
        let mut drafts = self.drafts.lock().expect("not poisoned");
        drafts.entry(account.to_string()).or_insert_with(|| self.files.drafts(account)).get(token).cloned()
    }

    /// Where the app icon chosen in Preferences is copied to, for the launcher entry to name (`app_icon`).
    pub fn icons_folder(&self) -> PathBuf {
        self.paths().data.join(ICONS)
    }

    /// The user's own folder of launcher entries, beside the app's data (`$XDG_DATA_HOME/applications`).
    pub fn applications_folder(&self) -> PathBuf {
        let data = &self.paths().data;
        data.parent().unwrap_or(data).join("applications")
    }

    pub fn settings(&self) -> Settings {
        let mut settings: Settings = read_json(&self.paths().config.join("settings.json")).unwrap_or_default();
        if settings.app_icon_dark.is_empty() {
            settings.app_icon_dark = settings.app_icon(false).by_night().key().to_owned();
        }
        settings
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        write_json(&self.paths().config.join("settings.json"), settings)
    }

    /// Where pictures made smaller wait to be sent; each is deleted once it is.
    pub fn outgoing_folder(&self) -> PathBuf {
        self.paths().cache.join("outgoing")
    }

    /// Where files dragged out of a conversation are fetched to, for the app they are dropped on to copy.
    pub fn dragged_folder(&self) -> PathBuf {
        self.paths().cache.join("dragged")
    }

    /// A folder of the cache, by its name (`vox_core::playing::PLAYING_FOLDER`, say).
    pub fn cache_folder(&self, name: &str) -> PathBuf {
        self.paths().cache.join(name)
    }

    pub fn cached_messages(&self, account: &str, token: &str) -> Vec<vox_core::talk_api::chat::Message> {
        self.files.cached_messages(account, token)
    }

    pub fn cache_messages(&self, account: &str, token: &str, messages: &[vox_core::talk_api::chat::Message]) -> std::io::Result<()> {
        self.files.cache_messages(account, token, messages)
    }

    /// The layout a conversation's calls had last (`vox_core::call_layout::Remembered`); the default before any.
    pub fn call_layout(&self, account: &str, token: &str) -> vox_core::call_layout::Remembered {
        self.files.call_layout(account, token)
    }

    pub fn save_call_layout(&self, account: &str, token: &str, layout: &vox_core::call_layout::Remembered) -> std::io::Result<()> {
        self.files.save_call_layout(account, token, layout)
    }

    /// The messages not yet confirmed in a conversation, as the timeline's outbox has them.
    pub fn outbox(&self, account: &str, token: &str) -> Vec<Outgoing> {
        self.files.outbox(account, token)
    }

    pub fn save_outbox(&self, account: &str, token: &str, outbox: &[Outgoing]) -> std::io::Result<()> {
        self.files.save_outbox(account, token, outbox)
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl DraftStore for Store {
    fn load(&self, account: &str, token: &str) -> Option<Draft> {
        self.files.load(account, token)
    }

    fn save(&self, account: &str, token: &str, draft: &Draft) {
        self.files.save(account, token, draft);
        let mut drafts = self.drafts.lock().expect("not poisoned");
        // Read from the folder first, as it was before this one: a later read would not find it otherwise.
        let kept = drafts.entry(account.to_string()).or_insert_with(|| self.files.drafts(account));
        if draft.is_empty() {
            kept.remove(token);
        } else {
            kept.insert(token.to_string(), draft.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_file_from_before_keeps_the_app_running() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::at(folder.path());
        std::fs::create_dir_all(folder.path().join("config")).unwrap();
        std::fs::write(folder.path().join("config/settings.json"), r#"{"runInBackground": false, "notifications": false}"#).unwrap();
        let settings = store.settings();
        assert!(!settings.notifications, "the file is read");
        assert!(settings.run_in_background, "the old key, false for everyone, is not");
        std::fs::write(folder.path().join("config/settings.json"), r#"{"keepRunning": false}"#).unwrap();
        assert!(!store.settings().run_in_background, "turned off by hand, it stays off");
    }

    #[test]
    fn keeps_the_settings_and_the_accounts_files_where_linux_has_them() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::at(folder.path());
        assert!(store.account().is_none());
        let account = Account { server: "https://cloud.example.com/".into(), login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), ..Default::default() };
        store.save_account(&account).unwrap();
        assert_eq!(store.account(), Some(account.clone()));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(folder.path().join("config/account.json")).unwrap().permissions().mode() & 0o777, 0o600);

        let mut settings = store.settings();
        assert_eq!(settings.noise_suppression, "rnnoise");
        assert!(settings.noise_suppression_on());
        for (value, on) in [("webrtc", true), ("off", false), ("platform", false)] {
            settings.noise_suppression = value.into();
            assert_eq!(settings.noise_suppression_on(), on, "{value}");
        }
        assert!(settings.echo_cancellation, "echo cancellation is on by default");
        // Written before echo cancellation was a choice, with noise suppression off: echo cancellation stays on.
        let older: Settings = serde_json::from_str(r#"{"noiseSuppression": "off"}"#).unwrap();
        assert!(older.echo_cancellation && !older.noise_suppression_on());
        let chosen: Settings = serde_json::from_str(r#"{"echoCancellation": false}"#).unwrap();
        assert!(!chosen.echo_cancellation && chosen.noise_suppression_on());
        assert!(settings.run_in_background, "closing the window keeps the app running by default");
        assert!(settings.tray_show && !settings.tray_colour);
        settings.noise_suppression = "rnnoise".into();
        settings.window_width = 1000;
        store.save_settings(&settings).unwrap();
        assert_eq!(store.settings().window_width, 1000);

        // The account's files are the core's (`vox_core::files`), in the XDG folders.
        let key = account.key();
        store.save(&key, "abc", &Draft { text: "half".into(), ..Default::default() });
        assert_eq!(DraftStore::load(&store, &key, "abc").unwrap().text, "half");
        assert!(folder.path().join("data/alice_cloud.example.com/drafts/abc.json").is_file());
        // The list's drafts come from memory, read from the folder once, and follow what is saved.
        assert_eq!(Store::at(folder.path()).draft(&key, "abc").map(|draft| draft.text), Some("half".into()));
        store.save(&key, "abc", &Draft::default());
        assert!(store.draft(&key, "abc").is_none());
        assert_eq!(store.settings().call_strip, "auto");

        std::fs::create_dir_all(store.icons_folder()).unwrap();
        std::fs::write(store.icons_folder().join("dev.hviid.VoxNubis-cloud.svg"), "<svg/>").unwrap();
        std::fs::write(store.palette_path(), "{}").unwrap();
        store.forget_account().unwrap();
        assert!(store.account().is_none());
        assert!(DraftStore::load(&store, &key, "abc").is_none());
        assert!(store.icons_folder().join("dev.hviid.VoxNubis-cloud.svg").is_file(), "the app icon's copy is the settings'");
        let mut left: Vec<_> = std::fs::read_dir(folder.path().join("data")).unwrap().flatten().map(|entry| entry.file_name()).collect();
        left.sort();
        assert_eq!(left, ["icons", "quickpick.json"], "what Go To learned is the device's");
        assert_eq!(store.applications_folder(), folder.path().join("applications"));
    }

    #[test]
    fn the_app_icon_of_each_style_and_the_one_choice_of_before() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::at(folder.path());
        let fresh = store.settings();
        assert_eq!((fresh.app_icon(false), fresh.app_icon(true)), (AppIcon::Tile, AppIcon::TileNight));
        std::fs::create_dir_all(folder.path().join("config")).unwrap();
        for (before, dark) in [("cloud", AppIcon::CloudNight), ("tile", AppIcon::TileNight), ("sand", AppIcon::TileNight)] {
            std::fs::write(folder.path().join("config/settings.json"), format!("{{\"appIcon\": \"{before}\"}}")).unwrap();
            assert_eq!(store.settings().app_icon(true), dark, "{before} chosen for both styles before");
        }
        let mut chosen = store.settings();
        chosen.app_icon = AppIcon::TileNight.key().into();
        chosen.app_icon_dark = AppIcon::Cloud.key().into();
        store.save_settings(&chosen).unwrap();
        let kept = store.settings();
        assert_eq!((kept.app_icon(false), kept.app_icon(true)), (AppIcon::TileNight, AppIcon::Cloud), "any drawing for either style");
    }
}
