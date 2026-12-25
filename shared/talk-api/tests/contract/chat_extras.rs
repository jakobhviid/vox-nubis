//! The chat's extras: pins, clearing, threads, polls, reminders, scheduled messages, locations, voice messages and
//! search, each test in a conversation of its own.

use talk_api::IntentTicket;
use super::management::group_with;
use super::{client, env, reference};
use std::time::Duration;
use talk_api::chat::{Change, MessageType, RichObject, SendMessage, SharedKind};
use talk_api::conversations::NotificationLevel;
use talk_api::files::{AttachTarget, AttachmentMeta};
use talk_api::polls::{NewPoll, PollResultMode, PollStatus};
use talk_api::scheduled::{NewScheduledMessage, ScheduledChange};
use talk_api::search::MessageSearch;

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn text(message: &str) -> SendMessage {
    SendMessage { message: message.into(), reference_id: Some(reference()), ..Default::default() }
}

#[tokio::test]
#[ignore]
async fn pins_are_shown_hidden_and_cleared_with_the_history() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Pins", &["bob"]).await;
    let sent = alice.send_message(&IntentTicket::person(), &token, &text("Pin me")).await.unwrap();
    let newest = bob.history(&token, None, 1).await.unwrap().messages[0].id;

    let until = now() + 3600;
    let pinned = alice.pin_message(&IntentTicket::person(), &token, sent.id, Some(until)).await.unwrap().expect("the pin's system message");
    assert_eq!(pinned.system_message, "message_pinned");
    let Some(Change::Replace(parent)) = pinned.change() else { panic!("a pin carries its message") };
    let pin = parent.pin().expect("pinned");
    assert_eq!((pin.actor_id, pin.until), (env("NC_ALICE_USER"), Some(until)));
    assert_eq!(bob.pin_message(&IntentTicket::person(), &token, sent.id, None).await.unwrap_err().status(), Some(403), "moderators pin");

    let conversation = bob.conversation(&token).await.unwrap();
    assert_eq!(conversation.pinned_to_show(), Some(sent.id));
    let listed = bob.pinned_messages(&token, 10).await.unwrap();
    assert_eq!(listed.iter().map(|message| message.id).collect::<Vec<_>>(), vec![sent.id]);
    let overview = bob.shared_overview(&token, 7).await.unwrap();
    assert_eq!(overview.get("pinned").map(Vec::len), Some(1));

    // Bob's wait brings the pin as a change, and shows it.
    let page = bob.wait_for_messages(&token, newest, None, Duration::from_secs(5), 50).await.unwrap();
    assert!(page.messages.iter().any(|message| message.system_message == "message_pinned" && message.is_visible()));

    bob.hide_pinned_message(&IntentTicket::person(), &token, sent.id).await.unwrap();
    let hidden = bob.conversation(&token).await.unwrap();
    assert_eq!((hidden.last_pinned_id, hidden.hidden_pinned_id, hidden.pinned_to_show()), (sent.id, sent.id, None));

    let unpinned = alice.unpin_message(&IntentTicket::person(), &token, sent.id).await.unwrap().expect("the unpin's system message");
    let Some(Change::Replace(parent)) = unpinned.change() else { panic!("an unpin carries its message") };
    assert!(parent.pin().is_none());
    assert_eq!(bob.conversation(&token).await.unwrap().last_pinned_id, 0);

    let cleared = alice.clear_history(&IntentTicket::person(), &token).await.unwrap();
    assert!(matches!(cleared.change(), Some(Change::HistoryCleared)));
    let left = bob.history(&token, None, 50).await.unwrap().messages;
    assert_eq!(left.iter().map(|message| message.system_message.as_str()).collect::<Vec<_>>(), vec!["history_cleared"]);
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn threads_are_started_followed_and_renamed() {
    let (alice, bob, carol) = (client("alice"), client("bob"), client("carol"));
    let token = group_with(&alice, "Threads", &["bob", "carol"]).await;
    let root = alice
        .send_message(&IntentTicket::person(), &token, &SendMessage { thread_title: Some("Contract thread".into()), ..text("Thread root") })
        .await
        .unwrap();
    assert!(root.starts_thread() && root.thread_title.as_deref() == Some("Contract thread"));
    let inside = bob.send_message(&IntentTicket::person(), &token, &SendMessage { thread_id: Some(root.id), ..text("In the thread") }).await.unwrap();
    assert_eq!(inside.thread(), Some(root.id));
    let reply = bob.send_message(&IntentTicket::person(), &token, &SendMessage { reply_to: Some(root.id), ..text("A reply joins it too") }).await.unwrap();
    assert_eq!(reply.thread(), Some(root.id));
    let outside = carol.send_message(&IntentTicket::person(), &token, &text("Not in a thread")).await.unwrap();
    assert_eq!(outside.thread(), None, "its threadId is its own id, and isThread false");

    let recent = carol.recent_threads(&token, 10).await.unwrap();
    let info = recent.iter().find(|info| info.thread.id == root.id).expect("the thread is recent");
    assert_eq!((info.thread.num_replies, info.thread.last_message_id), (2, reply.id));
    assert_eq!(info.first.as_ref().map(|message| message.id), Some(root.id));

    // The thread's history is the thread alone; the conversation's has every message.
    let thread_ids: Vec<i64> = carol.thread_history(&token, root.id, None, 50).await.unwrap().messages.iter().map(|message| message.id).collect();
    assert!(thread_ids.contains(&inside.id) && thread_ids.contains(&root.id) && !thread_ids.contains(&outside.id));
    let main = carol.history(&token, None, 50).await.unwrap().messages;
    let inside_in_main = main.iter().find(|message| message.id == inside.id).expect("thread messages are in the main history");
    assert_eq!(inside_in_main.parent.as_ref().map(|parent| parent.id()), Some(root.id), "the first message is the parent");
    assert!(main.iter().any(|message| message.system_message == "thread_created"));

    let refused = carol.set_thread_notification_level(&IntentTicket::person(), &token, inside.id, NotificationLevel::Always).await;
    assert_eq!(refused.unwrap_err().status(), Some(404), "the thread's id, not any of its messages");
    let subscribed = carol.set_thread_notification_level(&IntentTicket::person(), &token, root.id, NotificationLevel::Always).await.unwrap();
    assert_eq!(subscribed.attendee.notification_level, NotificationLevel::Always);
    assert!(carol.subscribed_threads(50, 0).await.unwrap().iter().any(|info| info.thread.id == root.id));
    assert_eq!(carol.thread(&token, root.id).await.unwrap().attendee.notification_level, NotificationLevel::Always);

    assert_eq!(carol.rename_thread(&IntentTicket::person(), &token, root.id, "Mine now").await.unwrap_err().status(), Some(403));
    let newest = carol.history(&token, None, 1).await.unwrap().messages[0].id;
    assert_eq!(alice.rename_thread(&IntentTicket::person(), &token, root.id, "Renamed thread").await.unwrap().thread.title, "Renamed thread");
    let page = carol.wait_for_messages(&token, newest, None, Duration::from_secs(5), 50).await.unwrap();
    let renamed = page.messages.iter().find(|message| message.system_message == "thread_renamed").expect("the rename arrives");
    let Some(Change::Replace(parent)) = renamed.change() else { panic!("a rename carries the first message") };
    assert_eq!(parent.thread_title.as_deref(), Some("Renamed thread"));
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_private_reply_quotes_the_group_message_in_the_one_to_one() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Private reply", &["bob"]).await;
    let theirs = bob.send_message(&IntentTicket::person(), &token, &text("Lunch at noon?")).await.unwrap();
    let mine = alice.send_message(&IntentTicket::person(), &token, &text("Mine")).await.unwrap();
    let new = talk_api::conversations::NewConversation {
        room_type: talk_api::conversations::ConversationType::OneToOne,
        invite: Some(env("NC_BOB_USER")),
        room_name: None,
    };
    let one = alice.create_conversation(&IntentTicket::person(), &new).await.unwrap().token;
    let private = |reply_to: i64, message: &str| SendMessage { reply_to: Some(reply_to), reply_to_token: Some(token.clone()), ..text(message) };

    let sent = alice.send_message(&IntentTicket::person(), &one, &private(theirs.id, "Yes, privately")).await.unwrap();
    let Some(talk_api::chat::Parent::Message(copy)) = &sent.parent else { panic!("the reply quotes a copy") };
    let origin = copy.private_origin().expect("the copy says where it came from");
    assert_eq!((origin.token.as_str(), origin.message_id), (token.as_str(), theirs.id));
    assert_eq!(copy.message, "Lunch at noon?");
    // Bob sees the reply with its quote, and not the hidden copy.
    let history = bob.history(&one, None, 20).await.unwrap().messages;
    let seen = history.iter().find(|message| message.id == sent.id).expect("bob sees the reply");
    assert!(seen.parent.as_ref().and_then(|parent| match parent {
        talk_api::chat::Parent::Message(parent) => parent.private_origin(),
        talk_api::chat::Parent::Deleted { .. } => None,
    }).is_some());
    assert!(history.iter().all(|message| message.id != copy.id), "the copy is not in the history");

    assert_eq!(alice.send_message(&IntentTicket::person(), &one, &private(mine.id, "Mine")).await.unwrap_err().status(), Some(400), "not one's own message");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn polls_are_voted_closed_and_drafted() {
    let (alice, bob, carol) = (client("alice"), client("bob"), client("carol"));
    let token = group_with(&alice, "Polls", &["bob", "carol"]).await;
    let question = NewPoll { question: "Tea or coffee?".into(), options: vec!["Tea".into(), "Coffee".into(), "Water".into()], max_votes: 1, ..Default::default() };
    let poll = alice.create_poll(&IntentTicket::person(), &token, &question).await.unwrap();
    assert_eq!((poll.status, poll.result_mode), (PollStatus::Open, PollResultMode::Public));
    let posted = bob.history(&token, None, 5).await.unwrap().messages;
    assert!(posted.iter().any(|message| message.poll_id() == Some(poll.id)), "the poll is posted as an object");

    let voted = bob.vote_poll(&IntentTicket::person(), &token, poll.id, &[1]).await.unwrap();
    assert_eq!((voted.votes_for(1), voted.voted_self.clone()), (1, vec![1]));
    let unseen = carol.poll(&token, poll.id).await.unwrap();
    assert!(unseen.votes.is_empty() && unseen.num_voters == Some(0), "no results before voting: {unseen:?}");
    assert_eq!(carol.vote_poll(&IntentTicket::person(), &token, poll.id, &[0, 1]).await.unwrap_err().status(), Some(400), "one vote at most");
    assert_eq!(carol.close_poll(&IntentTicket::person(), &token, poll.id).await.unwrap_err().status(), Some(403));

    let closed = alice.close_poll(&IntentTicket::person(), &token, poll.id).await.unwrap().expect("the closed poll");
    assert_eq!(closed.status, PollStatus::Closed);
    assert_eq!(closed.details.iter().map(|vote| (vote.actor_id.clone(), vote.option_id)).collect::<Vec<_>>(), vec![(env("NC_BOB_USER"), 1)]);
    let after = carol.history(&token, None, 5).await.unwrap().messages;
    assert!(after.iter().any(|message| message.system_message == "poll_closed"));

    let draft = alice.create_poll(&IntentTicket::person(), &token, &NewPoll { draft: true, result_mode: PollResultMode::Hidden, ..question.clone() }).await.unwrap();
    assert_eq!(draft.status, PollStatus::Draft);
    let edited = alice.edit_draft_poll(&IntentTicket::person(), &token, draft.id, &NewPoll { question: "Tea, coffee or juice?".into(), ..question.clone() }).await.unwrap();
    assert_eq!(edited.question, "Tea, coffee or juice?");
    assert!(alice.draft_polls(&token).await.unwrap().iter().any(|known| known.id == draft.id));
    assert!(alice.close_poll(&IntentTicket::person(), &token, draft.id).await.unwrap().is_none(), "a draft closes to nothing");
    assert!(alice.draft_polls(&token).await.unwrap().is_empty(), "closing a draft deletes it");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn reminders_and_scheduled_messages() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Later", &["bob"]).await;
    let sent = alice.send_message(&IntentTicket::person(), &token, &text("Remind me")).await.unwrap();

    let at = now() + 3600;
    let reminder = bob.set_reminder(&IntentTicket::person(), &token, sent.id, at).await.unwrap();
    assert_eq!((reminder.message_id, reminder.timestamp), (sent.id, at));
    assert_eq!(bob.reminder(&token, sent.id).await.unwrap().map(|known| known.timestamp), Some(at));
    assert!(alice.reminder(&token, sent.id).await.unwrap().is_none(), "a reminder is bob's alone");
    let upcoming = bob.upcoming_reminders().await.unwrap();
    let listed = upcoming.iter().find(|known| known.message_id == sent.id).expect("upcoming");
    assert_eq!((listed.room_token.as_str(), listed.message.as_str()), (token.as_str(), "Remind me"));
    bob.delete_reminder(&IntentTicket::person(), &token, sent.id).await.unwrap();
    assert!(bob.reminder(&token, sent.id).await.unwrap().is_none());

    let send_at = now() + 7200;
    let scheduled = alice
        .schedule_message(&IntentTicket::person(), &token, &NewScheduledMessage { message: "Later on".into(), send_at, reply_to: Some(sent.id), ..Default::default() })
        .await
        .unwrap();
    assert_eq!((scheduled.send_at, scheduled.parent.as_ref().map(|parent| parent.id)), (send_at, Some(sent.id)));
    assert!(alice.conversation(&token).await.unwrap().has_scheduled_messages > 0);
    assert!(bob.scheduled_messages(&token).await.unwrap().is_empty(), "scheduled messages are the author's");
    let changed = alice
        .edit_scheduled_message(&IntentTicket::person(), &token, &scheduled.id, &ScheduledChange { message: "Later still".into(), send_at: send_at + 60, ..Default::default() })
        .await
        .unwrap();
    assert_eq!((changed.message.as_str(), changed.send_at), ("Later still", send_at + 60));
    assert_eq!(alice.scheduled_messages(&token).await.unwrap().len(), 1);
    let past = alice.schedule_message(&IntentTicket::person(), &token, &NewScheduledMessage { message: "Too late".into(), send_at: now() - 60, ..Default::default() }).await;
    assert_eq!(past.unwrap_err().status(), Some(400));
    alice.delete_scheduled_message(&IntentTicket::person(), &token, &scheduled.id).await.unwrap();
    assert!(alice.scheduled_messages(&token).await.unwrap().is_empty());
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn a_location_and_a_voice_message_are_shared() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Shared", &["bob"]).await;
    let reference_id = reference();
    let place = alice.share_object(&IntentTicket::person(), &token, &RichObject::location(55.3673, 10.4319, "Odense"), Some(&reference_id)).await.unwrap();
    assert_eq!(place.reference_id.as_deref(), Some(reference_id.as_str()));
    let object = place.message_parameters.get("object").expect("the place");
    assert_eq!((object.kind.as_str(), object.name.as_str()), ("geo-location", "Odense"));

    let talk = alice.capabilities().await.unwrap().talk.unwrap();
    assert!(talk.has("voice-message-sharing"));
    let alice_id = alice.user().await.unwrap().id;
    let target = AttachTarget { token: &token, user_id: &alice_id, folder: &talk.attachments.folder, conversation_subfolders: talk.attachments.conversation_subfolders };
    let voice_reference = reference();
    // Not a real recording: Talk goes by the file's type, which Nextcloud reads from its name. An Ogg file is posted
    // as an ordinary file.
    alice.attach_file(&IntentTicket::person(), &target, "voice.mp3", b"ID3 contract".to_vec(), &AttachmentMeta::voice_message(&voice_reference)).await.unwrap();
    let ogg_reference = reference();
    alice.attach_file(&IntentTicket::person(), &target, "voice.ogg", b"OggS contract".to_vec(), &AttachmentMeta::voice_message(&ogg_reference)).await.unwrap();
    let mut found = None;
    for _ in 0..5 {
        let recent = bob.history(&token, None, 10).await.unwrap().messages;
        found = recent.into_iter().find(|message| message.reference_id.as_deref() == Some(voice_reference.as_str()));
        if found.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(found.expect("the voice message").message_type, MessageType::VoiceMessage);
    let recent = bob.history(&token, None, 10).await.unwrap().messages;
    let ogg = recent.iter().find(|message| message.reference_id.as_deref() == Some(ogg_reference.as_str())).expect("the Ogg file");
    assert_eq!(ogg.message_type, MessageType::Comment);
    let voices = bob.shared_items(&token, SharedKind::Voice, None, 10).await.unwrap();
    assert_eq!(voices.messages.len(), 1);
    let places = bob.shared_items(&token, SharedKind::Location, None, 10).await.unwrap();
    assert_eq!(places.messages.len(), 1);
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn messages_are_found_by_unified_search() {
    let (alice, bob) = (client("alice"), client("bob"));
    let token = group_with(&alice, "Search", &["bob"]).await;
    let word = format!("zebra{}", std::process::id());
    let mut sent = Vec::new();
    for number in 0..3 {
        sent.push(alice.send_message(&IntentTicket::person(), &token, &text(&format!("The {word} number {number}"))).await.unwrap().id);
    }
    let mut query = MessageSearch::new(&word);
    query.conversation = Some(&token);
    query.limit = 2;
    let first = bob.search_messages(&query).await.unwrap();
    assert_eq!(first.hits.len(), 2);
    assert!(first.has_more && first.cursor.is_some());
    let hit = &first.hits[0];
    assert_eq!((hit.token.as_str(), hit.actor_id.clone()), (token.as_str(), env("NC_ALICE_USER")));
    assert!(sent.contains(&hit.message_id) && hit.excerpt.contains(&word));
    query.cursor = first.cursor.clone();
    let second = bob.search_messages(&query).await.unwrap();
    assert_eq!(second.hits.len(), 1);
    assert!(!second.has_more);
    let mut found: Vec<i64> = first.hits.iter().chain(&second.hits).map(|hit| hit.message_id).collect();
    found.sort();
    assert_eq!(found, sent);
    let elsewhere = client("carol").search_messages(&MessageSearch::new(&word)).await.unwrap();
    assert!(elsewhere.hits.is_empty(), "carol is not in the conversation");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}

#[tokio::test]
#[ignore]
async fn messages_are_given_around_one_and_after_one() {
    let alice = client("alice");
    let token = group_with(&alice, "Context", &["bob"]).await;
    let mut sent = Vec::new();
    for number in 1..=12 {
        sent.push(alice.send_message(&IntentTicket::person(), &token, &text(&format!("Context {number}"))).await.unwrap().id);
    }
    // Around the sixth, 3 each way: the 3 older counting itself, then 3 newer, oldest first.
    let around = alice.message_context(&token, sent[5], 3).await.unwrap();
    let ids: Vec<i64> = around.messages.iter().map(|message| message.id).collect();
    assert_eq!(ids, sent[3..9].to_vec());
    // Near the newest, the newer side has fewer than asked for.
    let end = alice.message_context(&token, sent[10], 3).await.unwrap();
    assert_eq!(end.messages.iter().filter(|message| message.id > sent[10]).count(), 1);

    // After one, at once and oldest first, with the next offset.
    let after = alice.messages_after(&token, sent[2], 4).await.unwrap();
    assert_eq!(after.messages.iter().map(|message| message.id).collect::<Vec<_>>(), sent[3..7].to_vec());
    assert_eq!(after.last_given, Some(sent[6]));
    let started = std::time::Instant::now();
    let none = alice.messages_after(&token, sent[11], 4).await.unwrap();
    assert!(none.messages.is_empty() && started.elapsed() < Duration::from_secs(5), "answered without waiting");
    alice.delete_conversation(&IntentTicket::person(), &token).await.unwrap();
}
