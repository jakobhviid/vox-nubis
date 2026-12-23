//! The files kept for the account, in folders the platform gives ([`Paths`]): the account (never its credential, which
//! is the platform's [`crate::account::CredentialStore`]), drafts and the outbox per conversation, so nothing typed is
//! lost through a crash (PRINCIPLES.md, 1), each conversation's call layout, and a cache of its newest messages. On
//! Linux the folders are the XDG ones (`$XDG_CONFIG_HOME/vox-nubis` and the rest); on the Mac, the app's container.
//!
//! Files are written whole to a temporary name and renamed into place, so a crash mid-write leaves the old file, and
//! are private to their owner (folders 0700, files 0600), as drafts, the outbox and the cache hold message text.

use crate::account::Account;
use crate::drafts::{Draft, DraftStore};
use crate::timeline::Outgoing;
use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};

/// How many of a conversation's newest messages the cache keeps.
pub const CACHED_MESSAGES: usize = 100;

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
}

/// Reads a JSON file; `None` when it is missing or unreadable.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Writes a JSON file whole, privately ([module docs](self)).
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        private_folder(parent)?;
    }
    let temporary = path.with_extension("partial");
    let _ = std::fs::remove_file(&temporary);
    let mut file = private_file(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(value).expect("serialisable"))?;
    std::fs::rename(temporary, path)
}

#[cfg(unix)]
fn private_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    // A folder made before (by an earlier version) is made private too.
    let _ = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700));
    Ok(())
}

#[cfg(not(unix))]
fn private_folder(folder: &Path) -> std::io::Result<()> {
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

/// The account's files under the platform's [`Paths`].
#[derive(Clone, Debug)]
pub struct AccountFiles {
    paths: Paths,
}

impl AccountFiles {
    pub fn new(paths: Paths) -> Self {
        Self { paths }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn account(&self) -> Option<Account> {
        read_json(&self.paths.config.join("account.json"))
    }

    pub fn save_account(&self, account: &Account) -> std::io::Result<()> {
        write_json(&self.paths.config.join("account.json"), account)
    }

    /// Signing out: the account and everything kept for it go. What the data folder holds under the names in `keep`
    /// is the app's, not the account's, and stays.
    pub fn forget_account(&self, keep: &[&str]) -> std::io::Result<()> {
        let _ = std::fs::remove_file(self.paths.config.join("account.json"));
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

    fn conversation_file(&self, root: &Path, kind: &str, account: &str, token: &str) -> PathBuf {
        let safe = |text: &str| text.chars().map(|character| if character.is_ascii_alphanumeric() || "-_.".contains(character) { character } else { '_' }).collect::<String>();
        root.join(safe(account)).join(kind).join(format!("{}.json", safe(token)))
    }

    /// A conversation's newest messages as last seen, to show at once while the server is asked (PRINCIPLES.md, 5:
    /// a cache, not a store; the server's answer replaces it).
    pub fn cached_messages(&self, account: &str, token: &str) -> Vec<talk_api::chat::Message> {
        read_json(&self.conversation_file(&self.paths.cache, "timeline", account, token)).unwrap_or_default()
    }

    pub fn cache_messages(&self, account: &str, token: &str, messages: &[talk_api::chat::Message]) -> std::io::Result<()> {
        let start = messages.len().saturating_sub(CACHED_MESSAGES);
        write_json(&self.conversation_file(&self.paths.cache, "timeline", account, token), &messages[start..].to_vec())
    }

    /// The layout a conversation's calls had last (`call_layout::Remembered`); the default before any.
    pub fn call_layout(&self, account: &str, token: &str) -> crate::call_layout::Remembered {
        read_json(&self.conversation_file(&self.paths.data, "call-layout", account, token)).unwrap_or_default()
    }

    pub fn save_call_layout(&self, account: &str, token: &str, layout: &crate::call_layout::Remembered) -> std::io::Result<()> {
        write_json(&self.conversation_file(&self.paths.data, "call-layout", account, token), layout)
    }

    /// The messages not yet confirmed in a conversation, as the timeline's outbox has them.
    pub fn outbox(&self, account: &str, token: &str) -> Vec<Outgoing> {
        read_json(&self.conversation_file(&self.paths.data, "outbox", account, token)).unwrap_or_default()
    }

    pub fn save_outbox(&self, account: &str, token: &str, outbox: &[Outgoing]) -> std::io::Result<()> {
        let path = self.conversation_file(&self.paths.data, "outbox", account, token);
        if outbox.is_empty() {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        write_json(&path, &outbox)
    }
}

impl AccountFiles {
    /// Every draft kept for an account, by conversation: one read of its folder, for a list that shows them. A
    /// conversation is named by its file (a Talk token is kept as it is).
    pub fn drafts(&self, account: &str) -> std::collections::HashMap<String, Draft> {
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
        read_json(&self.conversation_file(&self.paths.data, "drafts", account, token))
    }

    fn save(&self, account: &str, token: &str, draft: &Draft) {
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
        files.save(&key, "abc/../x", &Draft { text: "half".into(), reply_to: Some(3), reply_label: Some("Bob: the plan".into()), mentions: Vec::new() });
        files.save(&key, "token1", &Draft { text: "later".into(), ..Default::default() });
        let drafts = files.drafts(&key);
        assert_eq!(drafts.get("token1").map(|draft| draft.text.as_str()), Some("later"), "listed by token");
        assert_eq!(drafts.len(), 2);
        files.save(&key, "token1", &Draft::default());
        assert_eq!(DraftStore::load(&files, &key, "abc/../x").unwrap().reply_to, Some(3));
        let mut timeline = crate::timeline::Timeline::new();
        timeline.queue(crate::timeline::OutgoingContent::Text("pending".into()), None, false, 0);
        files.save_outbox(&key, "abc", timeline.outbox()).unwrap();
        assert_eq!(files.outbox(&key, "abc").len(), 1);
        files.save_outbox(&key, "abc", &[]).unwrap();
        assert!(files.outbox(&key, "abc").is_empty());

        let message: talk_api::chat::Message = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "abc", "actorType": "users", "actorId": "alice", "timestamp": 1, "messageType": "comment", "message": "cached"
        }))
        .unwrap();
        files.cache_messages(&key, "abc", &vec![message; CACHED_MESSAGES + 5]).unwrap();
        assert_eq!(files.cached_messages(&key, "abc").len(), CACHED_MESSAGES);

        std::fs::create_dir_all(root.join("data/icons")).unwrap();
        std::fs::write(root.join("data/icons/kept.svg"), "<svg/>").unwrap();
        files.forget_account(&["icons"]).unwrap();
        assert!(files.cached_messages(&key, "abc").is_empty());
        assert!(files.account().is_none());
        assert!(DraftStore::load(&files, &key, "abc/../x").is_none());
        let left: Vec<_> = std::fs::read_dir(root.join("data")).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["icons"], "what the app keeps there stays");
        let _ = std::fs::remove_dir_all(root);
    }
}
