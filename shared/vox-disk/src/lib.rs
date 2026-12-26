//! The account's database: the store's [`Disk`] on SQLite (docs/store.md, 6; decisions D1 to D3), compiled in
//! (`rusqlite`'s `bundled`) so every platform has the same version with its full-text search, in a crate of its own so
//! the portable core stays pure Rust.
//!
//! **Two files per account,** under the platform's folders (`vox_core::files::Paths`): `data/<account>/state.sqlite3`,
//! what must survive (the outbox, drafts, call layouts, the manual order, the messages scheduled here), and
//! `cache/<account>/cache.sqlite3`, what may go (the cached list, messages and their runs, reading places, the search
//! index). One connection per account holds both, the cache attached, so a batch is one transaction; in WAL mode it is
//! whole in each file, and a crash in the middle of its commit could leave the cache's part out, which costs a fetch.
//! Files private to their owner (0600, in folders 0700) before SQLite writes to them; its `-wal` and `-shm` take
//! the same mode. The cache is written with `secure_delete`, so the pages freed while signed in keep no text.
//!
//! **Versions:** each file's `user_version`. A cache of another version is deleted and made again (it is fetched
//! again); the state file goes forward by numbered steps ([`STATE_STEPS`]), and one of a later version is refused, so
//! the app runs on the files for that run rather than write over what a later version kept.
//!
//! **The search** is FTS5 over the words of each cached message (folded as Go To folds them, by the core), each word
//! typed the start of a word of the message. A sensitive conversation's messages are kept out of the index, and out
//! of every answer, as are those of a conversation not in the cached list (D9).

use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use vox_core::files::Paths;
use vox_core::store::disk::{Disk, DiskError, Row, Shelf, Table, Write};
use vox_core::store::AccountKey;

/// The state file's version: the number of [`STATE_STEPS`] taken.
pub const STATE_VERSION: i64 = STATE_STEPS.len() as i64;

/// The steps that bring a state file from one version to the next, each run once, in order (the first makes it).
pub const STATE_STEPS: [&str; 1] = [STATE_SCHEMA];

/// The cache file's version: a cache of another is dropped and made again.
pub const CACHE_VERSION: i64 = 2;

/// The state file's tables, version 1: each a conversation's (or a name's) rows by number, as the store keeps them.
const STATE_SCHEMA: &str = "
CREATE TABLE meta (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE intents (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE drafts (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE thread_seen (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE scheduled_here (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE call_layouts (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE manual_order (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE agent_log (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
";

/// The cache file's tables: the same shape, with a message's words and a conversation's sensitivity beside them, when
/// each conversation was last open, and the search index, which triggers keep: a message is in it unless its
/// conversation is known to be sensitive.
const CACHE_SCHEMA: &str = "
CREATE TABLE conversations (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, sensitive INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (token, item));
CREATE TABLE messages (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, words TEXT, PRIMARY KEY (token, item));
CREATE TABLE runs (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE threads (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE participants (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE reading_places (token TEXT NOT NULL, item INTEGER NOT NULL, row TEXT NOT NULL, PRIMARY KEY (token, item));
CREATE TABLE timelines (token TEXT PRIMARY KEY, opened INTEGER NOT NULL);
CREATE VIRTUAL TABLE message_text USING fts5(words, tokenize = 'unicode61 remove_diacritics 2');
CREATE TRIGGER message_added AFTER INSERT ON messages
  WHEN new.words IS NOT NULL AND NOT EXISTS (SELECT 1 FROM conversations WHERE token = new.token AND sensitive = 1)
BEGIN INSERT INTO message_text (rowid, words) VALUES (new.rowid, new.words); END;
CREATE TRIGGER message_changed AFTER UPDATE ON messages BEGIN
  DELETE FROM message_text WHERE rowid = old.rowid;
  INSERT INTO message_text (rowid, words) SELECT new.rowid, new.words
    WHERE new.words IS NOT NULL AND NOT EXISTS (SELECT 1 FROM conversations WHERE token = new.token AND sensitive = 1);
END;
CREATE TRIGGER message_gone AFTER DELETE ON messages BEGIN DELETE FROM message_text WHERE rowid = old.rowid; END;
CREATE TRIGGER conversation_listed AFTER INSERT ON conversations WHEN new.sensitive = 1 BEGIN
  DELETE FROM message_text WHERE rowid IN (SELECT rowid FROM messages WHERE token = new.token);
END;
CREATE TRIGGER conversation_sensitivity AFTER UPDATE OF sensitive ON conversations WHEN new.sensitive <> old.sensitive BEGIN
  DELETE FROM message_text WHERE rowid IN (SELECT rowid FROM messages WHERE token = new.token);
  INSERT INTO message_text (rowid, words) SELECT rowid, words FROM messages
    WHERE token = new.token AND words IS NOT NULL AND new.sensitive = 0;
END;
";

const STATE_FILE: &str = "state.sqlite3";
const CACHE_FILE: &str = "cache.sqlite3";

/// The database of every account, under the platform's folders; each account's opened at its first use.
pub struct SqliteDisk {
    paths: Paths,
    open: Mutex<HashMap<AccountKey, Connection>>,
}

fn failed(kind: fn(String) -> DiskError) -> impl Fn(rusqlite::Error) -> DiskError {
    move |error| kind(error.to_string())
}

/// The schema a table is in, once the cache is attached.
fn schema(table: Table) -> &'static str {
    match table.shelf() {
        Shelf::Survives => "main",
        Shelf::MayGo => "cache",
    }
}

/// A database file and the two SQLite keeps beside it in WAL mode.
fn with_companions(file: &Path) -> [PathBuf; 3] {
    let named = |suffix: &str| {
        let mut name = file.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [file.to_path_buf(), named("-wal"), named("-shm")]
}

fn remove_files(file: &Path) -> std::io::Result<()> {
    for path in with_companions(file) {
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Makes the file private before SQLite opens it: SQLite gives its `-wal` and `-shm` the same mode.
fn private(file: &Path) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        vox_core::files::private_folder(folder)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o600);
        options.open(file)?;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    options.open(file)?;
    Ok(())
}

fn version(connection: &Connection) -> rusqlite::Result<i64> {
    connection.query_row("PRAGMA user_version", [], |row| row.get(0))
}

impl SqliteDisk {
    pub fn new(paths: Paths) -> Self {
        Self { paths, open: Mutex::new(HashMap::new()) }
    }

    fn state_file(&self, account: &AccountKey) -> PathBuf {
        self.paths.account_data(account.as_str()).join(STATE_FILE)
    }

    fn cache_file(&self, account: &AccountKey) -> PathBuf {
        self.paths.account_cache(account.as_str()).join(CACHE_FILE)
    }

    fn open_accounts(&self) -> MutexGuard<'_, HashMap<AccountKey, Connection>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The cache file, made ready: one of another version, or one that cannot be read, is deleted and made again.
    fn prepare_cache(&self, file: &Path) -> Result<(), DiskError> {
        let usable = |file: &Path| -> rusqlite::Result<i64> {
            let connection = Connection::open(file)?;
            let found = version(&connection)?;
            if found == 0 {
                connection.pragma_update(None, "journal_mode", "WAL")?;
                connection.execute_batch(&format!("BEGIN; {CACHE_SCHEMA} PRAGMA user_version = {CACHE_VERSION}; COMMIT;"))?;
                return Ok(CACHE_VERSION);
            }
            Ok(found)
        };
        private(file).map_err(|error| DiskError::Open(error.to_string()))?;
        match usable(file) {
            Ok(CACHE_VERSION) => return Ok(()),
            Ok(other) => log::info!("the cache of version {other} is dropped and made again"),
            Err(error) => log::warn!("the cache could not be read, and is made again: {error}"),
        }
        remove_files(file).map_err(|error| DiskError::Open(error.to_string()))?;
        private(file).map_err(|error| DiskError::Open(error.to_string()))?;
        match usable(file) {
            Ok(CACHE_VERSION) => Ok(()),
            Ok(other) => Err(DiskError::Open(format!("the new cache reads as version {other}"))),
            Err(error) => Err(DiskError::Open(error.to_string())),
        }
    }

    /// The state file, opened and brought to [`STATE_VERSION`], with the cache attached.
    fn connect(&self, account: &AccountKey) -> Result<Connection, DiskError> {
        let (state, cache) = (self.state_file(account), self.cache_file(account));
        private(&state).map_err(|error| DiskError::Open(error.to_string()))?;
        self.prepare_cache(&cache)?;
        let mut connection = Connection::open(&state).map_err(failed(DiskError::Open))?;
        connection.busy_timeout(std::time::Duration::from_secs(5)).map_err(failed(DiskError::Open))?;
        connection.pragma_update(None, "journal_mode", "WAL").map_err(failed(DiskError::Open))?;
        connection.pragma_update(None, "synchronous", "NORMAL").map_err(failed(DiskError::Open))?;
        let found = version(&connection).map_err(failed(DiskError::Open))?;
        if found > STATE_VERSION {
            return Err(DiskError::Later(found));
        }
        for (step, sql) in STATE_STEPS.iter().enumerate().skip(found as usize) {
            let transaction = connection.transaction().map_err(failed(DiskError::Open))?;
            transaction.execute_batch(sql).map_err(failed(DiskError::Open))?;
            transaction.pragma_update(None, "user_version", step as i64 + 1).map_err(failed(DiskError::Open))?;
            transaction.commit().map_err(failed(DiskError::Open))?;
        }
        let cache = cache.to_str().ok_or_else(|| DiskError::Open("the cache's path is not text".into()))?;
        connection.execute("ATTACH DATABASE ?1 AS cache", [cache]).map_err(failed(DiskError::Open))?;
        connection.pragma_update(Some("cache"), "journal_mode", "WAL").map_err(failed(DiskError::Open))?;
        connection.pragma_update(Some("cache"), "synchronous", "NORMAL").map_err(failed(DiskError::Open))?;
        connection.pragma_update(Some("cache"), "secure_delete", "ON").map_err(failed(DiskError::Open))?;
        Ok(connection)
    }

    /// Runs `work` on the account's connection, opening it first if this run has not.
    fn with<Answer>(&self, account: &AccountKey, work: impl FnOnce(&mut Connection) -> Result<Answer, DiskError>) -> Result<Answer, DiskError> {
        let mut open = self.open_accounts();
        if !open.contains_key(account) {
            let connection = self.connect(account)?;
            open.insert(account.clone(), connection);
        }
        work(open.get_mut(account).expect("just opened"))
    }

    fn select(connection: &Connection, sql: &str, parameters: impl rusqlite::Params) -> Result<Vec<Row>, DiskError> {
        let mut statement = connection.prepare_cached(sql).map_err(failed(DiskError::Read))?;
        let rows = statement
            .query_map(parameters, |row| Ok(Row { token: row.get(0)?, item: row.get(1)?, row: row.get(2)? }))
            .map_err(failed(DiskError::Read))?
            .collect::<rusqlite::Result<Vec<Row>>>()
            .map_err(failed(DiskError::Read));
        rows
    }
}

/// An FTS5 query for every word, each the start of a word: `"plan"* "lunch"*`.
fn fts_query(words: &[String]) -> String {
    words.iter().map(|word| format!("\"{}\"*", word.replace('"', "\"\""))).collect::<Vec<_>>().join(" ")
}

fn put(transaction: &rusqlite::Transaction<'_>, table: Table, row: &Row) -> rusqlite::Result<usize> {
    let sql = format!(
        "INSERT INTO {}.{} (token, item, row) VALUES (?1, ?2, ?3) ON CONFLICT (token, item) DO UPDATE SET row = excluded.row",
        schema(table),
        table.name()
    );
    transaction.prepare_cached(&sql)?.execute(params![row.token, row.item, row.row])
}

fn write_one(transaction: &rusqlite::Transaction<'_>, write: &Write) -> rusqlite::Result<()> {
    match write {
        Write::Put { table, row } => {
            put(transaction, *table, row)?;
        }
        Write::Remove { table, token, item } => {
            transaction.execute(&format!("DELETE FROM {}.{} WHERE token = ?1 AND item = ?2", schema(*table), table.name()), params![token, item])?;
        }
        Write::Conversation { table, token, rows } => {
            transaction.execute(&format!("DELETE FROM {}.{} WHERE token = ?1", schema(*table), table.name()), [token])?;
            for row in rows {
                put(transaction, *table, row)?;
            }
        }
        Write::Table { table, rows } => {
            transaction.execute(&format!("DELETE FROM {}.{}", schema(*table), table.name()), [])?;
            for row in rows {
                put(transaction, *table, row)?;
            }
        }
        Write::Timeline { token, runs, messages, opened } => {
            transaction.execute("DELETE FROM cache.runs WHERE token = ?1", [token])?;
            for run in runs {
                put(transaction, Table::Runs, run)?;
            }
            let kept: std::collections::HashSet<i64> = messages.iter().map(|message| message.id).collect();
            let held: Vec<i64> = transaction.prepare_cached("SELECT item FROM cache.messages WHERE token = ?1")?.query_map([token], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
            let mut remove = transaction.prepare_cached("DELETE FROM cache.messages WHERE token = ?1 AND item = ?2")?;
            for id in held.into_iter().filter(|id| !kept.contains(id)) {
                remove.execute(params![token, id])?;
            }
            // A message kept as it was is not written again, so its words stay in the index as they are.
            let mut upsert = transaction.prepare_cached(
                "INSERT INTO cache.messages (token, item, row, words) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (token, item) DO UPDATE SET row = excluded.row, words = excluded.words WHERE row IS NOT excluded.row OR words IS NOT excluded.words",
            )?;
            for message in messages {
                upsert.execute(params![token, message.id, message.row, message.words])?;
            }
            transaction.execute("INSERT INTO cache.timelines (token, opened) VALUES (?1, ?2) ON CONFLICT (token) DO UPDATE SET opened = excluded.opened", params![token, opened])?;
        }
        Write::Listed { row, sensitive } => {
            transaction
                .prepare_cached("INSERT INTO cache.conversations (token, item, row, sensitive) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (token, item) DO UPDATE SET row = excluded.row, sensitive = excluded.sensitive")?
                .execute(params![row.token, row.item, row.row, *sensitive as i64])?;
        }
        Write::Unlisted { token } => {
            transaction.execute("DELETE FROM cache.conversations WHERE token = ?1", [token])?;
            transaction.execute("DELETE FROM cache.threads WHERE token = ?1", [token])?;
            transaction.execute("DELETE FROM cache.participants WHERE token = ?1", [token])?;
        }
    }
    Ok(())
}

impl Disk for SqliteDisk {
    fn open(&self, account: &AccountKey) -> Result<(), DiskError> {
        self.with(account, |_| Ok(()))
    }

    fn rows(&self, account: &AccountKey, table: Table) -> Result<Vec<Row>, DiskError> {
        self.with(account, |connection| Self::select(connection, &format!("SELECT token, item, row FROM {}.{} ORDER BY token, item", schema(table), table.name()), []))
    }

    fn rows_of(&self, account: &AccountKey, table: Table, token: &str) -> Result<Vec<Row>, DiskError> {
        self.with(account, |connection| {
            Self::select(connection, &format!("SELECT token, item, row FROM {}.{} WHERE token = ?1 ORDER BY item", schema(table), table.name()), [token])
        })
    }

    fn write(&self, account: &AccountKey, batch: &[Write]) -> Result<(), DiskError> {
        self.with(account, |connection| {
            let transaction = connection.transaction().map_err(failed(DiskError::Write))?;
            for write in batch {
                write_one(&transaction, write).map_err(failed(DiskError::Write))?;
            }
            transaction.commit().map_err(failed(DiskError::Write))
        })
    }

    fn search(&self, account: &AccountKey, words: &[String], limit: usize) -> Result<Vec<Row>, DiskError> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        self.with(account, |connection| {
            Self::select(
                connection,
                "SELECT messages.token, messages.item, messages.row FROM cache.message_text
                   JOIN cache.messages ON messages.rowid = message_text.rowid
                   JOIN cache.conversations ON conversations.token = messages.token AND conversations.sensitive = 0
                 WHERE message_text MATCH ?1 ORDER BY messages.item DESC LIMIT ?2",
                params![fts_query(words), limit as i64],
            )
        })
    }

    fn prune(&self, account: &AccountKey, before: i64) -> Result<(), DiskError> {
        self.with(account, |connection| {
            let transaction = connection.transaction().map_err(failed(DiskError::Write))?;
            transaction
                .execute_batch(&format!(
                    "DELETE FROM cache.messages WHERE token IN (SELECT token FROM cache.timelines WHERE opened < {before});
                     DELETE FROM cache.runs WHERE token IN (SELECT token FROM cache.timelines WHERE opened < {before});
                     DELETE FROM cache.timelines WHERE opened < {before};"
                ))
                .map_err(failed(DiskError::Write))?;
            transaction.commit().map_err(failed(DiskError::Write))
        })
    }

    fn clear(&self, account: &AccountKey, shelf: Shelf) -> Result<(), DiskError> {
        match shelf {
            Shelf::MayGo => {
                self.open_accounts().remove(account);
                remove_files(&self.cache_file(account)).map_err(|error| DiskError::Write(error.to_string()))?;
                self.open(account)
            }
            Shelf::Survives => self.with(account, |connection| {
                let transaction = connection.transaction().map_err(failed(DiskError::Write))?;
                for table in Table::ALL.into_iter().filter(|table| table.shelf() == Shelf::Survives) {
                    transaction.execute(&format!("DELETE FROM main.{}", table.name()), []).map_err(failed(DiskError::Write))?;
                }
                transaction.commit().map_err(failed(DiskError::Write))
            }),
        }
    }

    fn forget(&self, account: &AccountKey) -> Result<(), DiskError> {
        // Closed first: the connection goes with the map's entry.
        self.open_accounts().remove(account);
        for file in [self.state_file(account), self.cache_file(account)] {
            remove_files(&file).map_err(|error| DiskError::Write(error.to_string()))?;
        }
        Ok(())
    }
}

impl SqliteDisk {
    /// Whether the account's database is open in this run.
    pub fn is_open(&self, account: &AccountKey) -> bool {
        self.open_accounts().contains_key(account)
    }

    /// The account's state file.
    pub fn state_path(&self, account: &AccountKey) -> PathBuf {
        self.state_file(account)
    }

    /// The account's cache file.
    pub fn cache_path(&self, account: &AccountKey) -> PathBuf {
        self.cache_file(account)
    }

    /// The account's cache file's version, as SQLite reads it: for the tests and the log.
    pub fn cache_version(&self, account: &AccountKey) -> Option<i64> {
        self.with(account, |connection| connection.query_row("PRAGMA cache.user_version", [], |row| row.get(0)).optional().map_err(failed(DiskError::Read))).ok().flatten()
    }
}

#[cfg(test)]
mod tests;
