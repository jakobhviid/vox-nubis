//! What joining a conversation does to the same account's other devices, against the lab server
//! (`lab/nextcloud-server`). ARCHITECTURE.md ("Opening a conversation in passing") has the numbers. Ignored in a
//! normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p talk-api --test join_contract -- --ignored --test-threads=1 --nocapture
//! ```
//!
//! alice has two devices here: `passing`, which opens the conversation as an app does when a row is selected, and
//! `phone`, her other device. bob writes.

use talk_api::IntentTicket;
use std::time::{Duration, Instant};
use talk_api::chat::SendMessage;
use talk_api::conversations::{ConversationType, NewConversation};
use talk_api::notifications::NotificationsPage;
use talk_api::participants::ParticipantSource;
use talk_api::push::{ListenerEvent, PushListener};
use talk_api::signaling::flags;
use talk_api::{Client, Credentials};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (join tests)")
        .unwrap()
        .signed_in(Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) })
}

/// A group of alice's with bob in it.
async fn group_with_bob(alice: &Client) -> String {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let conversation = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Join {stamp}")) })
        .await
        .unwrap();
    alice.add_participant(&IntentTicket::person(), &conversation.token, &env("NC_BOB_USER"), ParticipantSource::Users).await.unwrap();
    conversation.token
}

/// alice's sessions in the conversation and her in-call flags, as the participant list says.
async fn alice_there(any: &Client, token: &str) -> (usize, u32) {
    let alice = env("NC_ALICE_USER");
    let participants = any.participants(token, false).await.unwrap();
    let her = participants.iter().find(|participant| participant.actor_id == alice).expect("alice is in it");
    (her.session_ids.len(), her.in_call)
}

/// Whether alice has a notification about this message.
async fn alice_is_notified_of(alice: &Client, message_id: i64) -> bool {
    let NotificationsPage::Changed { notifications, .. } = alice.notifications(None).await.unwrap() else { return false };
    notifications.iter().any(|notification| notification.talk_target().is_some_and(|target| target.message_id == Some(message_id)))
}

/// The conversation as the phone sees it. The tunnel closes an idle kept-alive connection, so a failed request is
/// asked once more.
async fn seen(phone: &Client, token: &str) -> talk_api::conversations::Conversation {
    match phone.conversation(token).await {
        Ok(conversation) => conversation,
        Err(_) => phone.conversation(token).await.unwrap(),
    }
}

fn millis(since: Instant) -> u128 {
    since.elapsed().as_millis()
}

#[tokio::test]
#[ignore]
async fn a_join_in_passing_and_the_other_devices() {
    let alice = client("alice");
    let bob = client("bob");
    let passing = alice.fresh_session();
    let phone = alice.fresh_session();
    let token = group_with_bob(&alice).await;
    let mention = |text: &str| SendMessage { message: format!("{text} @{}", env("NC_ALICE_USER")), ..Default::default() };

    // How long a join and a leave take.
    let mut joins = Vec::new();
    let mut leaves = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        passing.join_conversation(&IntentTicket::person(), &token, false).await.unwrap();
        joins.push(millis(start));
        let start = Instant::now();
        passing.leave_conversation(&IntentTicket::person(), &token).await.unwrap();
        leaves.push(millis(start));
    }
    joins.sort();
    leaves.sort();
    eprintln!("join: {joins:?} ms, leave: {leaves:?} ms");

    // A notification waiting on the phone, and the unread count, through a join and a leave that read nothing.
    let waiting = bob.send_message(&IntentTicket::person(), &token, &mention("Before")).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(alice_is_notified_of(&phone, waiting.id).await, "the mention notifies alice");
    let before = seen(&phone, &token).await;
    let mut listener = PushListener::new(phone.clone(), &phone.capabilities().await.unwrap()).expect("Client Push");
    let first = tokio::time::timeout(Duration::from_secs(15), listener.next()).await.expect("connected in time");
    assert!(matches!(first, ListenerEvent::Connected));
    passing.join_conversation(&IntentTicket::person(), &token, false).await.unwrap();
    passing.leave_conversation(&IntentTicket::person(), &token).await.unwrap();
    let mut heard = Vec::new();
    while let Ok(event) = tokio::time::timeout(Duration::from_secs(5), listener.next()).await {
        heard.push(format!("{event:?}"));
    }
    let after = seen(&phone, &token).await;
    let still_notified = alice_is_notified_of(&phone, waiting.id).await;
    eprintln!(
        "a join and leave: the phone heard {heard:?}; notification kept: {still_notified}; unread {} -> {}, read marker {} -> {}, last activity {} -> {}",
        before.unread_messages, after.unread_messages, before.last_read_message, after.last_read_message, before.last_activity, after.last_activity
    );

    // A message while a passing session is still joined (active), and after it left.
    passing.join_conversation(&IntentTicket::person(), &token, false).await.unwrap();
    let during = bob.send_message(&IntentTicket::person(), &token, &mention("During")).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let notified_during = alice_is_notified_of(&phone, during.id).await;
    passing.leave_conversation(&IntentTicket::person(), &token).await.unwrap();
    let later = bob.send_message(&IntentTicket::person(), &token, &mention("After")).await.unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let notified_after = alice_is_notified_of(&phone, later.id).await;
    eprintln!("a mention while a session is joined notifies the phone: {notified_during}; after it left: {notified_after}");

    // The phone has the conversation open (joined, not in a call).
    phone.join_conversation(&IntentTicket::person(), &token, false).await.unwrap();
    let (sessions, _) = alice_there(&bob, &token).await;
    passing.join_conversation(&IntentTicket::person(), &token, false).await.unwrap();
    let (both, _) = alice_there(&bob, &token).await;
    passing.leave_conversation(&IntentTicket::person(), &token).await.unwrap();
    let (left, _) = alice_there(&bob, &token).await;
    let phone_polls = phone.poll_signaling(&token).await.is_ok();
    eprintln!("the phone joined, not in a call: alice's sessions {sessions} -> {both} with the passing join -> {left} after; the phone still signals: {phone_polls}");

    // The phone is in a call there.
    phone.join_call(&IntentTicket::person(), &token, flags::IN_CALL | flags::WITH_AUDIO, false, false).await.unwrap();
    let (_, in_call) = alice_there(&bob, &token).await;
    let without_force = passing.join_conversation(&IntentTicket::person(), &token, false).await.map(|_| ()).map_err(|error| error.status());
    let (sessions_after, in_call_after) = alice_there(&bob, &token).await;
    eprintln!("the phone in a call (flags {in_call}): a passing join without force answers {without_force:?}; alice's sessions {sessions_after}, in-call flags {in_call_after}");
    if without_force.is_ok() {
        passing.leave_conversation(&IntentTicket::person(), &token).await.unwrap();
    }
    let newest_before = phone.history(&token, None, 1).await.unwrap().messages.first().map(|message| message.id).unwrap_or(0);
    passing.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    let (forced_sessions, forced_in_call) = alice_there(&bob, &token).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let system: Vec<String> = phone
        .messages_after(&token, newest_before, 20)
        .await
        .map(|page| page.messages.into_iter().filter(|message| !message.system_message.is_empty()).map(|message| message.system_message).collect())
        .unwrap_or_default();
    let phone_after_force = phone.poll_signaling(&token).await.map(|_| ()).map_err(|error| error.status());
    eprintln!("a forced join: alice's sessions {forced_sessions}, in-call flags {forced_in_call}; system messages {system:?}; the phone's signaling answers {phone_after_force:?}");
    passing.leave_conversation(&IntentTicket::person(), &token).await.unwrap();

    // The same Nextcloud session joining again while its own Talk session is in the call: a stale call of this app.
    let again = phone.join_conversation(&IntentTicket::person(), &token, false).await.map(|_| ()).map_err(|error| error.status());
    let (again_sessions, again_in_call) = alice_there(&bob, &token).await;
    let forced_again = phone.join_conversation(&IntentTicket::person(), &token, true).await.map(|_| ()).map_err(|error| error.status());
    let (taken_sessions, taken_in_call) = alice_there(&bob, &token).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let system_again: Vec<String> = phone
        .messages_after(&token, newest_before, 20)
        .await
        .map(|page| page.messages.into_iter().filter(|message| !message.system_message.is_empty()).map(|message| message.system_message).collect())
        .unwrap_or_default();
    eprintln!(
        "the same session again without force answers {again:?} (sessions {again_sessions}, flags {again_in_call}); forced {forced_again:?}: sessions {taken_sessions}, flags {taken_in_call}; system messages {system_again:?}"
    );
    let _ = phone.leave_call(&IntentTicket::person(), &token, false).await;
    let _ = phone.leave_conversation(&IntentTicket::person(), &token).await;

    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();

    // What the numbers in ARCHITECTURE.md rest on. The push events are only printed: others' tests on the same server
    // may notify alice meanwhile.
    assert!(still_notified, "a join reads nothing: the phone's notification stays");
    assert_eq!((before.unread_messages, before.last_read_message), (after.unread_messages, after.last_read_message));
    assert!(notified_during && notified_after, "a joined session does not keep a mention from the phone");
    assert_eq!((sessions, both, left), (1, 2, 1), "a join adds a session of its own and leaves the phone's");
    assert!(phone_polls);
    assert!(without_force.is_ok(), "another device's call is no conflict");
    assert_eq!(in_call_after, in_call);
    assert_eq!(forced_in_call, in_call, "forcing from another session leaves the phone's call");
    assert!(system.is_empty());
    assert_eq!(again, Err(Some(409)), "the same session's own call is a conflict");
    assert!(forced_again.is_ok() && taken_in_call == 0, "forcing ends the same session's call");
    assert!(system_again.iter().any(|message| message == "call_left" || message == "call_ended"));
}
