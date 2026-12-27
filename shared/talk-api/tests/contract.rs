//! `talk-api` against a real Nextcloud with Talk: the lab server (`lab/nextcloud-server`, its skill has the loop).
//! Ignored in a normal `cargo test`; run them with the lab's environment:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p talk-api --test contract -- --ignored --test-threads=1
//! ```
//!
//! They change the lab server (messages, reactions, files), which its warm snapshot puts back.

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::chat::{Change, SendMessage};
use talk_api::conversations::ConversationType;
use talk_api::files::{AttachTarget, AttachmentMeta};
use talk_api::rich::Segment;
use talk_api::{Client, Credentials};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (contract tests)").unwrap().signed_in(Credentials {
        login_name: env(&format!("NC_{upper}_USER")),
        app_password: env(&format!("NC_{upper}_APP_PASSWORD")),
    })
}

// Fixtures of their own, each in a conversation made for it: conversation management and participants, the chat's
// extras (pins, threads, polls, reminders, scheduled messages, locations, voice messages, search), Nextcloud's
// notifications, statuses and chunked files, and breakout rooms.
#[path = "contract/management.rs"]
mod management;
#[path = "contract/chat_extras.rs"]
mod chat_extras;
#[path = "contract/nextcloud.rs"]
mod nextcloud;
#[path = "contract/breakout.rs"]
mod breakout;

fn reference() -> String {
    format!("contract-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())
}

#[tokio::test]
#[ignore]
async fn status_and_capabilities() {
    let alice = client("alice");
    let status = alice.status().await.unwrap();
    assert!(status.installed && !status.maintenance);
    let capabilities = alice.capabilities().await.unwrap();
    let talk = capabilities.talk.expect("Talk is enabled");
    for feature in ["chat-v2", "chat-reference-id", "edit-messages", "reactions", "chat-read-marker"] {
        assert!(talk.has(feature), "missing {feature}");
    }
    assert!(talk.chat.max_length >= 1000);
    assert!(capabilities.reference_api, "the reference API is on");
    let user = alice.user().await.unwrap();
    assert_eq!(user.id, env("NC_ALICE_USER"));
}

#[tokio::test]
#[ignore]
async fn the_seeded_conversations_are_listed() {
    let list = client("alice").conversations(None).await.unwrap();
    assert!(list.talk_hash.is_some() && list.modified_before.is_some());
    let kind = |token: String| list.conversations.iter().find(|conversation| conversation.token == token).map(|conversation| conversation.kind);
    assert_eq!(kind(env("NC_ROOM_GROUP")), Some(ConversationType::Group));
    assert_eq!(kind(env("NC_ROOM_ONE_TO_ONE")), Some(ConversationType::OneToOne));
    assert_eq!(kind(env("NC_ROOM_PUBLIC")), Some(ConversationType::Public));
    assert_eq!(kind(env("NC_ROOM_NOTE")), Some(ConversationType::NoteToSelf));
    let group = client("alice").conversation(&env("NC_ROOM_GROUP")).await.unwrap();
    assert!(group.participant_type.is_moderator() && group.can_chat());
}

#[tokio::test]
#[ignore]
async fn history_pages_backwards_without_gaps() {
    let alice = client("alice");
    let token = env("NC_ROOM_GROUP");
    let mut seen = Vec::new();
    let mut before = None;
    for _ in 0..20 {
        let page = alice.history(&token, before, 20).await.unwrap();
        if page.messages.is_empty() {
            break;
        }
        let ids: Vec<i64> = page.messages.iter().map(|message| message.id).collect();
        assert!(ids.windows(2).all(|pair| pair[0] > pair[1]), "newest first: {ids:?}");
        seen.extend(ids);
        before = page.last_given;
        assert!(before.is_some(), "X-Chat-Last-Given is sent");
        if page.messages.len() < 20 {
            break;
        }
    }
    let mut unique = seen.clone();
    unique.dedup();
    assert_eq!(unique.len(), seen.len(), "no message twice");
    assert!(seen.len() >= 60, "the seed has at least 60 messages, saw {}", seen.len());
}

#[tokio::test]
#[ignore]
async fn the_seed_has_a_mention_a_reply_a_reaction_and_a_file() {
    let alice = client("alice");
    let page = alice.history(&env("NC_ROOM_GROUP"), None, 200).await.unwrap();
    let messages = page.messages;
    assert!(messages.iter().any(|message| message.segments().iter().any(|segment| matches!(segment, Segment::Mention(mention) if mention.id == env("NC_BOB_USER")))));
    assert!(messages.iter().any(|message| message.parent.is_some() && message.system_message.is_empty()));
    assert!(messages.iter().any(|message| !message.reactions.is_empty()));
    let file = messages.iter().flat_map(|message| message.files()).next().expect("a shared file");
    assert!(!file.path.is_empty() && !file.id.is_empty());
}

#[tokio::test]
#[ignore]
async fn a_message_round_trips_with_edit_reaction_and_delete() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = env("NC_ROOM_GROUP");
    let newest = bob.history(&token, None, 1).await.unwrap().messages[0].id;
    let reference_id = reference();
    let sent = alice
        .send_message(&IntentTicket::person(), &token, &SendMessage { message: format!("Hello @{}", env("NC_BOB_USER")), reference_id: Some(reference_id.clone()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(sent.reference_id.as_deref(), Some(reference_id.as_str()));

    let arrived = bob.wait_for_messages(&token, newest, None, Duration::from_secs(10), 50).await.unwrap();
    let echo = arrived.messages.iter().find(|message| message.id == sent.id).expect("bob gets it");
    assert_eq!(echo.reference_id.as_deref(), Some(reference_id.as_str()));

    let edited = alice.edit_message(&IntentTicket::person(), &token, sent.id, "Hello again").await.unwrap();
    let Some(Change::Replace(parent)) = edited.change() else { panic!("an edit answers its change: {edited:?}") };
    assert_eq!(parent.message, "Hello again");
    assert!(parent.last_edit_timestamp.is_some());

    let reactions = bob.react(&IntentTicket::person(), &token, sent.id, "🎉").await.unwrap();
    assert!(reactions.0.get("🎉").is_some_and(|reactors| reactors.iter().any(|reactor| reactor.actor_id == env("NC_BOB_USER"))));

    // Bob's wait brings the edit and the reaction as changes to the message.
    let later = bob.wait_for_messages(&token, echo.id, None, Duration::from_secs(5), 50).await.unwrap();
    let changed: Vec<&str> = later.messages.iter().filter(|message| message.change().is_some()).map(|message| message.system_message.as_str()).collect();
    assert!(changed.contains(&"message_edited") && changed.contains(&"reaction"), "got {changed:?}");

    let deleted = alice.delete_message(&IntentTicket::person(), &token, sent.id).await.unwrap();
    let Some(Change::Replace(parent)) = deleted.change() else { panic!("a deletion answers its change") };
    assert!(parent.is_deleted());
}

#[tokio::test]
#[ignore]
async fn waiting_with_nothing_new_returns_empty() {
    let carol = client("carol");
    let token = env("NC_ROOM_ONE_TO_ONE");
    // Carol is not in the one-to-one: 404. In the group, a wait past the newest comes back empty.
    assert_eq!(carol.history(&token, None, 1).await.unwrap_err().status(), Some(404));
    let group = env("NC_ROOM_GROUP");
    let newest = carol.history(&group, None, 1).await.unwrap().messages[0].id;
    let started = std::time::Instant::now();
    let page = carol.wait_for_messages(&group, newest + 1_000_000, None, Duration::from_secs(2), 10).await.unwrap();
    assert!(page.messages.is_empty());
    assert!(started.elapsed() >= Duration::from_secs(1), "the server held the request");
}

#[tokio::test]
#[ignore]
async fn read_markers_and_mentions() {
    let bob = client("bob");
    let token = env("NC_ROOM_GROUP");
    let newest = bob.history(&token, None, 1).await.unwrap().messages[0].id;
    bob.mark_read(&IntentTicket::person(), &token, newest).await.unwrap();
    // Talk puts the marker on the newest shown message: hidden system messages (edits, reactions) do not count.
    let conversation = bob.conversation(&token).await.unwrap();
    let last_shown = conversation.last_message.as_ref().map(|message| message.id).expect("a last message");
    assert_eq!(conversation.last_read_message, last_shown);
    assert!(last_shown <= newest);
    // Read to the newest without naming it (what a proxy's copy is read with): the answer names the marker.
    let alice = client("alice");
    let message = SendMessage { message: "Read to the newest".into(), reference_id: Some(reference()), ..Default::default() };
    let sent = alice.send_message(&IntentTicket::person(), &token, &message).await.unwrap().id;
    let after = bob.mark_read_to_newest(&IntentTicket::person(), &token).await.unwrap().expect("the conversation, with federation-v1");
    assert_eq!((after.last_read_message, after.unread_messages), (sent, 0));
    let suggestions = bob.mention_suggestions(&token, "car", 10).await.unwrap();
    let carol = suggestions.iter().find(|suggestion| suggestion.id == env("NC_CAROL_USER")).expect("carol is suggested");
    assert_eq!(carol.mention_text(), format!("@{}", env("NC_CAROL_USER")));
}

#[tokio::test]
#[ignore]
async fn the_read_marker_goes_back_where_it_is_put() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = env("NC_ROOM_GROUP");
    let mut sent = Vec::new();
    for text in ["Unread from here, one", "two", "three"] {
        let message = SendMessage { message: text.into(), reference_id: Some(reference()), ..Default::default() };
        sent.push(alice.send_message(&IntentTicket::person(), &token, &message).await.unwrap().id);
    }
    bob.mark_read(&IntentTicket::person(), &token, sent[2]).await.unwrap();
    // Mark Unread from Here on the second: the marker goes behind it, and Talk counts what comes after it.
    let after = bob.mark_read(&IntentTicket::person(), &token, sent[0]).await.unwrap().expect("the conversation, with federation-v1");
    assert_eq!((after.last_read_message, after.unread_messages), (sent[0], 2));
    let listed = bob.conversation(&token).await.unwrap();
    assert_eq!((listed.last_read_message, listed.unread_messages), (sent[0], 2));
    bob.mark_read(&IntentTicket::person(), &token, sent[2]).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_file_is_attached_and_bob_can_open_it() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = env("NC_ROOM_GROUP");
    let talk = alice.capabilities().await.unwrap().talk.unwrap();
    let alice_id = alice.user().await.unwrap().id;
    let newest = bob.history(&token, None, 1).await.unwrap().messages[0].id;
    let reference_id = reference();
    let contents = format!("Vox Nubis contract test {reference_id}\n").into_bytes();
    let target = AttachTarget { token: &token, user_id: &alice_id, folder: &talk.attachments.folder, conversation_subfolders: talk.attachments.conversation_subfolders };
    let meta = AttachmentMeta { reference_id: reference_id.clone(), caption: Some("A caption".into()), ..Default::default() };
    let attached = alice.attach_file(&IntentTicket::person(), &target, "contract note.txt", contents.clone(), &meta).await.unwrap();
    assert!(attached.name.starts_with("contract note"));

    let page = bob.wait_for_messages(&token, newest, None, Duration::from_secs(10), 50).await.unwrap();
    let message = page.messages.iter().find(|message| message.reference_id.as_deref() == Some(reference_id.as_str())).expect("the file's message, by its reference id");
    let file = message.files().into_iter().next().expect("it carries the file");
    if talk.has("media-caption") {
        assert!(message.message.contains("A caption"), "the caption is the text: {}", message.message);
    }
    let bob_id = bob.user().await.unwrap().id;
    assert_eq!(bob.download_file(&bob_id, &file.path).await.unwrap(), contents);
}

#[tokio::test]
#[ignore]
async fn a_link_preview_resolves_on_the_server() {
    let alice = client("alice");
    let url = env("NC_PREVIEW_URL");
    let preview = alice.resolve_link(&url).await.unwrap().expect("the lab page resolves");
    assert_eq!(preview.title, "Vox Nubis lab page");
    assert!(preview.description.is_some());
    let found = alice.extract_links(&format!("Look at {url} please"), 1).await.unwrap();
    assert_eq!(found.len(), 1);
}

#[tokio::test]
#[ignore]
async fn the_classic_attachment_path_works_too() {
    // Servers without conversation subfolders upload into /Talk and share; Talk 25 still takes that path.
    let (alice, bob) = (client("alice"), client("bob"));
    let token = env("NC_ROOM_GROUP");
    let talk = alice.capabilities().await.unwrap().talk.unwrap();
    let alice_id = alice.user().await.unwrap().id;
    let newest = bob.history(&token, None, 1).await.unwrap().messages[0].id;
    let target = AttachTarget { token: &token, user_id: &alice_id, folder: &talk.attachments.folder, conversation_subfolders: false };
    let contents = b"classic path\n".to_vec();
    let mut names = Vec::new();
    for _ in 0..2 {
        let meta = AttachmentMeta { reference_id: reference(), ..Default::default() };
        names.push(alice.attach_file(&IntentTicket::person(), &target, "classic.txt", contents.clone(), &meta).await.unwrap().name);
    }
    assert_ne!(names[0], names[1], "a taken name is numbered, never overwritten: {names:?}");
    let page = bob.wait_for_messages(&token, newest, None, Duration::from_secs(10), 50).await.unwrap();
    let file = page.messages.iter().flat_map(|message| message.files()).find(|file| file.name == names[1]).expect("bob gets the second file");
    let bob_id = bob.user().await.unwrap().id;
    assert_eq!(bob.download_file(&bob_id, &file.path).await.unwrap(), contents);
}
