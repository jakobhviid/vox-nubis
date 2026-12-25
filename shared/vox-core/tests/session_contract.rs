//! `vox-core`'s session against the lab server (`lab/nextcloud-server`): sending through the outbox, honest
//! confirmation of unconfirmed messages, and link previews. Ignored in a normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test session_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::chat::SendMessage;
use talk_api::{Client, Credentials};
use vox_core::links::PreviewState;
use vox_core::session::{ChatSession, SendOutcome};
use vox_core::timeline::{Entry, OutgoingState};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn credentials(user: &str) -> Credentials {
    let upper = user.to_uppercase();
    Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) }
}

// Pins, clearing, voice messages, threads, polls and notifications through the core's models, in conversations made
// for the purpose.
#[path = "session_contract/extras.rs"]
mod extras;
// Breakout rooms through the core's model, and the calls that follow them without the HPB.
#[path = "session_contract/breakout.rs"]
mod breakout;

async fn session(user: &str, token: &str) -> (ChatSession, Client) {
    let client = Client::new(&env("NEXTCLOUD_URL"), &vox_core::product::user_agent("contract tests")).unwrap().signed_in(credentials(user));
    let (account, _) = vox_core::account::sign_in_with(&client, credentials(user)).await.unwrap();
    let capabilities = client.capabilities().await.unwrap();
    let session = ChatSession::new(client.clone(), capabilities.talk.unwrap(), capabilities.reference_api, &account.user_id, token);
    (session, client)
}

#[tokio::test]
#[ignore]
async fn a_queued_message_is_sent_confirmed_and_arrives() {
    let token = env("NC_ROOM_GROUP");
    let (mut alice, _) = session("alice", &token).await;
    let (mut bob, _) = session("bob", &token).await;
    alice.load_latest(20).await.unwrap();
    bob.load_latest(20).await.unwrap();

    let reference_id = alice.queue_text("Sent through the outbox", None, false);
    assert!(matches!(alice.timeline().entries().last(), Some(Entry::Pending(_))));
    let SendOutcome::Sent { message_id, .. } = alice.send_next().await.unwrap() else { panic!("not sent") };
    assert!(alice.timeline().outbox().is_empty(), "the answer confirms it");

    let applied = bob.wait_for_new(Duration::from_secs(10)).await.unwrap();
    assert!(applied.added.contains(&message_id));
    assert_eq!(bob.timeline().message(message_id).unwrap().reference_id.as_deref(), Some(reference_id.as_str()));
}

#[tokio::test]
#[ignore]
async fn an_unconfirmed_message_that_did_arrive_is_not_sent_twice() {
    let token = env("NC_ROOM_GROUP");
    let (mut alice, client) = session("alice", &token).await;
    alice.load_latest(20).await.unwrap();

    // The connection "dropped" after the request left: the server has the message, the app does not know.
    let reference_id = alice.queue_text("Did this arrive?", None, false);
    alice.timeline_mut().set_state(&reference_id, OutgoingState::Unconfirmed);
    client
        .send_message(&IntentTicket::person(), &token, &SendMessage { message: "Did this arrive?".into(), reference_id: Some(reference_id.clone()), ..Default::default() })
        .await
        .unwrap();

    assert_eq!(alice.send_next().await.unwrap(), SendOutcome::Idle, "settled by its echo, nothing sent");
    assert!(alice.timeline().outbox().is_empty());
    let recent = client.history(&token, None, 20).await.unwrap();
    let copies = recent.messages.iter().filter(|message| message.reference_id.as_deref() == Some(reference_id.as_str())).count();
    assert_eq!(copies, 1);
}

#[tokio::test]
#[ignore]
async fn an_unconfirmed_message_that_did_not_arrive_is_sent_again() {
    let token = env("NC_ROOM_GROUP");
    let (mut alice, _) = session("alice", &token).await;
    alice.load_latest(20).await.unwrap();
    let reference_id = alice.queue_text("Lost on the way", None, false);
    alice.timeline_mut().set_state(&reference_id, OutgoingState::Unconfirmed);
    let outcome = alice.send_next().await.unwrap();
    assert!(matches!(outcome, SendOutcome::Sent { reference_id: sent, .. } if sent == reference_id));
}

#[tokio::test]
#[ignore]
async fn a_file_is_pending_until_its_echo() {
    let token = env("NC_ROOM_GROUP");
    let (mut alice, _) = session("alice", &token).await;
    alice.load_latest(5).await.unwrap();
    let reference_id = alice.queue_file("session note.txt", "test://session-note", Some(12), Some("From the session".into()), None);
    let outcome = alice.send_file(&reference_id, b"hello, file\n".to_vec()).await.unwrap();
    assert!(matches!(outcome, SendOutcome::Unconfirmed { .. }), "{outcome:?}");
    for _ in 0..5 {
        alice.wait_for_new(Duration::from_secs(5)).await.unwrap();
        if alice.timeline().outbox().is_empty() {
            break;
        }
    }
    assert!(alice.timeline().outbox().is_empty(), "the file's echo confirmed it");
}

#[tokio::test]
#[ignore]
async fn a_link_gets_its_preview() {
    let token = env("NC_ROOM_GROUP");
    let (mut alice, _) = session("alice", &token).await;
    alice.load_latest(5).await.unwrap();
    alice.queue_text(&format!("Preview this: {}", env("NC_PREVIEW_URL")), None, false);
    let SendOutcome::Sent { message_id, .. } = alice.send_next().await.unwrap() else { panic!("not sent") };
    match alice.preview_for(message_id).await.unwrap() {
        Some(PreviewState::Ready(preview)) => assert_eq!(preview.title, "Vox Nubis lab page"),
        other => panic!("no preview: {other:?}"),
    }
}

#[tokio::test]
#[ignore]
async fn a_large_file_streams_in_chunks_with_progress() {
    let token = env("NC_ROOM_GROUP");
    let (mut alice, _) = session("alice", &token).await;
    alice.load_latest(5).await.unwrap();
    let size = 12 * 1024 * 1024 + 17;
    let bytes: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
    let reference_id = alice.queue_file("large.bin", "test://large", Some(size as u64), None, None);
    let mut reports = Vec::new();
    let outcome = alice
        .send_file_stream(&reference_id, std::io::Cursor::new(bytes), size as u64, |transfer| reports.push(transfer.done))
        .await
        .unwrap();
    assert!(matches!(outcome, SendOutcome::Unconfirmed { .. }), "{outcome:?}");
    assert!(reports.len() >= 2, "progress after each chunk: {reports:?}");
    assert_eq!(*reports.last().unwrap(), size as u64);
    for _ in 0..5 {
        alice.wait_for_new(Duration::from_secs(5)).await.unwrap();
        if alice.timeline().outbox().is_empty() {
            break;
        }
    }
    assert!(alice.timeline().outbox().is_empty(), "the file's echo confirmed it");
}
