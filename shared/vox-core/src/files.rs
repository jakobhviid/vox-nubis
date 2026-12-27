//! The files kept for the account, in folders the platform gives ([`Paths`]): the account (never its credential, which
//! is the platform's [`crate::account::CredentialStore`]), and its state, which goes through one door here.
//!
//! **The account's state is in its database** where the platform gives one ([`AccountFiles::with_disk`], SQLite in
//! `vox-disk`; docs/store.md, 6): per account a file that must survive (drafts, the outbox, call layouts, the manual
//! order, the messages scheduled here) and one that may go (the cached list, the conversations' runs of messages, the
//! places they were left at, the offline search's index). The first time an account's database is used in a run it
//! is opened, today's files are moved into it ([`crate::migration`]), and what it holds is read back; only then are
//! those files renamed (`.migrated`), so a version before the database finds none of them, and none of its outbox
//! is sent twice. **Where the database cannot be used** (it would not open, the migration failed, a later version's
//! file), the run keeps to the files as 2.0 kept them, says so in the log and nothing else, and tries the database
//! again at the next start.
//!
//! **The files** are written whole to a temporary name and renamed into place, so a crash mid-write leaves the old
//! file, and are private to their owner (folders 0700, files 0600), as drafts, the outbox and the cache hold message
//! text. On Linux the folders are the XDG ones (`$XDG_CONFIG_HOME/vox-nubis` and the rest); on the Mac, the app's
//! container.

use crate::account::Account;
use crate::drafts::{Draft, DraftStore};
use crate::reading_place::ReadingPlace;
use crate::send_later::Waiting;
use crate::store::disk::{CachedMessage, Disk, Row, Table, Write};
use crate::store::AccountKey;
use crate::timeline::{CachedRun, Outgoing};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use talk_api::chat::Message;
use talk_api::conversations::Conversation;

/// The version of a conversation's cached timeline file: its runs ([`CachedRun`]). A cache of another version is
/// dropped, and one from before there were versions (a list of the newest messages) is read as the newest run.
pub const TIMELINE_CACHE_VERSION: u32 = 2;

/// How long a conversation's cached messages are kept after it was last open (D14): 90 days.
pub const CACHE_KEPT_FOR: i64 = 90 * 86_400;

/// A conversation's cached timeline as it is read.
#[derive(Deserialize)]
struct TimelineCache {
    version: u32,
    runs: Vec<CachedRun>,
}

/// A conversation's cached timeline as it is written: compact, as nobody reads it but the app.
#[derive(Serialize)]
struct TimelineCacheOut<'a> {
    version: u32,
    runs: &'a [CachedRun],
}

/// The bytes of a conversation's cached timeline file, which also tell whether the runs changed since they were
/// last kept.
pub fn timeline_cache(runs: &[CachedRun]) -> Vec<u8> {
    serde_json::to_vec(&TimelineCacheOut { version: TIMELINE_CACHE_VERSION, runs }).expect("serialisable")
}

/// A cached timeline as it may be read: this version's, or the newest messages alone, as the cache kept them before.
#[derive(Deserialize)]
#[serde(untagged)]
enum TimelineCacheFile {
    Versioned(TimelineCache),
    Newest(Vec<talk_api::chat::Message>),
}

/// A cached timeline file's runs: nothing where it is of another version or cannot be read.
pub(crate) fn read_timeline_file(path: &Path) -> Option<Vec<CachedRun>> {
    match read_json::<TimelineCacheFile>(path)? {
        TimelineCacheFile::Versioned(cache) if cache.version == TIMELINE_CACHE_VERSION => Some(cache.runs),
        TimelineCacheFile::Newest(messages) if !messages.is_empty() => {
            // The newest run as the cache kept it before it kept several; how far down it held all is not known.
            let from = messages.iter().map(|message| message.id).min().unwrap_or(i64::MAX);
            Some(vec![CachedRun { from, to: i64::MAX, messages }])
        }
        _ => None,
    }
}

/// A run's stretch as the database keeps it, beside its messages.
#[derive(Serialize, Deserialize)]
struct Stretch {
    from: i64,
    to: i64,
}

/// A conversation's runs as the database writes them: the stretches, and each message once with its words.
pub fn timeline_write(token: &str, runs: &[CachedRun], opened: i64) -> Write {
    let stretches = runs.iter().map(|run| Row::new(token, run.from, serde_json::to_string(&Stretch { from: run.from, to: run.to }).expect("serialisable"))).collect();
    let mut messages: Vec<CachedMessage> = runs
        .iter()
        .flat_map(|run| run.messages.iter())
        .map(|message| CachedMessage { id: message.id, row: serde_json::to_string(message).expect("serialisable"), words: crate::palette::messages::indexed_words(message) })
        .collect();
    messages.sort_by_key(|message| message.id);
    messages.dedup_by_key(|message| message.id);
    Write::Timeline { token: token.to_string(), runs: stretches, messages, opened }
}

/// Where the account's files go, as the platform has them: settings-like files (`config`), what must survive (`data`),
/// and what may go (`cache`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Paths {
    /// The three under one folder (`config`, `data`, `cache`): for tests, and a platform with one folder of its own.
    pub fn under(root: &Path) -> Self {
        Self { config: root.join("config"), data: root.join("data"), cache: root.join("cache") }
    }

    /// An account's folder in the data folder, where its state file is (`state.sqlite3`).
    pub fn account_data(&self, account: &str) -> PathBuf {
        self.data.join(folder_name(account))
    }

    /// An account's folder in the cache folder, where its cache file is (`cache.sqlite3`).
    pub fn account_cache(&self, account: &str) -> PathBuf {
        self.cache.join(folder_name(account))
    }
}

/// A name made safe for a file or folder: letters, digits, `-`, `_` and `.` stay, anything else is `_`.
pub fn folder_name(text: &str) -> String {
    text.chars().map(|character| if character.is_ascii_alphanumeric() || "-_.".contains(character) { character } else { '_' }).collect()
}

/// Reads a JSON file; `None` when it is missing or unreadable.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Writes a JSON file whole, privately ([module docs](self)).
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    write_file(path, &serde_json::to_vec_pretty(value).expect("serialisable"))
}

/// Writes a file whole, privately ([module docs](self)).
fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        private_folder(parent)?;
    }
    // A name of this write's own: two writes of one file at once (from two threads) never share a half-written file.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let write = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = path.with_extension(format!("partial-{}-{write}", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let mut file = private_file(&temporary)?;
    if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

/// Held while the accounts' list is read, changed and written again, so two changes at once (the Mac's bridge
/// saves from its runtime and from the main thread) never drop one another's account.
static ACCOUNTS_FILE: Mutex<()> = Mutex::new(());

/// Makes a folder and those above it, private to their owner (0700), for a file that holds the account's state.
#[cfg(unix)]
pub fn private_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    // A folder made before (by an earlier version) is made private too.
    let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700));
    Ok(())
}

#[cfg(not(unix))]
pub fn private_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)
}

#[cfg(unix)]
fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

#[cfg(not(unix))]
fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path)
}

/// The database the platform gave, and how each account's went in this run: ready, or kept to the files.
struct Database {
    disk: Arc<dyn Disk>,
    accounts: Mutex<HashMap<String, bool>>,
}

/// The account's files under the platform's [`Paths`], and its database where the platform gives one.
#[derive(Clone)]
pub struct AccountFiles {
    paths: Paths,
    database: Option<Arc<Database>>,
}

impl std::fmt::Debug for AccountFiles {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AccountFiles").field("paths", &self.paths).field("database", &self.database.is_some()).finish()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl AccountFiles {
    /// The account's files alone, as 2.0 kept them: tests, and the contract tests against the lab.
    pub fn new(paths: Paths) -> Self {
        Self { paths, database: None }
    }

    /// The account's state in `disk` ([module docs](self)), the files only where it cannot be used.
    pub fn with_disk(paths: Paths, disk: Arc<dyn Disk>) -> Self {
        Self { paths, database: Some(Arc::new(Database { disk, accounts: Mutex::default() })) }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// The first account signed in (the one 2.x kept), while one is.
    pub fn account(&self) -> Option<Account> {
        self.accounts().into_iter().next()
    }

    /// Every account signed in, in the order they signed in (docs/store.md, 9): `accounts.json`, or 2.x's one
    /// `account.json` where there is no list yet.
    pub fn accounts(&self) -> Vec<Account> {
        read_json(&self.paths.config.join("accounts.json")).unwrap_or_else(|| read_json(&self.paths.config.join("account.json")).into_iter().collect())
    }

    /// Keeps `account`: in place of the one kept with its key (a certificate trusted, its name changed), or after the
    /// others. The first account is kept in `account.json` too, so 2.x, gone back to, still finds it.
    pub fn save_account(&self, account: &Account) -> std::io::Result<()> {
        let _held = locked(&ACCOUNTS_FILE);
        let mut accounts = self.accounts();
        match accounts.iter_mut().find(|kept| kept.key() == account.key()) {
            Some(kept) => *kept = account.clone(),
            None => accounts.push(account.clone()),
        }
        self.keep_accounts(&accounts)
    }

    fn keep_accounts(&self, accounts: &[Account]) -> std::io::Result<()> {
        match accounts.first() {
            Some(first) => {
                write_json(&self.paths.config.join("account.json"), first)?;
                write_json(&self.paths.config.join("accounts.json"), &accounts)
            }
            None => {
                let _ = std::fs::remove_file(self.paths.config.join("account.json"));
                let _ = std::fs::remove_file(self.paths.config.join("accounts.json"));
                Ok(())
            }
        }
    }

    /// The account's database, once it is ready for `account` in this run: opened, today's files moved in and read
    /// back ([`crate::migration`]). Done once per account and run, on the first use; never for an account that is
    /// not kept (signed out, or another's). `None`: the files, as 2.0 kept them.
    fn disk(&self, account: &str) -> Option<(&dyn Disk, AccountKey)> {
        let database = self.database.as_ref()?;
        let mut accounts = locked(&database.accounts);
        let key = AccountKey::from_kept(account);
        match accounts.get(account) {
            Some(true) => return Some((database.disk.as_ref(), key)),
            Some(false) => return None,
            None => {}
        }
        if !self.keeps(account) {
            return None;
        }
        let ready = match crate::migration::run(database.disk.as_ref(), self, &key) {
            Ok(moved) => {
                if moved.files > 0 {
                    log::info!("the account's state moved into its database: {} files ({} kept as they were)", moved.files, moved.left);
                }
                true
            }
            Err(error) => {
                log::warn!("the account's database is not used in this run, the files are: {error}");
                false
            }
        };
        accounts.insert(account.to_string(), ready);
        ready.then(|| (database.disk.as_ref(), key))
    }

    /// Whether `account`'s state is in its database in this run (opening it, and moving today's files in, if this is
    /// the first use).
    pub fn uses_database(&self, account: &str) -> bool {
        self.disk(account).is_some()
    }

    /// Writes a batch to the database; a failure is logged, as a file that could not be written is.
    fn write(disk: &dyn Disk, key: &AccountKey, batch: &[Write]) -> std::io::Result<()> {
        disk.write(key, batch).map_err(|error| std::io::Error::other(error.to_string()))
    }

    /// One row of a table, read: `None` where there is none, or it cannot be read.
    fn row<T: DeserializeOwned>(disk: &dyn Disk, key: &AccountKey, table: Table, token: &str) -> Option<T> {
        match disk.rows_of(key, table, token) {
            Ok(rows) => rows.into_iter().next().and_then(|row| serde_json::from_str(&row.row).ok()),
            Err(error) => {
                log::warn!("reading the account's database failed: {error}");
                None
            }
        }
    }

    /// Signing out of the first account (the one 2.x kept): as [`AccountFiles::forget`].
    pub fn forget_account(&self, keep: &[&str]) -> std::io::Result<()> {
        match self.account() {
            Some(account) => self.forget(&account.key(), keep),
            None => self.forget_everything(keep),
        }
    }

    /// Signing out of account `key`: the account and everything kept for it go, its database pair first (closed,
    /// then deleted), then its folders in the data and cache folders. The other accounts and theirs stay. The last
    /// account takes the rest of the data and cache folders with it, but for what the data folder holds under the
    /// names in `keep`, which is the app's, not the account's.
    pub fn forget(&self, key: &str, keep: &[&str]) -> std::io::Result<()> {
        if let Some(database) = &self.database {
            if let Err(error) = database.disk.forget(&AccountKey::from_kept(key)) {
                log::error!("the account's database could not be deleted: {error}");
            }
            locked(&database.accounts).remove(key);
        }
        let others = {
            let _held = locked(&ACCOUNTS_FILE);
            let others: Vec<Account> = self.accounts().into_iter().filter(|kept| kept.key() != key).collect();
            if !others.is_empty() {
                self.keep_accounts(&others)?;
            }
            others
        };
        if others.is_empty() {
            return self.forget_everything(keep);
        }
        for folder in [self.paths.account_data(key), self.paths.account_cache(key)] {
            match std::fs::remove_dir_all(&folder) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// The last account went: every account's file, the cache folder, and the data folder but for `keep`.
    fn forget_everything(&self, keep: &[&str]) -> std::io::Result<()> {
        if let Some(database) = &self.database {
            locked(&database.accounts).clear();
        }
        let _ = std::fs::remove_file(self.paths.config.join("account.json"));
        let _ = std::fs::remove_file(self.paths.config.join("accounts.json"));
        let _ = std::fs::remove_dir_all(&self.paths.cache);
        let listing = match std::fs::read_dir(&self.paths.data) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            listing => listing?,
        };
        for entry in listing {
            let entry = entry?;
            if keep.iter().any(|kept| entry.file_name() == *kept) {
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

    /// A conversation's file of a kind, as 2.0 kept them: `<root>/<account>/<kind>/<token>.json`.
    pub(crate) fn conversation_file(&self, root: &Path, kind: &str, account: &str, token: &str) -> PathBuf {
        root.join(folder_name(account)).join(kind).join(format!("{}.json", folder_name(token)))
    }

    /// One of the account's own files in its data folder (the manual order, the messages scheduled here), for a run
    /// kept to the files.
    pub(crate) fn account_file(&self, account: &str, name: &str) -> PathBuf {
        self.paths.account_data(account).join(name)
    }

    /// Whether `account` is one of the accounts kept: what is cached for it is written only then, so a write that
    /// comes after signing out (a view closing as it happens) leaves nothing behind.
    fn keeps(&self, account: &str) -> bool {
        self.accounts().iter().any(|kept| kept.key() == account)
    }

    /// A conversation's runs of messages as last seen ([`crate::timeline::Timeline::cached_runs`]), to show at once
    /// while the server is asked (PRINCIPLES.md, 5: a cache, not a store; the server's answers replace it). Nothing
    /// when there is no cache, or it cannot be read.
    pub fn cached_timeline(&self, account: &str, token: &str) -> Vec<CachedRun> {
        let Some((disk, key)) = self.disk(account) else {
            return read_timeline_file(&self.conversation_file(&self.paths.cache, "timeline", account, token)).unwrap_or_default();
        };
        let read = || -> Result<Vec<CachedRun>, crate::store::disk::DiskError> {
            let stretches = disk.rows_of(&key, Table::Runs, token)?;
            let messages: Vec<Message> = disk.rows_of(&key, Table::Messages, token)?.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect();
            Ok(stretches
                .into_iter()
                .filter_map(|row| serde_json::from_str::<Stretch>(&row.row).ok())
                .map(|stretch| CachedRun {
                    from: stretch.from,
                    to: stretch.to,
                    messages: messages.iter().filter(|message| (stretch.from..=stretch.to).contains(&message.id)).cloned().collect(),
                })
                .filter(|run| !run.messages.is_empty())
                .collect())
        };
        read().unwrap_or_else(|error| {
            log::warn!("the conversation's cache was not read: {error}");
            Vec::new()
        })
    }

    /// Keeps a conversation's runs, only while the account is kept ([`AccountFiles::keeps`]). It was open now: its
    /// messages are kept another 90 days ([`CACHE_KEPT_FOR`]).
    pub fn cache_timeline(&self, account: &str, token: &str, runs: &[CachedRun]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        match self.disk(account) {
            Some((disk, key)) => Self::write(disk, &key, &[timeline_write(token, runs, crate::now_seconds())]),
            None => write_file(&self.conversation_file(&self.paths.cache, "timeline", account, token), &timeline_cache(runs)),
        }
    }

    /// The account's own picture as last fetched, for the sidebar's foot before the first connection (a start without
    /// the server). Kept in the account's cache folder, so it goes with the cache on signing out.
    pub fn own_picture(&self, account: &str) -> Option<Vec<u8>> {
        std::fs::read(self.paths.account_cache(account).join("own-picture")).ok()
    }

    /// Keeps the account's own picture, only while the account is kept ([`AccountFiles::keeps`]).
    pub fn keep_own_picture(&self, account: &str, bytes: &[u8]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        write_file(&self.paths.account_cache(account).join("own-picture"), bytes)
    }

    /// Where a conversation was left (`crate::reading_place`), kept with the cache, so it goes with it on signing
    /// out.
    pub fn reading_place(&self, account: &str, token: &str) -> Option<ReadingPlace> {
        match self.disk(account) {
            Some((disk, key)) => Self::row(disk, &key, Table::ReadingPlaces, token),
            None => read_json(&self.conversation_file(&self.paths.cache, "place", account, token)),
        }
    }

    /// Keeps a conversation's place, or forgets it (`None`); kept only while the account is.
    pub fn save_reading_place(&self, account: &str, token: &str, place: Option<ReadingPlace>) -> std::io::Result<()> {
        if let Some((disk, key)) = self.disk(account) {
            let write = match place {
                Some(place) => Write::Put { table: Table::ReadingPlaces, row: Row::new(token, 0, serde_json::to_string(&place).expect("serialisable")) },
                None => Write::Remove { table: Table::ReadingPlaces, token: token.to_string(), item: 0 },
            };
            return Self::write(disk, &key, &[write]);
        }
        let path = self.conversation_file(&self.paths.cache, "place", account, token);
        match place {
            Some(place) if self.keeps(account) => write_json(&path, &place),
            _ => match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    /// The layout a conversation's calls had last (`call_layout::Remembered`); the default before any.
    pub fn call_layout(&self, account: &str, token: &str) -> crate::call_layout::Remembered {
        match self.disk(account) {
            Some((disk, key)) => Self::row(disk, &key, Table::CallLayouts, token),
            None => read_json(&self.conversation_file(&self.paths.data, "call-layout", account, token)),
        }
        .unwrap_or_default()
    }

    pub fn save_call_layout(&self, account: &str, token: &str, layout: &crate::call_layout::Remembered) -> std::io::Result<()> {
        match self.disk(account) {
            Some((disk, key)) => {
                Self::write(disk, &key, &[Write::Put { table: Table::CallLayouts, row: Row::new(token, 0, serde_json::to_string(layout).expect("serialisable")) }])
            }
            None => write_json(&self.conversation_file(&self.paths.data, "call-layout", account, token), layout),
        }
    }

    /// The messages not yet confirmed in a conversation, as the timeline's outbox has them, in order.
    pub fn outbox(&self, account: &str, token: &str) -> Vec<Outgoing> {
        match self.disk(account) {
            Some((disk, key)) => match disk.rows_of(&key, Table::Intents, token) {
                Ok(rows) => rows.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect(),
                Err(error) => {
                    log::error!("the outbox was not read: {error}");
                    Vec::new()
                }
            },
            None => read_json(&self.conversation_file(&self.paths.data, "outbox", account, token)).unwrap_or_default(),
        }
    }

    /// Every conversation's outbox kept for the account, each in order: read back at a start and as it connects.
    pub fn outboxes(&self, account: &str) -> Vec<(String, Vec<Outgoing>)> {
        let mut outboxes: Vec<(String, Vec<Outgoing>)> = Vec::new();
        match self.disk(account) {
            Some((disk, key)) => match disk.rows(&key, Table::Intents) {
                Ok(rows) => {
                    for row in rows {
                        let Ok(outgoing) = serde_json::from_str::<Outgoing>(&row.row) else { continue };
                        match outboxes.iter_mut().find(|(token, _)| *token == row.token) {
                            Some((_, outbox)) => outbox.push(outgoing),
                            None => outboxes.push((row.token, vec![outgoing])),
                        }
                    }
                }
                Err(error) => log::error!("the outboxes were not read: {error}"),
            },
            None => {
                let folder = self.conversation_file(&self.paths.data, "outbox", account, "x").parent().map(Path::to_path_buf);
                let entries = folder.and_then(|folder| std::fs::read_dir(folder).ok());
                for entry in entries.into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                        continue;
                    }
                    let Some(token) = path.file_stem().and_then(|stem| stem.to_str()).map(str::to_string) else { continue };
                    let outbox: Vec<Outgoing> = read_json(&path).unwrap_or_default();
                    if !outbox.is_empty() {
                        outboxes.push((token, outbox));
                    }
                }
            }
        }
        outboxes
    }

    /// Keeps a conversation's outbox whole, in one transaction: on disk before each send (PRINCIPLES.md, 1).
    pub fn save_outbox(&self, account: &str, token: &str, outbox: &[Outgoing]) -> std::io::Result<()> {
        if let Some((disk, key)) = self.disk(account) {
            return Self::write(disk, &key, &[outbox_write(token, outbox)]);
        }
        let path = self.conversation_file(&self.paths.data, "outbox", account, token);
        if outbox.is_empty() {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        write_json(&path, &outbox)
    }

    /// The account's manual order of the conversation list (the sidebar's Manual order), as the person left it;
    /// `None` before it was ever kept here, when an app hands over the order it kept itself (Linux's `settings.json`,
    /// the Mac's defaults).
    pub fn manual_order(&self, account: &str) -> Option<Vec<String>> {
        match self.disk(account) {
            Some((disk, key)) => Self::row(disk, &key, Table::ManualOrder, ""),
            None => read_json(&self.account_file(account, MANUAL_ORDER_FILE)),
        }
    }

    pub fn set_manual_order(&self, account: &str, order: &[String]) -> std::io::Result<()> {
        match self.disk(account) {
            Some((disk, key)) => {
                Self::write(disk, &key, &[Write::Table { table: Table::ManualOrder, rows: vec![Row::new("", 0, serde_json::to_string(order).expect("serialisable"))] }])
            }
            None => write_json(&self.account_file(account, MANUAL_ORDER_FILE), &order),
        }
    }

    /// The messages scheduled here and not yet posted (`send_later::ScheduledHere`), as kept.
    pub fn scheduled_here(&self, account: &str) -> Vec<Waiting> {
        match self.disk(account) {
            Some((disk, key)) => match disk.rows(&key, Table::ScheduledHere) {
                Ok(rows) => rows.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect(),
                Err(error) => {
                    log::warn!("the messages scheduled here were not read: {error}");
                    Vec::new()
                }
            },
            None => read_json(&self.account_file(account, SCHEDULED_HERE_FILE)).unwrap_or_default(),
        }
    }

    pub fn save_scheduled_here(&self, account: &str, waiting: &[Waiting]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        match self.disk(account) {
            Some((disk, key)) => Self::write(disk, &key, &[scheduled_write(waiting)]),
            None => write_json(&self.account_file(account, SCHEDULED_HERE_FILE), &waiting),
        }
    }

    /// The conversation list as the server last listed it, for a start without the server (docs/store.md, 6.5):
    /// nothing in a run kept to the files.
    pub fn cached_list(&self, account: &str) -> Vec<Conversation> {
        let Some((disk, key)) = self.disk(account) else { return Vec::new() };
        match disk.rows(&key, Table::Conversations) {
            Ok(rows) => rows.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect(),
            Err(error) => {
                log::warn!("the cached list was not read: {error}");
                Vec::new()
            }
        }
    }

    /// Keeps the conversations listed that changed and drops those gone, in one batch, only while the account is
    /// kept: nothing in a run kept to the files.
    pub fn keep_list(&self, account: &str, listed: &[Conversation], gone: &[String]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        let Some((disk, key)) = self.disk(account) else { return Ok(()) };
        let mut batch: Vec<Write> = listed
            .iter()
            .map(|conversation| Write::Listed {
                row: Row::new(&conversation.token, 0, serde_json::to_string(conversation).expect("serialisable")),
                sensitive: conversation.is_sensitive,
            })
            .collect();
        batch.extend(gone.iter().map(|token| Write::Unlisted { token: token.clone() }));
        Self::write(disk, &key, &batch)
    }

    /// What was seen of each conversation's threads, kept while a reply is not seen (`store::read::Kept`, the
    /// `thread_seen` table): nothing in a run kept to the files, where it lasts the run.
    pub fn kept_reads(&self, account: &str) -> HashMap<String, crate::store::read::Kept> {
        let Some((disk, key)) = self.disk(account) else { return HashMap::new() };
        match disk.rows(&key, Table::ThreadSeen) {
            Ok(rows) => rows.into_iter().filter_map(|row| Some((row.token, serde_json::from_str(&row.row).ok()?))).collect(),
            Err(error) => {
                log::warn!("what was seen of the threads was not read: {error}");
                HashMap::new()
            }
        }
    }

    /// Keeps what changed of the read state and drops what is no longer kept, in one batch, only while the account is
    /// kept: nothing in a run kept to the files.
    pub fn keep_reads(&self, account: &str, changed: &[(String, crate::store::read::Kept)], gone: &[String]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        let Some((disk, key)) = self.disk(account) else { return Ok(()) };
        let mut batch: Vec<Write> = changed
            .iter()
            .map(|(token, kept)| Write::Put { table: Table::ThreadSeen, row: Row::new(token, 0, serde_json::to_string(kept).expect("serialisable")) })
            .collect();
        batch.extend(gone.iter().map(|token| Write::Remove { table: Table::ThreadSeen, token: token.clone(), item: 0 }));
        Self::write(disk, &key, &batch)
    }

    /// A conversation's threads as the server last listed them (`store::threads`, the `threads` table), for a view
    /// that wants them before the server answers: nothing in a run kept to the files.
    pub fn cached_threads(&self, account: &str, token: &str) -> Vec<talk_api::threads::ThreadInfo> {
        let Some((disk, key)) = self.disk(account) else { return Vec::new() };
        match disk.rows_of(&key, Table::Threads, token) {
            Ok(rows) => rows.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect(),
            Err(error) => {
                log::warn!("the threads were not read: {error}");
                Vec::new()
            }
        }
    }

    /// Keeps each conversation's threads as given, replacing what was kept of it, in one batch, only while the account
    /// is kept: nothing in a run kept to the files.
    pub fn keep_threads(&self, account: &str, threads: &[(String, Vec<talk_api::threads::ThreadInfo>)]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        let Some((disk, key)) = self.disk(account) else { return Ok(()) };
        let batch: Vec<Write> = threads
            .iter()
            .map(|(token, infos)| Write::Conversation {
                table: Table::Threads,
                token: token.clone(),
                rows: infos.iter().map(|info| Row::new(token, info.thread.id, serde_json::to_string(info).expect("serialisable"))).collect(),
            })
            .collect();
        Self::write(disk, &key, &batch)
    }

    /// A conversation's participants as last fetched (`store::participants`, the `participants` table), for its header
    /// and People page before the server answers: nothing in a run kept to the files.
    pub fn cached_participants(&self, account: &str, token: &str) -> Vec<talk_api::participants::Participant> {
        let Some((disk, key)) = self.disk(account) else { return Vec::new() };
        match disk.rows_of(&key, Table::Participants, token) {
            Ok(rows) => rows.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect(),
            Err(error) => {
                log::warn!("the participants were not read: {error}");
                Vec::new()
            }
        }
    }

    /// Keeps a conversation's participants as fetched, replacing what was kept of it, only while the account is kept:
    /// nothing in a run kept to the files.
    pub fn keep_participants(&self, account: &str, token: &str, people: &[talk_api::participants::Participant]) -> std::io::Result<()> {
        if !self.keeps(account) {
            return Ok(());
        }
        let Some((disk, key)) = self.disk(account) else { return Ok(()) };
        let rows = people.iter().map(|person| Row::new(token, person.attendee_id, serde_json::to_string(person).expect("serialisable"))).collect();
        Self::write(disk, &key, &[Write::Conversation { table: Table::Participants, token: token.to_string(), rows }])
    }

    /// The cached messages holding every word of `text` (`palette::messages::query_words`), newest first, by
    /// conversation: never a sensitive conversation's. Nothing in a run kept to the files.
    pub fn search_cached(&self, account: &str, text: &str, limit: usize) -> Vec<(String, Message)> {
        let words = crate::palette::messages::query_words(text);
        if words.is_empty() {
            return Vec::new();
        }
        let Some((disk, key)) = self.disk(account) else { return Vec::new() };
        match disk.search(&key, &words, limit) {
            Ok(rows) => rows.into_iter().filter_map(|row| Some((row.token, serde_json::from_str(&row.row).ok()?))).collect(),
            Err(error) => {
                log::warn!("the offline search failed: {error}");
                Vec::new()
            }
        }
    }
}

/// The file the manual order is kept in, in a run kept to the files.
pub(crate) const MANUAL_ORDER_FILE: &str = "manual-order.json";
/// The file the messages scheduled here are kept in, in a run kept to the files.
pub(crate) const SCHEDULED_HERE_FILE: &str = "scheduled-here.json";

/// A conversation's outbox as the database keeps it: each message under its place in the queue.
pub(crate) fn outbox_write(token: &str, outbox: &[Outgoing]) -> Write {
    let rows = outbox.iter().zip(0..).map(|(outgoing, place)| Row::new(token, place, serde_json::to_string(outgoing).expect("serialisable"))).collect();
    Write::Conversation { table: Table::Intents, token: token.to_string(), rows }
}

/// The messages scheduled here as the database keeps them.
pub(crate) fn scheduled_write(waiting: &[Waiting]) -> Write {
    let rows = waiting.iter().zip(0..).map(|(message, place)| Row::new(&message.token, place, serde_json::to_string(message).expect("serialisable"))).collect();
    Write::Table { table: Table::ScheduledHere, rows }
}

impl AccountFiles {
    /// Every draft kept for an account, by conversation: one read, for a list that shows them. In a run kept to the
    /// files a conversation is named by its file (a Talk token is kept as it is).
    pub fn drafts(&self, account: &str) -> HashMap<String, Draft> {
        if let Some((disk, key)) = self.disk(account) {
            return match disk.rows(&key, Table::Drafts) {
                Ok(rows) => rows.into_iter().filter_map(|row| Some((row.token, serde_json::from_str(&row.row).ok()?))).collect(),
                Err(error) => {
                    log::warn!("the drafts were not read: {error}");
                    HashMap::new()
                }
            };
        }
        let folder = self.conversation_file(&self.paths.data, "drafts", account, "x");
        let Some(entries) = folder.parent().and_then(|folder| std::fs::read_dir(folder).ok()) else { return Default::default() };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let token = path.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
                Some((token, read_json::<Draft>(&path)?))
            })
            .collect()
    }
}

impl DraftStore for AccountFiles {
    fn load(&self, account: &str, token: &str) -> Option<Draft> {
        match self.disk(account) {
            Some((disk, key)) => Self::row(disk, &key, Table::Drafts, token),
            None => read_json(&self.conversation_file(&self.paths.data, "drafts", account, token)),
        }
    }

    fn save(&self, account: &str, token: &str, draft: &Draft) {
        if let Some((disk, key)) = self.disk(account) {
            let write = if draft.is_empty() {
                Write::Remove { table: Table::Drafts, token: token.to_string(), item: 0 }
            } else {
                Write::Put { table: Table::Drafts, row: Row::new(token, 0, serde_json::to_string(draft).expect("serialisable")) }
            };
            if let Err(error) = Self::write(disk, &key, &[write]) {
                log::error!("a draft was not kept: {error}");
            }
            return;
        }
        let path = self.conversation_file(&self.paths.data, "drafts", account, token);
        if draft.is_empty() {
            let _ = std::fs::remove_file(path);
        } else {
            let _ = write_json(&path, draft);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vox-core-files-{}", crate::new_reference_id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }


    fn message(id: i64) -> talk_api::chat::Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "abc", "actorType": "users", "actorId": "alice", "timestamp": id, "messageType": "comment", "message": "cached"
        }))
        .unwrap()
    }

    /// Files with an account kept, and its key.
    fn signed_in() -> (PathBuf, AccountFiles, String) {
        let root = folder();
        let files = AccountFiles::new(Paths::under(&root));
        let account = Account { server: "https://cloud.example.com/".into(), login_name: "alice".into(), user_id: "alice".into(), ..Default::default() };
        files.save_account(&account).unwrap();
        (root, files, account.key())
    }

    #[test]
    fn the_cache_keeps_runs_and_reads_or_drops_what_came_before() {
        let (root, files, key) = signed_in();
        assert!(files.cached_timeline(&key, "abc").is_empty());
        let runs = [CachedRun { from: 1, to: 3, messages: vec![message(1), message(3)] }, CachedRun { from: 10, to: i64::MAX, messages: vec![message(10)] }];
        files.cache_timeline(&key, "abc", &runs).unwrap();
        let read = files.cached_timeline(&key, "abc");
        assert_eq!(read.iter().map(|run| (run.from, run.to, run.messages.len())).collect::<Vec<_>>(), vec![(1, 3, 2), (10, i64::MAX, 1)]);
        let path = files.conversation_file(&root.join("cache"), "timeline", &key, "abc");
        assert!(!std::fs::read_to_string(&path).unwrap().contains('\n'), "compact");

        // The cache as it was before it kept several runs (develop's, a list of the newest messages): the newest run.
        std::fs::write(&path, serde_json::to_vec_pretty(&vec![message(40), message(42)]).unwrap()).unwrap();
        let read = files.cached_timeline(&key, "abc");
        assert_eq!(read.iter().map(|run| (run.from, run.to, run.messages.len())).collect::<Vec<_>>(), vec![(40, i64::MAX, 2)]);
        // Another version, an empty list, or anything else: nothing, and no crash.
        for unreadable in [r#"{"version": 3, "runs": []}"#, "[]", "{", "\"text\"", r#"{"version": 2, "runs": [{"from": "a"}]}"#, ""] {
            std::fs::write(&path, unreadable).unwrap();
            assert!(files.cached_timeline(&key, "abc").is_empty(), "{unreadable}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn accounts_saved_at_once_from_several_threads_are_all_kept() {
        let root = folder();
        let files = AccountFiles::new(Paths::under(&root));
        let saving: Vec<_> = (0..8)
            .map(|index| {
                let files = files.clone();
                std::thread::spawn(move || {
                    let account = Account { server: format!("https://cloud{index}.example.com/"), login_name: "ann".into(), user_id: "ann".into(), ..Default::default() };
                    files.save_account(&account).unwrap();
                })
            })
            .collect();
        for thread in saving {
            thread.join().unwrap();
        }
        assert_eq!(files.accounts().len(), 8);
        let left: Vec<String> = std::fs::read_dir(root.join("config")).unwrap().filter_map(|entry| entry.ok()?.file_name().into_string().ok()).filter(|name| name.contains("partial")).collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn nothing_is_cached_for_an_account_not_kept() {
        let (root, files, key) = signed_in();
        files.forget_account(&[]).unwrap();
        // A view closing just after signing out writes its cache and its place: nothing is left behind.
        files.cache_timeline(&key, "abc", &[CachedRun { from: 1, to: 1, messages: vec![message(1)] }]).unwrap();
        files.save_reading_place(&key, "abc", Some(ReadingPlace { message_id: 1, offset: 0.0 })).unwrap();
        assert!(!root.join("cache").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn keeps_the_own_picture_for_a_start_without_the_server_and_forgets_it() {
        let (root, files, key) = signed_in();
        assert_eq!(files.own_picture(&key), None);
        files.keep_own_picture(&key, b"png").unwrap();
        assert_eq!(files.own_picture(&key).as_deref(), Some(&b"png"[..]));
        files.forget_account(&[]).unwrap();
        assert_eq!(files.own_picture(&key), None);
        // Fetched just after signing out: nothing is left behind.
        files.keep_own_picture(&key, b"png").unwrap();
        assert!(!root.join("cache").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn keeps_a_conversations_place() {
        let (root, files, key) = signed_in();
        let place = ReadingPlace { message_id: 42, offset: -12.5 };
        files.save_reading_place(&key, "abc", Some(place)).unwrap();
        assert_eq!(files.reading_place(&key, "abc"), Some(place));
        assert_eq!(files.reading_place(&key, "def"), None);
        files.save_reading_place(&key, "abc", None).unwrap();
        files.save_reading_place(&key, "abc", None).unwrap();
        assert_eq!(files.reading_place(&key, "abc"), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn keeps_each_conversations_call_layout() {
        let root = folder();
        let files = AccountFiles::new(Paths::under(&root));
        use crate::call_layout::{LayoutChoice, Remembered};
        assert_eq!(files.call_layout("alice@cloud", "abc"), Remembered::default());
        let speaker = Remembered { layout: LayoutChoice::Speaker, hide_without_video: true };
        files.save_call_layout("alice@cloud", "abc", &speaker).unwrap();
        assert_eq!(files.call_layout("alice@cloud", "abc"), speaker);
        assert_eq!(files.call_layout("alice@cloud", "other"), Remembered::default(), "per conversation");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn keeps_the_account_drafts_outbox_and_cache_and_forgets_them() {
        let root = folder();
        let files = AccountFiles::new(Paths::under(&root));
        assert!(files.account().is_none());
        let account = Account { server: "https://cloud.example.com/".into(), login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), ..Default::default() };
        files.save_account(&account).unwrap();
        assert_eq!(files.account(), Some(account.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(root.join("config/account.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let key = account.key();
        files.save(&key, "abc/../x", &Draft { text: "half".into(), reply_to: Some(3), reply_label: Some("Bob: the plan".into()), reply_from: None, mentions: Vec::new() });
        files.save(&key, "token1", &Draft { text: "later".into(), ..Default::default() });
        let drafts = files.drafts(&key);
        assert_eq!(drafts.get("token1").map(|draft| draft.text.as_str()), Some("later"), "listed by token");
        assert_eq!(drafts.len(), 2);
        files.save(&key, "token1", &Draft::default());
        assert_eq!(DraftStore::load(&files, &key, "abc/../x").unwrap().reply_to, Some(3));
        let pending = crate::store::NewMessage::new(crate::timeline::OutgoingContent::Text("pending".into()), None, None, None);
        files.save_outbox(&key, "abc", &[pending.outgoing(&crate::store::IntentState::Waiting)]).unwrap();
        assert_eq!(files.outbox(&key, "abc").len(), 1);
        files.save_outbox(&key, "abc", &[]).unwrap();
        assert!(files.outbox(&key, "abc").is_empty());

        files.cache_timeline(&key, "abc", &[CachedRun { from: 1, to: i64::MAX, messages: vec![message(1)] }]).unwrap();
        assert_eq!(files.cached_timeline(&key, "abc").len(), 1);
        files.save_reading_place(&key, "abc", Some(ReadingPlace { message_id: 1, offset: 4.0 })).unwrap();

        std::fs::create_dir_all(root.join("data/icons")).unwrap();
        std::fs::write(root.join("data/icons/kept.svg"), "<svg/>").unwrap();
        files.forget_account(&["icons"]).unwrap();
        assert!(files.cached_timeline(&key, "abc").is_empty());
        assert_eq!(files.reading_place(&key, "abc"), None, "signing out forgets the place");
        assert!(files.account().is_none());
        assert!(DraftStore::load(&files, &key, "abc/../x").is_none());
        let left: Vec<_> = std::fs::read_dir(root.join("data")).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["icons"], "what the app keeps there stays");
        let _ = std::fs::remove_dir_all(root);
    }
}
