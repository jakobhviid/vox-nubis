//! Vox Nubis's calls (ARCHITECTURE.md, "Calls"): Talk's call signaling, over the internal signaling or the High
//! Performance Backend, driving WebRTC peer connections (webrtc-rs), with the audio pipeline between them and the
//! platform's microphone and speakers.
//!
//! - [`controller`]: who connects to whom, as a pure state machine (mesh or media server).
//! - [`engine`]: the peer connections on webrtc-rs.
//! - [`audio`]: noise suppression (RNNoise, or Google's audio processing module with `apm`), Opus, playback.
//! - [`codecs`]: the video codecs a call can use (AV1, VP9, H.264, VP8), which it offers, their SDP and RTP.
//! - [`video`] (feature `video`): encoding and decoding (libvpx's VP8 and VP9, and the platform's behind traits).
//! - [`call`]: the runtime that ties signaling, controller, engine and audio together for one call.
//!
//! The platform's part is small: it pushes 10 ms microphone frames into a [`call::Call`] and pulls 10 ms frames for
//! the speakers, and shows the [`call::CallEvent`]s.

pub mod audio;
pub mod call;
pub mod codecs;
pub mod controller;
pub mod engine;
#[cfg(feature = "video")]
pub mod video;
