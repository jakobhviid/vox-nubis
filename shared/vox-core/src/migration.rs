//! Moving the account's files as 2.0 kept them into its database (docs/store.md, 6.4): real people's drafts and
//! unsent messages, so it is careful above all.
//!
//! **What moves,** per account: the outbox (`data/<account>/outbox/<token>.json`) into the intents' queue, every
//! message in order with its state (one unconfirmed stays unconfirmed); drafts and call layouts as they are; the
//! places conversations were left at and their cached runs of messages (`cache/<account>/place`, `timeline`, both
//! versions of the timeline's file); and the files a run kept to the files writes instead of the database (the
//! manual order, the messages scheduled here).
//!
//! **How:**
//! 1. The database is opened ([`Disk::open`]); a state file of a later version is refused, and the run keeps to the
//!    files.
//! 2. Every file is read. One that cannot be read is left where it is, as 2.0 left it, and not moved.
//! 3. What was read goes in one batch, whole or not at all, merged with what the database holds: an outbox's
//!    messages already there (by their reference) are not added twice, so a migration run again, or one after going
//!    back to 2.0 and forward again, gives the same queue; a draft, a layout, a place or a cached run in a file is
//!    newer than the database's (a file is there only because a run without the database wrote it).
//! 4. What was written is read back: the store loads. Only then are the files renamed, each to `<name>.migrated`,
//!    so 2.0 finds none of them and sends none of the outbox a second time.
//! 5. Anything failing on the way leaves the files as they were and the run keeps to them ([`crate::files`]); where
//!    the batch was written already, everything it wrote that the files hold is put back as it was before it (the
//!    outboxes, drafts, call layouts, reading places, the manual order, the messages scheduled here, the stamp), so
//!    nothing is in both places: a draft sent meanwhile does not come back, and a message scheduled here that posts
//!    meanwhile is not queued again at the next try. The cached runs of messages are left: a cache, which the next
//!    try writes again from the files. The next start tries again.
//!
//! **The renamed files** are kept, untouched, for going back: 2.0 ignores them, and a person may rename them back
//! (WORKFLOWS.md). A later release deletes them (ROADMAP.md).

use crate::drafts::Draft;
use crate::files::{folder_name, read_json, read_timeline_file, AccountFiles, MANUAL_ORDER_FILE, SCHEDULED_HERE_FILE};
use crate::reading_place::ReadingPlace;
use crate::send_later::Waiting;
use crate::store::disk::{Disk, DiskError, Row, Table, Write};
use crate::store::AccountKey;
use crate::timeline::{CachedRun, Outgoing};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What a migration moved: the files read and renamed, and those left where they were (unreadable).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub files: usize,
    pub left: usize,
}

/// Why the database is not used in this run.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("{0}")]
    Disk(#[from] DiskError),
    #[error("what was moved did not read back: {0}")]
    Check(String),
    #[error("a moved file could not be renamed: {0}")]
    Rename(std::io::Error),
}

/// The suffix a moved file is renamed with.
pub const MOVED_SUFFIX: &str = ".migrated";

/// One file found, read.
enum Found {
    Outbox(String, Vec<Outgoing>),
    Draft(String, Draft),
    Layout(String, crate::call_layout::Remembered),
    Place(String, ReadingPlace),
    Timeline(String, Vec<CachedRun>, i64),
    ManualOrder(Vec<String>),
    Scheduled(Vec<Waiting>),
}

/// The JSON files in a folder, with the token each is named for.
fn listed(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let token = path.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            path.is_file().then_some((token, path))
        })
        .collect();
    files.sort();
    files
}

/// When a file was last written, in seconds since the epoch (now where it cannot be told).
fn written(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_secs() as i64)
        .unwrap_or_else(crate::now_seconds)
}

/// Every file as 2.0 kept it for `account`, read: those read, with their paths, and how many could not be.
fn find(files: &AccountFiles, account: &str) -> (Vec<(Found, PathBuf)>, usize) {
    let paths = files.paths();
    let data = paths.data.join(folder_name(account));
    let cache = paths.cache.join(folder_name(account));
    let mut found = Vec::new();
    let mut left = 0;
    let mut take = |read: Option<Found>, path: PathBuf| match read {
        Some(read) => found.push((read, path)),
        None => left += 1,
    };
    for (token, path) in listed(&data.join("outbox")) {
        take(read_json::<Vec<Outgoing>>(&path).map(|outbox| Found::Outbox(token, outbox)), path);
    }
    for (token, path) in listed(&data.join("drafts")) {
        take(read_json::<Draft>(&path).map(|draft| Found::Draft(token, draft)), path);
    }
    for (token, path) in listed(&data.join("call-layout")) {
        take(read_json(&path).map(|layout| Found::Layout(token, layout)), path);
    }
    for (token, path) in listed(&cache.join("place")) {
        take(read_json::<ReadingPlace>(&path).map(|place| Found::Place(token, place)), path);
    }
    for (token, path) in listed(&cache.join("timeline")) {
        let opened = written(&path);
        take(read_timeline_file(&path).map(|runs| Found::Timeline(token, runs, opened)), path);
    }
    let order = files.account_file(account, MANUAL_ORDER_FILE);
    if order.is_file() {
        take(read_json::<Vec<String>>(&order).map(Found::ManualOrder), order);
    }
    let scheduled = files.account_file(account, SCHEDULED_HERE_FILE);
    if scheduled.is_file() {
        take(read_json::<Vec<Waiting>>(&scheduled).map(Found::Scheduled), scheduled);
    }
    (found, left)
}

fn rows<T: serde::de::DeserializeOwned>(rows: Vec<Row>) -> Vec<T> {
    rows.into_iter().filter_map(|row| serde_json::from_str(&row.row).ok()).collect()
}

/// Opens `account`'s database, moves its files into it, reads them back and renames them ([module docs](self)).
/// Run once per account and run, by [`AccountFiles`]; reads the files directly, never through it.
pub fn run(disk: &dyn Disk, files: &AccountFiles, account: &AccountKey) -> Result<Moved, MigrationError> {
    disk.open(account)?;
    let (found, left) = find(files, account.as_str());
    let moved = if found.is_empty() { 0 } else { move_in(disk, account, found)? };
    // The cache's 90 days (D14), once a run: a failure keeps the messages a while longer, nothing worse.
    if let Err(error) = disk.prune(account, crate::now_seconds() - crate::files::CACHE_KEPT_FOR) {
        log::warn!("the cache's old messages were not dropped: {error}");
    }
    Ok(Moved { files: moved, left })
}

/// Writes what was found into the database, reads it back and renames the files: how many moved.
fn move_in(disk: &dyn Disk, account: &AccountKey, found: Vec<(Found, PathBuf)>) -> Result<usize, MigrationError> {
    // What the database holds now of what the batch writes, to merge into and to put back should anything fail.
    let mut before: Vec<Write> = Vec::new();
    let kept = |table: Table, token: &str| -> Result<Write, MigrationError> { Ok(Write::Conversation { table, token: token.to_owned(), rows: disk.rows_of(account, table, token)? }) };
    let mut batch: Vec<Write> = Vec::new();
    let mut expected_outbox: Vec<(String, Vec<String>)> = Vec::new();
    let mut scheduled: Option<Vec<Waiting>> = None;
    for (read, _) in &found {
        match read {
            Found::Outbox(token, outbox) => {
                let held = disk.rows_of(account, Table::Intents, token)?;
                let mut merged: Vec<Outgoing> = rows(held.clone());
                let known: HashSet<String> = merged.iter().map(|outgoing| outgoing.reference_id.clone()).collect();
                merged.extend(outbox.iter().filter(|outgoing| !known.contains(&outgoing.reference_id)).cloned());
                expected_outbox.push((token.clone(), outbox.iter().map(|outgoing| outgoing.reference_id.clone()).collect()));
                before.push(Write::Conversation { table: Table::Intents, token: token.clone(), rows: held });
                batch.push(crate::files::outbox_write(token, &merged));
            }
            Found::Draft(token, draft) if !draft.is_empty() => {
                before.push(kept(Table::Drafts, token)?);
                batch.push(Write::Put { table: Table::Drafts, row: Row::new(token, 0, serde_json::to_string(draft).expect("serialisable")) });
            }
            Found::Draft(..) => {}
            Found::Layout(token, layout) => {
                before.push(kept(Table::CallLayouts, token)?);
                batch.push(Write::Put { table: Table::CallLayouts, row: Row::new(token, 0, serde_json::to_string(layout).expect("serialisable")) });
            }
            Found::Place(token, place) => {
                before.push(kept(Table::ReadingPlaces, token)?);
                batch.push(Write::Put { table: Table::ReadingPlaces, row: Row::new(token, 0, serde_json::to_string(place).expect("serialisable")) });
            }
            Found::Timeline(token, runs, opened) => batch.push(crate::files::timeline_write(token, runs, *opened)),
            Found::ManualOrder(order) => {
                before.push(Write::Table { table: Table::ManualOrder, rows: disk.rows(account, Table::ManualOrder)? });
                batch.push(Write::Table { table: Table::ManualOrder, rows: vec![Row::new("", 0, serde_json::to_string(order).expect("serialisable"))] });
            }
            Found::Scheduled(waiting) => scheduled = Some(waiting.clone()),
        }
    }
    if let Some(waiting) = scheduled {
        let held = disk.rows(account, Table::ScheduledHere)?;
        before.push(Write::Table { table: Table::ScheduledHere, rows: held.clone() });
        let mut merged: Vec<Waiting> = rows(held);
        for message in waiting {
            merged.retain(|kept| kept.id != message.id);
            merged.push(message);
        }
        batch.push(crate::files::scheduled_write(&merged));
    }
    before.push(kept(Table::Meta, "migrated")?);
    batch.push(Write::Put {
        table: Table::Meta,
        row: Row::new("migrated", 0, serde_json::json!({ "at": crate::now_seconds(), "files": found.len() }).to_string()),
    });
    disk.write(account, &batch)?;

    let put_back = |why: MigrationError| -> MigrationError {
        if let Err(error) = disk.write(account, &before) {
            log::error!("the database could not be put back as it was before the migration: {error}");
        }
        why
    };

    // The store loads what was written: every message of every outbox, every draft, layout, place and run.
    if let Err(why) = check(disk, account, &found, &expected_outbox) {
        return Err(put_back(why));
    }

    // Renamed only now, all of them or none.
    let mut renamed: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (_, path) in &found {
        let mut moved = path.clone().into_os_string();
        moved.push(MOVED_SUFFIX);
        let moved = PathBuf::from(moved);
        if let Err(error) = std::fs::rename(path, &moved) {
            for (original, moved) in renamed.iter().rev() {
                let _ = std::fs::rename(moved, original);
            }
            return Err(put_back(MigrationError::Rename(error)));
        }
        renamed.push((path.clone(), moved));
    }
    Ok(found.len())
}

/// Reads back what [`move_in`] wrote: an error names what is missing.
fn check(disk: &dyn Disk, account: &AccountKey, found: &[(Found, PathBuf)], expected_outbox: &[(String, Vec<String>)]) -> Result<(), MigrationError> {
    for (token, expected) in expected_outbox {
        let held: HashSet<String> = rows::<Outgoing>(disk.rows_of(account, Table::Intents, token)?).into_iter().map(|outgoing| outgoing.reference_id).collect();
        if let Some(missing) = expected.iter().find(|reference| !held.contains(*reference)) {
            return Err(MigrationError::Check(format!("an outbox message ({missing}) is missing")));
        }
    }
    for (read, _) in found {
        let (table, token, what) = match read {
            Found::Draft(token, draft) if !draft.is_empty() => (Table::Drafts, token.as_str(), "a draft"),
            Found::Layout(token, _) => (Table::CallLayouts, token.as_str(), "a call layout"),
            Found::Place(token, _) => (Table::ReadingPlaces, token.as_str(), "a reading place"),
            Found::Timeline(token, runs, _) if !runs.is_empty() => (Table::Runs, token.as_str(), "a cached timeline"),
            Found::ManualOrder(_) => (Table::ManualOrder, "", "the manual order"),
            _ => continue,
        };
        if disk.rows_of(account, table, token)?.is_empty() {
            return Err(MigrationError::Check(format!("{what} is missing")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Account;
    use crate::drafts::DraftStore;
    use crate::files::Paths;
    use crate::store::MemoryDisk;
    use crate::timeline::{OutgoingContent, OutgoingState};
    use std::sync::Arc;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vox-core-migration-{}", crate::new_reference_id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// 2.0's files for a kept account: the files alone, and the account's key.
    fn as_2_0(root: &Path) -> (AccountFiles, String) {
        let files = AccountFiles::new(Paths::under(root));
        let account = Account { server: "https://cloud.example.com/".into(), login_name: "ann".into(), user_id: "ann".into(), ..Default::default() };
        files.save_account(&account).unwrap();
        (files, account.key())
    }

    /// A start of the new version on the same disk: its files through the database.
    fn start(root: &Path, disk: &Arc<MemoryDisk>) -> AccountFiles {
        AccountFiles::with_disk(Paths::under(root), disk.clone())
    }

    /// An outbox in the states a person may leave one in: unconfirmed, failed, one on its way as the app stopped,
    /// and one waiting.
    fn outbox() -> Vec<Outgoing> {
        let states = [
            OutgoingState::Unconfirmed,
            OutgoingState::Failed { reason: "read-only".into() },
            OutgoingState::Sending,
            OutgoingState::Queued,
        ];
        // Each message's reference fixed, so two calls give the same outbox.
        states.into_iter().enumerate().map(|(place, state)| outgoing(&format!("message {place}"), place, (place == 1).then_some(4), place == 2, state)).collect()
    }

    fn outgoing(text: &str, place: usize, reply_to: Option<i64>, silent: bool, state: OutgoingState) -> Outgoing {
        Outgoing {
            reference_id: format!("reference-{place}"),
            content: OutgoingContent::Text(text.into()),
            reply_to,
            reply_from: None,
            thread: None,
            silent,
            queued_at: 100 + place as i64,
            state,
        }
    }

    fn file(root: &Path, key: &str, shelf: &str, kind: &str, token: &str) -> PathBuf {
        root.join(shelf).join(folder_name(key)).join(kind).join(format!("{token}.json"))
    }

    fn moved(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(MOVED_SUFFIX);
        PathBuf::from(name)
    }

    #[test]
    fn the_migration_keeps_the_outbox_in_order_with_its_states() {
        let root = folder();
        let (old, key) = as_2_0(&root);
        old.save_outbox(&key, "room", &outbox()).unwrap();
        old.save_outbox(&key, "other", &outbox()[3..]).unwrap();
        let disk = Arc::new(MemoryDisk::default());
        let files = start(&root, &disk);
        assert_eq!(files.outbox(&key, "room"), outbox(), "every message, in order, each in its state (one on its way stays so, for the timeline to check)");
        assert_eq!(files.outbox(&key, "other"), outbox()[3..].to_vec());
        assert!(files.uses_database(&key));
        assert!(old.outbox(&key, "room").is_empty(), "2.0 finds no outbox to send a second time");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_migration_keeps_drafts_places_and_layouts() {
        let root = folder();
        let (old, key) = as_2_0(&root);
        let draft = Draft { text: "half typed".into(), reply_to: Some(7), reply_label: Some("Bo: the plan".into()), reply_from: None, mentions: Vec::new() };
        old.save(&key, "room", &draft);
        old.save(&key, "quiet", &Draft { text: "later".into(), ..Default::default() });
        let place = ReadingPlace { message_id: 42, offset: -12.5 };
        old.save_reading_place(&key, "room", Some(place)).unwrap();
        let layout = crate::call_layout::Remembered { layout: crate::call_layout::LayoutChoice::Speaker, hide_without_video: true };
        old.save_call_layout(&key, "room", &layout).unwrap();
        let message: talk_api::chat::Message = serde_json::from_value(serde_json::json!({
            "id": 5, "token": "room", "actorType": "users", "actorId": "bo", "timestamp": 5, "messageType": "comment", "message": "cached"
        }))
        .unwrap();
        old.cache_timeline(&key, "room", &[CachedRun { from: 1, to: i64::MAX, messages: vec![message] }]).unwrap();
        // The cache as it was before it kept several runs: the newest messages alone.
        let older = file(&root, &key, "cache", "timeline", "old");
        std::fs::write(&older, r#"[{"id": 9, "token": "old", "actorType": "users", "actorId": "bo", "timestamp": 9, "messageType": "comment", "message": "older"}]"#).unwrap();

        let disk = Arc::new(MemoryDisk::default());
        let files = start(&root, &disk);
        assert_eq!(files.load(&key, "room"), Some(draft));
        assert_eq!(files.drafts(&key).len(), 2);
        assert_eq!(files.reading_place(&key, "room"), Some(place));
        assert_eq!(files.call_layout(&key, "room"), layout);
        assert_eq!(files.cached_timeline(&key, "room").iter().map(|run| (run.from, run.messages.len())).collect::<Vec<_>>(), [(1, 1)]);
        assert_eq!(files.cached_timeline(&key, "old").iter().map(|run| (run.from, run.to)).collect::<Vec<_>>(), [(9, i64::MAX)]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_failed_migration_leaves_the_files_and_runs_without_a_disk() {
        let root = folder();
        let (old, key) = as_2_0(&root);
        old.save_outbox(&key, "room", &outbox()).unwrap();
        old.save(&key, "room", &Draft { text: "typed".into(), ..Default::default() });
        let outbox_file = file(&root, &key, "data", "outbox", "room");
        let before = std::fs::read(&outbox_file).unwrap();
        let disk = Arc::new(MemoryDisk::default());
        disk.fail_writes(true);
        let files = start(&root, &disk);
        // The run keeps to the files, as 2.0 did: everything is there, nothing alarming.
        assert!(!files.uses_database(&key));
        assert_eq!(files.outbox(&key, "room"), outbox());
        assert_eq!(files.load(&key, "room").unwrap().text, "typed");
        assert_eq!(std::fs::read(&outbox_file).unwrap(), before, "untouched");
        assert!(!moved(&outbox_file).exists());
        // What the run changes goes to the files; the next start moves it.
        files.save(&key, "room", &Draft { text: "typed more".into(), ..Default::default() });
        disk.fail_writes(false);
        let files = start(&root, &disk);
        assert!(files.uses_database(&key));
        assert_eq!(files.load(&key, "room").unwrap().text, "typed more");
        assert_eq!(files.outbox(&key, "room"), outbox());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_old_files_are_renamed_not_deleted() {
        let root = folder();
        let (old, key) = as_2_0(&root);
        old.save_outbox(&key, "room", &outbox()).unwrap();
        old.save(&key, "room", &Draft { text: "typed".into(), ..Default::default() });
        old.save_reading_place(&key, "room", Some(ReadingPlace { message_id: 1, offset: 0.0 })).unwrap();
        let paths = [file(&root, &key, "data", "outbox", "room"), file(&root, &key, "data", "drafts", "room"), file(&root, &key, "cache", "place", "room")];
        let contents: Vec<Vec<u8>> = paths.iter().map(|path| std::fs::read(path).unwrap()).collect();
        let disk = Arc::new(MemoryDisk::default());
        assert!(start(&root, &disk).uses_database(&key));
        for (path, content) in paths.iter().zip(contents) {
            assert!(!path.exists(), "{} renamed", path.display());
            assert_eq!(std::fs::read(moved(path)).unwrap(), content, "kept as it was");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_migration_run_again_adds_nothing_twice() {
        let root = folder();
        let (old, key) = as_2_0(&root);
        old.save_outbox(&key, "room", &outbox()).unwrap();
        let disk = Arc::new(MemoryDisk::default());
        assert_eq!(start(&root, &disk).outbox(&key, "room").len(), 4);
        // As if the app stopped after the database took the outbox and before the file was renamed.
        let outbox_file = file(&root, &key, "data", "outbox", "room");
        std::fs::rename(moved(&outbox_file), &outbox_file).unwrap();
        let files = start(&root, &disk);
        assert_eq!(files.outbox(&key, "room"), outbox(), "the same queue, nothing doubled");
        assert!(!outbox_file.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn going_back_to_2_0_and_forward_again_keeps_what_2_0_wrote() {
        let root = folder();
        let (old, key) = as_2_0(&root);
        old.save_outbox(&key, "room", &outbox()[..1]).unwrap();
        let disk = Arc::new(MemoryDisk::default());
        start(&root, &disk).outbox(&key, "room");
        // 2.0 again: it finds no outbox, and queues a message of its own; a draft too.
        old.save_outbox(&key, "room", &[outgoing("from 2.0", 9, None, false, OutgoingState::Queued)]).unwrap();
        old.save(&key, "room", &Draft { text: "2.0's draft".into(), ..Default::default() });
        let files = start(&root, &disk);
        let texts: Vec<OutgoingContent> = files.outbox(&key, "room").into_iter().map(|outgoing| outgoing.content).collect();
        assert_eq!(texts, [OutgoingContent::Text("message 0".into()), OutgoingContent::Text("from 2.0".into())]);
        assert_eq!(files.load(&key, "room").unwrap().text, "2.0's draft");
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_migration_puts_back_everything_it_wrote_so_a_retry_brings_nothing_back() {
        use std::os::unix::fs::PermissionsExt;
        let root = folder();
        let (old, key) = as_2_0(&root);
        let account = AccountKey::from_kept(key.clone());
        old.save_outbox(&key, "room", &outbox()[3..]).unwrap();
        old.save(&key, "room", &Draft { text: "typed".into(), ..Default::default() });
        old.save_call_layout(&key, "room", &crate::call_layout::Remembered { layout: crate::call_layout::LayoutChoice::Speaker, hide_without_video: true }).unwrap();
        old.save_reading_place(&key, "room", Some(ReadingPlace { message_id: 3, offset: 0.0 })).unwrap();
        old.save_scheduled_here(&key, &[Waiting { id: "s1".into(), token: "room".into(), send_at: 4_000_000_000 }]).unwrap();
        std::fs::write(old.account_file(&key, MANUAL_ORDER_FILE), r#"["room"]"#).unwrap();
        // What the database held before: the run fails after its batch, as a file cannot be renamed.
        let disk = Arc::new(MemoryDisk::default());
        disk.open(&account).unwrap();
        let before: Vec<(Table, Vec<Row>)> = Table::ALL.iter().map(|table| (*table, disk.rows(&account, *table).unwrap())).collect();
        let drafts = file(&root, &key, "data", "drafts", "room").parent().unwrap().to_path_buf();
        std::fs::set_permissions(&drafts, std::fs::Permissions::from_mode(0o500)).unwrap();
        let files = start(&root, &disk);
        let refused = !files.uses_database(&key);
        std::fs::set_permissions(&drafts, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !refused {
            // Running as root, which renames anyway: nothing to check here.
            let _ = std::fs::remove_dir_all(root);
            return;
        }
        // Every table as it was before the batch, but the cache's runs, which the next try writes again.
        for (table, rows) in before {
            if matches!(table, Table::Runs | Table::Messages) {
                continue;
            }
            assert_eq!(disk.rows(&account, table).unwrap(), rows, "{table:?} as before");
        }
        // Meanwhile the run keeps to the files: the draft is sent (its file goes), the scheduled message posts.
        files.save(&key, "room", &Draft::default());
        files.save_scheduled_here(&key, &[]).unwrap();
        // The next start moves what the files hold then: nothing comes back.
        let files = start(&root, &disk);
        assert!(files.uses_database(&key));
        assert_eq!(files.load(&key, "room"), None, "the sent draft does not come back");
        assert!(files.scheduled_here(&key).is_empty(), "the posted message is not queued again");
        assert_eq!(files.outbox(&key, "room"), outbox()[3..].to_vec());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_renamed_puts_the_outbox_back_and_keeps_to_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let root = folder();
        let (old, key) = as_2_0(&root);
        old.save_outbox(&key, "room", &outbox()).unwrap();
        old.save(&key, "room", &Draft { text: "typed".into(), ..Default::default() });
        // The drafts' folder cannot be written to: its file cannot be renamed.
        let drafts = file(&root, &key, "data", "drafts", "room").parent().unwrap().to_path_buf();
        std::fs::set_permissions(&drafts, std::fs::Permissions::from_mode(0o500)).unwrap();
        let disk = Arc::new(MemoryDisk::default());
        let files = start(&root, &disk);
        let refused = !files.uses_database(&key);
        std::fs::set_permissions(&drafts, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !refused {
            // Running as root, which renames anyway: nothing to check here.
            let _ = std::fs::remove_dir_all(root);
            return;
        }
        assert_eq!(files.outbox(&key, "room"), outbox(), "from the files, which are back where they were");
        assert!(file(&root, &key, "data", "outbox", "room").exists());
        let account = AccountKey::from_kept(key.clone());
        assert!(disk.rows_of(&account, Table::Intents, "room").unwrap().is_empty(), "never in both places");
        let _ = std::fs::remove_dir_all(root);
    }
}
