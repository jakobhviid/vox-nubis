//! The account's database on SQLite, through the account's files as the apps use them.

use super::*;
use std::sync::Arc;
use talk_api::chat::Message;
use talk_api::conversations::Conversation;
use vox_core::account::Account;
use vox_core::drafts::{Draft, DraftStore};
use vox_core::files::AccountFiles;
use vox_core::reading_place::ReadingPlace;
use vox_core::timeline::{CachedRun, Outgoing, OutgoingContent, OutgoingState};

/// A folder of the test's own, under the build's temporary folder.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("vox-disk-{name}-{}", vox_core::new_reference_id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Files with an account kept: as 2.0 kept them (no database), and the account's key.
fn signed_in(root: &Path) -> (AccountFiles, String) {
    let files = AccountFiles::new(Paths::under(root));
    let account = Account { server: "https://cloud.example.com/".into(), login_name: "ann".into(), user_id: "ann".into(), ..Default::default() };
    files.save_account(&account).unwrap();
    (files, account.key())
}

/// A run of the app with the database: its disk, and its files through it.
fn run_with_database(root: &Path) -> (Arc<SqliteDisk>, AccountFiles) {
    let disk = Arc::new(SqliteDisk::new(Paths::under(root)));
    (disk.clone(), AccountFiles::with_disk(Paths::under(root), disk))
}

fn message(id: i64, text: &str) -> Message {
    serde_json::from_value(serde_json::json!({
        "id": id, "token": "t", "actorType": "users", "actorId": "bo", "actorDisplayName": "Bo", "timestamp": id,
        "messageType": "comment", "message": text, "messageParameters": {}
    }))
    .unwrap()
}

fn conversation(token: &str, sensitive: bool) -> Conversation {
    serde_json::from_value(serde_json::json!({
        "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 5, "isSensitive": sensitive
    }))
    .unwrap()
}

/// An outbox of three, in the states a person may leave one in.
fn outbox() -> Vec<Outgoing> {
    let outgoing = |text: &str, reply_to, silent, queued_at, state| Outgoing {
        reference_id: vox_core::new_reference_id(),
        content: OutgoingContent::Text(text.into()),
        reply_to,
        reply_from: None,
        thread: None,
        silent,
        queued_at,
        state,
    };
    vec![
        outgoing("first", None, false, 10, OutgoingState::Unconfirmed),
        outgoing("second", Some(4), true, 11, OutgoingState::Failed { reason: "read-only".into() }),
        outgoing("third", None, false, 12, OutgoingState::Queued),
    ]
}

fn texts(outbox: &[Outgoing]) -> Vec<(String, OutgoingState)> {
    outbox
        .iter()
        .map(|outgoing| match &outgoing.content {
            OutgoingContent::Text(text) => (text.clone(), outgoing.state.clone()),
            other => (format!("{other:?}"), outgoing.state.clone()),
        })
        .collect()
}

#[test]
fn the_migration_into_sqlite_keeps_everything_and_runs_once() {
    let root = folder("migration");
    let (old, key) = signed_in(&root);
    old.save_outbox(&key, "t", &outbox()).unwrap();
    old.save(&key, "t", &Draft { text: "half typed".into(), reply_to: Some(3), ..Default::default() });
    let layout = vox_core::call_layout::Remembered { layout: vox_core::call_layout::LayoutChoice::Speaker, hide_without_video: true };
    old.save_call_layout(&key, "t", &layout).unwrap();
    old.save_reading_place(&key, "t", Some(ReadingPlace { message_id: 2, offset: -3.5 })).unwrap();
    old.cache_timeline(&key, "t", &[CachedRun { from: 1, to: i64::MAX, messages: vec![message(1, "one"), message(2, "two")] }]).unwrap();

    let (disk, files) = run_with_database(&root);
    assert_eq!(texts(&files.outbox(&key, "t")), texts(&outbox()), "in order, with their states");
    assert!(disk.is_open(&AccountKey::from_kept(key.clone())));
    assert_eq!(files.load(&key, "t").unwrap().text, "half typed");
    assert_eq!(files.call_layout(&key, "t"), layout);
    assert_eq!(files.reading_place(&key, "t"), Some(ReadingPlace { message_id: 2, offset: -3.5 }));
    let runs = files.cached_timeline(&key, "t");
    assert_eq!(runs.iter().map(|run| (run.from, run.to, run.messages.len())).collect::<Vec<_>>(), [(1, i64::MAX, 2)]);
    // The old files are renamed, and 2.0 finds none of them.
    let outbox_file = root.join("data").join(vox_core::files::folder_name(&key)).join("outbox/t.json");
    assert!(!outbox_file.exists());
    assert!(outbox_file.with_extension("json.migrated").exists());
    assert!(old.outbox(&key, "t").is_empty() && old.load(&key, "t").is_none(), "2.0 starts without them, and sends nothing twice");

    // A new start: nothing moves again, nothing is doubled.
    drop(files);
    drop(disk);
    let (_disk, files) = run_with_database(&root);
    assert_eq!(files.outbox(&key, "t").len(), 3);
    let _ = std::fs::remove_dir_all(root);
}

/// A run with a draft and a list kept: the root, the files, the disk, the account and its two files.
fn with_both_files(name: &str) -> (PathBuf, AccountFiles, Arc<SqliteDisk>, AccountKey, PathBuf, PathBuf) {
    let root = folder(name);
    let (_, key) = signed_in(&root);
    let (disk, files) = run_with_database(&root);
    files.save(&key, "t", &Draft { text: "typed".into(), ..Default::default() });
    files.keep_list(&key, &[conversation("t", false)], &[]).unwrap();
    let account = AccountKey::from_kept(key);
    let (state, cache) = (disk.state_path(&account), disk.cache_path(&account));
    (root, files, disk, account, state, cache)
}

#[cfg(unix)]
#[test]
fn the_databases_are_private_to_their_owner() {
    use std::os::unix::fs::PermissionsExt;
    let (root, _files, _disk, _account, state, cache) = with_both_files("private");
    for file in [&state, &cache] {
        assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600, "{}", file.display());
        assert_eq!(std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        for companion in &with_companions(file)[1..] {
            if companion.exists() {
                assert_eq!(std::fs::metadata(companion).unwrap().permissions().mode() & 0o777, 0o600, "SQLite's own {}", companion.display());
            }
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn signing_out_deletes_both_databases() {
    let (root, files, disk, account, state, cache) = with_both_files("signout");
    assert!(state.exists() && cache.exists());
    files.forget_account(&[]).unwrap();
    assert!(!disk.is_open(&account));
    for file in with_companions(&state).iter().chain(with_companions(&cache).iter()) {
        assert!(!file.exists(), "{} is gone", file.display());
    }
    // A write that comes after (a view closing as it happens) makes no database again.
    files.save_reading_place(account.as_str(), "t", Some(ReadingPlace { message_id: 1, offset: 0.0 })).unwrap();
    assert!(!state.exists() && !cache.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_emptied_cache_folder_starts_like_a_first_sign_in_and_keeps_the_outbox() {
    let root = folder("emptied");
    let (_, key) = signed_in(&root);
    {
        let (_disk, files) = run_with_database(&root);
        files.save_outbox(&key, "t", &outbox()).unwrap();
        files.keep_list(&key, &[conversation("t", false)], &[]).unwrap();
        files.cache_timeline(&key, "t", &[CachedRun { from: 1, to: i64::MAX, messages: vec![message(1, "one")] }]).unwrap();
        assert_eq!(files.cached_list(&key).len(), 1);
    }
    // The system empties the cache folder while the app is closed.
    std::fs::remove_dir_all(root.join("cache")).unwrap();
    let (_disk, files) = run_with_database(&root);
    assert!(files.cached_list(&key).is_empty(), "as after a first sign-in");
    assert!(files.cached_timeline(&key, "t").is_empty());
    assert_eq!(texts(&files.outbox(&key, "t")), texts(&outbox()), "nothing typed is lost");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn offline_search_finds_cached_messages_but_not_sensitive_ones() {
    let root = folder("search");
    let (_, key) = signed_in(&root);
    let (_disk, files) = run_with_database(&root);
    files.keep_list(&key, &[conversation("open", false), conversation("hush", true)], &[]).unwrap();
    files.cache_timeline(&key, "open", &[CachedRun { from: 1, to: i64::MAX, messages: vec![message(1, "The lunch plan"), message(3, "Trip to Århus")] }]).unwrap();
    files.cache_timeline(&key, "hush", &[CachedRun { from: 2, to: i64::MAX, messages: vec![message(2, "A secret plan")] }]).unwrap();
    let found = |text: &str| files.search_cached(&key, text, 10).into_iter().map(|(token, message)| (token, message.id)).collect::<Vec<_>>();
    assert_eq!(found("plan"), [("open".to_string(), 1)], "not the sensitive conversation's");
    assert_eq!(found("pla"), [("open".to_string(), 1)], "a word typed is the start of a word");
    assert_eq!(found("lunch plan"), [("open".to_string(), 1)], "every word");
    assert!(found("lan").is_empty(), "not inside a word");
    assert_eq!(found("aarhus"), [("open".to_string(), 3)], "folded as Go To folds");
    // The conversation made sensitive leaves the index; made ordinary again, it is found again.
    files.keep_list(&key, &[conversation("open", true)], &[]).unwrap();
    assert!(found("plan").is_empty());
    files.keep_list(&key, &[conversation("open", false), conversation("hush", false)], &[]).unwrap();
    assert_eq!(found("plan"), [("open".to_string(), 1), ("hush".to_string(), 2)].into_iter().rev().collect::<Vec<_>>(), "newest first");
    // Gone from the list: not found.
    files.keep_list(&key, &[], &["hush".to_string()]).unwrap();
    assert_eq!(found("plan"), [("open".to_string(), 1)]);
    // A message edited: found by its new words only.
    files.cache_timeline(&key, "open", &[CachedRun { from: 1, to: i64::MAX, messages: vec![message(1, "The dinner idea"), message(3, "Trip to Århus")] }]).unwrap();
    assert!(found("lunch").is_empty());
    assert_eq!(found("dinner"), [("open".to_string(), 1)]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_cache_of_another_version_is_dropped() {
    let root = folder("version");
    let (_, key) = signed_in(&root);
    let account = AccountKey::from_kept(key.clone());
    let cache = {
        let (disk, files) = run_with_database(&root);
        files.keep_list(&key, &[conversation("t", false)], &[]).unwrap();
        files.save(&key, "t", &Draft { text: "typed".into(), ..Default::default() });
        disk.cache_path(&account)
    };
    Connection::open(&cache).unwrap().pragma_update(None, "user_version", 99).unwrap();
    let (disk, files) = run_with_database(&root);
    assert!(files.cached_list(&key).is_empty(), "dropped and made again");
    assert_eq!(disk.cache_version(&account), Some(CACHE_VERSION));
    assert_eq!(files.load(&key, "t").unwrap().text, "typed", "what must survive did");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_state_file_of_a_later_version_keeps_the_run_on_the_files() {
    let root = folder("later");
    let (old, key) = signed_in(&root);
    old.save(&key, "t", &Draft { text: "from the files".into(), ..Default::default() });
    let account = AccountKey::from_kept(key.clone());
    let state = SqliteDisk::new(Paths::under(&root)).state_path(&account);
    private(&state).unwrap();
    Connection::open(&state).unwrap().pragma_update(None, "user_version", STATE_VERSION + 1).unwrap();
    let (_disk, files) = run_with_database(&root);
    assert!(!files.uses_database(&key));
    assert_eq!(files.load(&key, "t").unwrap().text, "from the files", "the files, untouched");
    assert!(root.join("data").join(vox_core::files::folder_name(&key)).join("drafts/t.json").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn messages_of_a_conversation_not_open_for_90_days_go_at_the_next_start() {
    let root = folder("prune");
    let (_, key) = signed_in(&root);
    let account = AccountKey::from_kept(key.clone());
    {
        let disk = SqliteDisk::new(Paths::under(&root));
        let long_ago = vox_core::now_seconds() - vox_core::files::CACHE_KEPT_FOR - 60;
        let recently = vox_core::now_seconds() - 60;
        let runs = |id| [CachedRun { from: id, to: i64::MAX, messages: vec![message(id, "kept?")] }];
        let old = vox_core::files::timeline_write("old", &runs(1), long_ago);
        let new = vox_core::files::timeline_write("new", &runs(2), recently);
        disk.write(&account, &[old, new]).unwrap();
    }
    let (_disk, files) = run_with_database(&root);
    assert!(files.cached_timeline(&key, "old").is_empty());
    assert_eq!(files.cached_timeline(&key, "new").len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_cached_list_reads_back_as_listed() {
    let root = folder("list");
    let (_, key) = signed_in(&root);
    let (_disk, files) = run_with_database(&root);
    files.keep_list(&key, &[conversation("a", false), conversation("b", true)], &[]).unwrap();
    files.keep_list(&key, &[], &["a".to_string()]).unwrap();
    let listed = files.cached_list(&key);
    assert_eq!(listed, [conversation("b", true)]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn two_accounts_are_held_at_once_and_come_back_after_a_restart() {
    let root = folder("two-accounts");
    let work = Account { server: "https://work.example.com/".into(), login_name: "ann".into(), user_id: "ann".into(), ..Default::default() };
    let home = Account { server: "https://home.example.org/nextcloud".into(), login_name: "ann".into(), user_id: "ann".into(), ..Default::default() };
    {
        let (_disk, files) = run_with_database(&root);
        files.save_account(&work).unwrap();
        files.save_account(&home).unwrap();
        // One token on both servers: two conversations, one in each account's database pair.
        files.keep_list(&work.key(), &[conversation("t", false), conversation("w", false)], &[]).unwrap();
        files.keep_list(&home.key(), &[conversation("t", true)], &[]).unwrap();
        files.save_outbox(&work.key(), "t", &outbox()).unwrap();
    }
    // A restart: a new run of the app, both accounts read back with what each kept.
    let (disk, files) = run_with_database(&root);
    assert_eq!(files.accounts().iter().map(Account::key).collect::<Vec<_>>(), [work.key(), home.key()], "in the order they signed in");
    assert_eq!(files.account().map(|account| account.key()), Some(work.key()), "2.x's one account is the first");
    let tokens = |key: &str| files.cached_list(key).into_iter().map(|conversation| (conversation.token, conversation.is_sensitive)).collect::<Vec<_>>();
    let mut at_work = tokens(&work.key());
    at_work.sort();
    assert_eq!(at_work, [("t".to_string(), false), ("w".to_string(), false)]);
    assert_eq!(tokens(&home.key()), [("t".to_string(), true)]);
    assert_eq!(files.outbox(&work.key(), "t").len(), 3);
    assert!(files.outbox(&home.key(), "t").is_empty(), "the outbox is the account's");
    let (work_key, home_key) = (AccountKey::of(&work), AccountKey::of(&home));
    for key in [&work_key, &home_key] {
        assert!(disk.state_path(key).exists() && disk.cache_path(key).exists(), "a database pair for {key}");
    }
    // Signing out of one leaves the other and all it kept.
    files.forget(&work.key(), &[]).unwrap();
    assert_eq!(files.accounts().iter().map(Account::key).collect::<Vec<_>>(), [home.key()]);
    assert!(!disk.state_path(&work_key).exists() && !disk.cache_path(&work_key).exists());
    assert_eq!(tokens(&home.key()), [("t".to_string(), true)]);
    assert!(files.cached_list(&work.key()).is_empty());
    // The last one takes the rest with it.
    files.forget(&home.key(), &[]).unwrap();
    assert!(files.accounts().is_empty() && !disk.state_path(&home_key).exists());
    let _ = std::fs::remove_dir_all(root);
}
