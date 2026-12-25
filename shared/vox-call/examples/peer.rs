//! A call peer for the lab: joins a conversation's call, sends a tone (and with `--video` a test picture), and prints
//! one JSON line of what it heard and saw. Used to check an app's calls against something known. With `--follow` it
//! follows the HPB's `switchto` (breakout rooms) into the other conversation's call, as the app does, and reports
//! where it went and what it heard there.
//!
//! With `--toggle-mute N` it mutes and unmutes every N seconds; the line then says what the others told of
//! themselves (status channel messages by type, how often their microphone and speaking changed). It also counts
//! the HPB connection dropping and coming back, and what it heard after the last time it came back. For a network
//! change it says how long it heard nothing at the longest once it had heard the others (`longest_silence_s`; at the
//! end, `silent_at_end_s`), and
//! how its connections came back (`ice_restarts`, `ice_restarts_answered`, `connections_remade`); it logs each
//! connection lost and up to stderr.
//!
//! With `--react N` it sends a reaction every N seconds; the line says who it saw raise a hand (`hands_raised`, by
//! user) and the reactions it received (`reactions_received`).
//!
//! With `--video` it sends colour bars and says which codec each video stream used and what encoded or decoded it
//! (`video_streams`), and how many pictures it received kept the bars' colours (`video_frames_with_bars`, and over
//! the last 10 s `late_frames`), which another Vox Nubis's pictures should all do. `VOX_NUBIS_CODECS` limits and orders
//! the codecs, as in the app. This peer has libvpx's VP8 and VP9 alone; vox-linux's `linux-peer` example is the same with
//! the platform's encoders and decoders.
//!
//!   VOX_SERVER=... VOX_USER=bob VOX_APP_PASSWORD=... cargo run -p vox-call --example peer -- <token> [seconds] [--video] [--relay] [--typing] [--follow] [--toggle-mute N] [--react N] [--consent]

use talk_api::IntentTicket;
use std::collections::HashMap;
use std::time::Duration;
use vox_call::audio::{level_dbfs, Tone};
use vox_call::call::{Call, CallEvent, CallOptions};
use vox_call::video::{I420Frame, Picture};

#[allow(dead_code)]
#[tokio::main]
async fn main() {
    run(|_| {}).await
}

/// The peer, with `prepare` adding to its call options (a platform's encoders and decoders).
pub async fn run(prepare: impl FnOnce(&mut CallOptions)) {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let token = arguments.first().expect("a conversation token").clone();
    let seconds: u64 = arguments.get(1).and_then(|text| text.parse().ok()).unwrap_or(20);
    let flag = |name: &str| arguments.iter().any(|argument| argument == name);
    let (video, relay_only, typing, follow, recording_consent) = (flag("--video"), flag("--relay"), flag("--typing"), flag("--follow"), flag("--consent"));
    let number = |name: &str| arguments.iter().position(|argument| argument == name).and_then(|index| arguments.get(index + 1)).and_then(|text| text.parse::<u64>().ok()).unwrap_or(0);
    let (toggle_mute, react) = (number("--toggle-mute"), number("--react"));
    let variable = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let client = talk_api::Client::new(&variable("VOX_SERVER"), "Vox Nubis (lab peer)")
        .unwrap()
        .signed_in(talk_api::Credentials { login_name: variable("VOX_USER"), app_password: variable("VOX_APP_PASSWORD") });
    let mut options = CallOptions {
        video,
        relay_only,
        nick: format!("{} (peer)", variable("VOX_USER")),
        silent: true,
        recording_consent,
        codecs: vox_call::codecs::codecs_from_env(),
        ..Default::default()
    };
    prepare(&mut options);
    let (mut call, mut events) = match Call::start(client.fresh_session(), &token, options.clone(), &IntentTicket::person()).await {
        Ok(started) => started,
        Err(error) => {
            println!("{{\"joined\":false,\"error\":{}}}", serde_json::Value::String(error.to_string()));
            std::process::exit(1);
        }
    };
    let started = tokio::time::Instant::now();
    let elapsed = move || started.elapsed().as_secs_f32();
    let mut switched: Vec<String> = Vec::new();
    let mut loudest_after_switch = -96.0f32;
    let mut tone = Tone::new(660.0, 0.3);
    let (mut loudest, mut connected, mut frames, mut index) = (-96.0f32, 0, 0, 0u32);
    // Video: each stream as told (codec, coder), pictures with the bars' colours, and the last 10 s of pictures (when,
    // and whether they had the bars).
    let (mut streams, mut plan, mut with_bars) = (Vec::new(), serde_json::Value::Null, 0u32);
    let mut recent: std::collections::VecDeque<(f32, bool)> = std::collections::VecDeque::new();
    // What the others showed: microphone and speaking changes, as last known per session.
    let (mut microphones, mut speaking): (HashMap<String, bool>, HashMap<String, bool>) = (HashMap::new(), HashMap::new());
    let (mut microphone_changes, mut speaking_changes, mut speaking_seen) = (0, 0, [false, false]);
    let (mut reconnecting, mut resumed, mut fresh, mut recording) = (0, 0, 0, Vec::new());
    let mut heard_since_reconnect: Option<f32> = None;
    let mut received_at_reconnect = 0u64;
    let mut muted = false;
    // The longest stretch without hearing anyone, once they were heard (10 ms frames).
    let (mut heard_once, mut silent_frames, mut longest_silence) = (false, 0u32, 0u32);
    let mut audio_tick = tokio::time::interval(Duration::from_millis(10));
    let mut video_tick = tokio::time::interval(Duration::from_millis(66));
    let mut typing_tick = tokio::time::interval(Duration::from_secs(3));
    let mut mute_tick = tokio::time::interval(Duration::from_secs(toggle_mute.max(1)));
    mute_tick.tick().await;
    let mut react_tick = tokio::time::interval(Duration::from_secs(react.max(1)));
    react_tick.tick().await;
    let (mut hands_raised, mut reactions_received, mut reactions_sent) = (std::collections::BTreeSet::new(), Vec::new(), 0u32);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    while tokio::time::Instant::now() < deadline {
        tokio::select! {
            Some(event) = events.recv() => match event {
                CallEvent::Connected(key) => {
                    connected += 1;
                    eprintln!("{:6.1}s connected: {} ({})", elapsed(), key.session, key.room_type);
                }
                CallEvent::Disconnected(key) => eprintln!("{:6.1}s lost: {} ({})", elapsed(), key.session, key.room_type),
                CallEvent::VideoFrame { frame, .. } => {
                    frames += 1;
                    let bars = match frame {
                        Picture::I420(picture) => picture.has_bars(BARS_TOLERANCE),
                        Picture::Native(_) => false,
                    };
                    with_bars += u32::from(bars);
                    let now = elapsed();
                    recent.push_back((now, bars));
                    while recent.front().is_some_and(|(at, _)| now - at > 10.0) {
                        recent.pop_front();
                    }
                }
                CallEvent::VideoCodecs(chosen) => {
                    let names = |codecs: &[vox_call::codecs::VideoCodec]| codecs.iter().map(|codec| codec.name()).collect::<Vec<_>>();
                    eprintln!("{:6.1}s codecs: sending {:?}, receiving {:?}, through the HPB {:?}", elapsed(), names(&chosen.send), names(&chosen.receive), names(&chosen.publish));
                    plan = serde_json::json!({ "send": names(&chosen.send), "receive": names(&chosen.receive), "publish": names(&chosen.publish) });
                }
                CallEvent::VideoStream { key, sending, codec, coder, hardware } => {
                    eprintln!("{:6.1}s {} {} {} {} ({}), {} by {coder} ({})", elapsed(), if sending { "sending" } else { "receiving" }, codec.name(), if sending { "to" } else { "from" },
                        key.session, key.room_type, if sending { "encoded" } else { "decoded" }, if hardware { "hardware" } else { "software" });
                    streams.push(serde_json::json!({ "t": (elapsed() * 10.0).round() / 10.0, "sending": sending, "codec": codec.name(), "coder": coder, "hardware": hardware, "room_type": key.room_type.clone() }));
                }
                CallEvent::Warning(warning) => eprintln!("{:6.1}s warning: {warning}", elapsed()),
                CallEvent::Reaction { from, emoji } => {
                    eprintln!("{:6.1}s reaction {emoji} from {from}", elapsed());
                    reactions_received.push(emoji);
                }
                CallEvent::Participants(participants) => {
                    for participant in participants {
                        if participant.state.hand_raised && hands_raised.insert(participant.user_id.clone()) {
                            eprintln!("{:6.1}s {} raised a hand", elapsed(), participant.user_id);
                        }
                        let on = participant.microphone_on();
                        if microphones.insert(participant.session_id.clone(), on).is_some_and(|was| was != on) {
                            microphone_changes += 1;
                            eprintln!("{:6.1}s {} microphone {}", elapsed(), participant.user_id, if on { "on" } else { "off" });
                        }
                    }
                }
                CallEvent::RemoteSpeaking { session_id, speaking: now } => {
                    speaking_seen[usize::from(now)] = true;
                    if speaking.insert(session_id, now) != Some(now) {
                        speaking_changes += 1;
                    }
                }
                CallEvent::Reconnecting => {
                    reconnecting += 1;
                    eprintln!("{:6.1}s the HPB connection dropped: reconnecting", elapsed());
                }
                CallEvent::Reconnected { resumed: same } => {
                    if same { resumed += 1 } else { fresh += 1 }
                    eprintln!("{:6.1}s reconnected ({})", elapsed(), if same { "session resumed" } else { "new session" });
                    heard_since_reconnect = Some(-96.0);
                    received_at_reconnect = call.stats().await.audio_packets_received.values().sum();
                }
                CallEvent::Recording { status } => {
                    eprintln!("{:6.1}s recording status {status}", elapsed());
                    recording.push(status);
                }
                CallEvent::SwitchTo { token: target } if follow => {
                    eprintln!("switching to {target}");
                    call.leave(&IntentTicket::person(), false);
                    let (next, next_events) = Call::start(client.fresh_session(), &target, options.clone(), &IntentTicket::person()).await.expect("joined the next call");
                    (call, events) = (next, next_events);
                    switched.push(target);
                }
                CallEvent::Ended { reason } => {
                    eprintln!("{:6.1}s the call ended: {reason}", elapsed());
                    break;
                }
                _ => {}
            },
            _ = audio_tick.tick() => {
                let _ = call.push_microphone(&tone.next_frame()).await;
                let level = level_dbfs(&call.pull_speaker().await);
                loudest = loudest.max(level);
                if level > -40.0 {
                    if heard_once && silent_frames >= 50 {
                        eprintln!("{:6.1}s heard again after {:.1}s", elapsed(), silent_frames as f32 / 100.0);
                    }
                    heard_once = true;
                    silent_frames = 0;
                } else if heard_once {
                    silent_frames += 1;
                    longest_silence = longest_silence.max(silent_frames);
                }
                if !switched.is_empty() {
                    loudest_after_switch = loudest_after_switch.max(level);
                }
                if let Some(heard) = heard_since_reconnect.as_mut() {
                    *heard = heard.max(level);
                }
            }
            _ = mute_tick.tick(), if toggle_mute > 0 => {
                muted = !muted;
                call.set_muted(muted);
                eprintln!("{:6.1}s {}", elapsed(), if muted { "muted" } else { "unmuted" });
            }
            _ = typing_tick.tick(), if typing => call.set_typing(true),
            _ = react_tick.tick(), if react > 0 => {
                call.send_reaction(["👍", "🎉", "❤️", "😂"][reactions_sent as usize % 4]);
                reactions_sent += 1;
            }
            _ = video_tick.tick(), if video => {
                let _ = call.push_camera(&I420Frame::colour_bars(640, 360, index)).await;
                index += 1;
            }
        }
    }
    let stats = call.stats().await;
    call.leave(&IntentTicket::person(), false);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let received: u64 = stats.audio_packets_received.values().sum();
    let after_reconnect = heard_since_reconnect.map(|heard| serde_json::json!({ "loudest_dbfs": (heard * 10.0).round() / 10.0, "audio_packets_received": received - received_at_reconnect }));
    let line = serde_json::json!({
        "connected": connected,
        "loudest_dbfs": (loudest * 10.0).round() / 10.0,
        "video_frames": frames,
        "video_frames_with_bars": with_bars,
        "late_frames": { "count": recent.len(), "with_bars": recent.iter().filter(|(_, bars)| *bars).count() },
        "video_codecs": plan,
        "video_streams": streams,
        "audio_packets_sent": stats.audio_packets_sent,
        "audio_packets_received": received,
        "switched_to": switched,
        "loudest_after_switch_dbfs": (loudest_after_switch * 10.0).round() / 10.0,
        "status_received": stats.status_received,
        "microphone_changes": microphone_changes,
        "speaking_changes": speaking_changes,
        "speaking_seen": { "on": speaking_seen[1], "off": speaking_seen[0] },
        "reconnecting": reconnecting,
        "resumed": resumed,
        "fresh_sessions": fresh,
        "after_reconnect": after_reconnect,
        "recording": recording,
        "longest_silence_s": longest_silence as f32 / 100.0,
        "silent_at_end_s": silent_frames as f32 / 100.0,
        "ice_restarts": stats.ice_restarts,
        "ice_restarts_answered": stats.ice_restarts_answered,
        "connections_remade": stats.connections_remade,
        "hands_raised": hands_raised,
        "reactions_received": reactions_received,
        "reactions_sent": reactions_sent,
    });
    println!("{line}");
}

/// How far a received picture's bars may be from the colours sent, per plane: a codec's loss at a camera's bit rate.
const BARS_TOLERANCE: u8 = 16;
