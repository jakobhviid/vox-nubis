//! The open conversation's driver against the lab server (`lab/nextcloud-server`), as an app runs it. Ignored in a
//! normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test conversation_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use std::sync::Arc;
use std::time::Duration;
use talk_api::chat::{Message, SendMessage};
use talk_api::conversations::{ConversationType, NewConversation};
use talk_api::participants::ParticipantSource;
use talk_api::signaling::{InternalSignal, PeerMessage};
use talk_api::{Client, Credentials};
use vox_core::account::Account;
use vox_core::conversation::{Command, ConversationDriver, ConversationEvent, ConversationPlatform, OpenConversations, Opening};
use vox_core::driver::Session;
use vox_core::files::{AccountFiles, Paths};
use vox_core::rows::{held_messages, Item};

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

struct Events(tokio::sync::mpsc::UnboundedSender<ConversationEvent>);

impl ConversationPlatform for Events {
    fn event(&self, event: ConversationEvent) {
        let _ = self.0.send(event);
    }
}

/// Waits for the first event `wanted` takes, within `seconds`.
async fn wait_for<Found>(step: &str, events: &mut tokio::sync::mpsc::UnboundedReceiver<ConversationEvent>, seconds: u64, mut wanted: impl FnMut(&ConversationEvent) -> Option<Found>) -> Found {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv()).await.unwrap_or_else(|_| panic!("{step}: the event came in time")).expect("the driver runs");
        if let Some(found) = wanted(&event) {
            return found;
        }
    }
}

/// The first message in a snapshot that `wanted` takes.
fn message_in(event: &ConversationEvent, wanted: impl Fn(&Message) -> bool) -> Option<Message> {
    match event {
        ConversationEvent::Timeline(snapshot) => held_messages(&snapshot.items).find(|message| wanted(message)).cloned(),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn the_driver_receives_sends_edits_reacts_reads_and_hears_typing() {
    let bob = env("NC_BOB_USER");
    let bob_client = client("bob");
    let session = Session {
        account: Account { server: format!("{}/", env("NEXTCLOUD_URL").trim_end_matches('/')), login_name: bob.clone(), user_id: bob.clone(), display_name: "Bob".into(), trusted_certificates: Vec::new() },
        capabilities: bob_client.capabilities().await.unwrap(),
        client: bob_client,
        network: Default::default(),
    };
    let alice = client("alice");
    let conversation = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Conversation driver {}", vox_core::now_seconds())) })
        .await
        .unwrap();
    let token = conversation.token.clone();
    alice.add_participant(&IntentTicket::person(), &token, &bob, ParticipantSource::Users).await.unwrap();
    alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: "Before opening".into(), ..Default::default() }).await.unwrap();

    let folder = std::env::temp_dir().join(format!("vox-conversation-contract-{}", vox_core::now_seconds()));
    let files = AccountFiles::new(Paths::under(&folder));
    // The cache is written only for the account kept.
    files.save_account(&session.account).unwrap();
    let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
    let driver = ConversationDriver::open(
        tokio::runtime::Handle::current(),
        Arc::new(Events(sender)),
        Arc::new(vox_core::session::PathReferences),
        files.clone(),
        &session,
        &token,
        Opening { local_previews: false, shown: true },
    );
    // Opened: the newest messages, nothing cached yet.
    let first = wait_for("opened", &mut events, 20, |event| message_in(event, |message| message.message == "Before opening")).await;

    // A message from someone else arrives by waiting.
    alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: "While open".into(), ..Default::default() }).await.unwrap();
    let arrived = wait_for("arrived", &mut events, 40, |event| message_in(event, |message| message.message == "While open")).await;

    // Sent: shown pending at once, then the server's message in its place.
    driver.send(Command::SendText { text: "From the driver".into(), reply_to: None, reply_from: None });
    wait_for("pending", &mut events, 10, |event| match event {
        ConversationEvent::Timeline(snapshot) => snapshot.items.iter().any(|item| matches!(item, Item::Pending(_))).then_some(()),
        _ => None,
    })
    .await;
    // Writing reads the conversation: the marker goes as the message is sent, before the snapshot that shows it.
    let mut read = None;
    let sent = wait_for("sent", &mut events, 20, |event| {
        if let ConversationEvent::Read { marker } = event {
            read = Some(*marker);
        }
        message_in(event, |message| message.message == "From the driver" && message.actor_id == bob)
    })
    .await;
    assert!(read.is_some_and(|marker| marker >= sent.id), "{read:?}");

    // Edited and reacted to, each shown from the server's answer.
    driver.send(Command::Edit { id: sent.id, text: "From the driver, edited".into() });
    wait_for("edited", &mut events, 20, |event| message_in(event, |message| message.id == sent.id && message.message == "From the driver, edited")).await;
    driver.send(Command::React { id: arrived.id, emoji: "👍".into() });
    wait_for("reacted", &mut events, 20, |event| message_in(event, |message| message.id == arrived.id && message.reactions_self.contains(&"👍".to_string()))).await;

    // The read marker as the view sends it.
    driver.send(Command::MarkRead { up_to: first.id });
    wait_for("marked read", &mut events, 20, |event| matches!(event, ConversationEvent::Read { .. }).then_some(())).await;

    // Typing: alice's signaling session tells bob's, and the line names her.
    let typing_alice = alice.fresh_session();
    let joined = typing_alice.join_conversation(&IntentTicket::person(), &token, false).await.unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    let bob_session = loop {
        assert!(tokio::time::Instant::now() < deadline, "bob's session joined");
        let signals = typing_alice.poll_signaling(&token).await.unwrap_or_default();
        let found = signals.into_iter().find_map(|signal| match signal {
            InternalSignal::UsersInRoom(sessions) => sessions.into_iter().find(|session| session.user_id == bob && session.session_id != joined.session_id).map(|session| session.session_id),
            _ => None,
        });
        if let Some(found) = found {
            break found;
        }
    };
    typing_alice.send_signaling(&IntentTicket::person(), &token, &joined.session_id, &[PeerMessage::typing(&bob_session, true)]).await.unwrap();
    let line = wait_for("typing", &mut events, 20, |event| match event {
        ConversationEvent::Typing(line) if !line.is_empty() => Some(line.clone()),
        _ => None,
    })
    .await;
    assert!(line.contains("typing"), "{line}");
    typing_alice.send_signaling(&IntentTicket::person(), &token, &joined.session_id, &[PeerMessage::typing(&bob_session, false)]).await.unwrap();
    wait_for("stopped typing", &mut events, 20, |event| matches!(event, ConversationEvent::Typing(line) if line.is_empty()).then_some(())).await;
    let _ = typing_alice.leave_conversation(&IntentTicket::person(), &token).await;

    // Closed: the signaling session leaves, and the newest messages are cached for the next opening.
    driver.close();
    tokio::time::timeout(Duration::from_secs(20), driver.left()).await.expect("the signaling session left");
    assert!(files.cached_timeline(&session.account.key(), &token).iter().flat_map(|run| run.messages.iter()).any(|message| message.id == sent.id));

    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
    let _ = std::fs::remove_dir_all(folder);
}

/// The call window's chat beside the main window's timeline (ARCHITECTURE.md, "One conversation in two places"): one
/// driver for both, so a message sent from either goes once and shows in both, the draft and the "New Messages" line
/// follow, and the conversation stays open while either view does.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn two_views_of_one_conversation_share_its_driver() {
    let bob = env("NC_BOB_USER");
    let bob_client = client("bob");
    let session = Session {
        account: Account { server: format!("{}/", env("NEXTCLOUD_URL").trim_end_matches('/')), login_name: bob.clone(), user_id: bob.clone(), display_name: "Bob".into(), trusted_certificates: Vec::new() },
        capabilities: bob_client.capabilities().await.unwrap(),
        client: bob_client,
        network: Default::default(),
    };
    let alice = client("alice");
    let conversation = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Two views {}", vox_core::now_seconds())) })
        .await
        .unwrap();
    let token = conversation.token.clone();
    alice.add_participant(&IntentTicket::person(), &token, &bob, ParticipantSource::Users).await.unwrap();
    alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: "Before opening".into(), ..Default::default() }).await.unwrap();

    let folder = std::env::temp_dir().join(format!("vox-two-views-contract-{}", vox_core::now_seconds()));
    let files = AccountFiles::new(Paths::under(&folder));
    files.save_account(&session.account).unwrap();
    let open = OpenConversations::default();
    let opening = |shown| Opening { local_previews: false, shown };
    let (main_sender, mut main) = tokio::sync::mpsc::unbounded_channel();
    let main_view = open.open(tokio::runtime::Handle::current(), Arc::new(Events(main_sender)), Arc::new(vox_core::session::PathReferences), files.clone(), &session, &token, opening(true));
    wait_for("opened", &mut main, 20, |event| message_in(event, |message| message.message == "Before opening")).await;
    assert_eq!(main_view.line(5), 5, "the first view places the line");

    // The call window's chat joins the same driver, and has the timeline at once.
    let (panel_sender, mut panel) = tokio::sync::mpsc::unbounded_channel();
    let panel_view = open.open(tokio::runtime::Handle::current(), Arc::new(Events(panel_sender)), Arc::new(vox_core::session::PathReferences), files.clone(), &session, &token, opening(true));
    assert!(matches!(panel.try_recv(), Ok(ConversationEvent::Timeline(_))), "the timeline as it is, at once");
    assert_eq!(panel_view.line(9), 5, "the line as the first view placed it");

    // Sent from the panel: once, and in both views.
    panel_view.send(Command::SendText { text: "From the panel".into(), reply_to: None, reply_from: None });
    let from_panel = |message: &Message| message.message == "From the panel" && message.actor_id == bob;
    let sent = wait_for("sent, in the panel", &mut panel, 20, |event| message_in(event, from_panel)).await;
    wait_for("sent, in the main window", &mut main, 20, |event| message_in(event, from_panel)).await;
    let history = alice.history(&token, None, 20).await.unwrap();
    assert_eq!(history.messages.iter().filter(|message| message.message == "From the panel").count(), 1, "sent once");

    // The draft and the line follow to the other view.
    main_view.set_draft(vox_core::drafts::Draft { text: "Half written".into(), ..Default::default() });
    wait_for("the draft", &mut panel, 5, |event| matches!(event, ConversationEvent::Draft(draft) if draft.text == "Half written").then_some(())).await;
    assert_eq!(panel_view.draft().map(|draft| draft.text).as_deref(), Some("Half written"));
    panel_view.move_line(sent.id - 1);
    wait_for("the line", &mut main, 5, |event| matches!(event, ConversationEvent::Line(after) if *after == sent.id - 1).then_some(())).await;

    // Both views mark what they saw: the server takes it once (a mark at or below the last is not sent again).
    main_view.send(Command::MarkRead { up_to: sent.id });
    panel_view.send(Command::MarkRead { up_to: sent.id });

    // The main window moves to another conversation: the panel's view goes on, and hears a new message.
    main_view.close();
    assert!(!main_view.is_open() && panel_view.is_open());
    alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: "After the main window left".into(), ..Default::default() }).await.unwrap();
    wait_for("arrived in the panel", &mut panel, 40, |event| message_in(event, |message| message.message == "After the main window left")).await;
    assert!(open.is_open(&token));

    // The last view closes the conversation.
    panel_view.close();
    tokio::time::timeout(Duration::from_secs(20), panel_view.left()).await.expect("the signaling session left");
    assert!(!open.is_open(&token));

    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
    let _ = std::fs::remove_dir_all(folder);
}
