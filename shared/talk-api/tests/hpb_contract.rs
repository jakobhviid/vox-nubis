//! The HPB's signaling against the lab's HPB instance (`lab/nextcloud-server/up.sh --hpb`). Ignored in a normal
//! `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.hpb.local; set +a
//! cargo test -p talk-api --test hpb_contract -- --ignored --test-threads=1
//! ```

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::hpb::{self, HpbEvent};
use talk_api::signaling::{PeerMessage, Signal};
use talk_api::{Client, Credentials};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.hpb.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (HPB tests)")
        .unwrap()
        .signed_in(Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) })
}

#[tokio::test]
#[ignore]
async fn two_sessions_see_each_other_and_typing_arrives() {
    assert_eq!(env("NC_SIGNALING_MODE"), "external", "run with the HPB instance's environment");
    let token = env("NC_ROOM_GROUP");
    let (alice, bob) = (client("alice"), client("bob"));
    let settings = alice.signaling_settings(&token).await.unwrap();
    assert!(settings.is_external());

    let alice_joined = alice.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    let (alice_session, _alice_sender, mut alice_events) = hpb::connect(&alice, &settings, &token, &alice_joined.session_id).await.unwrap();
    assert!(alice_session.has("mcu"));
    let bob_settings = bob.signaling_settings(&token).await.unwrap();
    let bob_joined = bob.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    let (bob_session, bob_sender, _bob_events) = hpb::connect(&bob, &bob_settings, &token, &bob_joined.session_id).await.unwrap();

    // Alice hears Bob join the room, then Bob's typing.
    let mut saw_join = false;
    let mut typing = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline && !typing {
        if saw_join {
            bob_sender.send(&PeerMessage::typing(&alice_session.session_id, true)).await.unwrap();
        }
        let Ok(Ok(event)) = tokio::time::timeout(Duration::from_secs(1), alice_events.next()).await else { continue };
        match event {
            HpbEvent::RoomJoined(sessions) => saw_join |= sessions.iter().any(|(session, user)| *session == bob_session.session_id && user.as_deref() == Some(env("NC_BOB_USER").as_str())),
            HpbEvent::Message { from, message, .. } => typing |= from == bob_session.session_id && message.signal() == Signal::StartedTyping,
            _ => {}
        }
    }
    let _ = bob_sender.bye().await;
    let _ = alice.leave_conversation(&IntentTicket::person(), &token).await;
    let _ = bob.leave_conversation(&IntentTicket::person(), &token).await;
    assert!(saw_join, "alice saw bob join the room");
    assert!(typing, "bob's typing reached alice");
}

/// A connection dropped without a goodbye: the session is resumed on a new one, still in its room, and a message
/// sent to it while it was away arrives.
#[tokio::test]
#[ignore]
async fn a_dropped_connection_resumes_its_session() {
    let token = env("NC_ROOM_GROUP");
    let (alice, bob) = (client("alice"), client("bob"));
    let settings = alice.signaling_settings(&token).await.unwrap();
    let alice_joined = alice.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    let (alice_session, alice_sender, alice_events) = hpb::connect(&alice, &settings, &token, &alice_joined.session_id).await.unwrap();
    let bob_settings = bob.signaling_settings(&token).await.unwrap();
    let bob_joined = bob.join_conversation(&IntentTicket::person(), &token, true).await.unwrap();
    let (_, bob_sender, _bob_events) = hpb::connect(&bob, &bob_settings, &token, &bob_joined.session_id).await.unwrap();

    drop((alice_sender, alice_events));
    tokio::time::sleep(Duration::from_secs(1)).await;
    bob_sender.send(&PeerMessage::typing(&alice_session.session_id, true)).await.unwrap();
    let (alice_sender, mut alice_events) = hpb::resume(&alice, &settings, &alice_session).await.unwrap().expect("the HPB kept the session");
    let mut typing = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline && !typing {
        let Ok(Ok(event)) = tokio::time::timeout(Duration::from_secs(1), alice_events.next()).await else { continue };
        typing |= matches!(event, HpbEvent::Message { message, .. } if message.signal() == Signal::StartedTyping);
    }
    let _ = alice_sender.bye().await;
    let _ = bob_sender.bye().await;
    let _ = alice.leave_conversation(&IntentTicket::person(), &token).await;
    let _ = bob.leave_conversation(&IntentTicket::person(), &token).await;
    assert!(typing, "the message sent while alice was away arrived after the resume");
}

/// The next `switchto` on a connection, within a deadline; other events pass.
async fn next_switch(events: &mut hpb::HpbReceiver) -> Option<String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        let Ok(Ok(event)) = tokio::time::timeout(Duration::from_secs(1), events.next()).await else { continue };
        if let HpbEvent::SwitchTo { room_id, .. } = event {
            return Some(room_id);
        }
    }
    None
}

#[tokio::test]
#[ignore]
async fn switchto_moves_a_participant_into_their_breakout_room_and_back() {
    use talk_api::breakout::{AttendeeMap, BreakoutRoomMode};
    use talk_api::conversations::{ConversationType, NewConversation};
    use talk_api::participants::ParticipantSource;
    assert_eq!(env("NC_SIGNALING_MODE"), "external", "run with the HPB instance's environment");
    let (alice, bob) = (client("alice"), client("bob"));
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let parent = alice
        .create_conversation(&IntentTicket::person(), &NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(format!("Switch {stamp}")) })
        .await
        .unwrap()
        .token;
    alice.add_participant(&IntentTicket::person(), &parent, &env("NC_BOB_USER"), ParticipantSource::Users).await.unwrap();
    let bob_id = alice.participants(&parent, false).await.unwrap().into_iter().find(|participant| participant.actor_id == env("NC_BOB_USER")).unwrap().attendee_id;
    let configured = alice.configure_breakout_rooms(&IntentTicket::person(), &parent, BreakoutRoomMode::Manual, 2, &[(bob_id, 1)].into_iter().collect::<AttendeeMap>()).await.unwrap();
    let mut rooms: Vec<_> = configured.into_iter().filter(|conversation| conversation.breakout_parent() == Some(parent.as_str())).collect();
    rooms.sort_by_key(|room| room.id);
    let bobs_room = rooms[1].token.clone();

    // Bob is in the parent (its session and the HPB's room, no call needed) when the rooms start.
    let settings = bob.signaling_settings(&parent).await.unwrap();
    let joined = bob.join_conversation(&IntentTicket::person(), &parent, true).await.unwrap();
    let (_, sender, mut events) = hpb::connect(&bob, &settings, &parent, &joined.session_id).await.unwrap();
    alice.start_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    assert_eq!(next_switch(&mut events).await.as_deref(), Some(bobs_room.as_str()), "on start, to bob's room");
    let _ = sender.bye().await;
    let _ = bob.leave_conversation(&IntentTicket::person(), &parent).await;

    // He follows; when the rooms stop, he is sent back.
    let in_room = bob.fresh_session();
    let joined = in_room.join_conversation(&IntentTicket::person(), &bobs_room, true).await.unwrap();
    let settings = in_room.signaling_settings(&bobs_room).await.unwrap();
    let (_, sender, mut events) = hpb::connect(&in_room, &settings, &bobs_room, &joined.session_id).await.unwrap();
    alice.stop_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    assert_eq!(next_switch(&mut events).await.as_deref(), Some(parent.as_str()), "on stop, back to the parent");
    let _ = sender.bye().await;
    let _ = in_room.leave_conversation(&IntentTicket::person(), &bobs_room).await;
    alice.remove_breakout_rooms(&IntentTicket::person(), &parent).await.unwrap();
    let _ = alice.delete_conversation(&IntentTicket::person(), &parent).await;
}
