//! What the palette learns (docs/palette.md, "The frecency store"): per entry, a score that grows by one with each use
//! and halves every 14 days, and when it was last used; per folded text typed, which entries were picked for it and
//! how often. Nothing else: no text that led nowhere, no content.
//!
//! It is kept on the device, in one JSON file private to its owner ([`FileStore`]) written through a temporary file and a rename, so a
//! crash leaves the old file or the new one, never half of one. A file that cannot be read is set aside and the store
//! starts empty: losing an order is harmless. The decay is computed when read, so no timer runs.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The score halves in this time.
pub const HALF_LIFE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// At most this many entries are kept, the least recently used dropped first.
pub const MAX_ENTRIES: usize = 500;
/// At most this many typed texts are kept, the least recently used dropped first.
pub const MAX_QUERIES: usize = 1000;
/// A typed text is kept to this many characters.
pub const MAX_QUERY_CHARS: usize = 64;
/// Per typed text, at most this many entries picked for it.
const MAX_PICKS_PER_QUERY: usize = 5;
/// An entry picked this often for a text, and more than any other, goes first for it.
pub const LEARNED_AFTER: u32 = 2;
/// The file's format.
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Use {
    /// The score at `last`.
    score: f64,
    /// Seconds since the epoch.
    last: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Picks {
    last: u64,
    /// The entries picked for the text, with how often.
    ids: Vec<(String, u32)>,
}

/// What has been learned, in memory.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    entries: HashMap<String, Use>,
    #[serde(default)]
    queries: HashMap<String, Picks>,
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn key(text: &str) -> String {
    text.chars().take(MAX_QUERY_CHARS).collect()
}

impl Store {
    pub fn new() -> Self {
        Store { version: VERSION, ..Store::default() }
    }

    /// How much `id` is used, decayed to `now`: 0 for one never used.
    pub fn frecency(&self, id: &str, now: SystemTime) -> f64 {
        self.entries.get(id).map_or(0.0, |used| decayed(*used, seconds(now)))
    }

    /// When `id` was last used.
    pub fn last_used(&self, id: &str) -> Option<SystemTime> {
        self.entries.get(id).map(|used| UNIX_EPOCH + Duration::from_secs(used.last))
    }

    /// The entry learned for a folded text: picked for it at least [`LEARNED_AFTER`] times, and more than any other.
    pub fn learned(&self, text: &str) -> Option<&str> {
        let picks = self.queries.get(&key(text))?;
        let mut counts: Vec<&(String, u32)> = picks.ids.iter().collect();
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let (id, count) = counts.first()?;
        let ahead = counts.get(1).is_none_or(|(_, second)| count > second);
        (*count >= LEARNED_AFTER && ahead).then_some(id.as_str())
    }

    /// The entries used, most recent first.
    pub fn recent(&self) -> Vec<&str> {
        let mut used: Vec<(&String, &Use)> = self.entries.iter().collect();
        used.sort_by(|left, right| right.1.last.cmp(&left.1.last).then(left.0.cmp(right.0)));
        used.into_iter().map(|(id, _)| id.as_str()).collect()
    }

    /// `id` was used now: a place opened from anywhere, a command run.
    pub fn used(&mut self, id: &str, now: SystemTime) {
        let now = seconds(now);
        let score = self.entries.get(id).map_or(0.0, |used| decayed(*used, now)) + 1.0;
        self.entries.insert(id.to_string(), Use { score, last: now });
        self.trim();
    }

    /// `id` was picked from the palette for the folded `text`: used, and learned for the text.
    pub fn picked(&mut self, id: &str, text: &str, now: SystemTime) {
        self.used(id, now);
        self.learn(id, text, now);
    }

    /// Learns `id` for the folded `text` alone, where its use is counted elsewhere (a place opened counts itself).
    pub fn learn(&mut self, id: &str, text: &str, now: SystemTime) {
        let text = key(text);
        if text.is_empty() {
            return;
        }
        let last = seconds(now);
        let picks = self.queries.entry(text).or_insert(Picks { last, ids: Vec::new() });
        picks.last = last;
        match picks.ids.iter_mut().find(|(picked, _)| picked == id) {
            Some((_, count)) => *count += 1,
            None => {
                if picks.ids.len() >= MAX_PICKS_PER_QUERY {
                    // The least picked makes room.
                    if let Some(least) = picks.ids.iter().enumerate().min_by_key(|(_, (_, count))| *count).map(|(index, _)| index) {
                        picks.ids.remove(least);
                    }
                }
                picks.ids.push((id.to_string(), 1));
            }
        }
        self.trim();
    }

    /// Forgets `id`: its use and every pick of it.
    pub fn forget(&mut self, id: &str) {
        self.retain(|kept| kept != id);
    }

    /// Forgets everything.
    pub fn forget_all(&mut self) {
        self.entries.clear();
        self.queries.clear();
    }

    /// Keeps only the entries `keep` says to: the places of an account that left are dropped.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.entries.retain(|id, _| keep(id));
        for picks in self.queries.values_mut() {
            picks.ids.retain(|(id, _)| keep(id));
        }
        self.queries.retain(|_, picks| !picks.ids.is_empty());
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.queries.is_empty()
    }

    fn trim(&mut self) {
        if self.entries.len() > MAX_ENTRIES {
            let mut by_age: Vec<(String, u64)> = self.entries.iter().map(|(id, used)| (id.clone(), used.last)).collect();
            by_age.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
            for (id, _) in by_age.into_iter().take(self.entries.len() - MAX_ENTRIES) {
                self.entries.remove(&id);
            }
        }
        if self.queries.len() > MAX_QUERIES {
            let mut by_age: Vec<(String, u64)> = self.queries.iter().map(|(text, picks)| (text.clone(), picks.last)).collect();
            by_age.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
            for (text, _) in by_age.into_iter().take(self.queries.len() - MAX_QUERIES) {
                self.queries.remove(&text);
            }
        }
    }

    /// The store as its file's bytes.
    pub fn to_json(&self) -> Vec<u8> {
        let mut store = self.clone();
        store.version = VERSION;
        serde_json::to_vec(&store).unwrap_or_default()
    }

    /// A store from its file's bytes, or `None` where they are not one this version reads.
    pub fn from_json(bytes: &[u8]) -> Option<Self> {
        let store: Store = serde_json::from_slice(bytes).ok()?;
        (store.version == VERSION).then_some(store)
    }
}

fn decayed(used: Use, now: u64) -> f64 {
    let elapsed = now.saturating_sub(used.last) as f64;
    used.score * 0.5f64.powf(elapsed / HALF_LIFE.as_secs_f64())
}

/// The store kept in a file the app names.
#[derive(Debug)]
pub struct FileStore {
    path: PathBuf,
    store: Store,
    dirty: bool,
}

impl FileStore {
    /// Reads the file at `path`; a missing one is an empty store, and one that cannot be read is set aside (renamed
    /// with `.unreadable` added) and the store starts empty.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let store = match std::fs::read(&path) {
            Ok(bytes) => Store::from_json(&bytes).unwrap_or_else(|| {
                let _ = std::fs::rename(&path, set_aside(&path));
                Store::new()
            }),
            Err(_) => Store::new(),
        };
        FileStore { path, store, dirty: false }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Changes the store; it is written at the next [`FileStore::save`].
    pub fn change(&mut self, change: impl FnOnce(&mut Store)) {
        change(&mut self.store);
        self.dirty = true;
    }

    /// Whether there is something to write.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Writes the store if it changed: to a temporary file beside it, synced, then renamed over it.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = temporary(&self.path);
        {
            use std::io::Write;
            let mut file = private_file(&temporary)?;
            file.write_all(&self.store.to_json())?;
            file.sync_all()?;
        }
        std::fs::rename(&temporary, &self.path)?;
        self.dirty = false;
        Ok(())
    }
}

/// A new file only its owner reads: what was typed and picked is the person's own.
#[cfg(unix)]
fn private_file(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)
}

#[cfg(not(unix))]
fn private_file(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::create(path)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

fn temporary(path: &Path) -> PathBuf {
    with_suffix(path, ".tmp")
}

fn set_aside(path: &Path) -> PathBuf {
    with_suffix(path, ".unreadable")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(days: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + days * 24 * 60 * 60)
    }

    #[test]
    fn the_score_grows_with_use_and_halves_every_fourteen_days() {
        let mut store = Store::new();
        store.used("a", at(0));
        store.used("a", at(0));
        assert!((store.frecency("a", at(0)) - 2.0).abs() < 1e-9);
        assert!((store.frecency("a", at(14)) - 1.0).abs() < 1e-9);
        assert!((store.frecency("a", at(28)) - 0.5).abs() < 1e-9);
        store.used("a", at(14));
        assert!((store.frecency("a", at(14)) - 2.0).abs() < 1e-9, "decayed to one, then one more");
        assert_eq!(store.frecency("never", at(0)), 0.0);
        assert_eq!(store.last_used("a"), Some(at(14)));
    }

    #[test]
    fn a_pick_is_learned_after_two_and_when_ahead() {
        let mut store = Store::new();
        store.picked("design", "d", at(0));
        assert_eq!(store.learned("d"), None, "once is not a habit");
        store.picked("design", "d", at(1));
        assert_eq!(store.learned("d"), Some("design"));
        store.picked("dora", "d", at(2));
        store.picked("dora", "d", at(3));
        assert_eq!(store.learned("d"), None, "a tie learns nothing");
        store.picked("dora", "d", at(4));
        assert_eq!(store.learned("d"), Some("dora"));
        assert_eq!(store.learned(""), None);
    }

    #[test]
    fn forgetting() {
        let mut store = Store::new();
        store.picked("conv:one:a", "a", at(0));
        store.picked("conv:one:a", "a", at(0));
        store.picked("conv:two:b", "b", at(0));
        store.forget("conv:one:a");
        assert_eq!(store.learned("a"), None);
        assert_eq!(store.recent(), ["conv:two:b"]);
        store.picked("conv:one:a", "a", at(1));
        store.retain(|id| !id.starts_with("conv:one:"));
        assert_eq!(store.recent(), ["conv:two:b"], "an account's places dropped");
        store.forget_all();
        assert!(store.is_empty());
    }

    #[test]
    fn the_limits_drop_the_oldest() {
        let mut store = Store::new();
        for index in 0..MAX_ENTRIES + 20 {
            store.used(&format!("e{index}"), UNIX_EPOCH + Duration::from_secs(1_000 + index as u64));
        }
        assert_eq!(store.entries.len(), MAX_ENTRIES);
        assert!(store.last_used("e0").is_none() && store.last_used("e19").is_none());
        assert!(store.last_used("e20").is_some());
        for index in 0..MAX_QUERIES + 5 {
            store.picked("x", &format!("q{index}"), UNIX_EPOCH + Duration::from_secs(10_000 + index as u64));
        }
        assert_eq!(store.queries.len(), MAX_QUERIES);
        assert!(!store.queries.contains_key("q0"));
        let long = "a".repeat(100);
        store.picked("x", &long, at(5));
        store.picked("x", &long, at(5));
        assert_eq!(store.learned(&long), Some("x"));
        assert!(store.queries.keys().all(|text| text.chars().count() <= MAX_QUERY_CHARS));
        for index in 0..8 {
            store.picked(&format!("id{index}"), "many", at(6));
        }
        assert_eq!(store.queries["many"].ids.len(), MAX_PICKS_PER_QUERY);
    }

    #[test]
    fn the_file_is_written_whole_and_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data").join("quickpick.json");
        let mut file = FileStore::open(&path);
        assert!(file.store().is_empty());
        file.save().unwrap();
        assert!(!path.exists(), "nothing written while nothing changed");
        file.change(|store| store.picked("design", "d", at(0)));
        assert!(file.is_dirty());
        file.save().unwrap();
        assert!(!file.is_dirty());
        assert!(!temporary(&path).exists(), "the temporary file was renamed over it");
        let again = FileStore::open(&path);
        assert_eq!(again.store(), file.store());
        assert_eq!(again.store().last_used("design"), Some(at(0)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "private to its owner");
        }
    }

    #[test]
    fn an_unreadable_file_is_set_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("quickpick.json");
        std::fs::write(&path, b"{ not json").unwrap();
        let file = FileStore::open(&path);
        assert!(file.store().is_empty());
        assert!(!path.exists());
        assert_eq!(std::fs::read(set_aside(&path)).unwrap(), b"{ not json");
        std::fs::write(&path, br#"{"version": 99}"#).unwrap();
        assert!(FileStore::open(&path).store().is_empty(), "a later version's file is not read");
    }
}
