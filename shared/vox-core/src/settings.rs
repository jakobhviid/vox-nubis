//! The app's own settings, kept on this device (SPEC.md, "Settings"): one file, `settings.json` in the platform's
//! config folder, which Linux's Preferences and the Mac's Settings both read and write through here, so a setting the
//! two apps share is one field with one meaning. A setting only one app has is a field the other leaves alone.
//!
//! **Defaults by platform** ([`Settings::defaults`]): where the two apps' designs differ on a default (the menu bar
//! item is off on the Mac, Linux's top bar icon on; the Mac's noise suppression is the system's voice processing), a
//! key missing from the file takes the platform's default ([`read`]). Linux's defaults are [`Settings::default`].
//!
//! The account's own settings in Talk (sharing one's read status, Unarchive on New Messages) are not here: they are the
//! server's (`talk_api::settings`), the same on every device.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::files::{read_json, write_json};
use crate::product::AppIcon;
use crate::settings_rows::Platform;

/// The file's name in the config folder.
const FILE: &str = "settings.json";

/// The app's settings, as Preferences (Linux) and Settings (the Mac) show them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Noise suppression: `rnnoise`, on by default on Linux, or `off` (`platform`, an older name, reads as off, and
    /// `webrtc`, an older name, as on). The Mac's choices are [`NoiseSuppression`]'s, the system's voice processing
    /// (`macos`) by default. It says nothing of echo cancellation, which has its own key.
    pub noise_suppression: String,
    /// Echo cancellation (AEC3, `vox_call::audio::Processing`): on by default. A settings file written before there
    /// was a choice has no key, and reads as on, whatever its noise suppression says.
    pub echo_cancellation: bool,
    pub notifications: bool,
    pub send_typing: bool,
    pub window_width: i32,
    pub window_height: i32,
    pub window_maximized: bool,
    /// The conversation open in the main window, by token, kept across launches so the window opens at it again;
    /// empty for none. Kept while it is open, also while the window is closed into the background, and forgotten when
    /// it closes (left, deleted, gone from the list) and at sign-out. Linux's; the Mac keeps the same in its own
    /// defaults (`conversation.open`).
    pub open_conversation: String,
    /// Closing the window keeps Vox Nubis running for notifications and calls; on by default. Kept under a key of its
    /// own: `runInBackground`, its earlier key, was written `false` into every settings file whether or not anyone
    /// chose it, so it is not read. Linux's alone: the Mac always runs on with no window.
    #[serde(rename = "keepRunning")]
    pub run_in_background: bool,
    /// The one-time notification that closing the window left the app running has been shown.
    pub told_running_in_background: bool,
    /// The top bar icon (Linux's `tray`), the Mac's menu bar item: shown, and in colour rather than symbolic. Shown
    /// by default on both.
    pub tray_show: bool,
    /// The person chose `tray_show` (the switch was changed). The Mac's menu bar item was off by default in its first
    /// beta, and the file is written whole, so a `false` without this is that default, not a choice: the Mac reads
    /// it as its default now, and keeps only what was chosen.
    pub tray_show_chosen: bool,
    pub tray_colour: bool,
    /// Devices by name; empty for the system's default.
    pub microphone: String,
    pub speakers: String,
    pub camera: String,
    /// Large pictures are made smaller before they are sent (`vox_core::pictures`).
    pub send_smaller_pictures: bool,
    /// When new messages play a sound, and incoming calls ring (`vox_core::sounds::SoundChoice::key`). The Mac has
    /// only the ring (its Ring): a message's sound is its notification's.
    pub message_sound: String,
    pub call_sound: String,
    /// The ringtone an incoming call rings with (`vox_core::ringtones::Ringtone::key`): empty for the platform's
    /// default, the sound theme's on Linux and FaceTime's on the Mac. Each platform's own, as the system's tones
    /// differ; the own tones' identifiers are the same on both.
    pub ringtone: String,
    /// Starts at login with the window hidden (Linux's `autostart`; it needs `run_in_background`), the Mac's Open at
    /// Login.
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
    /// ([`Settings::app_icon`]), so the cloud chosen then stays the cloud.
    #[serde(default)]
    pub app_icon_dark: String,
    /// The Archived row's badge counts every unread archived conversation, rather than only those that need the
    /// person (`vox_core::conversations::archived_attention`).
    pub archived_badge_all: bool,
    /// Linux's Show Favorites as a Grid: the favourites as round pictures at the top of the conversation list, three
    /// across, as the Mac always shows them; on by default. Until it is chosen in Preferences
    /// (`favorites_grid_chosen`), the default stands, whatever a file written before kept.
    pub favorites_grid: bool,
    pub favorites_grid_chosen: bool,
    /// Conversations have been archived in Vox Nubis before, by account key: the first archive may turn on Talk's
    /// Unarchive on New Messages and says so.
    pub archived_before: Vec<String>,
    /// The person chose Unarchive on New Messages in Preferences, by account key: the first archive leaves it be.
    pub unarchive_chosen: Vec<String>,
    /// Vox Nubis's default for Unarchive on New Messages, All Messages, was given on the account, by key
    /// ([`Settings::unarchive_default_due`]): not again, so Off chosen later, anywhere, stays.
    pub unarchive_given: Vec<String>,
    /// Where a call's strip of people goes (`vox_core::call_layout::StripPlacement::key`): `auto`, `side` or `below`.
    pub call_strip: String,
    /// Holding Space in the call's window unmutes the microphone (`vox_core::call_basics::PushToTalk`); on by default.
    pub push_to_talk: bool,
    /// Misspelt words in the composer are underlined (libspelling, where the system has it); on by default.
    pub check_spelling: bool,
    /// The language spelling is checked in, as libspelling names it (`da_DK`), chosen in the composer's menu; empty
    /// for libspelling's own choice, which follows the system's language.
    pub spelling_language: String,
    /// The Mac's Stay in the Dock without a Window: on by default; off, the app leaves the Dock when its last window
    /// closes, while the menu bar item shows (docs/mac-design.md, "Running in the background").
    pub stay_in_dock: bool,
    /// The Mac's Ring in a Panel: on by default; off, a ringing call is a time-sensitive notification only.
    pub ring_in_panel: bool,
    /// The Mac's Show When the Call Is Hidden: the mini window shows for a call window minimised, hidden, covered or on
    /// another Space, not only a closed one (`vox_core::mini_call::wanted`); on by default.
    pub mini_window_when_hidden: bool,
    /// Where the Mac's mini window was left (`vox_core::mini_call::Place`): its corner's key, its width in points (0
    /// for the first width) and its display's name (empty for the screen with the pointer).
    pub mini_window_corner: String,
    pub mini_window_width: i32,
    pub mini_window_display: String,
    /// Linux's Compact View has said once how to keep it on top (the window menu's Always on Top).
    pub told_always_on_top: bool,
}

impl Settings {
    /// The defaults on a platform: Linux's are [`Settings::default`]; the Mac's differ where its design does.
    pub fn defaults(platform: Platform) -> Self {
        match platform {
            Platform::Linux => Self::default(),
            Platform::Mac => Self { noise_suppression: NoiseSuppression::System.key().into(), ..Self::default() },
        }
    }

    /// Whether noise suppression is on (Preferences: on by default). Settings written before echo cancellation was
    /// always on keep their choice: `rnnoise` and `webrtc` are on, `off` and `platform` off.
    pub fn noise_suppression_on(&self) -> bool {
        !matches!(self.noise_suppression.as_str(), "off" | "platform")
    }

    /// Whether archiving now on the account `key`, whose Talk setting Unarchive on New Messages is `unarchive`, is the
    /// first archive that turns that setting to All Messages (SPEC.md, "Conversations"): nothing archived in Vox Nubis
    /// on the account before, the setting not chosen in the app, and still the server's default (Off). Its outcome
    /// says so, with the way to the setting.
    /// Not where Vox Nubis's default was already given on the account (`unarchive_default_due`): the first archive
    /// then catches an account whose default could not be given as it connected.
    pub fn first_archive(&self, key: &str, unarchive: Option<talk_api::settings::Unarchive>) -> bool {
        let key = key.to_string();
        !self.archived_before.contains(&key)
            && !self.unarchive_chosen.contains(&key)
            && !self.unarchive_given.contains(&key)
            && unarchive == Some(talk_api::settings::Unarchive::Never)
    }

    /// Whether the first archive in Vox Nubis on the account `key` says that an archived conversation comes back when
    /// someone writes, with the way to the setting, its setting being `unarchive`: nothing archived here before, and
    /// the setting at All Messages (Vox Nubis's default, given as the account connected, or the person's own).
    pub fn first_archive_says_it_comes_back(&self, key: &str, unarchive: Option<talk_api::settings::Unarchive>) -> bool {
        !self.archived_before.iter().any(|kept| kept == key) && unarchive == Some(talk_api::settings::Unarchive::Always)
    }

    /// Whether Vox Nubis's default for Talk's Unarchive on New Messages, All Messages, is still to be given on the
    /// account `key`, whose setting is `unarchive` (SPEC.md, "Archived conversations"): once per account, as it
    /// connects, where the setting is still the server's default (Off), was not chosen in the app, and the first
    /// archive did not already decide it. Mentions Only or All Messages chosen anywhere stays, and so does Off chosen
    /// after the default was given.
    pub fn unarchive_default_due(&self, key: &str, unarchive: Option<talk_api::settings::Unarchive>) -> bool {
        let kept = |list: &[String]| list.iter().any(|kept| kept == key);
        !kept(&self.unarchive_given)
            && !kept(&self.unarchive_chosen)
            && !kept(&self.archived_before)
            && unarchive == Some(talk_api::settings::Unarchive::Never)
    }

    /// Vox Nubis's default for Unarchive on New Messages was given on the account `key`. Whether that changed.
    pub fn unarchive_default_given(&mut self, key: &str) -> bool {
        if self.unarchive_given.iter().any(|kept| kept == key) {
            return false;
        }
        self.unarchive_given.push(key.to_string());
        true
    }

    /// A conversation was archived on the account `key`: its next archive is not the first. Whether that changed.
    pub fn archived_on(&mut self, key: &str) -> bool {
        if self.archived_before.iter().any(|kept| kept == key) {
            return false;
        }
        self.archived_before.push(key.to_string());
        true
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
        Self {
            noise_suppression: "rnnoise".into(),
            echo_cancellation: true,
            notifications: true,
            send_typing: true,
            window_width: 0,
            window_height: 0,
            window_maximized: false,
            open_conversation: String::new(),
            run_in_background: true,
            told_running_in_background: false,
            tray_show: true,
            tray_show_chosen: false,
            tray_colour: false,
            microphone: String::new(),
            speakers: String::new(),
            camera: String::new(),
            send_smaller_pictures: true,
            message_sound: "unless-dnd".into(),
            call_sound: "unless-dnd".into(),
            ringtone: String::new(),
            start_at_login: false,
            conversation_order: "latest".into(),
            manual_order: Default::default(),
            local_link_previews: false,
            app_icon: AppIcon::DEFAULT_LIGHT.key().into(),
            app_icon_dark: AppIcon::DEFAULT_DARK.key().into(),
            archived_badge_all: false,
            favorites_grid: true,
            favorites_grid_chosen: false,
            archived_before: Vec::new(),
            unarchive_chosen: Vec::new(),
            unarchive_given: Vec::new(),
            call_strip: "auto".into(),
            push_to_talk: true,
            check_spelling: true,
            spelling_language: String::new(),
            stay_in_dock: true,
            ring_in_panel: true,
            mini_window_when_hidden: true,
            mini_window_corner: String::new(),
            mini_window_width: 0,
            mini_window_display: String::new(),
            told_always_on_top: false,
        }
    }
}

/// Where the settings file is, in the platform's config folder.
pub fn path(config: &Path) -> PathBuf {
    config.join(FILE)
}

/// The settings kept in `config`, each key the file lacks at the platform's default; the platform's defaults where
/// there is no file, or it cannot be read.
pub fn read(config: &Path, platform: Platform) -> Settings {
    let defaults = Settings::defaults(platform);
    let tray_default = defaults.tray_show;
    let grid_default = defaults.favorites_grid;
    let Some(serde_json::Value::Object(kept)) = read_json::<serde_json::Value>(&path(config)) else { return defaults };
    let mut merged = match serde_json::to_value(&defaults) {
        Ok(serde_json::Value::Object(merged)) => merged,
        _ => return defaults,
    };
    // A file from before there was a dark style's icon has none: its light style's drawing by night stands for it.
    let dark_kept = kept.contains_key("appIconDark");
    merged.extend(kept);
    let mut settings: Settings = serde_json::from_value(serde_json::Value::Object(merged)).unwrap_or(defaults);
    if !dark_kept || settings.app_icon_dark.is_empty() {
        settings.app_icon_dark = settings.app_icon(false).by_night().key().to_owned();
    }
    if platform == Platform::Mac && !settings.tray_show_chosen {
        settings.tray_show = tray_default;
    }
    // Files written before the grid was on by default kept it off without anyone choosing: the default stands until
    // it is chosen.
    if !settings.favorites_grid_chosen {
        settings.favorites_grid = grid_default;
    }
    settings
}

/// Keeps the settings in `config`, written whole.
pub fn write(config: &Path, settings: &Settings) -> std::io::Result<()> {
    write_json(&path(config), settings)
}

/// The Mac's Noise Suppression (docs/mac-design.md, "Settings"): the system's voice processing, RNNoise, WebRTC's
/// module, or none. Linux's switch keeps `rnnoise` or `off`, which read as the same choices here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseSuppression {
    /// The system's voice processing (macOS's, with its Mic Mode chosen in Control Center).
    System,
    RnNoise,
    WebRtc,
    Off,
}

impl NoiseSuppression {
    pub fn key(self) -> &'static str {
        match self {
            Self::System => "macos",
            Self::RnNoise => "rnnoise",
            Self::WebRtc => "webrtc",
            Self::Off => "off",
        }
    }

    /// The choice a kept value names; an unknown one is the system's (the Mac's default). `platform`, Linux's older
    /// name for off, is off.
    pub fn parse(key: &str) -> Self {
        match key {
            "rnnoise" => Self::RnNoise,
            "webrtc" => Self::WebRtc,
            "off" | "platform" => Self::Off,
            _ => Self::System,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vox-core-settings-{}", crate::new_reference_id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn only_the_first_archive_on_an_account_still_off_turns_unarchive_on() {
        use talk_api::settings::Unarchive;
        let mut settings = Settings::default();
        assert!(settings.first_archive("ann@lab", Some(Unarchive::Never)));
        assert!(!settings.first_archive("ann@lab", Some(Unarchive::Mention)), "a setting already chosen on the server stays");
        assert!(!settings.first_archive("ann@lab", None), "a server without the setting");
        assert!(settings.archived_on("ann@lab"));
        assert!(!settings.archived_on("ann@lab"), "kept once");
        assert!(!settings.first_archive("ann@lab", Some(Unarchive::Never)), "only the first");
        assert!(settings.first_archive("ben@lab", Some(Unarchive::Never)), "each account has its first");
        settings.unarchive_chosen.push("ben@lab".into());
        assert!(!settings.first_archive("ben@lab", Some(Unarchive::Never)), "chosen in the app, Off stays");
        assert!(settings.unarchive_default_given("cid@lab"));
        assert!(!settings.first_archive("cid@lab", Some(Unarchive::Never)), "Off chosen after the default was given stays");
    }

    #[test]
    fn unarchive_is_turned_on_once_per_account_where_nobody_chose() {
        use talk_api::settings::Unarchive;
        let mut settings = Settings::default();
        assert!(settings.unarchive_default_due("ann@lab", Some(Unarchive::Never)), "the server's default, Off, is not a choice");
        assert!(!settings.unarchive_default_due("ann@lab", Some(Unarchive::Mention)), "chosen on the server, it stays");
        assert!(!settings.unarchive_default_due("ann@lab", Some(Unarchive::Always)));
        assert!(!settings.unarchive_default_due("ann@lab", None), "a server without the setting");
        assert!(settings.unarchive_default_given("ann@lab"));
        assert!(!settings.unarchive_default_given("ann@lab"), "kept once");
        assert!(!settings.unarchive_default_due("ann@lab", Some(Unarchive::Never)), "Off chosen after it was given stays");
        settings.unarchive_chosen.push("ben@lab".into());
        assert!(!settings.unarchive_default_due("ben@lab", Some(Unarchive::Never)), "Off chosen in the app stays");
        settings.archived_on("cid@lab");
        assert!(!settings.unarchive_default_due("cid@lab", Some(Unarchive::Never)), "the first archive decided it already");
        assert!(settings.unarchive_default_due("dan@lab", Some(Unarchive::Never)), "each account has its own");
    }

    #[test]
    fn the_first_archive_says_it_comes_back_where_the_setting_is_all_messages() {
        use talk_api::settings::Unarchive;
        let mut settings = Settings::default();
        assert!(settings.first_archive_says_it_comes_back("ann@lab", Some(Unarchive::Always)));
        assert!(!settings.first_archive_says_it_comes_back("ann@lab", Some(Unarchive::Mention)));
        assert!(!settings.first_archive_says_it_comes_back("ann@lab", Some(Unarchive::Never)));
        settings.archived_on("ann@lab");
        assert!(!settings.first_archive_says_it_comes_back("ann@lab", Some(Unarchive::Always)), "only the first archive");
    }

    #[test]
    fn the_favourites_grid_is_on_until_chosen_off() {
        let folder = folder();
        assert!(read(&folder, Platform::Linux).favorites_grid, "on by default");
        // As every file before was written: the grid off, never chosen.
        std::fs::write(path(&folder), r#"{"favoritesGrid": false, "sendSmallerPictures": false}"#).unwrap();
        let linux = read(&folder, Platform::Linux);
        assert!(linux.favorites_grid && !linux.send_smaller_pictures);
        std::fs::write(path(&folder), r#"{"favoritesGrid": false, "favoritesGridChosen": true}"#).unwrap();
        assert!(!read(&folder, Platform::Linux).favorites_grid, "turned off, it stays off");
    }

    #[test]
    fn a_missing_file_gives_the_platforms_defaults() {
        let folder = folder();
        assert_eq!(read(&folder, Platform::Linux), Settings::default());
        let mac = read(&folder, Platform::Mac);
        assert!(mac.tray_show, "the menu bar item is on by default on the Mac");
        assert_eq!(NoiseSuppression::parse(&mac.noise_suppression), NoiseSuppression::System);
        assert!(mac.stay_in_dock && mac.ring_in_panel && mac.send_smaller_pictures && mac.mini_window_when_hidden);
        assert!(Settings::default().tray_show && Settings::default().noise_suppression_on());
    }

    #[test]
    fn a_kept_key_wins_and_a_missing_one_takes_the_platforms_default() {
        let folder = folder();
        std::fs::write(path(&folder), r#"{"sendSmallerPictures": false, "speakers": "AirPods"}"#).unwrap();
        let mac = read(&folder, Platform::Mac);
        assert!(!mac.send_smaller_pictures);
        assert_eq!(mac.speakers, "AirPods");
        assert!(mac.tray_show);
        let linux = read(&folder, Platform::Linux);
        assert!(linux.tray_show);
        assert_eq!(linux.noise_suppression, "rnnoise");

        let mut chosen = mac.clone();
        chosen.tray_show = false;
        chosen.tray_show_chosen = true;
        chosen.stay_in_dock = false;
        write(&folder, &chosen).unwrap();
        assert_eq!(read(&folder, Platform::Mac), chosen);
    }

    #[test]
    fn the_first_betas_written_default_turns_the_menu_bar_item_on_and_a_choice_holds() {
        let folder = folder();
        // As the Mac's first beta wrote every file: the item off, never chosen.
        std::fs::write(path(&folder), r#"{"trayShow": false, "sendSmallerPictures": false}"#).unwrap();
        let mac = read(&folder, Platform::Mac);
        assert!(mac.tray_show && !mac.send_smaller_pictures);
        assert!(!read(&folder, Platform::Linux).tray_show, "Linux keeps what is written");
        std::fs::write(path(&folder), r#"{"trayShow": false, "trayShowChosen": true}"#).unwrap();
        assert!(!read(&folder, Platform::Mac).tray_show, "turned off, it stays off");
    }

    #[test]
    fn the_open_conversation_is_kept_under_its_key_and_none_by_default() {
        let folder = folder();
        assert_eq!(read(&folder, Platform::Linux).open_conversation, "");
        let mut kept = read(&folder, Platform::Linux);
        kept.open_conversation = "abc123".into();
        write(&folder, &kept).unwrap();
        assert!(std::fs::read_to_string(path(&folder)).unwrap().contains(r#""openConversation": "abc123""#));
        assert_eq!(read(&folder, Platform::Linux).open_conversation, "abc123");
    }

    #[test]
    fn an_unreadable_file_gives_the_defaults() {
        let folder = folder();
        std::fs::write(path(&folder), "not json").unwrap();
        assert_eq!(read(&folder, Platform::Mac), Settings::defaults(Platform::Mac));
        std::fs::write(path(&folder), r#"{"traySHow": true, "trayShow": "yes"}"#).unwrap();
        assert_eq!(read(&folder, Platform::Mac), Settings::defaults(Platform::Mac), "a wrong type is no setting");
    }

    #[test]
    fn noise_suppression_reads_linuxs_values() {
        for (key, choice) in [("macos", NoiseSuppression::System), ("rnnoise", NoiseSuppression::RnNoise), ("webrtc", NoiseSuppression::WebRtc), ("off", NoiseSuppression::Off), ("platform", NoiseSuppression::Off), ("", NoiseSuppression::System)] {
            assert_eq!(NoiseSuppression::parse(key), choice, "{key}");
        }
        for choice in [NoiseSuppression::System, NoiseSuppression::RnNoise, NoiseSuppression::WebRtc, NoiseSuppression::Off] {
            assert_eq!(NoiseSuppression::parse(choice.key()), choice);
        }
    }
}
