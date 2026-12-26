//! The account's driver against the lab server (`lab/nextcloud-server`), as an app runs it. Ignored in a normal
//! `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test driver_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use std::sync::Arc;
use std::time::Duration;
use talk_api::chat::SendMessage;
use talk_api::conversations::{ConversationType, NewConversation};
use talk_api::participants::ParticipantSource;
use talk_api::{Client, Credentials};
use vox_core::account::Account;
use vox_core::driver::{AccountDriver, AccountEvent, AccountPlatform};
use vox_core::notifications::Alerting;

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn credentials(user: &str) -> Credentials {
    let upper = user.to_uppercase();
    Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) }
}

fn client(user: &str) -> Client {
    Client::new(&env("NEXTCLOUD_URL"), &vox_core::product::user_agent("contract tests")).unwrap().signed_in(credentials(user))
}

struct Events(tokio::sync::mpsc::UnboundedSender<AccountEvent>);

impl AccountPlatform for Events {
    fn event(&self, event: AccountEvent) {
        let _ = self.0.send(event);
    }
    fn alerting(&self) -> Alerting {
        Alerting::default()
    }
}

/// Waits for the first event `wanted` takes, within `seconds`.
async fn wait_for<Found>(events: &mut tokio::sync::mpsc::UnboundedReceiver<AccountEvent>, seconds: u64, mut wanted: impl FnMut(&AccountEvent) -> Option<Found>) -> Found {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv()).await.expect("the event came in time").expect("the driver runs");
        if let Some(found) = wanted(&event) {
            return found;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn the_driver_connects_follows_the_list_and_posts_a_mention() {
    let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
    let store = Arc::new(vox_core::account::MemoryCredentials::default());
    let driver = AccountDriver::new(tokio::runtime::Handle::current(), Arc::new(Events(sender)), store, &vox_core::product::user_agent("contract tests"));
    let bob = env("NC_BOB_USER");
    let account = Account { server: format!("{}/", env("NEXTCLOUD_URL").trim_end_matches('/')), login_name: bob.clone(), user_id: bob.clone(), display_name: "Bob".into(), trusted_certificates: Vec::new() };
    driver.connect(account, credentials("bob"));
    wait_for(&mut events, 20, |event| matches!(event, AccountEvent::Connected).then_some(())).await;
    assert!(driver.session().is_some());
    wait_for(&mut events, 20, |event| matches!(event, AccountEvent::ListUpdated { .. }).then_some(())).await;
    assert!(driver.list().get(&env("NC_ROOM_GROUP")).is_some(), "the seeded group is in bob's list");
    // The heartbeat goes at once, and the status follows it.
    wait_for(&mut events, 20, |event| matches!(event, AccountEvent::OwnStatus { .. }).then_some(())).await;
    // Let the first notifications come in, which alert nothing.
    tokio::time::sleep(Duration::from_secs(2)).await;

    let alice = client("alice");
    let conversation = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Driver {}", vox_core::now_seconds())) })
        .await
        .unwrap();
    alice.add_participant(&IntentTicket::person(), &conversation.token, &bob, ParticipantSource::Users).await.unwrap();
    alice.send_message(&IntentTicket::person(), &conversation.token, &SendMessage { message: format!("Driver check @{bob}"), ..Default::default() }).await.unwrap();
    // Client Push brings the notification and the list.
    let token = conversation.token.clone();
    let posted = wait_for(&mut events, 40, |event| match event {
        // The invitation first, then the mention.
        AccountEvent::Post(posting) => posting.posted.iter().find(|posted| posted.token.as_deref() == Some(token.as_str()) && posted.alert.body.as_deref().is_some_and(|body| body.contains("Driver check"))).cloned(),
        _ => None,
    })
    .await;
    assert!(posted.alert.title.starts_with("Driver "), "{posted:?}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    while driver.conversation(&token).is_none() && tokio::time::Instant::now() < deadline {
        wait_for(&mut events, 40, |event| matches!(event, AccountEvent::ListUpdated { .. }).then_some(())).await;
    }
    assert!(driver.conversation(&token).is_some_and(|conversation| conversation.unread_messages >= 1));
    // Opening it takes its notification off the desktop; reading it dismisses it on the server.
    assert!(driver.set_open(Some(&token)).contains(&posted.id));
    let newest = driver.conversation(&token).and_then(|conversation| conversation.last_message).map(|message| message.id).unwrap();
    let key = driver.key(&token).unwrap();
    let read = vox_core::store::Action::MarkRead { conversation: key, up_to: newest };
    driver.act_and_wait(vox_core::store::Origin::Person(vox_core::store::Gesture::Menu), read).await.unwrap();
    wait_for(&mut events, 10, |event| matches!(event, AccountEvent::Withdraw(ids) if ids.contains(&posted.id)).then_some(())).await;
    assert_eq!(driver.conversation(&token).unwrap().unread_messages, 0);

    alice.delete_conversation(&IntentTicket::person(), &conversation.token).await.unwrap();
    // Not signed out here: that would revoke the seeded app password the other contract tests use.
}

struct Quiet;

impl vox_core::conversation::ConversationPlatform for Quiet {
    fn event(&self, _event: vox_core::conversation::ConversationEvent) {}
}

/// The Mac's "Cannot reach the server" just after a send (ROADMAP.md, M3, step 6): the account's driver and an open
/// conversation's on one client, as the apps run them, sending a message every few seconds, with Client Push and
/// the list's refreshes around them. The banner never shows.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn sending_does_not_take_the_server_away() {
    let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
    let store = Arc::new(vox_core::account::MemoryCredentials::default());
    let driver = AccountDriver::new(tokio::runtime::Handle::current(), Arc::new(Events(sender)), store, &vox_core::product::user_agent("contract tests"));
    let bob = env("NC_BOB_USER");
    let account = Account { server: format!("{}/", env("NEXTCLOUD_URL").trim_end_matches('/')), login_name: bob.clone(), user_id: bob.clone(), display_name: "Bob".into(), trusted_certificates: Vec::new() };
    driver.connect(account, credentials("bob"));
    wait_for(&mut events, 20, |event| matches!(event, AccountEvent::Connected).then_some(())).await;
    let session = driver.session().unwrap();
    let token = env("NC_ROOM_GROUP");
    let folder = std::env::temp_dir().join(format!("vox-driver-contract-{}", vox_core::now_seconds()));
    let files = vox_core::files::AccountFiles::new(vox_core::files::Paths::under(&folder));
    let opening = vox_core::conversation::Opening { local_previews: false, shown: true };
    // Sends go through the account's store, as in the apps.
    let open = vox_core::conversation::OpenConversations::default();
    driver.watch_views(open.clone());
    let conversation = open.open(tokio::runtime::Handle::current(), Arc::new(Quiet), Arc::new(vox_core::session::PathReferences), files, &session, &token, opening);
    let started = tokio::time::Instant::now();
    let mut banners = Vec::new();
    for round in 0..12u64 {
        conversation.send(vox_core::conversation::Command::SendText { text: format!("Sent in a row, {round}"), reply_to: None, reply_from: None });
        driver.refresh();
        let until = tokio::time::Instant::now() + Duration::from_secs(3 + round % 4);
        while let Ok(Some(event)) = tokio::time::timeout_at(until, events.recv()).await {
            if let AccountEvent::Banner(banner) = event {
                banners.push((started.elapsed().as_secs(), banner));
            }
        }
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(40);
    while let Ok(Some(event)) = tokio::time::timeout_at(until, events.recv()).await {
        if let AccountEvent::Banner(banner) = event {
            banners.push((started.elapsed().as_secs(), banner));
        }
    }
    conversation.close();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(banners.is_empty(), "the banner showed: {banners:?}");
}

/// Asked right after a start, before the session is there (a conversation opened from a notification as the app
/// launches), the session is waited for with its first list, rather than refused as "not connected".
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn what_is_asked_right_after_a_start_waits_for_the_session() {
    let (sender, _events) = tokio::sync::mpsc::unbounded_channel();
    let store = Arc::new(vox_core::account::MemoryCredentials::default());
    let bob = env("NC_BOB_USER");
    let account = Account { server: format!("{}/", env("NEXTCLOUD_URL").trim_end_matches('/')), login_name: bob.clone(), user_id: bob.clone(), display_name: "Bob".into(), trusted_certificates: Vec::new() };
    vox_core::account::CredentialStore::save(store.as_ref(), &account.key(), &credentials("bob")).await.unwrap();
    let driver = AccountDriver::new(tokio::runtime::Handle::current(), Arc::new(Events(sender)), store, &vox_core::product::user_agent("contract tests"));
    driver.start(account);
    assert!(driver.session().is_none(), "nothing is connected yet");
    let session = tokio::time::timeout(Duration::from_secs(20), driver.ready_session()).await.expect("in time").expect("connected");
    assert_eq!(session.account.user_id, bob);
    assert!(driver.conversation(&env("NC_ROOM_GROUP")).is_some(), "the first list is in");
    let shared = session.client.shared_overview(&env("NC_ROOM_GROUP"), 7).await;
    assert!(shared.is_ok(), "the first request goes: {shared:?}");
    // Not signed out: that would revoke the lab's shared app password.
}
