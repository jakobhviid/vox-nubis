//! The files Vox Nubis keeps, under the XDG folders (`$XDG_CONFIG_HOME/vox-nubis`, `$XDG_DATA_HOME/vox-nubis`):
//! the account (never its credential, which is the keyring's), settings, drafts and the outbox per conversation, so
//! nothing typed is lost through a crash (PRINCIPLES.md, 1). Files are written whole to a temporary name and renamed
//! into place, so a crash mid-write leaves the old file.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vox_core::account::Account;
use vox_core::product::AppIcon;
use vox_core::drafts::{Draft, DraftStore};
use vox_core::timeline::Outgoing;

/// Where the files are: the real XDG folders, or a test's own.
#[derive(Clone, Debug)]
pub struct Store {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

/// The folder in the app's data that signing out leaves (`Store::icons_folder`).
const ICONS: &str = "icons";

/// How many of a conversation's newest messages the cache keeps.
pub const CACHED_MESSAGES: usize = 100;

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
    /// `rnnoise` (the default), `webrtc`, or `off`, which leaves the microphone as the system gives it (`platform`,
    /// an older name for it, reads the same).
    pub noise_suppression: String,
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
}

impl Settings {
    /// Whether noise suppression is on (Preferences: on by default).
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
        Self { noise_suppression: "rnnoise".into(), notifications: true, send_typing: true, window_width: 0, window_height: 0, window_maximized: false, run_in_background: true, told_running_in_background: false, tray_show: true, tray_colour: false, microphone: String::new(), speakers: String::new(), camera: String::new(), send_smaller_pictures: true, message_sound: "unless-dnd".into(), call_sound: "unless-dnd".into(), start_at_login: false, conversation_order: "latest".into(), manual_order: Default::default(), local_link_previews: false, app_icon: AppIcon::DEFAULT_LIGHT.key().into(), app_icon_dark: AppIcon::DEFAULT_DARK.key().into(), archived_badge_all: false, archived_before: Vec::new(), unarchive_chosen: Vec::new(), call_strip: "auto".into(), push_to_talk: true }
    }
}

impl Store {
    pub fn new() -> Self {
        Self {
            config: xdg("XDG_CONFIG_HOME", ".config").join("vox-nubis"),
            data: xdg("XDG_DATA_HOME", ".local/share").join("vox-nubis"),
            cache: xdg("XDG_CACHE_HOME", ".cache").join("vox-nubis"),
        }
    }

    pub fn at(root: &Path) -> Self {
        Self { config: root.join("config"), data: root.join("data"), cache: root.join("cache") }
    }

    fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Written whole to a temporary file and renamed into place; private to its owner (folders 0700, files 0600), as
    /// drafts, the outbox and the cache hold message text.
    fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        if let Some(parent) = path.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
            // A folder made before (by an earlier version) is made private too.
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
        let temporary = path.with_extension("partial");
        let _ = std::fs::remove_file(&temporary);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(value).expect("serialisable"))?;
        std::fs::rename(temporary, path)
    }

    pub fn account(&self) -> Option<Account> {
        Self::read(&self.config.join("account.json"))
    }

    pub fn save_account(&self, account: &Account) -> std::io::Result<()> {
        Self::write(&self.config.join("account.json"), account)
    }

    /// Signing out: the account and everything kept for it go. The app icon's copy (`icons_folder`) is the settings',
    /// not the account's, and stays, as the launcher entry may name it.
    pub fn forget_account(&self) -> std::io::Result<()> {
        let _ = std::fs::remove_file(self.config.join("account.json"));
        let _ = std::fs::remove_dir_all(&self.cache);
        let listing = match std::fs::read_dir(&self.data) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            listing => listing?,
        };
        for entry in listing {
            let entry = entry?;
            if entry.file_name() == ICONS {
                continue;
            }
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(entry.path())?;
            } else {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Where the app icon chosen in Preferences is copied to, for the launcher entry to name (`app_icon`).
    pub fn icons_folder(&self) -> PathBuf {
        self.data.join(ICONS)
    }

    /// The user's own folder of launcher entries, beside the app's data (`$XDG_DATA_HOME/applications`).
    pub fn applications_folder(&self) -> PathBuf {
        self.data.parent().unwrap_or(&self.data).join("applications")
    }

    pub fn settings(&self) -> Settings {
        let mut settings: Settings = Self::read(&self.config.join("settings.json")).unwrap_or_default();
        if settings.app_icon_dark.is_empty() {
            settings.app_icon_dark = settings.app_icon(false).by_night().key().to_owned();
        }
        settings
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        Self::write(&self.config.join("settings.json"), settings)
    }

    fn conversation_file(&self, kind: &str, account: &str, token: &str) -> PathBuf {
        self.file_under(&self.data, kind, account, token)
    }

    fn file_under(&self, root: &Path, kind: &str, account: &str, token: &str) -> PathBuf {
        let safe = |text: &str| text.chars().map(|character| if character.is_ascii_alphanumeric() || "-_.".contains(character) { character } else { '_' }).collect::<String>();
        root.join(safe(account)).join(kind).join(format!("{}.json", safe(token)))
    }

    /// A conversation's newest messages as last seen, to show at once while the server is asked (PRINCIPLES.md, 5:
    /// a cache, not a store; the server's answer replaces it).
    /// Where pictures made smaller wait to be sent; each is deleted once it is.
    pub fn outgoing_folder(&self) -> PathBuf {
        self.cache.join("outgoing")
    }

    /// Where files dragged out of a conversation are fetched to, for the app they are dropped on to copy.
    pub fn dragged_folder(&self) -> PathBuf {
        self.cache.join("dragged")
    }

    pub fn cached_messages(&self, account: &str, token: &str) -> Vec<vox_core::talk_api::chat::Message> {
        Self::read(&self.file_under(&self.cache, "timeline", account, token)).unwrap_or_default()
    }

    pub fn cache_messages(&self, account: &str, token: &str, messages: &[vox_core::talk_api::chat::Message]) -> std::io::Result<()> {
        let start = messages.len().saturating_sub(CACHED_MESSAGES);
        Self::write(&self.file_under(&self.cache, "timeline", account, token), &messages[start..].to_vec())
    }

    /// The layout a conversation's calls had last (`vox_core::call_layout::Remembered`); the default before any.
    pub fn call_layout(&self, account: &str, token: &str) -> vox_core::call_layout::Remembered {
        Self::read(&self.conversation_file("call-layout", account, token)).unwrap_or_default()
    }

    pub fn save_call_layout(&self, account: &str, token: &str, layout: &vox_core::call_layout::Remembered) -> std::io::Result<()> {
        Self::write(&self.conversation_file("call-layout", account, token), layout)
    }

    /// The messages not yet confirmed in a conversation, as the timeline's outbox has them.
    pub fn outbox(&self, account: &str, token: &str) -> Vec<Outgoing> {
        Self::read(&self.conversation_file("outbox", account, token)).unwrap_or_default()
    }

    pub fn save_outbox(&self, account: &str, token: &str, outbox: &[Outgoing]) -> std::io::Result<()> {
        let path = self.conversation_file("outbox", account, token);
        if outbox.is_empty() {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        Self::write(&path, &outbox)
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl DraftStore for Store {
    fn load(&self, account: &str, token: &str) -> Option<Draft> {
        Self::read(&self.conversation_file("drafts", account, token))
    }

    fn save(&self, account: &str, token: &str, draft: &Draft) {
        let path = self.conversation_file("drafts", account, token);
        if draft.is_empty() {
            let _ = std::fs::remove_file(path);
        } else {
            let _ = Self::write(&path, draft);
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
    fn keeps_each_conversations_call_layout() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::at(folder.path());
        use vox_core::call_layout::{LayoutChoice, Remembered};
        assert_eq!(store.call_layout("alice@cloud", "abc"), Remembered::default());
        let speaker = Remembered { layout: LayoutChoice::Speaker, hide_without_video: true };
        store.save_call_layout("alice@cloud", "abc", &speaker).unwrap();
        assert_eq!(store.call_layout("alice@cloud", "abc"), speaker);
        assert_eq!(store.call_layout("alice@cloud", "other"), Remembered::default(), "per conversation");
        assert_eq!(store.settings().call_strip, "auto");
    }

    #[test]
    fn keeps_the_account_settings_drafts_and_outbox() {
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
        assert!(settings.run_in_background, "closing the window keeps the app running by default");
        assert!(settings.tray_show && !settings.tray_colour);
        settings.noise_suppression = "rnnoise".into();
        settings.window_width = 1000;
        store.save_settings(&settings).unwrap();
        assert_eq!(store.settings().window_width, 1000);

        let key = account.key();
        store.save(&key, "abc/../x", &Draft { text: "half".into(), reply_to: Some(3), reply_label: Some("Bob: the plan".into()) });
        assert_eq!(DraftStore::load(&store, &key, "abc/../x").unwrap().reply_to, Some(3));
        let mut timeline = vox_core::timeline::Timeline::new();
        timeline.queue(vox_core::timeline::OutgoingContent::Text("pending".into()), None, false, 0);
        store.save_outbox(&key, "abc", timeline.outbox()).unwrap();
        assert_eq!(store.outbox(&key, "abc").len(), 1);
        store.save_outbox(&key, "abc", &[]).unwrap();
        assert!(store.outbox(&key, "abc").is_empty());

        let message: vox_core::talk_api::chat::Message = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "abc", "actorType": "users", "actorId": "alice", "timestamp": 1, "messageType": "comment", "message": "cached"
        }))
        .unwrap();
        store.cache_messages(&key, "abc", &vec![message; CACHED_MESSAGES + 5]).unwrap();
        assert_eq!(store.cached_messages(&key, "abc").len(), CACHED_MESSAGES);

        std::fs::create_dir_all(store.icons_folder()).unwrap();
        std::fs::write(store.icons_folder().join("dev.hviid.VoxNubis-cloud.svg"), "<svg/>").unwrap();
        store.forget_account().unwrap();
        assert!(store.cached_messages(&key, "abc").is_empty());
        assert!(store.account().is_none());
        assert!(DraftStore::load(&store, &key, "abc/../x").is_none());
        assert!(store.icons_folder().join("dev.hviid.VoxNubis-cloud.svg").is_file(), "the app icon's copy is the settings'");
        let left: Vec<_> = std::fs::read_dir(folder.path().join("data")).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["icons"]);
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
