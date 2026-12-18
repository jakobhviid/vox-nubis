//! The HPB's signaling against the lab's HPB instance (`lab/nextcloud-server/up.sh --hpb`). Ignored in a normal
//! `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.hpb.local; set +a
//! cargo test -p talk-api --test hpb_contract -- --ignored --test-threads=1
//! ```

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

    let alice_joined = alice.join_conversation(&token, true).await.unwrap();
    let (alice_session, _alice_sender, mut alice_events) = hpb::connect(&alice, &settings, &token, &alice_joined.session_id).await.unwrap();
    assert!(alice_session.has("mcu"));
    let bob_settings = bob.signaling_settings(&token).await.unwrap();
    let bob_joined = bob.join_conversation(&token, true).await.unwrap();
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
    let _ = alice.leave_conversation(&token).await;
    let _ = bob.leave_conversation(&token).await;
    assert!(saw_join, "alice saw bob join the room");
    assert!(typing, "bob's typing reached alice");
}
