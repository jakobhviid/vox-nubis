//! The files Vox Nubis keeps, under the XDG folders (`$XDG_CONFIG_HOME/vox-nubis`, `$XDG_DATA_HOME/vox-nubis`,
//! `$XDG_CACHE_HOME/vox-nubis`): the account's, which the core keeps in the folders Linux gives it, its state in its
//! database (`vox_core::files`, `vox_disk`), and the app's own settings, the app icon's copy and the folders the
//! window uses.

use std::path::{Path, PathBuf};
use vox_core::account::Account;
use vox_core::drafts::{Draft, DraftStore};
use vox_core::files::{AccountFiles, Paths};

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

/// What the data folder keeps when its last account goes: the app's, not an account's (the app icon's copy, what Go
/// To learned, the ringtones imported).
pub const APP_FILES: [&str; 3] = [ICONS, vox_core::palette::STORE_FILE, vox_core::ringtones::IMPORTED_FOLDER];

fn xdg(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback))
}

/// The app's settings, as the Preferences show them: the core's, which the Mac's Settings share (`vox_core::settings`).
pub use vox_core::settings::Settings;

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

    /// The account's files, its state in its database (`vox_disk`, under the XDG data and cache folders), the files
    /// only where that cannot be used (`vox_core::files`).
    fn with_paths(paths: Paths) -> Self {
        let disk = std::sync::Arc::new(vox_disk::SqliteDisk::new(paths.clone()));
        Self { files: AccountFiles::with_disk(paths, disk), drafts: Default::default() }
    }

    fn paths(&self) -> &Paths {
        self.files.paths()
    }

    /// The account's files, as the core keeps them.
    pub fn files(&self) -> &AccountFiles {
        &self.files
    }

    /// Every account kept, in the order they were added (`AccountFiles::accounts`).
    pub fn accounts(&self) -> Vec<Account> {
        self.files.accounts()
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
        self.files.forget_account(&APP_FILES)
    }

    /// One account removed beside others (`AccountDriver::remove`, which deletes its files): its drafts read so far go
    /// from memory too.
    pub fn forget_drafts(&self, account: &str) {
        self.drafts.lock().expect("not poisoned").remove(account);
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
        vox_core::settings::read(&self.paths().config, vox_core::settings_rows::Platform::Linux)
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        vox_core::settings::write(&self.paths().config, settings)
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
    /// The app's data folder (`$XDG_DATA_HOME/vox-nubis`), where the imported ringtone is kept
    /// (`vox_core::ringtones::imported`).
    pub fn data_folder(&self) -> PathBuf {
        self.paths().data.clone()
    }

    pub fn cache_folder(&self, name: &str) -> PathBuf {
        self.paths().cache.join(name)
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
    use vox_core::product::AppIcon;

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
        assert!(folder.path().join("data/alice_cloud.example.com/state.sqlite3").is_file(), "drafts are in the account's database");
        assert!(!folder.path().join("data/alice_cloud.example.com/drafts/abc.json").exists());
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
