//! What the store keeps on disk goes through [`Disk`], so the portable core never touches a file format: SQLite
//! implements it in a crate of its own in stage 2 (docs/store.md, 6; decisions D1 to D3), and tests and stage 0 use
//! [`MemoryDisk`].
//!
//! Per account there are two shelves (D3): what must survive (the intents' queue with the outbox, drafts, thread
//! replies seen, messages scheduled here, call layouts, the manual order) and what may go (the conversations'
//! snapshots, messages, threads, reading places), which the system may empty without losing anything typed. A
//! batch is written whole or not at all, so an intent and its pending fields go to disk together.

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
    Intents,
    Drafts,
    ThreadSeen,
    ScheduledHere,
    CallLayouts,
    ManualOrder,
    AgentLog,
    Conversations,
    ListCursor,
    Messages,
    Threads,
    ReadingPlaces,
}

impl Table {
    pub fn shelf(self) -> Shelf {
        match self {
            Table::Intents | Table::Drafts | Table::ThreadSeen | Table::ScheduledHere | Table::CallLayouts | Table::ManualOrder | Table::AgentLog => {
                Shelf::Survives
            }
            Table::Conversations | Table::ListCursor | Table::Messages | Table::Threads | Table::ReadingPlaces => Shelf::MayGo,
        }
    }
}

/// One change to a table: a row by its key, written or removed. Rows are the store's own text (JSON).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    Put { table: Table, key: String, row: String },
    Remove { table: Table, key: String },
}

/// Why the disk could not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error("the account's files could not be opened: {0}")]
    Open(String),
    #[error("writing failed: {0}")]
    Write(String),
    #[error("reading failed: {0}")]
    Read(String),
}

/// Where the store keeps what it keeps. Calls block: the store calls them from its writer task, never from a
/// platform's main thread.
pub trait Disk: Send + Sync {
    /// Every row of a table, by key, in key order.
    fn rows(&self, account: &AccountKey, table: Table) -> Result<Vec<(String, String)>, DiskError>;
    /// Writes a batch whole, or nothing of it.
    fn write(&self, account: &AccountKey, batch: &[Write]) -> Result<(), DiskError>;
    /// Empties one shelf (the cache, when its version is not this one's).
    fn clear(&self, account: &AccountKey, shelf: Shelf) -> Result<(), DiskError>;
    /// Removes everything the account kept: signing out.
    fn forget(&self, account: &AccountKey) -> Result<(), DiskError>;
}

type Tables = HashMap<Table, BTreeMap<String, String>>;

/// A disk in memory: for tests, and for a run whose files could not be opened (docs/store.md, 6.4).
#[derive(Debug, Default)]
pub struct MemoryDisk {
    accounts: Mutex<HashMap<AccountKey, Tables>>,
}

impl MemoryDisk {
    fn accounts(&self) -> std::sync::MutexGuard<'_, HashMap<AccountKey, Tables>> {
        self.accounts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Disk for MemoryDisk {
    fn rows(&self, account: &AccountKey, table: Table) -> Result<Vec<(String, String)>, DiskError> {
        let accounts = self.accounts();
        let rows = accounts.get(account).and_then(|tables| tables.get(&table));
        Ok(rows.map(|rows| rows.iter().map(|(key, row)| (key.clone(), row.clone())).collect()).unwrap_or_default())
    }

    fn write(&self, account: &AccountKey, batch: &[Write]) -> Result<(), DiskError> {
        // One lock over the whole batch: whole, or nothing (nothing here can fail halfway).
        let mut accounts = self.accounts();
        let tables = accounts.entry(account.clone()).or_default();
        for write in batch {
            match write {
                Write::Put { table, key, row } => {
                    tables.entry(*table).or_default().insert(key.clone(), row.clone());
                }
                Write::Remove { table, key } => {
                    if let Some(rows) = tables.get_mut(table) {
                        rows.remove(key);
                    }
                }
            }
        }
        Ok(())
    }

    fn clear(&self, account: &AccountKey, shelf: Shelf) -> Result<(), DiskError> {
        if let Some(tables) = self.accounts().get_mut(account) {
            tables.retain(|table, _| table.shelf() != shelf);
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
        let put = |table, key: &str, row: &str| Write::Put { table, key: key.into(), row: row.into() };
        disk.write(&ann, &[put(Table::Intents, "1", "archive"), put(Table::Conversations, "t", "{}"), put(Table::Drafts, "t", "Hi")]).unwrap();
        disk.write(&ben, &[put(Table::Drafts, "t", "Other")]).unwrap();
        disk.write(&ann, &[Write::Remove { table: Table::Drafts, key: "t".into() }]).unwrap();
        assert_eq!(disk.rows(&ann, Table::Intents).unwrap(), [("1".to_string(), "archive".to_string())]);
        assert!(disk.rows(&ann, Table::Drafts).unwrap().is_empty());
        assert_eq!(disk.rows(&ben, Table::Drafts).unwrap().len(), 1, "accounts stay apart");
        disk.clear(&ann, Shelf::MayGo).unwrap();
        assert!(disk.rows(&ann, Table::Conversations).unwrap().is_empty());
        assert_eq!(disk.rows(&ann, Table::Intents).unwrap().len(), 1, "the queue survives an emptied cache");
        disk.forget(&ann).unwrap();
        assert!(disk.rows(&ann, Table::Intents).unwrap().is_empty());
        assert_eq!(disk.rows(&ben, Table::Drafts).unwrap().len(), 1);
    }
}
