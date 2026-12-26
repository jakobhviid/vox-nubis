//! `vox-core`'s session and sending against the lab server (`lab/nextcloud-server`): what the outbox's messages lane
//! sends (`vox_core::sending`), the echoes that confirm unconfirmed messages, and link previews. Ignored in a normal
//! `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test session_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::capabilities::TalkCapabilities;
use talk_api::chat::{Message, SendMessage};
use talk_api::{Client, Credentials};
use vox_core::links::PreviewState;
use vox_core::sending::{self, Posted};
use vox_core::session::ChatSession;
use vox_core::store::NewMessage;
use vox_core::timeline::OutgoingContent;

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

/// What sends for `user` in `token`, as the store's messages lane does.
pub(crate) struct Writer {
    client: Client,
    talk: TalkCapabilities,
    user_id: String,
    token: String,
}

impl Writer {
    /// Sends `text`, as the lane does: the message as the server answered it.
    pub(crate) async fn send(&self, text: &str) -> (Message, String) {
        let message = NewMessage::new(OutgoingContent::Text(text.into()), None, None, None);
        match sending::send_text(&self.client, &self.talk, &IntentTicket::person(), &self.token, &message).await {
            Posted::Answered(sent) => (*sent, message.reference_id),
            other => panic!("not sent: {other:?}"),
        }
    }

    /// Uploads and posts a file (a voice message too) from `bytes`: what it came to, and its reference id.
    pub(crate) async fn send_file(&self, name: &str, bytes: Vec<u8>, voice: bool, progress: impl FnMut(talk_api::files::Transfer) + Send) -> (Posted, String) {
        let size = bytes.len() as u64;
        let content = OutgoingContent::File { name: name.into(), source: format!("test://{name}"), size: Some(size), caption: None, voice };
        let message = NewMessage::new(content, None, None, None);
        let upload = sending::upload(&self.client, &self.talk, &self.user_id, IntentTicket::person(), &self.token, &message).unwrap_or_else(|posted| panic!("{posted:?}"));
        (sending::after_upload(upload.run(std::io::Cursor::new(bytes), size, progress).await), message.reference_id)
    }

    /// Whether the conversation's latest messages hold `reference_id`, looked for a few times while its echo comes.
    pub(crate) async fn echoed(&self, reference_id: &str) -> Option<Message> {
        for _ in 0..10 {
            let recent = sending::recent(&self.client, &self.token).await.unwrap();
            if let Some(echo) = recent.into_iter().find(|message| message.reference_id.as_deref() == Some(reference_id)) {
                return Some(echo);
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        None
    }
}

async fn session(user: &str, token: &str) -> (ChatSession, Client) {
    let (session, client, _) = session_writing(user, token).await;
    (session, client)
}

pub(crate) async fn session_writing(user: &str, token: &str) -> (ChatSession, Client, Writer) {
    let client = Client::new(&env("NEXTCLOUD_URL"), &vox_core::product::user_agent("contract tests")).unwrap().signed_in(credentials(user));
    let (account, _) = vox_core::account::sign_in_with(&client, credentials(user)).await.unwrap();
    let capabilities = client.capabilities().await.unwrap();
    let talk = capabilities.talk.unwrap();
    let session = ChatSession::new(client.clone(), talk.clone(), capabilities.reference_api, &account.user_id, token);
    let writer = Writer { client: client.clone(), talk, user_id: account.user_id.clone(), token: token.to_string() };
    (session, client, writer)
}

#[tokio::test]
#[ignore]
async fn a_message_is_sent_confirmed_and_arrives() {
    let token = env("NC_ROOM_GROUP");
    let (_, _, alice) = session_writing("alice", &token).await;
    let (mut bob, _) = session("bob", &token).await;
    bob.load_latest(20).await.unwrap();

    let (sent, reference_id) = alice.send("Sent through the outbox").await;
    assert_eq!(sent.reference_id.as_deref(), Some(reference_id.as_str()), "the answer confirms it");

    let applied = bob.wait_for_new(Duration::from_secs(10)).await.unwrap();
    assert!(applied.added.contains(&sent.id));
    assert_eq!(bob.timeline().message(sent.id).unwrap().reference_id.as_deref(), Some(reference_id.as_str()));
}

#[tokio::test]
#[ignore]
async fn an_unconfirmed_message_that_did_arrive_is_found_by_its_echo() {
    let token = env("NC_ROOM_GROUP");
    let (_, client, alice) = session_writing("alice", &token).await;

    // The connection "dropped" after the request left: the server has the message, the app does not know.
    let message = NewMessage::new(OutgoingContent::Text("Did this arrive?".into()), None, None, None);
    client
        .send_message(&IntentTicket::person(), &token, &SendMessage { message: "Did this arrive?".into(), reference_id: Some(message.reference_id.clone()), ..Default::default() })
        .await
        .unwrap();

    // What the lane looks in before sending it again: the echo is there, once, so it is not sent twice.
    let recent = sending::recent(&client, &token).await.unwrap();
    let copies = recent.iter().filter(|echo| echo.reference_id.as_deref() == Some(message.reference_id.as_str())).count();
    assert_eq!(copies, 1);
    assert!(alice.echoed(&message.reference_id).await.is_some());
}

#[tokio::test]
#[ignore]
async fn an_unconfirmed_message_that_did_not_arrive_is_not_found_and_goes_again() {
    let token = env("NC_ROOM_GROUP");
    let (_, client, alice) = session_writing("alice", &token).await;
    let message = NewMessage::new(OutgoingContent::Text("Lost on the way".into()), None, None, None);
    let recent = sending::recent(&client, &token).await.unwrap();
    assert!(!recent.iter().any(|echo| echo.reference_id.as_deref() == Some(message.reference_id.as_str())));
    let posted = sending::send_text(&client, &alice.talk, &IntentTicket::person(), &token, &message).await;
    assert!(matches!(posted, Posted::Answered(ref sent) if sent.reference_id.as_deref() == Some(message.reference_id.as_str())), "{posted:?}");
}

#[tokio::test]
#[ignore]
async fn a_file_is_pending_until_its_echo() {
    let token = env("NC_ROOM_GROUP");
    let (_, _, alice) = session_writing("alice", &token).await;
    let (posted, reference_id) = alice.send_file("session note.txt", b"hello, file\n".to_vec(), false, |_| {}).await;
    assert!(matches!(posted, Posted::FilePosted), "{posted:?}");
    assert!(alice.echoed(&reference_id).await.is_some(), "the file's echo confirms it");
}

#[tokio::test]
#[ignore]
async fn a_link_gets_its_preview() {
    let token = env("NC_ROOM_GROUP");
    let (mut session, _, alice) = session_writing("alice", &token).await;
    let (sent, _) = alice.send(&format!("Preview this: {}", env("NC_PREVIEW_URL"))).await;
    session.load_latest(5).await.unwrap();
    match session.preview_for(sent.id).await.unwrap() {
        Some(PreviewState::Ready(preview)) => assert_eq!(preview.title, "Vox Nubis lab page"),
        other => panic!("no preview: {other:?}"),
    }
}

#[tokio::test]
#[ignore]
async fn a_large_file_streams_in_chunks_with_progress() {
    let token = env("NC_ROOM_GROUP");
    let (_, _, alice) = session_writing("alice", &token).await;
    let size = 12 * 1024 * 1024 + 17;
    let bytes: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
    let mut reports = Vec::new();
    let (posted, reference_id) = alice.send_file("large.bin", bytes, false, |transfer| reports.push(transfer.done)).await;
    assert!(matches!(posted, Posted::FilePosted), "{posted:?}");
    assert!(reports.len() >= 2, "progress after each chunk: {reports:?}");
    assert_eq!(*reports.last().unwrap(), size as u64);
    assert!(alice.echoed(&reference_id).await.is_some(), "the file's echo confirms it");
}
