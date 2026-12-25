//! Calls through the lab's Talk (`lab/nextcloud-server`): two Vox Nubis clients in one call, over the internal
//! signaling (`.env.local`) or the HPB (`.env.hpb.local`), with real audio and video between them. Ignored in a normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-call --test call_contract -- --ignored --test-threads=1
//! ```
//!
//! Both clients run on the workstation, so their peer connection is local; the server carries the signaling.

use talk_api::IntentTicket;
use std::time::Duration;
use talk_api::{Client, Credentials};
use vox_call::audio::{level_dbfs, Tone};
use vox_call::call::{Call, CallEvent, CallOptions};
use vox_call::controller::Mode;

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn client(user: &str) -> Client {
    let upper = user.to_uppercase();
    Client::new(&env("NEXTCLOUD_URL"), "Vox Nubis (call tests)")
        .unwrap()
        .signed_in(Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) })
}

/// Waits until a call has ended (its leave went through), so the next test starts with nobody in the call.
async fn ended(events: &mut tokio::sync::mpsc::UnboundedReceiver<CallEvent>) {
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = events.recv().await {
            if matches!(event, CallEvent::Ended { .. }) {
                return;
            }
        }
    })
    .await;
}

fn options(nick: &str) -> CallOptions {
    CallOptions { nick: nick.into(), silent: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn two_clients_hear_each_other() {
    let token = env("NC_ROOM_ONE_TO_ONE");
    let (alice, mut alice_events) = Call::start(client("alice"), &token, options("Alice"), &IntentTicket::person()).await.unwrap();
    let (bob, mut bob_events) = Call::start(client("bob"), &token, options("Bob"), &IntentTicket::person()).await.unwrap();
    // Mesh over the internal signaling, the media server with the HPB (run with `.env.hpb.local`).
    let expected = if std::env::var("NC_SIGNALING_MODE").as_deref() == Ok("external") { Mode::MediaServer } else { Mode::Mesh };
    assert!(matches!(alice_events.recv().await, Some(CallEvent::Joined { mode, .. }) if mode == expected));
    assert!(matches!(bob_events.recv().await, Some(CallEvent::Joined { mode, .. }) if mode == expected));

    let mut tone = Tone::new(440.0, 0.4);
    let mut silence_from_bob = Tone::new(0.0, 0.0);
    let mut loudest_at_bob = -96.0f32;
    let mut alice_connected = false;
    let mut bob_connected = false;
    let mut bob_saw_alice_unmuted = false;
    let mut ticker = tokio::time::interval(Duration::from_millis(10));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while tokio::time::Instant::now() < deadline {
        tokio::select! {
            Some(event) = alice_events.recv() => {
                if let CallEvent::Connected(_) = event { alice_connected = true; }
            }
            Some(event) = bob_events.recv() => match event {
                CallEvent::Connected(_) => bob_connected = true,
                CallEvent::Participants(participants) => {
                    bob_saw_alice_unmuted |= participants.iter().any(|participant| participant.user_id == env("NC_ALICE_USER") && participant.state.audio_on == Some(true));
                }
                _ => {}
            },
            _ = ticker.tick() => {
                alice.push_microphone(&tone.next_frame()).await.unwrap();
                bob.push_microphone(&silence_from_bob.next_frame()).await.unwrap();
                let heard = bob.pull_speaker().await;
                let _ = alice.pull_speaker().await;
                loudest_at_bob = loudest_at_bob.max(level_dbfs(&heard));
                if alice_connected && bob_connected && loudest_at_bob > -20.0 && bob_saw_alice_unmuted {
                    break;
                }
            }
        }
    }
    let stats = bob.stats().await;
    alice.leave(&IntentTicket::person(), false);
    bob.leave(&IntentTicket::person(), false);
    assert!(alice_connected && bob_connected, "connected: alice {alice_connected}, bob {bob_connected}");
    assert!(loudest_at_bob > -20.0, "bob hears alice's tone: {loudest_at_bob} dBFS, {stats:?}");
    assert!(bob_saw_alice_unmuted, "bob knows alice's microphone is on");
    // Both leave cleanly.
    for events in [&mut alice_events, &mut bob_events] {
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = events.recv().await {
                if let CallEvent::Ended { reason } = event {
                    return reason;
                }
            }
            String::new()
        })
        .await
        .unwrap();
        assert_eq!(ended, "left");
    }
    let participants = client("alice").call_participants(&token).await.unwrap();
    assert!(participants.is_empty(), "nobody is left in the call: {participants:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn typing_and_reactions_travel_over_signaling() {
    let token = env("NC_ROOM_ONE_TO_ONE");
    let (alice, mut alice_events) = Call::start(client("alice"), &token, options("Alice"), &IntentTicket::person()).await.unwrap();
    let (bob, mut bob_events) = Call::start(client("bob"), &token, options("Bob"), &IntentTicket::person()).await.unwrap();
    let mut typing = false;
    let mut reaction = None;
    let mut sent_at = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    while tokio::time::Instant::now() < deadline && !(typing && reaction.is_some()) {
        tokio::select! {
            Some(event) = bob_events.recv() => match event {
                CallEvent::Typing { typing: true, .. } => typing = true,
                CallEvent::Reaction { emoji, .. } => reaction = Some(emoji),
                CallEvent::Participants(participants) if sent_at.is_none() && !participants.is_empty() => {
                    alice.set_typing(true);
                    alice.send_reaction("👍");
                    sent_at = Some(tokio::time::Instant::now());
                }
                _ => {}
            },
            Some(_) = alice_events.recv() => {}
            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                // Alice may not know Bob yet when Bob's list arrives: say it again until it lands.
                if let Some(at) = sent_at {
                    if at.elapsed() > Duration::from_secs(3) {
                        alice.set_typing(true);
                        alice.send_reaction("👍");
                        sent_at = Some(tokio::time::Instant::now());
                    }
                }
            }
        }
    }
    alice.leave(&IntentTicket::person(), false);
    bob.leave(&IntentTicket::person(), false);
    ended(&mut alice_events).await;
    ended(&mut bob_events).await;
    assert!(typing, "bob sees alice typing");
    assert_eq!(reaction.as_deref(), Some("👍"));
}

#[cfg(feature = "video")]
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn video_goes_from_one_camera_to_the_other() {
    use vox_call::video::I420Frame;
    let token = env("NC_ROOM_ONE_TO_ONE");
    let (alice, mut alice_events) = Call::start(client("alice"), &token, CallOptions { video: true, ..options("Alice") }, &IntentTicket::person()).await.unwrap();
    let (bob, mut bob_events) = Call::start(client("bob"), &token, options("Bob"), &IntentTicket::person()).await.unwrap();
    let mut pictures = 0;
    let mut size = (0, 0);
    let mut index = 0;
    let mut ticker = tokio::time::interval(Duration::from_millis(33));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while tokio::time::Instant::now() < deadline && pictures < 30 {
        tokio::select! {
            Some(_) = alice_events.recv() => {}
            Some(event) = bob_events.recv() => {
                if let CallEvent::VideoFrame { frame, .. } = event {
                    pictures += 1;
                    size = (frame.width(), frame.height());
                }
            }
            _ = ticker.tick() => {
                alice.push_camera(&I420Frame::test_pattern(640, 360, index)).await.unwrap();
                index += 1;
            }
        }
    }
    alice.leave(&IntentTicket::person(), false);
    bob.leave(&IntentTicket::person(), false);
    ended(&mut alice_events).await;
    ended(&mut bob_events).await;
    assert!(pictures >= 30, "bob saw alice's camera: {pictures} pictures");
    assert_eq!(size, (640, 360));
}

#[cfg(feature = "video")]
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_shared_screen_reaches_the_other_side() {
    use vox_call::video::I420Frame;
    let token = env("NC_ROOM_ONE_TO_ONE");
    let (alice, mut alice_events) = Call::start(client("alice"), &token, options("Alice"), &IntentTicket::person()).await.unwrap();
    let (bob, mut bob_events) = Call::start(client("bob"), &token, options("Bob"), &IntentTicket::person()).await.unwrap();
    let mut shared = false;
    let mut screen_pictures = 0;
    let mut index = 0;
    let mut ticker = tokio::time::interval(Duration::from_millis(66));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while tokio::time::Instant::now() < deadline && screen_pictures < 20 {
        tokio::select! {
            Some(event) = alice_events.recv() => {
                // Share once the call is set up with Bob.
                if matches!(event, CallEvent::Connected(_)) && !shared {
                    alice.set_screen_share(true);
                    shared = true;
                }
            }
            Some(event) = bob_events.recv() => {
                if let CallEvent::VideoFrame { key, frame } = event {
                    if key.room_type == "screen" {
                        screen_pictures += 1;
                        assert_eq!((frame.width(), frame.height()), (1280, 720));
                    }
                }
            }
            _ = ticker.tick() => if shared {
                alice.push_screen(&I420Frame::test_pattern(1280, 720, index)).await.unwrap();
                index += 1;
            },
        }
    }
    alice.set_screen_share(false);
    alice.leave(&IntentTicket::person(), false);
    bob.leave(&IntentTicket::person(), false);
    ended(&mut alice_events).await;
    ended(&mut bob_events).await;
    assert!(screen_pictures >= 20, "bob saw alice's screen: {screen_pictures} pictures");
}
