//! What the store keeps on disk goes through [`Disk`], so the portable core never touches a file format: SQLite
//! implements it in a crate of its own (`vox-disk`, docs/store.md, 6; decisions D1 to D3), and tests use
//! [`MemoryDisk`]. The account's files ([`crate::files::AccountFiles`]) are the one way to it: they open it, move
//! today's files into it once ([`crate::migration`]), and fall back to those files where it cannot be used.
//!
//! Per account there are two shelves (D3): what must survive (the intents' queue with the outbox, drafts, messages
//! scheduled here, call layouts, the manual order) and what may go (the conversations' snapshots, messages and their
//! runs, reading places, the search index), which the system may empty without losing anything typed. A batch is
//! written whole or not at all.
//!
//! **Rows are the store's own JSON,** each under a conversation's token and a number within it (a message's id, an
//! outbox entry's place, a run's first id; 0 where a conversation has one row), so the disk does not follow every
//! field Talk adds. Two things beside them are the disk's to know: the words a cached message is found by
//! ([`CachedMessage::words`], folded as Go To folds them), and whether a conversation is sensitive, whose messages
//! the search never finds (D9).

use super::keys::AccountKey;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// Which of the account's two files a table lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shelf {
    /// `data/<account>/state.sqlite3`: what must survive.
    Survives,
    /// `cache/<account>/cache.sqlite3`: what may go.
    MayGo,
}

/// The store's tables (docs/store.md, 6.3), each on its shelf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    /// What the disk keeps about itself and the account: the migration's stamp, the manual order handed over.
    Meta,
    /// The intents' queue: today its messages lane, the outbox, by conversation in order.
    Intents,
    Drafts,
    ThreadSeen,
    ScheduledHere,
    CallLayouts,
    ManualOrder,
    AgentLog,
    /// The conversations as the server last listed them ([`Write::Listed`]).
    Conversations,
    /// Cached messages ([`Write::Timeline`]), read with [`Disk::rows_of`].
    Messages,
    /// The stretches of ids the cached messages hold whole.
    Runs,
    Threads,
    /// The participants of a conversation as last fetched, by attendee (`store::participants`).
    Participants,
    ReadingPlaces,
}

impl Table {
    pub fn shelf(self) -> Shelf {
        match self {
            Table::Meta | Table::Intents | Table::Drafts | Table::ThreadSeen | Table::ScheduledHere | Table::CallLayouts | Table::ManualOrder | Table::AgentLog => {
                Shelf::Survives
            }
            Table::Conversations | Table::Messages | Table::Runs | Table::Threads | Table::Participants | Table::ReadingPlaces => Shelf::MayGo,
        }
    }

    /// Every table, for a disk that makes them.
    pub const ALL: [Table; 14] = [
        Table::Meta,
        Table::Intents,
        Table::Drafts,
        Table::ThreadSeen,
        Table::ScheduledHere,
        Table::CallLayouts,
        Table::ManualOrder,
        Table::AgentLog,
        Table::Conversations,
        Table::Messages,
        Table::Runs,
        Table::Threads,
        Table::Participants,
        Table::ReadingPlaces,
    ];

    /// The table's name in a database.
    pub fn name(self) -> &'static str {
        match self {
            Table::Meta => "meta",
            Table::Intents => "intents",
            Table::Drafts => "drafts",
            Table::ThreadSeen => "thread_seen",
            Table::ScheduledHere => "scheduled_here",
            Table::CallLayouts => "call_layouts",
            Table::ManualOrder => "manual_order",
            Table::AgentLog => "agent_log",
            Table::Conversations => "conversations",
            Table::Messages => "messages",
            Table::Runs => "runs",
            Table::Threads => "threads",
            Table::Participants => "participants",
            Table::ReadingPlaces => "reading_places",
        }
    }
}

/// A row: under a conversation's token (or a name, in [`Table::Meta`]) and a number within it, the store's JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub token: String,
    pub item: i64,
    pub row: String,
}

impl Row {
    pub fn new(token: impl Into<String>, item: i64, row: impl Into<String>) -> Self {
        Self { token: token.into(), item, row: row.into() }
    }
}

/// A cached message, with the words the offline search finds it by (none: never found, a system message say).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedMessage {
    pub id: i64,
    pub row: String,
    pub words: Option<String>,
}

/// One change, in a batch written whole or not at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// A row, over the one under its token and number.
    Put { table: Table, row: Row },
    /// The row under a token and number goes.
    Remove { table: Table, token: String, item: i64 },
    /// A conversation's rows in a table, replaced by these (none: they go). An outbox is written whole this way.
    Conversation { table: Table, token: String, rows: Vec<Row> },
    /// A whole table, replaced by these rows (the manual order, the messages scheduled here).
    Table { table: Table, rows: Vec<Row> },
    /// A conversation's cached messages and runs, replaced: messages kept as they were are not written again, so
    /// the search index changes only where they did. `opened` (seconds since the epoch) is when the conversation was
    /// last open, for the cache's 90 days ([`Disk::prune`]).
    Timeline { token: String, runs: Vec<Row>, messages: Vec<CachedMessage>, opened: i64 },
    /// A conversation as listed, and whether it is sensitive: its messages are then out of the search.
    Listed { row: Row, sensitive: bool },
    /// A conversation gone from the list, with its threads and participants.
    Unlisted { token: String },
}

/// Why the disk could not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error("the account's files could not be opened: {0}")]
    Open(String),
    #[error("the account's state file is of a later version ({0}) than this one knows")]
    Later(i64),
    #[error("writing failed: {0}")]
    Write(String),
    #[error("reading failed: {0}")]
    Read(String),
}

/// Where the store keeps what it keeps. Calls block, briefly: a batch is one transaction.
pub trait Disk: Send + Sync {
    /// Opens the account's two files, made where they are missing: a cache of another version is emptied and made
    /// again; a state file of a later version is refused ([`DiskError::Later`]), so going back a version never
    /// writes over what a later one kept.
    fn open(&self, account: &AccountKey) -> Result<(), DiskError>;
    /// Every row of a table, by token, then number.
    fn rows(&self, account: &AccountKey, table: Table) -> Result<Vec<Row>, DiskError>;
    /// One conversation's rows of a table, by number.
    fn rows_of(&self, account: &AccountKey, table: Table, token: &str) -> Result<Vec<Row>, DiskError>;
    /// Writes a batch whole, or nothing of it.
    fn write(&self, account: &AccountKey, batch: &[Write]) -> Result<(), DiskError>;
    /// The cached messages holding every word (each at the start of a word of theirs, as [`CachedMessage::words`]
    /// has them), newest first, at most `limit`: never a sensitive conversation's, nor one not in the cached list.
    fn search(&self, account: &AccountKey, words: &[String], limit: usize) -> Result<Vec<Row>, DiskError>;
    /// The cached messages and runs of conversations last open before `before` (seconds since the epoch) go (D14).
    fn prune(&self, account: &AccountKey, before: i64) -> Result<(), DiskError>;
    /// Empties one shelf.
    fn clear(&self, account: &AccountKey, shelf: Shelf) -> Result<(), DiskError>;
    /// Closes the account's files and deletes them: signing out.
    fn forget(&self, account: &AccountKey) -> Result<(), DiskError>;
}

/// A conversation's cached messages in memory: by id, with their words, and when it was last open.
#[derive(Debug, Default)]
struct MemoryTimeline {
    messages: BTreeMap<i64, CachedMessage>,
    opened: i64,
}

#[derive(Debug, Default)]
struct MemoryAccount {
    tables: HashMap<Table, BTreeMap<(String, i64), String>>,
    timelines: HashMap<String, MemoryTimeline>,
    sensitive: HashMap<String, bool>,
}

/// A disk in memory, for tests: the same rules as SQLite's, kept in maps.
#[derive(Debug, Default)]
pub struct MemoryDisk {
    accounts: Mutex<HashMap<AccountKey, MemoryAccount>>,
    /// Every write fails while set: for the tests of what happens then.
    failing: std::sync::atomic::AtomicBool,
}

impl MemoryDisk {
    fn accounts(&self) -> std::sync::MutexGuard<'_, HashMap<AccountKey, MemoryAccount>> {
        self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Makes every write fail from now on (`true`), or work again.
    pub fn fail_writes(&self, failing: bool) {
        self.failing.store(failing, std::sync::atomic::Ordering::Relaxed);
    }

    fn put(account: &mut MemoryAccount, table: Table, row: &Row) {
        account.tables.entry(table).or_default().insert((row.token.clone(), row.item), row.row.clone());
    }

    fn remove_conversation(account: &mut MemoryAccount, table: Table, token: &str) {
        if let Some(rows) = account.tables.get_mut(&table) {
            rows.retain(|(kept, _), _| kept != token);
        }
    }
}

impl Disk for MemoryDisk {
    fn open(&self, account: &AccountKey) -> Result<(), DiskError> {
        self.accounts().entry(account.clone()).or_default();
        Ok(())
    }

    fn rows(&self, account: &AccountKey, table: Table) -> Result<Vec<Row>, DiskError> {
        let accounts = self.accounts();
        let rows = accounts.get(account).and_then(|kept| kept.tables.get(&table));
        Ok(rows.map(|rows| rows.iter().map(|((token, item), row)| Row::new(token.clone(), *item, row.clone())).collect()).unwrap_or_default())
    }

    fn rows_of(&self, account: &AccountKey, table: Table, token: &str) -> Result<Vec<Row>, DiskError> {
        if table == Table::Messages {
            let accounts = self.accounts();
            let messages = accounts.get(account).and_then(|kept| kept.timelines.get(token));
            return Ok(messages.map(|timeline| timeline.messages.values().map(|message| Row::new(token, message.id, message.row.clone())).collect()).unwrap_or_default());
        }
        Ok(self.rows(account, table)?.into_iter().filter(|row| row.token == token).collect())
    }

    fn write(&self, account: &AccountKey, batch: &[Write]) -> Result<(), DiskError> {
        if self.failing.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(DiskError::Write("the disk is full".into()));
        }
        // One lock over the whole batch: whole, or nothing (nothing here can fail halfway).
        let mut accounts = self.accounts();
        let kept = accounts.entry(account.clone()).or_default();
        for write in batch {
            match write {
                Write::Put { table, row } => Self::put(kept, *table, row),
                Write::Remove { table, token, item } => {
                    if let Some(rows) = kept.tables.get_mut(table) {
                        rows.remove(&(token.clone(), *item));
                    }
                }
                Write::Conversation { table, token, rows } => {
                    Self::remove_conversation(kept, *table, token);
                    for row in rows {
                        Self::put(kept, *table, row);
                    }
                }
                Write::Table { table, rows } => {
                    kept.tables.remove(table);
                    for row in rows {
                        Self::put(kept, *table, row);
                    }
                }
                Write::Timeline { token, runs, messages, opened } => {
                    Self::remove_conversation(kept, Table::Runs, token);
                    for run in runs {
                        Self::put(kept, Table::Runs, run);
                    }
                    let timeline = kept.timelines.entry(token.clone()).or_default();
                    timeline.messages = messages.iter().map(|message| (message.id, message.clone())).collect();
                    timeline.opened = *opened;
                }
                Write::Listed { row, sensitive } => {
                    Self::put(kept, Table::Conversations, row);
                    kept.sensitive.insert(row.token.clone(), *sensitive);
                }
                Write::Unlisted { token } => {
                    Self::remove_conversation(kept, Table::Conversations, token);
                    Self::remove_conversation(kept, Table::Threads, token);
                    Self::remove_conversation(kept, Table::Participants, token);
                    kept.sensitive.remove(token);
                }
            }
        }
        Ok(())
    }

    fn search(&self, account: &AccountKey, words: &[String], limit: usize) -> Result<Vec<Row>, DiskError> {
        let accounts = self.accounts();
        let Some(kept) = accounts.get(account) else { return Ok(Vec::new()) };
        let mut found: Vec<Row> = kept
            .timelines
            .iter()
            .filter(|(token, _)| kept.sensitive.get(*token) == Some(&false))
            .flat_map(|(token, timeline)| timeline.messages.values().map(move |message| (token, message)))
            .filter(|(_, message)| {
                let Some(text) = &message.words else { return false };
                let held: Vec<&str> = text.split(|character: char| !character.is_alphanumeric()).collect();
                words.iter().all(|word| held.iter().any(|held| held.starts_with(word.as_str())))
            })
            .map(|(token, message)| Row::new(token.clone(), message.id, message.row.clone()))
            .collect();
        found.sort_by_key(|row| std::cmp::Reverse(row.item));
        found.truncate(limit);
        Ok(found)
    }

    fn prune(&self, account: &AccountKey, before: i64) -> Result<(), DiskError> {
        let mut accounts = self.accounts();
        let Some(kept) = accounts.get_mut(account) else { return Ok(()) };
        let old: Vec<String> = kept.timelines.iter().filter(|(_, timeline)| timeline.opened < before).map(|(token, _)| token.clone()).collect();
        for token in old {
            kept.timelines.remove(&token);
            Self::remove_conversation(kept, Table::Runs, &token);
        }
        Ok(())
    }

    fn clear(&self, account: &AccountKey, shelf: Shelf) -> Result<(), DiskError> {
        if let Some(kept) = self.accounts().get_mut(account) {
            kept.tables.retain(|table, _| table.shelf() != shelf);
            if shelf == Shelf::MayGo {
                kept.timelines.clear();
                kept.sensitive.clear();
            }
        }
        Ok(())
    }

    fn forget(&self, account: &AccountKey) -> Result<(), DiskError> {
        self.accounts().remove(account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_is_kept_per_account_and_emptying_the_cache_keeps_what_must_survive() {
        let disk = MemoryDisk::default();
        let (ann, ben) = (AccountKey::from_kept("ann@a.example"), AccountKey::from_kept("ben@b.example"));
        let put = |table, token: &str, row: &str| Write::Put { table, row: Row::new(token, 0, row) };
        disk.write(&ann, &[put(Table::Intents, "t", "archive"), put(Table::Conversations, "t", "{}"), put(Table::Drafts, "t", "Hi")]).unwrap();
        disk.write(&ben, &[put(Table::Drafts, "t", "Other")]).unwrap();
        disk.write(&ann, &[Write::Remove { table: Table::Drafts, token: "t".into(), item: 0 }]).unwrap();
        assert_eq!(disk.rows(&ann, Table::Intents).unwrap(), [Row::new("t", 0, "archive")]);
        assert!(disk.rows(&ann, Table::Drafts).unwrap().is_empty());
        assert_eq!(disk.rows(&ben, Table::Drafts).unwrap().len(), 1, "accounts stay apart");
        disk.clear(&ann, Shelf::MayGo).unwrap();
        assert!(disk.rows(&ann, Table::Conversations).unwrap().is_empty());
        assert_eq!(disk.rows(&ann, Table::Intents).unwrap().len(), 1, "the queue survives an emptied cache");
        disk.forget(&ann).unwrap();
        assert!(disk.rows(&ann, Table::Intents).unwrap().is_empty());
        assert_eq!(disk.rows(&ben, Table::Drafts).unwrap().len(), 1);
    }

    #[test]
    fn a_failing_disk_writes_nothing() {
        let disk = MemoryDisk::default();
        let ann = AccountKey::from_kept("ann@a.example");
        disk.fail_writes(true);
        assert!(disk.write(&ann, &[Write::Put { table: Table::Drafts, row: Row::new("t", 0, "Hi") }]).is_err());
        disk.fail_writes(false);
        assert!(disk.rows(&ann, Table::Drafts).unwrap().is_empty());
    }
}
