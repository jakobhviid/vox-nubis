//! The account's driver against the lab server (`lab/nextcloud-server`), as an app runs it. Ignored in a normal
//! `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test driver_contract -- --ignored --test-threads=1
//! ```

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
    let driver = AccountDriver::new(tokio::runtime::Handle::current(), Arc::new(Events(sender)), &vox_core::product::user_agent("contract tests"));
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
        .create_conversation(&NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Driver {}", vox_core::now_seconds())) })
        .await
        .unwrap();
    alice.add_participant(&conversation.token, &bob, ParticipantSource::Users).await.unwrap();
    alice.send_message(&conversation.token, &SendMessage { message: format!("Driver check @{bob}"), ..Default::default() }).await.unwrap();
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
    let read = driver.read(&token, vox_core::account_list::ReadMark { marker: newest, left: 0, newest });
    assert!(read.row_changed && read.withdraw.contains(&posted.id));
    assert_eq!(driver.conversation(&token).unwrap().unread_messages, 0);

    alice.delete_conversation(&conversation.token).await.unwrap();
    // Signing out here stops everything (the seeded app password is not revoked by the driver).
    assert!(driver.sign_out().is_some());
    assert!(driver.session().is_none() && driver.list().all().next().is_none());
}
