//! Two accounts held at once in one app store, each on a fake server of its own (docs/store.md, 9): the merged list,
//! intents reaching their own account's server alone, the status for all, the call manager across accounts, whose
//! messages are one's own, and each account's refresh its own.

use super::*;
use crate::account::MemoryCredentials;
use crate::list_filter::Accounts;
use crate::store::views::ListView;
use serde_json::json;
use std::sync::Mutex as StdMutex;

struct Quiet;

impl AccountPlatform for Quiet {
    fn event(&self, _event: AccountEvent) {}
    fn alerting(&self) -> crate::notifications::Alerting {
        crate::notifications::Alerting::default()
    }
}

/// A fake server: every request's method and path noted; the list answers `listed`; setting the status is refused
/// where `refuses_status`; every other write answers ok.
async fn serve(listed: Vec<serde_json::Value>, refuses_status: bool) -> (String, Arc<StdMutex<Vec<String>>>) {
    let noted = Arc::new(StdMutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let kept = noted.clone();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut socket, _)) = listener.accept().await {
            let (noted, listed) = (kept.clone(), listed.clone());
            tokio::spawn(async move {
                let mut request = [0u8; 8192];
                let mut read = socket.read(&mut request).await.unwrap_or(0);
                // The body, where one is announced, may come after the head.
                let length = |bytes: &[u8]| {
                    let text = String::from_utf8_lossy(bytes).to_lowercase();
                    let announced = text.lines().find_map(|line| line.strip_prefix("content-length:").and_then(|value| value.trim().parse::<usize>().ok()));
                    text.find("\r\n\r\n").map(|end| (end + 4, announced.unwrap_or(0)))
                };
                while let Some((start, announced)) = length(&request[..read]) {
                    if read >= start + announced || read == request.len() {
                        break;
                    }
                    match socket.read(&mut request[read..]).await {
                        Ok(0) | Err(_) => break,
                        Ok(more) => read += more,
                    }
                }
                let head = String::from_utf8_lossy(&request[..read]).to_string();
                let body = head.split_once("\r\n\r\n").map(|(_, body)| body.to_owned()).unwrap_or_default();
                let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                let line = line.split('?').next().unwrap_or_default().to_owned();
                // A read notes what it was asked to read to: a marker, or nothing (to the newest).
                noted.lock().unwrap().push(if line.ends_with("/read") { format!("{line} {body}") } else { line.clone() });
                let room = "/ocs/v2.php/apps/spreed/api/v4/room";
                let chat = "/ocs/v2.php/apps/spreed/api/v1/chat";
                let read_to_newest = line.starts_with("POST") && line.ends_with("/read") && !body.contains("lastReadMessage");
                let (code, data) = if let Some(token) = line.strip_prefix(&format!("POST {chat}/")).and_then(|path| path.strip_suffix("/read")).filter(|_| read_to_newest) {
                    // Read to the newest: the answer names the marker, the host's id of its newest message.
                    let mut found = listed.iter().find(|conversation| conversation["token"] == token).cloned().unwrap_or(json!(null));
                    found["lastReadMessage"] = json!(NEWEST_ON_THE_HOST);
                    found["unreadMessages"] = json!(0);
                    (200, found)
                } else if line == format!("GET {room}") {
                    (200, json!(listed))
                } else if let Some(token) = line.strip_prefix(&format!("GET {room}/")) {
                    (200, listed.iter().find(|conversation| conversation["token"] == token).cloned().unwrap_or(json!(null)))
                } else if let Some((token, on)) = line.strip_suffix("/sensitive").and_then(|line| {
                    let (method, path) = line.split_once(' ')?;
                    Some((path.strip_prefix(&format!("{room}/"))?.to_owned(), method == "POST"))
                }) {
                    let mut found = listed.iter().find(|conversation| conversation["token"] == token.as_str()).cloned().unwrap_or(json!(null));
                    found["isSensitive"] = json!(on);
                    (200, found)
                } else if line.ends_with("/user_status/status") {
                    if refuses_status {
                        (500, json!(null))
                    } else {
                        (200, json!({ "userId": "ann", "status": "away" }))
                    }
                } else if line.starts_with("GET") {
                    (200, json!({}))
                } else {
                    (200, json!(null))
                };
                let body = json!({ "ocs": { "meta": { "status": if code == 200 { "ok" } else { "failure" }, "statuscode": code }, "data": data } }).to_string();
                let answer = format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    (address, noted)
}

/// The newest message's id in a pair's conversation, as its host names it on both copies.
const NEWEST_ON_THE_HOST: i64 = 2750;

fn conversation(token: &str, name: &str, activity: i64, unread: u32) -> serde_json::Value {
    json!({ "id": 1, "token": token, "type": 2, "displayName": name, "participantType": 3, "lastActivity": activity, "unreadMessages": unread, "notificationLevel": 1 })
}

/// Account `user` on the server at `server`, signed in, in `app`, its list `listed`.
fn signed_in(app: &Arc<AppStore>, server: &str, user: &str, listed: &[serde_json::Value]) -> AccountDriver {
    signed_in_having(app, server, user, listed, &["archived-conversations-v2"])
}

/// [`signed_in`], its Talk having `features`.
fn signed_in_having(app: &Arc<AppStore>, server: &str, user: &str, listed: &[serde_json::Value], features: &[&str]) -> AccountDriver {
    let driver = AccountDriver::in_app(app.clone(), Handle::current(), Arc::new(Quiet), Arc::new(MemoryCredentials::default()), "test");
    let client = Client::new(server, "test").unwrap().signed_in(Credentials { login_name: user.into(), app_password: "none".into() });
    let talk = TalkCapabilities {
        version: "22.0.0".into(),
        features: features.iter().map(|feature| feature.to_string()).collect(),
        chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
        attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
        config: json!({}),
    };
    let server_version = talk_api::capabilities::ServerVersion { major: 32, minor: 0, micro: 0, string: "32.0.0".into() };
    let user_status = Some(talk_api::capabilities::UserStatusSupport { emoji: true, busy: true });
    let capabilities = Capabilities { server: server_version, talk: Some(talk), reference_api: false, push: None, user_status, notifications: false };
    let account = Account { server: server.into(), login_name: user.into(), user_id: user.into(), display_name: user.into(), trusted_certificates: Vec::new() };
    let conversations = listed.iter().map(|value| serde_json::from_value(value.clone()).unwrap()).collect();
    driver.signed_in_for_test(Session { account, client, capabilities, network: Default::default() }, conversations);
    driver
}

async fn until(what: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !what() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(what(), "in time");
}

struct Two {
    app: Arc<AppStore>,
    work: AccountDriver,
    home: AccountDriver,
    at_work: Arc<StdMutex<Vec<String>>>,
    at_home: Arc<StdMutex<Vec<String>>>,
}

impl Two {
    /// Work's list: "t" (Design review, unread) and "w"; home's: "t" too (Family, unread), one token on two servers.
    /// Home's server refuses a status.
    async fn new() -> Self {
        let work_list = vec![conversation("t", "Design review", 30, 2), conversation("w", "Budget", 10, 0)];
        let home_list = vec![conversation("t", "Family", 20, 1)];
        let (work_server, at_work) = serve(work_list.clone(), false).await;
        let (home_server, at_home) = serve(home_list.clone(), true).await;
        let app = AppStore::new();
        let work = signed_in(&app, &work_server, "ann", &work_list);
        let home = signed_in(&app, &home_server, "annie", &home_list);
        Self { app, work, home, at_work, at_home }
    }

    fn work_key(&self) -> AccountKey {
        self.work.account_key().unwrap()
    }

    fn home_key(&self) -> AccountKey {
        self.home.account_key().unwrap()
    }
}

fn names(rows: &[crate::store::views::Row]) -> Vec<(String, String)> {
    rows.iter().map(|row| (row.key.account.to_string(), row.conversation.display_name.clone())).collect()
}

#[tokio::test]
async fn the_merged_list_holds_both_accounts_and_the_filter_narrows_it() {
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    assert_eq!(two.app.accounts(), [work.clone(), home.clone()], "in the order they signed in");
    let every = two.app.rows(&ListView::default(), &[]);
    assert_eq!(
        names(&every.conversations),
        [(work.to_string(), "Design review".into()), (home.to_string(), "Family".into()), (work.to_string(), "Budget".into())],
        "one list, newest first, each row with its account"
    );
    assert_eq!(every.conversations[1].key, home.conversation("t"), "one token on two servers is two rows");
    let home_alone = two.app.rows(&ListView { accounts: Accounts::One(home.clone()), ..ListView::default() }, &[]);
    assert_eq!(names(&home_alone.conversations), [(home.to_string(), "Family".into())]);
    let unread = two.app.rows(&ListView { show: crate::list_filter::Show::Unread, ..ListView::default() }, &[]);
    assert_eq!(names(&unread.shown).len(), 2, "both accounts' unread");
    // The summary follows the filter.
    let summary = two.app.summary(&Accounts::All);
    assert_eq!((summary.unread_conversations, summary.first_unread), (2, Some(work.conversation("t"))));
    let summary = two.app.summary(&Accounts::One(home.clone()));
    assert_eq!((summary.unread_conversations, summary.first_unread), (1, Some(home.conversation("t"))));
    // Here per conversation, from that conversation's own account.
    assert!(two.app.here(&home.conversation("t")).is_some() && two.app.here(&home.conversation("w")).is_none(), "home has no w");
    // Signed out, an account's rows leave the merged list.
    two.home.sign_out();
    assert_eq!(two.app.accounts(), std::slice::from_ref(&work));
    assert!(two.app.rows(&ListView::default(), &[]).conversations.iter().all(|row| row.key.account == work));
    two.work.sign_out();
}

#[tokio::test]
async fn an_intent_on_one_account_never_reaches_the_others_server() {
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    let favorite = Action::SetFavorite { conversation: home.conversation("t"), favorite: true };
    two.app.act_and_wait(Origin::Person(Gesture::Click), favorite).await.unwrap();
    assert!(two.at_home.lock().unwrap().iter().any(|line| line.ends_with("/room/t/favorite")), "home's server took it");
    assert!(!two.at_work.lock().unwrap().iter().any(|line| line.contains("favorite")), "work's never heard: {:?}", two.at_work.lock().unwrap());
    assert!(two.home.conversation("t").unwrap().is_favorite && !two.work.conversation("t").unwrap().is_favorite, "shown on home's row alone");
    // An account not signed in queues nothing anywhere.
    let elsewhere = AccountKey::from_kept("ann@elsewhere.example.net").conversation("t");
    assert!(two.app.act(Origin::Person(Gesture::Click), Action::SetFavorite { conversation: elsewhere, favorite: true }).is_none());
    let _ = work;
    two.work.sign_out();
    two.home.sign_out();
}

#[tokio::test]
async fn the_status_for_all_reaches_both_and_names_the_one_that_failed() {
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    let outcome = two.app.set_status(Origin::Person(Gesture::Menu), StatusType::Away).await;
    assert_eq!(outcome.sent, [work.clone(), home.clone()]);
    assert_eq!(outcome.failed.iter().map(|(key, error)| (key.clone(), error.status())).collect::<Vec<_>>(), [(home.clone(), Some(500))], "home's server refused it");
    let status_writes = |noted: &Arc<StdMutex<Vec<String>>>| noted.lock().unwrap().iter().filter(|line| line.starts_with("PUT") && line.ends_with("/user_status/status")).count();
    assert_eq!((status_writes(&two.at_work), status_writes(&two.at_home)), (1, 1), "each in its own lane");
    // The person is told the account it failed for (its key, as it has no label here).
    let said = outcome.say(crate::failure::Action::SetPresence, &crate::accounts::Labels::default()).unwrap();
    assert!(said.starts_with(&format!("On {home}: ")), "{said}");
    assert!(said.ends_with(&crate::failure::say(crate::failure::Action::SetPresence, &outcome.failed[0].1)), "{said}");
    // A lasting override on work: the next status for all skips it.
    two.app.set_status_override(&work, Some(StatusType::Away));
    let outcome = two.app.set_status(Origin::Person(Gesture::Menu), StatusType::Online).await;
    assert_eq!(outcome.sent, std::slice::from_ref(&home));
    assert_eq!(status_writes(&two.at_work), 1, "work kept its own");
    // Sent for one account alone, and failed: the sentence as with one account.
    let said = outcome.say(crate::failure::Action::SetPresence, &crate::accounts::Labels::default()).unwrap();
    assert_eq!(said, crate::failure::say(crate::failure::Action::SetPresence, &outcome.failed[0].1));
    two.work.sign_out();
    two.home.sign_out();
}

#[tokio::test]
async fn the_call_manager_keys_calls_by_conversation_across_accounts() {
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    let crate::calls::Start::Begin { generation, .. } = two.work.start_call("t", false) else { panic!("a new call") };
    assert!(two.work.calls(|calls| calls.in_call("t")) && !two.home.calls(|calls| calls.in_call("t")), "home's t is another conversation");
    assert_eq!(two.home.calls(|calls| (calls.current().is_none(), calls.busy())), (true, true), "a call on elsewhere");
    assert_eq!(two.app.calls().current_call(), Some(work.conversation("t")));
    // One call at a time: home's call replaces work's.
    let start = two.home.start_call("t", false);
    assert!(matches!(&start, crate::calls::Start::Begin { replaces: Some((replaced, ended, _)), .. } if *replaced == work.conversation("t") && *ended == generation), "{start:?}");
    assert_eq!(two.app.calls().current_call(), Some(home.conversation("t")));
    assert!(two.app.summary(&Accounts::One(work.clone())).badge == crate::store::summary::Badge::InCall, "in a call shows on every account");
    two.work.sign_out();
    two.home.sign_out();
}

/// Call waiting across accounts (docs/store.md, 8.4): a call on home rings as waiting during work's, Hold & Answer
/// holds work's and starts home's beside it, Resume swaps them, and the held call's end leaves nothing held.
#[tokio::test]
async fn hold_and_answer_and_resume_go_through_one_manager_across_accounts() {
    use crate::store::calls::{RingLook, WaitingOffer};
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    assert_eq!(two.home.ring_look("t"), RingLook::Ring, "no call: a ring");
    let crate::calls::Start::Begin { generation: first, .. } = two.work.start_call("t", false) else { panic!("a new call") };
    let joining = RingLook::Waiting { offers: vec![WaitingOffer::AnswerEnding, WaitingOffer::Decline] };
    assert_eq!(two.home.ring_look("t"), joining, "work's call on its way in: waiting, without Hold & Answer");
    assert!(two.work.call_joined(first));
    assert_eq!(two.home.ring_look("t").waiting(), (true, true), "work's call up: Hold & Answer offered");
    let answered = two.home.answer_holding("t", false);
    let crate::calls::Start::Begin { generation: second, replaces: None } = answered.start else { panic!("home's call beside work's: {answered:?}") };
    assert_eq!(answered.held, Some((work.conversation("t"), first)));
    let current = two.app.calls().current_call();
    assert_eq!((current, two.home.held_call()), (Some(home.conversation("t")), Some((work.conversation("t"), first))));
    assert!(two.work.calls(|calls| !calls.in_call("t")) && two.home.calls(|calls| calls.in_call("t")));
    // Resume waits for home's call to be up; then work's is current and home's held.
    assert!(two.work.resume_held().is_none(), "home's call is on its way in");
    assert!(two.home.call_joined(second));
    let swap = two.work.resume_held().expect("resumed");
    assert_eq!((swap.resumed, swap.held), ((work.conversation("t"), first), Some((home.conversation("t"), second))));
    // Home's call, held, ends: nothing is held, and work's goes on.
    assert!(two.home.held_over(second) && two.work.held_call().is_none());
    assert_eq!(two.app.calls().current_call(), Some(work.conversation("t")));
    two.work.sign_out();
    two.home.sign_out();
}

#[tokio::test]
async fn mine_holds_across_both_identities() {
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    let message = |actor_type: &str, actor_id: &str| -> Message {
        serde_json::from_value(json!({ "id": 40, "token": "t", "actorType": actor_type, "actorId": actor_id, "actorDisplayName": "Ann",
            "timestamp": 40, "message": "Hello", "messageParameters": [], "systemMessage": "", "messageType": "comment" }))
        .unwrap()
    };
    // Home's identity writing in a conversation on work's server, as a federated actor: one's own on work too.
    let from_home = message("federated_users", home.as_str());
    let from_work = message("federated_users", work.as_str());
    assert!(two.work.own().is_mine(&from_home) && two.home.own().is_mine(&from_work));
    assert!(two.work.own().is_mine(&message("users", "ann")) && !two.work.own().is_mine(&message("users", "annie")));
    assert!(!two.work.own().is_account(&from_home), "not work's to edit");
    // So it counts as nothing unread on work's row, and offers no Mark Unread from Here.
    assert!(!crate::timeline::offers_unread_from_here(&from_home, &two.work.own()));
    assert_eq!(crate::timeline::count_unread([&from_home], 0, &two.work.own()), 0);
    assert_eq!(crate::timeline::count_unread([&message("users", "bob")], 0, &two.work.own()), 1);
    // Home signs out: its actor is no longer one's own on work.
    two.home.sign_out();
    assert!(!two.work.own().is_mine(&from_home));
    two.work.sign_out();
}

#[tokio::test]
async fn one_accounts_refresh_does_not_mark_the_others() {
    let two = Two::new().await;
    let lists = |noted: &Arc<StdMutex<Vec<String>>>| noted.lock().unwrap().iter().filter(|line| line.starts_with("GET") && line.ends_with("/api/v4/room")).count();
    let rooms = |noted: &Arc<StdMutex<Vec<String>>>| noted.lock().unwrap().iter().filter(|line| line.starts_with("GET") && line.ends_with("/api/v4/room/t")).count();
    two.work.refresh();
    until(|| lists(&two.at_work) == 1).await;
    // Marked stale on work: work's server fetches it alone, home's hears nothing.
    two.work.stale("t");
    until(|| rooms(&two.at_work) == 1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!((lists(&two.at_home), rooms(&two.at_home)), (0, 0), "home's server: {:?}", two.at_home.lock().unwrap());
    // Each account's request clock is its own: work's list moved work's alone.
    assert_eq!(two.home.state().list.clock(), crate::store::Clock::START);
    assert!(two.work.state().list.clock() > crate::store::Clock::START);
    two.work.sign_out();
    two.home.sign_out();
}

/// A second account added beside the first, then removed (SPEC.md, "More than one account"): its rows leave the
/// merged list, its credential and its files go, the first account's stay, and the labels go with one account left.
#[tokio::test]
async fn an_account_removed_takes_its_rows_its_credential_and_its_files_and_leaves_the_other() {
    let root = std::env::temp_dir().join(format!("vox-core-remove-{}", crate::new_reference_id()));
    let files = crate::files::AccountFiles::new(crate::files::Paths::under(&root));
    let work_list = vec![conversation("t", "Design review", 30, 2)];
    let home_list = vec![conversation("t", "Family", 20, 1)];
    let (work_server, _) = serve(work_list.clone(), false).await;
    let (home_server, at_home) = serve(home_list.clone(), false).await;
    let app = AppStore::new();
    let work = signed_in(&app, &work_server, "ann", &work_list);
    // The second account, with a credential kept and files of its own.
    let credentials = Arc::new(MemoryCredentials::default());
    let home = AccountDriver::in_app(app.clone(), Handle::current(), Arc::new(Quiet), credentials.clone(), "test");
    let home_account = Account { server: home_server.clone(), login_name: "annie".into(), user_id: "annie".into(), display_name: "Annie".into(), trusted_certificates: Vec::new() };
    let work_account = work.session().unwrap().account;
    files.save_account(&work_account).unwrap();
    files.save_account(&home_account).unwrap();
    credentials.save(&home_account.key(), &Credentials { login_name: "annie".into(), app_password: "secret".into() }).await.unwrap();
    std::fs::create_dir_all(files.paths().account_data(&home_account.key())).unwrap();
    std::fs::create_dir_all(files.paths().account_data(&work_account.key())).unwrap();
    let client = Client::new(&home_server, "test").unwrap().signed_in(Credentials { login_name: "annie".into(), app_password: "secret".into() });
    let capabilities = work.session().unwrap().capabilities;
    let conversations = home_list.iter().map(|value| serde_json::from_value(value.clone()).unwrap()).collect();
    home.signed_in_for_test(Session { account: home_account.clone(), client, capabilities, network: Default::default() }, conversations);
    assert_eq!(app.rows(&ListView::default(), &[]).conversations.len(), 2, "one token on two servers is two rows");
    let accounts = files.accounts();
    assert!(crate::accounts::labels(&accounts, &HashMap::new()).any(), "two accounts are labelled");

    assert!(home.remove(&files, &[]), "the server was told");
    until(|| at_home.lock().unwrap().iter().any(|line| line.starts_with("DELETE") && line.contains("apppassword"))).await;
    let deadline = Instant::now() + Duration::from_secs(5);
    while credentials.load(&home_account.key()).await.unwrap().is_some() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(credentials.load(&home_account.key()).await.unwrap().is_none(), "its credential goes");
    assert_eq!(app.accounts(), [AccountKey::of(&work_account)], "the first account stays");
    let rows = app.rows(&ListView::default(), &[]);
    assert_eq!(names(&rows.conversations), [(work_account.key(), "Design review".to_string())]);
    assert_eq!(files.accounts(), std::slice::from_ref(&work_account), "its line goes from the accounts kept");
    assert!(!files.paths().account_data(&home_account.key()).exists(), "its files go");
    assert!(files.paths().account_data(&work_account.key()).exists(), "the other's stay");
    assert!(!crate::accounts::labels(&files.accounts(), &HashMap::new()).any(), "no labels with one account");
    let _ = std::fs::remove_dir_all(root);
}

/// The accounts kept and their labels come back as they were after a restart: `accounts.json` in the order they were
/// added, and each account's label, colour and lasting status in `settings.json`.
#[test]
fn the_accounts_and_their_labels_come_back_after_a_restart() {
    let root = std::env::temp_dir().join(format!("vox-core-labels-{}", crate::new_reference_id()));
    let paths = crate::files::Paths::under(&root);
    let work = Account { server: "https://cloud.acme.example/".into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
    let home = Account { server: "https://home.example/".into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
    {
        let files = crate::files::AccountFiles::new(paths.clone());
        files.save_account(&work).unwrap();
        files.save_account(&home).unwrap();
        let mut settings = crate::settings::Settings::default();
        settings.change_account(&home.key(), |own| {
            own.label = Some("Private".into());
            own.colour = Some(crate::accounts::LabelColour::Green.key().into());
            own.set_status_override(Some(StatusType::Dnd));
        });
        settings.account_filter = home.key();
        crate::settings::write(&paths.config, &settings).unwrap();
    }
    let files = crate::files::AccountFiles::new(paths.clone());
    let settings = crate::settings::read(&paths.config, crate::settings_rows::Platform::Linux);
    assert_eq!(files.accounts(), [work.clone(), home.clone()]);
    let labels = crate::accounts::labels(&files.accounts(), &settings.accounts);
    assert_eq!(labels.text(&AccountKey::of(&work)), "Acme");
    assert_eq!(labels.of(&AccountKey::of(&home)), crate::accounts::AccountLabel { text: "Private".into(), colour: Some(crate::accounts::LabelColour::Green) });
    assert_eq!(settings.account(&home.key()).status_override(), Some(StatusType::Dnd));
    let signed_in = [AccountKey::of(&work), AccountKey::of(&home)];
    assert_eq!(settings.accounts_shown(&signed_in), Accounts::One(AccountKey::of(&home)));
    assert_eq!(settings.accounts_shown(&signed_in[..1]), Accounts::All, "a filter on an account gone shows every one");
    let mut forgotten = settings.clone();
    forgotten.forget_account(&home.key());
    assert!(forgotten.accounts.is_empty() && forgotten.account_filter.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

/// A fake server that keeps one account's status as Nextcloud does: the status, and a predefined message's id or
/// words of one's own; each write noted.
async fn serve_status(start: &str) -> (String, Arc<StdMutex<(String, Option<String>, Option<String>)>>, Arc<StdMutex<Vec<String>>>) {
    let state = Arc::new(StdMutex::new((start.to_owned(), None::<String>, None::<String>)));
    let noted = Arc::new(StdMutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (kept, kept_noted) = (state.clone(), noted.clone());
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut socket, _)) = listener.accept().await {
            let (state, noted) = (kept.clone(), kept_noted.clone());
            tokio::spawn(async move {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let whole = String::from_utf8_lossy(&request[..read]).to_string();
                let line = whole.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                let line = line.split('?').next().unwrap_or_default().to_owned();
                let body = whole.split("\r\n\r\n").nth(1).unwrap_or_default().to_owned();
                let field = |name: &str| -> Option<String> {
                    let value: serde_json::Value = serde_json::from_str(&body).ok()?;
                    value.get(name).and_then(|value| value.as_str()).map(str::to_owned)
                };
                let status_path = "/ocs/v2.php/apps/user_status/api/v1/user_status";
                {
                    let mut state = state.lock().unwrap();
                    if line == format!("PUT {status_path}/status") {
                        state.0 = field("statusType").unwrap_or_default();
                    } else if line == format!("PUT {status_path}/message/predefined") {
                        (state.1, state.2) = (field("messageId"), None);
                    } else if line == format!("PUT {status_path}/message/custom") {
                        (state.1, state.2) = (None, field("message"));
                    } else if line == format!("DELETE {status_path}/message") {
                        (state.1, state.2) = (None, None);
                    }
                }
                if !line.starts_with("GET") {
                    noted.lock().unwrap().push(line.clone());
                }
                let (status, id, words) = state.lock().unwrap().clone();
                let own = json!({ "userId": "ann", "status": status, "messageId": id, "messageIsPredefined": id.is_some(), "message": words, "statusIsUserDefined": true });
                let data = if line.starts_with(&format!("GET {status_path}")) || line.contains("/user_status/") { own } else if line.starts_with("GET /ocs/v2.php/apps/spreed/api/v4/room") { json!([]) } else { json!(null) };
                let body = json!({ "ocs": { "meta": { "status": "ok", "statuscode": 200 }, "data": data } }).to_string();
                let answer = format!("HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            });
        }
    });
    (address, state, noted)
}

#[tokio::test]
async fn in_a_call_every_account_shows_it_and_gets_its_earlier_status_back_unless_it_changed() {
    let (work_server, _, at_work) = serve_status("online").await;
    let (home_server, home, at_home) = serve_status("away").await;
    let (lab_server, lab, at_lab) = serve_status("dnd").await;
    let app = AppStore::new();
    let work = signed_in(&app, &work_server, "ann", &[]);
    let home_driver = signed_in(&app, &home_server, "annie", &[]);
    let lab_driver = signed_in(&app, &lab_server, "ann", &[]);
    let call = work.account_key().unwrap().conversation("t");
    // A call on work: home shows "In a call"; work is Talk's to set; lab's Do Not Disturb says more, and stays.
    app.clone().call_began(call.clone()).await;
    assert_eq!(home.lock().unwrap().clone(), ("busy".to_owned(), Some("call".to_owned()), None));
    assert!(at_work.lock().unwrap().is_empty(), "the call's own account is left to Talk");
    assert_eq!((lab.lock().unwrap().0.as_str(), at_lab.lock().unwrap().len()), ("dnd", 0));
    // After the call: away again, the call's message gone.
    app.clone().call_ended(call.clone()).await;
    assert_eq!(home.lock().unwrap().clone(), ("away".to_owned(), None, None));
    let writes = at_home.lock().unwrap().len();
    // Changed during the call (the person, or elsewhere): it stays.
    app.clone().call_began(call.clone()).await;
    *home.lock().unwrap() = ("online".to_owned(), None, Some("Lunch".to_owned()));
    app.clone().call_ended(call.clone()).await;
    assert_eq!(home.lock().unwrap().clone(), ("online".to_owned(), None, Some("Lunch".to_owned())));
    assert_eq!(at_home.lock().unwrap().len(), writes + 2, "set for the call (status and message), never put back");
    // An account with a lasting status of its own takes no part, and nothing at all with the setting off.
    app.set_status_override(&home_driver.account_key().unwrap(), Some(StatusType::Away));
    app.clone().call_began(call.clone()).await;
    app.clone().call_ended(call.clone()).await;
    app.set_status_override(&home_driver.account_key().unwrap(), None);
    app.set_in_call_for_all(false);
    app.clone().call_began(call.clone()).await;
    assert_eq!(at_home.lock().unwrap().len(), writes + 2);
    for driver in [work, home_driver, lab_driver] {
        driver.sign_out();
    }
}

#[tokio::test]
async fn a_quit_right_after_the_call_waits_for_the_earlier_status_to_be_back() {
    let (work_server, _, _) = serve_status("online").await;
    let (home_server, home, _) = serve_status("away").await;
    let app = AppStore::new();
    let work = signed_in(&app, &work_server, "ann", &[]);
    let home_driver = signed_in(&app, &home_server, "annie", &[]);
    let call = work.account_key().unwrap().conversation("t");
    app.statuses_settled().await;
    app.clone().call_began(call.clone()).await;
    assert_eq!(home.lock().unwrap().0, "busy");
    // The leave hands the put-back to a task of its own, as the driver does; a quit (or an update's restart) right
    // after it finds the put-back counted before the task has had a turn, and waits for it.
    let put_back = tokio::spawn(app.clone().call_ended(call.clone()));
    app.statuses_settled().await;
    assert_eq!(home.lock().unwrap().clone(), ("away".to_owned(), None, None));
    put_back.await.unwrap();
    app.statuses_settled().await;
    for driver in [work, home_driver] {
        driver.sign_out();
    }
}

#[tokio::test]
async fn a_federated_pair_is_one_row_counted_once_and_read_on_both_copies() {
    // Work hosts "Federated review"; home has its federated copy, as the lab's two servers list it.
    let work_list = vec![conversation("host1", "Federated review", 30, 2), conversation("w", "Budget", 10, 0)];
    let (work_server, at_work) = serve(work_list.clone(), false).await;
    let mut proxy = conversation("proxy1", "Federated review", 30, 2);
    proxy["remoteServer"] = json!(work_server.trim_end_matches('/'));
    proxy["remoteToken"] = json!("host1");
    let home_list = vec![proxy, conversation("h", "Family", 20, 1)];
    let (home_server, at_home) = serve(home_list.clone(), false).await;
    let app = AppStore::new();
    let features = ["archived-conversations-v2", "chat-read-marker"];
    let work = signed_in_having(&app, &work_server, "ann", &work_list, &features);
    let home = signed_in_having(&app, &home_server, "annie", &home_list, &features);
    let (work_key, home_key) = (work.account_key().unwrap(), home.account_key().unwrap());
    // One row, the host's copy by default; the other quiet.
    let rows = app.rows(&ListView::default(), &[]);
    assert_eq!(names(&rows.conversations), [(work_key.to_string(), "Federated review".into()), (home_key.to_string(), "Family".into()), (work_key.to_string(), "Budget".into())]);
    assert_eq!(app.summary(&Accounts::All).unread_conversations, 2, "the pair's unread counted once, with Family's");
    assert_eq!(app.quiet_tokens(&home_key), std::collections::HashSet::from(["proxy1".to_string()]));
    assert!(app.quiet_tokens(&work_key).is_empty());
    // The person chooses home's copy: its row in the pair's place, work's copy quiet.
    let (origin, chosen) = app.choose_copy(&home_key.conversation("proxy1")).unwrap();
    assert_eq!((origin.as_str(), &chosen), (format!("host1 {}", work_server.trim_start_matches("http://").trim_end_matches('/')).as_str(), &home_key));
    let rows = app.rows(&ListView::default(), &[]);
    assert_eq!(rows.conversations.iter().map(|row| row.key.clone()).collect::<Vec<_>>(), [home_key.conversation("proxy1"), home_key.conversation("h"), work_key.conversation("w")]);
    assert_eq!(app.quiet_tokens(&work_key), std::collections::HashSet::from(["host1".to_string()]));
    // A message alerts once, whichever copy tells it first; a quiet copy's alert opens the shown copy.
    let pairs = app.pairs();
    assert!(app.first_alert(&pairs, &work_key.conversation("host1"), 2741));
    assert!(!app.first_alert(&pairs, &home_key.conversation("proxy1"), 2741), "the other copy's alert of the same message");
    assert!(app.first_alert(&pairs, &home_key.conversation("proxy1"), 2742));
    assert!(app.first_alert(&pairs, &work_key.conversation("w"), 2741), "not in a pair");
    assert_eq!(app.opens(&work_key.conversation("host1")), home_key.conversation("proxy1"));
    assert_eq!(app.opens(&work_key.conversation("w")), work_key.conversation("w"));
    // Filtered to work: work's copy shows, and counts.
    let only_work = ListView { accounts: Accounts::One(work_key.clone()), ..ListView::default() };
    assert_eq!(names(&app.rows(&only_work, &[]).conversations), [(work_key.to_string(), "Federated review".into()), (work_key.to_string(), "Budget".into())]);
    assert_eq!(app.summary(&Accounts::One(work_key.clone())).unread_conversations, 1);
    // Reading the shown copy reads the other: the same message id on both servers, once each.
    home.act(Origin::Person(Gesture::Click), Action::MarkRead { conversation: home_key.conversation("proxy1"), up_to: 2741 });
    let read = |noted: &Arc<StdMutex<Vec<String>>>, token: &str| noted.lock().unwrap().iter().filter(|line| line.starts_with("POST") && line.contains(&format!("/chat/{token}/read"))).count();
    until(|| read(&at_home, "proxy1") == 1 && read(&at_work, "host1") == 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((read(&at_home, "proxy1"), read(&at_work, "host1")), (1, 1), "the copy's read is not read back again");
    // A copy whose server keeps no read marker is left.
    let (plain_server, at_plain) = serve(work_list.clone(), false).await;
    let plain_app = AppStore::new();
    let _plain = signed_in(&plain_app, &plain_server, "ann", &work_list);
    let mut proxy = conversation("proxy2", "Federated review", 30, 2);
    proxy["remoteServer"] = json!(plain_server);
    proxy["remoteToken"] = json!("host1");
    let (other_server, _) = serve(vec![proxy.clone()], false).await;
    let other = signed_in_having(&plain_app, &other_server, "annie", &[proxy], &features);
    other.act(Origin::Person(Gesture::Click), Action::MarkRead { conversation: other.key("proxy2").unwrap(), up_to: 2741 });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(read(&at_plain, "host1"), 0);
}

#[tokio::test]
async fn mark_as_read_on_a_proxys_copy_reads_to_the_newest_and_the_host_up_to_its_last() {
    // Home's copy is a proxy's: its last message names no id. Work's, the host's, names it.
    let mut host = conversation("host1", "Federated review", 30, 2);
    host["lastMessage"] = json!({ "id": NEWEST_ON_THE_HOST, "token": "host1", "actorType": "users", "actorId": "cat", "actorDisplayName": "Cat", "timestamp": 30, "messageType": "comment", "systemMessage": "", "message": "Row check", "messageParameters": [] });
    let work_list = vec![host];
    let (work_server, at_work) = serve(work_list.clone(), false).await;
    let mut proxy = conversation("proxy1", "Federated review", 30, 2);
    proxy["remoteServer"] = json!(work_server.trim_end_matches('/'));
    proxy["remoteToken"] = json!("host1");
    proxy["lastMessage"] = json!({ "actorType": "federated_users", "actorId": "cat@work", "actorDisplayName": "Cat", "timestamp": 30, "messageType": "comment", "systemMessage": "", "message": "Row check", "messageParameters": [] });
    let home_list = vec![proxy];
    let (home_server, at_home) = serve(home_list.clone(), false).await;
    let app = AppStore::new();
    let features = ["archived-conversations-v2", "chat-read-marker", "chat-read-last"];
    let _work = signed_in_having(&app, &work_server, "ann", &work_list, &features);
    let home = signed_in_having(&app, &home_server, "annie", &home_list, &features);
    let copy = home.key("proxy1").unwrap();
    // The row's Mark as Read on the proxy's copy: to the newest, as no id is named.
    let action = Action::mark_read_from_list(copy.clone(), &home.conversation("proxy1").unwrap()).expect("something to read");
    assert_eq!(action, Action::MarkRead { conversation: copy.clone(), up_to: crate::store::intents::NEWEST });
    home.act(Origin::Person(Gesture::Menu), action);
    let reads = |noted: &Arc<StdMutex<Vec<String>>>, token: &str| noted.lock().unwrap().iter().filter(|line| line.starts_with("POST") && line.contains(&format!("/chat/{token}/read"))).cloned().collect::<Vec<_>>();
    until(|| reads(&at_home, "proxy1").len() == 1 && reads(&at_work, "host1").len() == 1).await;
    assert!(!reads(&at_home, "proxy1")[0].contains("lastReadMessage"), "to the newest, naming no marker");
    assert!(reads(&at_work, "host1")[0].contains(&format!("\"lastReadMessage\":{NEWEST_ON_THE_HOST}")), "the host's copy up to the last message it names");
    // The proxy's copy shows read, its marker the one the answer named.
    until(|| home.conversation("proxy1").is_some_and(|listed| listed.last_read_message == NEWEST_ON_THE_HOST)).await;
    assert_eq!(home.conversation("proxy1").unwrap().unread_messages, 0);
    // A conversation with no message at all has nothing to read.
    let empty: talk_api::conversations::Conversation = serde_json::from_value(conversation("e", "Empty", 1, 0)).unwrap();
    assert_eq!(Action::mark_read_from_list(copy, &empty), None);
}

#[tokio::test]
async fn a_federated_pair_is_sensitive_where_either_copy_is_and_marked_on_both() {
    // Home's copy was marked sensitive (before the pair was one, or on another client); work's, which shows, was not.
    let work_list = vec![conversation("host1", "Federated review", 30, 2), conversation("w", "Budget", 10, 0)];
    let (work_server, at_work) = serve(work_list.clone(), false).await;
    let mut proxy = conversation("proxy1", "Federated review", 30, 2);
    proxy["remoteServer"] = json!(work_server.trim_end_matches('/'));
    proxy["remoteToken"] = json!("host1");
    proxy["isSensitive"] = json!(true);
    let home_list = vec![proxy];
    let (home_server, at_home) = serve(home_list.clone(), false).await;
    let app = AppStore::new();
    let work = signed_in(&app, &work_server, "ann", &work_list);
    let home = signed_in(&app, &home_server, "annie", &home_list);
    let (host, copy) = (work.account_key().unwrap().conversation("host1"), home.account_key().unwrap().conversation("proxy1"));
    // The shown copy shows sensitive: its row, an agent's list, a picture, a banner, the search.
    assert!(app.is_sensitive(&host) && app.is_sensitive(&copy));
    assert!(work.conversation("host1").unwrap().is_sensitive && !work.own_sensitive("host1"), "its own flag stays the server's");
    assert!(!app.is_sensitive(&work.account_key().unwrap().conversation("w")));
    let shown = app.shown_list(&host.account).unwrap();
    assert!(shown.get("host1").unwrap().is_sensitive);
    // The person turns it off on the copy that shows: both copies' servers are told, and neither shows sensitive.
    work.act(Origin::Person(Gesture::Click), Action::SetSensitive { conversation: host.clone(), sensitive: false });
    let told = |noted: &Arc<StdMutex<Vec<String>>>, line: String| noted.lock().unwrap().contains(&line);
    let room = "/ocs/v2.php/apps/spreed/api/v4/room";
    until(|| told(&at_home, format!("DELETE {room}/proxy1/sensitive"))).await;
    until(|| !app.is_sensitive(&host) && !app.is_sensitive(&copy)).await;
    assert!(!told(&at_work, format!("DELETE {room}/proxy1/sensitive")), "each copy on its own server");
    // Marked again on one copy: both are.
    home.act(Origin::Person(Gesture::Click), Action::SetSensitive { conversation: copy.clone(), sensitive: true });
    until(|| told(&at_work, format!("POST {room}/host1/sensitive"))).await;
    until(|| work.own_sensitive("host1") && app.is_sensitive(&host)).await;
    for driver in [work, home] {
        driver.sign_out();
    }
}

#[tokio::test]
async fn a_focus_filter_keeps_its_accounts_and_quiets_the_others() {
    let two = Two::new().await;
    let (work, home) = (two.work_key(), two.home_key());
    assert!(!two.app.hidden_by_focus(&home), "no Focus filter: nothing hidden");
    // A Focus keeping work: home's rows, count, rings and banners go; the filter chosen by hand comes back after.
    two.app.set_focus(Some(vec![work.clone()]));
    assert!(two.app.hidden_by_focus(&home) && !two.app.hidden_by_focus(&work));
    let shown = two.app.shown_accounts(&Accounts::One(home.clone()));
    assert_eq!(shown, Accounts::One(work.clone()), "a filter by hand on an account the Focus hides gives way");
    assert_eq!(names(&two.app.rows(&ListView { accounts: shown.clone(), ..ListView::default() }, &[]).conversations), [(work.to_string(), "Design review".into()), (work.to_string(), "Budget".into())]);
    assert_eq!(two.app.summary(&shown).unread_conversations, 1, "the Dock counts work's alone");
    assert_eq!(two.app.quiet_tokens(&home), std::collections::HashSet::from(["t".to_string()]), "home rings for nothing");
    assert!(two.app.quiet_tokens(&work).is_empty());
    // The Focus ends: the hand's choice again.
    two.app.set_focus(None);
    assert_eq!(two.app.shown_accounts(&Accounts::One(home.clone())), Accounts::One(home.clone()));
    assert!(two.app.quiet_tokens(&home).is_empty());
}
