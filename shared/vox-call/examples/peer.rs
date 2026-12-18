//! A call peer for the lab: joins a conversation's call, sends a tone (and with `--video` a test picture), and prints
//! one JSON line of what it heard and saw. Used to check an app's calls against something known. With `--follow` it
//! follows the HPB's `switchto` (breakout rooms) into the other conversation's call, as the app does, and reports
//! where it went and what it heard there.
//!
//!   VOX_SERVER=... VOX_USER=bob VOX_APP_PASSWORD=... cargo run -p vox-call --example peer -- <token> [seconds] [--video] [--relay] [--typing] [--follow]

use std::time::Duration;
use vox_call::audio::{level_dbfs, Tone};
use vox_call::call::{Call, CallEvent, CallOptions};

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let token = arguments.first().expect("a conversation token").clone();
    let seconds: u64 = arguments.get(1).and_then(|text| text.parse().ok()).unwrap_or(20);
    let video = arguments.iter().any(|argument| argument == "--video");
    let relay_only = arguments.iter().any(|argument| argument == "--relay");
    let typing = arguments.iter().any(|argument| argument == "--typing");
    let follow = arguments.iter().any(|argument| argument == "--follow");
    let variable = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let client = talk_api::Client::new(&variable("VOX_SERVER"), "Vox Nubis (lab peer)")
        .unwrap()
        .signed_in(talk_api::Credentials { login_name: variable("VOX_USER"), app_password: variable("VOX_APP_PASSWORD") });
    let options = CallOptions { video, relay_only, nick: format!("{} (peer)", variable("VOX_USER")), silent: true, ..Default::default() };
    let (mut call, mut events) = Call::start(client.fresh_session(), &token, options.clone()).await.expect("joined the call");
    let mut switched: Vec<String> = Vec::new();
    let mut loudest_after_switch = -96.0f32;
    let mut tone = Tone::new(660.0, 0.3);
    let (mut loudest, mut connected, mut frames, mut index) = (-96.0f32, 0, 0, 0u32);
    let mut audio_tick = tokio::time::interval(Duration::from_millis(10));
    let mut video_tick = tokio::time::interval(Duration::from_millis(66));
    let mut typing_tick = tokio::time::interval(Duration::from_secs(3));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    while tokio::time::Instant::now() < deadline {
        tokio::select! {
            Some(event) = events.recv() => match event {
                CallEvent::Connected(_) => connected += 1,
                CallEvent::VideoFrame { .. } => frames += 1,
                CallEvent::Warning(warning) => eprintln!("warning: {warning}"),
                CallEvent::SwitchTo { token: target } if follow => {
                    eprintln!("switching to {target}");
                    call.leave(false);
                    let (next, next_events) = Call::start(client.fresh_session(), &target, options.clone()).await.expect("joined the next call");
                    (call, events) = (next, next_events);
                    switched.push(target);
                }
                _ => {}
            },
            _ = audio_tick.tick() => {
                let _ = call.push_microphone(&tone.next_frame()).await;
                let level = level_dbfs(&call.pull_speaker().await);
                loudest = loudest.max(level);
                if !switched.is_empty() {
                    loudest_after_switch = loudest_after_switch.max(level);
                }
            }
            _ = typing_tick.tick(), if typing => call.set_typing(true),
            _ = video_tick.tick(), if video => {
                let _ = call.push_camera(&vox_call::video::I420Frame::test_pattern(640, 360, index)).await;
                index += 1;
            }
        }
    }
    let stats = call.stats().await;
    call.leave(false);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let switched: Vec<String> = switched.iter().map(|token| format!("\"{token}\"")).collect();
    println!(
        "{{\"connected\":{connected},\"loudest_dbfs\":{loudest:.1},\"video_frames\":{frames},\"audio_packets_sent\":{},\"audio_packets_received\":{},\"switched_to\":[{}],\"loudest_after_switch_dbfs\":{loudest_after_switch:.1}}}",
        stats.audio_packets_sent,
        stats.audio_packets_received.values().sum::<u64>(),
        switched.join(",")
    );
}
