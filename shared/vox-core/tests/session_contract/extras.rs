//! The core's models fed by real answers, each test in a conversation made for it.

use talk_api::IntentTicket;
use super::{credentials, env, session};
use std::time::Duration;
use talk_api::chat::{MessageType, SendMessage};
use talk_api::conversations::{ConversationType, NewConversation, ParticipantType};
use talk_api::notifications::NotificationsPage;
use talk_api::participants::ParticipantSource;
use talk_api::polls::NewPoll;
use talk_api::Client;
use vox_core::store::notifications::Inbox;
use vox_core::pins::Pins;
use vox_core::session::SendOutcome;
use vox_core::threads::ThreadList;

pub(super) fn client(user: &str) -> Client {
    Client::new(&env("NEXTCLOUD_URL"), &vox_core::product::user_agent("contract tests")).unwrap().signed_in(credentials(user))
}

pub(super) async fn group_with(owner: &Client, name: &str, members: &[&str]) -> String {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let conversation = owner
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("{name} {stamp}")) })
        .await
        .unwrap();
    for member in members {
        owner.add_participant(&IntentTicket::person(), &conversation.token, &env(&format!("NC_{}_USER", member.to_uppercase())), ParticipantSource::Users).await.unwrap();
    }
    conversation.token
}

#[tokio::test]
#[ignore]
async fn pins_reach_the_timeline_and_the_banner_and_clearing_empties_it() {
    let alice = client("alice");
    let token = group_with(&alice, "Session pins", &["bob"]).await;
    let (mut owner, _) = session("alice", &token).await;
    let (mut reader, bob) = session("bob", &token).await;
    owner.load_latest(20).await.unwrap();
    reader.load_latest(20).await.unwrap();
    owner.queue_text("Pin this one", None, false);
    let SendOutcome::Sent { message_id, .. } = owner.send_next().await.unwrap() else { panic!("not sent") };

    let applied = owner.pin(message_id, None).await.unwrap();
    assert!(applied.changed.contains(&message_id), "the owner's timeline shows the pin at once");
    let now = vox_core::now_seconds();
    assert_eq!(owner.timeline().pinned(now).iter().map(|message| message.id).collect::<Vec<_>>(), vec![message_id]);

    // Bob's wait brings the pin, applied and shown; his banner follows from the server's list and the chat.
    let mut pins = Pins::new(bob.pinned_messages(&token, 10).await.unwrap());
    let arrived = reader.wait_for_new(Duration::from_secs(5)).await.unwrap();
    assert!(arrived.changed.contains(&message_id) || reader.timeline().message(message_id).is_some_and(|message| message.pin().is_some()));
    let conversation = bob.conversation(&token).await.unwrap();
    assert_eq!(pins.banner(conversation.hidden_pinned_id, now).map(|message| message.id), Some(message_id));

    let unpinned = owner.unpin(message_id).await.unwrap();
    assert!(unpinned.changed.contains(&message_id));
    let later = bob.history(&token, None, 5).await.unwrap().messages;
    let unpin = later.iter().find(|message| message.system_message == "message_unpinned").expect("the unpin");
    assert!(pins.apply(unpin) && pins.banner(0, now).is_none());

    let cleared = owner.clear_history().await.unwrap();
    assert!(cleared.removed.contains(&message_id));
    assert!(owner.timeline().message(message_id).is_none());
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_voice_message_goes_through_the_outbox() {
    let alice = client("alice");
    let token = group_with(&alice, "Session voice", &[]).await;
    let (mut owner, _) = session("alice", &token).await;
    owner.load_latest(5).await.unwrap();
    let reference_id = owner.queue_voice_message("recording.mp3", "test://recording", Some(12), None);
    let outcome = owner.send_file(&reference_id, b"ID3 recording".to_vec()).await.unwrap();
    assert!(matches!(outcome, SendOutcome::Unconfirmed { .. }), "{outcome:?}");
    for _ in 0..5 {
        owner.wait_for_new(Duration::from_secs(5)).await.unwrap();
        if owner.timeline().outbox().is_empty() {
            break;
        }
    }
    assert!(owner.timeline().outbox().is_empty(), "its echo confirmed it");
    let echoed = owner.timeline().entries().into_iter().find_map(|entry| match entry {
        vox_core::timeline::Entry::Message(message) if message.reference_id.as_deref() == Some(reference_id.as_str()) => Some(message.clone()),
        _ => None,
    });
    assert_eq!(echoed.expect("the voice message").message_type, MessageType::VoiceMessage);
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn threads_polls_participants_and_notifications_from_real_answers() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Session models", &["bob", "carol"]).await;

    // Participants: alice may act on bob, bob on nobody.
    let list = alice.participants(&token, true).await.unwrap();
    let ordered = vox_core::participants::ordered(&list);
    assert_eq!(ordered[0].participant_type, ParticipantType::Owner);
    let own = alice.conversation(&token).await.unwrap();
    let bob_entry = list.iter().find(|participant| participant.actor_id == env("NC_BOB_USER")).unwrap();
    assert!(vox_core::participants::actions(own.participant_type, own.attendee_id, bob_entry, true).promote);
    let bob_view = bob.conversation(&token).await.unwrap();
    assert!(!vox_core::participants::actions(bob_view.participant_type, bob_view.attendee_id, &list[0], true).any());

    // Threads: the list follows a reply.
    let root = alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: "Root".into(), thread_title: Some("Topic".into()), ..Default::default() }).await.unwrap();
    let mut threads = ThreadList::default();
    threads.apply_infos(bob.recent_threads(&token, 10).await.unwrap());
    let reply = bob.send_message(&IntentTicket::person(), &token, &SendMessage { message: "Reply".into(), thread_id: Some(root.id), ..Default::default() }).await.unwrap();
    assert_eq!(threads.apply_message(&reply), Some(root.id));
    assert_eq!(threads.get(root.id).unwrap().thread.num_replies, 1);

    // Polls: bob sees no results until he votes.
    let poll = alice.create_poll(&IntentTicket::person(), &token, &NewPoll { question: "Q?".into(), options: vec!["A".into(), "B".into()], max_votes: 1, ..Default::default() }).await.unwrap();
    let before = vox_core::polls::view(&bob.poll(&token, poll.id).await.unwrap(), false);
    assert!(!before.results_visible && before.can_vote);
    vox_core::polls::check_choice(&poll, &[1]).unwrap();
    let after = vox_core::polls::view(&bob.vote_poll(&IntentTicket::person(), &token, poll.id, &[1]).await.unwrap(), false);
    assert!(after.results_visible && after.options[1].voted_self && after.options[1].share == 1.0);

    // Notifications: the first list is quiet, a new mention alerts, and reading dismisses it.
    let mut inbox = Inbox::default();
    let first = inbox.apply(bob.notifications(None).await.unwrap(), None);
    assert!(first.alert.is_empty());
    let mention = alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: format!("Hi @{}", env("NC_BOB_USER")), ..Default::default() }).await.unwrap();
    let mut alerted = Vec::new();
    for _ in 0..10 {
        let page = bob.notifications(inbox.etag()).await.unwrap();
        let changes = inbox.apply(page, None);
        alerted.extend(changes.alert);
        if alerted.iter().any(|id| inbox.get(*id).and_then(|notification| notification.talk_target()).is_some_and(|target| target.message_id == Some(mention.id))) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let for_mention = alerted
        .iter()
        .copied()
        .find(|id| inbox.get(*id).and_then(|notification| notification.talk_target()).is_some_and(|target| target.message_id == Some(mention.id)))
        .expect("the mention alerts");
    for id in inbox.for_conversation(&token) {
        bob.delete_notification(&IntentTicket::person(), id).await.unwrap();
        inbox.dismissed(id);
    }
    assert!(inbox.get(for_mention).is_none());
    let NotificationsPage::Changed { notifications, .. } = bob.notifications(None).await.unwrap() else { panic!("a list") };
    assert!(!notifications.iter().any(|notification| notification.notification_id == for_mention));
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_jump_opens_a_run_whose_gap_fills_and_a_thread_opens_in_place() {
    use vox_core::timeline::{Entry, GapEdge};
    let alice = client("alice");
    let token = group_with(&alice, "Gaps", &["bob"]).await;
    let mut sent = Vec::new();
    let root = alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: "Old topic".into(), thread_title: Some("Old topic".into()), ..Default::default() }).await.unwrap();
    for number in 1..=40 {
        let thread_id = (number <= 3).then_some(root.id);
        sent.push(alice.send_message(&IntentTicket::person(), &token, &SendMessage { message: format!("Gap {number}"), thread_id, ..Default::default() }).await.unwrap().id);
    }
    let (mut bob, _) = session("bob", &token).await;
    bob.load_latest(10).await.unwrap();
    assert!(bob.timeline().message(root.id).is_none());

    // The thread's first message, older than those loaded: a run around it, and a gap to the newest.
    bob.load_around(root.id, 5).await.unwrap().expect("the server has chat-get-context");
    assert!(bob.timeline().message(root.id).is_some());
    assert_eq!(bob.timeline().gaps().len(), 1);
    // Its replies fold under it; opening it brings the one not held.
    let Some(Entry::Thread(summary)) = bob.timeline().entries().into_iter().find(|entry| matches!(entry, Entry::Thread(_))) else { panic!("a summary") };
    assert_eq!((summary.title.as_str(), summary.replies), ("Old topic", 3));
    bob.set_thread_open(root.id, true).await.unwrap();
    let replies = bob.timeline().entries().iter().filter(|entry| matches!(entry, Entry::ThreadReply(_))).count();
    assert_eq!(replies, 3);

    // Scrolling down into the gap fills it page by page until the runs meet.
    for _ in 0..10 {
        let Some(gap) = bob.timeline().gaps().first().copied() else { break };
        bob.fill_gap(gap, GapEdge::Older, 8).await.unwrap();
    }
    assert!(bob.timeline().gaps().is_empty());
    assert!(sent.iter().all(|id| bob.timeline().message(*id).is_some()));
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}
