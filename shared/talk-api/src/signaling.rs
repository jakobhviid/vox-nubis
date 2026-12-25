//! Calls and signaling (ARCHITECTURE.md, "Calls"): the conversation session a call needs, the call API, the
//! signaling settings, the internal signaling transport, and the messages participants exchange.
//!
//! **Order of a call:** join the conversation (a Talk session id), fetch the signaling settings (internal or the
//! High Performance Backend, with STUN and TURN servers), connect the signaling (internal: long polls here; HPB:
//! [`crate::hpb`]), join the call with the media flags, then exchange [`PeerMessage`]s to set up the peer
//! connections. Leaving goes backwards.
//!
//! **Messages are the same on both transports;** only the wrapper differs (Talk's `signaling-messages.md`). The
//! server's own events differ: the internal signaling has only the sessions in the conversation, while the HPB also
//! tells of the room list, the chat and moves to another conversation ([`crate::hpb::HpbEvent::SwitchTo`], for
//! breakout rooms). Talk sends no `switchto` over the internal signaling; a client on it learns of breakout rooms
//! starting and stopping from the conversations themselves ([`crate::breakout`]).

use crate::IntentTicket;
use crate::conversations::{Conversation, BASE as V4};
use crate::serde_lenient::EachOrSkip;
use crate::ocs::{self, OcsRequest};
use crate::{Client, Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const V3: &str = "ocs/v2.php/apps/spreed/api/v3";

/// The call's recording status (the conversation's `callRecording`, and the HPB's `recording` message).
pub mod recording {
    pub const NONE: u8 = 0;
    pub const VIDEO: u8 = 1;
    pub const AUDIO: u8 = 2;
    pub const STARTING_VIDEO: u8 = 3;
    pub const STARTING_AUDIO: u8 = 4;
    pub const FAILED: u8 = 5;
}

/// In-call flags.
pub mod flags {
    pub const DISCONNECTED: u8 = 0;
    pub const IN_CALL: u8 = 1;
    pub const WITH_AUDIO: u8 = 2;
    pub const WITH_VIDEO: u8 = 4;
    pub const WITH_PHONE: u8 = 8;
}

impl Client {
    /// Joins the conversation: a Talk session, which signaling and calls need. `force` takes over a session this
    /// account already has there (Talk answers 409 without it, and suggests forcing when that session is stale).
    pub async fn join_conversation(&self, ticket: &IntentTicket, token: &str, force: bool) -> Result<JoinedConversation> {
        self.ticketed(ticket);
        self.require_credentials("joining the conversation")?;
        let request = self
            .request(reqwest::Method::POST, &format!("{V4}/room/{token}/participants/active"))?
            .json(&serde_json::json!({ "force": force }));
        let conversation: serde_json::Value = ocs::send(request, "joining the conversation").await?.data;
        let session_id = conversation
            .get("sessionId")
            .and_then(|value| value.as_str())
            .filter(|session| !session.is_empty() && *session != "0")
            .ok_or(Error::Protocol { what: "joining the conversation", detail: "no session id".into() })?
            .to_string();
        let conversation = serde_json::from_value(conversation)
            .map_err(|error| Error::Protocol { what: "joining the conversation", detail: error.to_string() })?;
        Ok(JoinedConversation { session_id, conversation })
    }

    /// Leaves the conversation's session (not the conversation): the end of a call or of signaling.
    pub async fn leave_conversation(&self, ticket: &IntentTicket, token: &str) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{V4}/room/{token}/participants/active"))?;
        ocs::send::<serde_json::Value>(request, "leaving the conversation").await.map(|_| ())
    }

    /// Says whether the person is looking at the conversation this client's session joined (`session-state`): while
    /// its only sessions there are inactive, Talk notifies the account of new messages as if it were away, on its
    /// other devices too. Joining starts a session active.
    pub async fn set_session_state(&self, ticket: &IntentTicket, token: &str, active: bool) -> Result<()> {
        self.ticketed(ticket);
        self.require_credentials("the session's state")?;
        let request = self
            .request(reqwest::Method::PUT, &format!("{V4}/room/{token}/participants/state"))?
            .json(&serde_json::json!({ "state": u8::from(active) }));
        ocs::send::<serde_json::Value>(request, "the session's state").await.map(|_| ())
    }

    /// How to signal in this conversation: internal or the HPB, and the STUN and TURN servers.
    pub async fn signaling_settings(&self, token: &str) -> Result<SignalingSettings> {
        let request = self.request(reqwest::Method::GET, &format!("{V3}/signaling/settings"))?.query(&[("token", token)]);
        Ok(ocs::send(request, "signaling settings").await?.data)
    }

    /// Joins the call with media flags ([`flags`]). `silent` starts it without notifying the others.
    /// `recording_consent` says the person agreed to being recorded, where the conversation asks for it
    /// ([`Conversation::needs_recording_consent`]); Talk answers 400 to a join without it there.
    pub async fn join_call(&self, ticket: &IntentTicket, token: &str, call_flags: u8, silent: bool, recording_consent: bool) -> Result<()> {
        self.ticketed(ticket);
        let mut body = serde_json::json!({ "flags": call_flags, "silent": silent });
        if recording_consent {
            body["recordingConsent"] = serde_json::Value::Bool(true);
        }
        let request = self.request(reqwest::Method::POST, &format!("{V4}/call/{token}"))?.json(&body);
        ocs::send::<serde_json::Value>(request, "joining the call").await.map(|_| ())
    }

    /// Turns live transcription on or off for this participant (capability `config => call => live-transcription`).
    /// Talk's transcription service then sends this session `transcript` messages over the HPB; it is per
    /// participant, so others turning it on does not send them here.
    pub async fn set_live_transcription(&self, ticket: &IntentTicket, token: &str, on: bool) -> Result<()> {
        self.ticketed(ticket);
        let method = if on { reqwest::Method::POST } else { reqwest::Method::DELETE };
        let request = self.request(method, &format!("ocs/v2.php/apps/spreed/api/v1/live-transcription/{token}"))?;
        ocs::send::<serde_json::Value>(request, "live transcription").await.map(|_| ())
    }

    /// Changes what this participant sends in the call (audio, video).
    pub async fn update_call_flags(&self, ticket: &IntentTicket, token: &str, call_flags: u8) -> Result<()> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{V4}/call/{token}"))?
            .json(&serde_json::json!({ "flags": call_flags }));
        ocs::send::<serde_json::Value>(request, "updating call flags").await.map(|_| ())
    }

    /// Leaves the call; with `end_for_everyone`, as a moderator, ends it for all.
    pub async fn leave_call(&self, ticket: &IntentTicket, token: &str, end_for_everyone: bool) -> Result<()> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::DELETE, &format!("{V4}/call/{token}"))?
            .json(&serde_json::json!({ "all": end_for_everyone }));
        ocs::send::<serde_json::Value>(request, "leaving the call").await.map(|_| ())
    }

    /// Who is in the call now.
    pub async fn call_participants(&self, token: &str) -> Result<Vec<CallPeer>> {
        let request = self.request(reqwest::Method::GET, &format!("{V4}/call/{token}"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "call participants").await?.data.0)
    }

    /// Rings a participant who is not in the call (by attendee id), as a moderator.
    pub async fn ring(&self, ticket: &IntentTicket, token: &str, attendee_id: i64) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{V4}/call/{token}/ring/{attendee_id}"))?;
        ocs::send::<serde_json::Value>(request, "ringing").await.map(|_| ())
    }

    /// Sends messages over the internal signaling, from this client's session.
    pub async fn send_signaling(&self, ticket: &IntentTicket, token: &str, session_id: &str, messages: &[PeerMessage]) -> Result<()> {
        self.ticketed(ticket);
        let wrapped: Vec<serde_json::Value> = messages
            .iter()
            .map(|message| {
                serde_json::json!({
                    "ev": "message",
                    "fn": serde_json::to_string(message).expect("serialisable"),
                    "sessionId": session_id,
                })
            })
            .collect();
        let request = self
            .request(reqwest::Method::POST, &format!("{V3}/signaling/{token}"))?
            .json(&serde_json::json!({ "messages": serde_json::to_string(&wrapped).expect("serialisable") }));
        ocs::send::<serde_json::Value>(request, "sending signaling").await.map(|_| ())
    }

    /// Waits (up to about 30 s, the server's choice) for internal signaling messages. Always ends with the sessions
    /// in the conversation. A `404` means this session is gone, a `409` that it was taken over.
    pub async fn poll_signaling(&self, token: &str) -> Result<Vec<InternalSignal>> {
        let request = self
            .request(reqwest::Method::GET, &format!("{V3}/signaling/{token}"))?
            .timeout(Duration::from_secs(45))
            .ocs();
        let response = request.send().await?;
        let status = response.status().as_u16();
        let body = response.bytes().await?;
        match status {
            200..=299 => {}
            401 => return Err(Error::Unauthorized { what: "signaling" }),
            _ => return Err(Error::Status { what: "signaling", status, message: None }),
        }
        #[derive(Deserialize)]
        struct Envelope {
            ocs: Body,
        }
        #[derive(Deserialize)]
        struct Body {
            data: Vec<RawSignal>,
        }
        #[derive(Deserialize)]
        struct RawSignal {
            #[serde(rename = "type")]
            kind: String,
            data: serde_json::Value,
        }
        let envelope: Envelope =
            serde_json::from_slice(&body).map_err(|error| Error::Protocol { what: "signaling", detail: error.to_string() })?;
        let mut signals = Vec::new();
        for raw in envelope.ocs.data {
            match raw.kind.as_str() {
                "message" => {
                    let text = raw.data.as_str().unwrap_or_default();
                    if let Ok(message) = serde_json::from_str::<PeerMessage>(text) {
                        signals.push(InternalSignal::Message(message));
                    }
                }
                "usersInRoom" => {
                    // One odd entry is skipped rather than taking everyone with it.
                    let sessions = raw.data.as_array().map(|list| list.iter().filter_map(|entry| serde_json::from_value(entry.clone()).ok()).collect()).unwrap_or_default();
                    signals.push(InternalSignal::UsersInRoom(sessions));
                }
                _ => {}
            }
        }
        Ok(signals)
    }
}

/// A joined conversation: the session id signaling uses, and the conversation as it is.
#[derive(Clone, Debug)]
pub struct JoinedConversation {
    pub session_id: String,
    pub conversation: Conversation,
}

/// `signaling/settings`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalingSettings {
    /// `internal`, `external` or `conversation_cluster`.
    pub signaling_mode: String,
    #[serde(default)]
    pub user_id: Option<String>,
    /// The HPB's address, when external.
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub ticket: String,
    #[serde(default)]
    pub stunservers: Vec<IceServer>,
    #[serde(default)]
    pub turnservers: Vec<IceServer>,
    /// The `hello` parameters by protocol version (`"1.0"`, `"2.0"`).
    #[serde(default)]
    pub hello_auth_params: serde_json::Value,
}

impl SignalingSettings {
    pub fn is_external(&self) -> bool {
        self.signaling_mode != "internal" && !self.server.is_empty()
    }

    /// Every STUN and TURN server, for the peer connections.
    pub fn ice_servers(&self) -> Vec<IceServer> {
        self.stunservers.iter().chain(self.turnservers.iter()).cloned().collect()
    }

    /// The HPB's WebSocket address, as Talk's clients make it from `server`: `http` becomes `ws`, and `/spreed` is
    /// added unless it is there.
    pub fn websocket_url(&self) -> Option<String> {
        if !self.is_external() {
            return None;
        }
        let mut url = self.server.trim_end_matches('/').to_string();
        if let Some(rest) = url.strip_prefix("https://") {
            url = format!("wss://{rest}");
        } else if let Some(rest) = url.strip_prefix("http://") {
            url = format!("ws://{rest}");
        }
        if !url.ends_with("/spreed") {
            url.push_str("/spreed");
        }
        Some(url)
    }
}

/// A STUN or TURN server.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}

/// Someone in the call (the call API's list).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallPeer {
    pub actor_type: String,
    pub actor_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub last_ping: i64,
    pub session_id: String,
}

/// What the internal signaling brings.
#[derive(Clone, Debug)]
pub enum InternalSignal {
    Message(PeerMessage),
    /// The sessions in the conversation, with their call flags: ends every poll.
    UsersInRoom(Vec<SignalingSession>),
}

/// A session in the conversation, as signaling sees it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SignalingSession {
    pub session_id: String,
    #[serde(default)]
    pub in_call: u8,
    #[serde(default, alias = "userid")]
    pub user_id: String,
    #[serde(default)]
    pub actor_type: String,
    #[serde(default)]
    pub actor_id: String,
    #[serde(default)]
    pub last_ping: i64,
    #[serde(default)]
    pub participant_permissions: u32,
    /// HPB: an internal client (recording, SIP bridge, transcription).
    #[serde(default)]
    pub internal: bool,
    /// HPB: a phone participant.
    #[serde(default, rename = "virtual")]
    pub is_virtual: bool,
    #[serde(default)]
    pub display_name: Option<String>,
}

impl SignalingSession {
    pub fn in_call(&self) -> bool {
        self.in_call & flags::IN_CALL != 0
    }

    /// Whether it sends audio or video: only those get a peer connection to receive from.
    pub fn publishes(&self) -> bool {
        self.in_call() && self.in_call & (flags::WITH_AUDIO | flags::WITH_VIDEO) != 0
    }
}

/// A message between call participants, as both transports carry it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PeerMessage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcaster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    /// On an offer to the HPB for this client's own stream: the video codecs the media server should take, best
    /// first, comma-separated (`vp9,vp8`; its feature `offer-codecs`). Without it, the media server takes VP8 alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub videocodec: Option<String>,
}

/// An ICE candidate as signaling carries it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Candidate {
    pub candidate: String,
    #[serde(rename = "sdpMid", default)]
    pub sdp_mid: Option<String>,
    #[serde(rename = "sdpMLineIndex", default)]
    pub sdp_mline_index: Option<u16>,
}

/// What a [`PeerMessage`] says, read.
#[derive(Clone, Debug, PartialEq)]
pub enum Signal {
    Offer { sdp: String, nick: Option<String> },
    Answer { sdp: String, nick: Option<String> },
    Candidate(Candidate),
    EndOfCandidates,
    ConnectivityError,
    /// `audio` or `video` turned off, or on.
    Mute(String),
    Unmute(String),
    NickChanged(String),
    RaiseHand { raised: bool, timestamp: i64 },
    Reaction(String),
    UnshareScreen,
    StartedTyping,
    StoppedTyping,
    /// A moderator muted `peer_id` (this client, if it is its session).
    ForceMute { peer_id: String },
    /// Anything else: ignored, as Talk asks.
    Other,
}

pub const ROOM_VIDEO: &str = "video";
pub const ROOM_SCREEN: &str = "screen";

/// The label of the data channel on which participants tell what they are doing (Talk's web client): microphone
/// and camera on and off, speaking, and the name. Screen connections have none.
pub const STATUS_CHANNEL: &str = "status";

/// A message on the `status` data channel, JSON `{"type": ..., "payload": ...}`. Talk's web client sends them on
/// each peer connection in a mesh, and on its publisher connection with the media server, which hands them to
/// every subscriber. Speaking travels only here; the rest also goes as signaling (`mute`, `unmute`,
/// `nickChanged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusMessage {
    AudioOn,
    AudioOff,
    VideoOn,
    VideoOff,
    Speaking,
    StoppedSpeaking,
    /// The name: the payload is the name alone for a guest, `{"name", "userid"}` for a user.
    NickChanged { name: String, user_id: Option<String> },
}

impl StatusMessage {
    /// Reads one message; `None` for anything else (ignored, as Talk's web client does).
    pub fn parse(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        Some(match value.get("type")?.as_str()? {
            "audioOn" => Self::AudioOn,
            "audioOff" => Self::AudioOff,
            "videoOn" => Self::VideoOn,
            "videoOff" => Self::VideoOff,
            "speaking" => Self::Speaking,
            "stoppedSpeaking" => Self::StoppedSpeaking,
            "nickChanged" => match value.get("payload")? {
                serde_json::Value::String(name) => Self::NickChanged { name: name.clone(), user_id: None },
                payload => Self::NickChanged {
                    name: payload.get("name")?.as_str()?.to_string(),
                    user_id: payload.get("userid").and_then(|user| user.as_str()).map(str::to_string),
                },
            },
            _ => return None,
        })
    }

    /// The message's `type`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::AudioOn => "audioOn",
            Self::AudioOff => "audioOff",
            Self::VideoOn => "videoOn",
            Self::VideoOff => "videoOff",
            Self::Speaking => "speaking",
            Self::StoppedSpeaking => "stoppedSpeaking",
            Self::NickChanged { .. } => "nickChanged",
        }
    }

    pub fn to_json(&self) -> String {
        match self {
            Self::NickChanged { name, user_id } => {
                let payload = match user_id {
                    Some(user_id) => serde_json::json!({ "name": name, "userid": user_id }),
                    None => serde_json::Value::String(name.clone()),
                };
                serde_json::json!({ "type": self.kind(), "payload": payload }).to_string()
            }
            _ => serde_json::json!({ "type": self.kind() }).to_string(),
        }
    }

    /// The microphone's (`audio_on`) or the camera's state as a message.
    pub fn media(audio: bool, on: bool) -> Self {
        match (audio, on) {
            (true, true) => Self::AudioOn,
            (true, false) => Self::AudioOff,
            (false, true) => Self::VideoOn,
            (false, false) => Self::VideoOff,
        }
    }
}

impl PeerMessage {
    fn to_peer(to: &str, kind: &str, room_type: Option<&str>, sid: Option<&str>, payload: Option<serde_json::Value>) -> Self {
        PeerMessage {
            to: Some(to.to_string()),
            from: None,
            kind: kind.to_string(),
            room_type: room_type.map(str::to_string),
            sid: sid.map(str::to_string),
            broadcaster: None,
            payload,
            videocodec: None,
        }
    }

    pub fn offer(to: &str, sid: &str, room_type: &str, sdp: &str, nick: &str) -> Self {
        Self::to_peer(to, "offer", Some(room_type), Some(sid), Some(serde_json::json!({ "type": "offer", "sdp": sdp, "nick": nick })))
    }

    pub fn answer(to: &str, sid: &str, room_type: &str, sdp: &str, nick: &str) -> Self {
        Self::to_peer(to, "answer", Some(room_type), Some(sid), Some(serde_json::json!({ "type": "answer", "sdp": sdp, "nick": nick })))
    }

    pub fn candidate(to: &str, sid: &str, room_type: &str, candidate: &Candidate) -> Self {
        Self::to_peer(to, "candidate", Some(room_type), Some(sid), Some(serde_json::json!({ "candidate": candidate })))
    }

    pub fn end_of_candidates(to: &str, sid: &str, room_type: &str) -> Self {
        Self::to_peer(to, "endOfCandidates", Some(room_type), Some(sid), Some(serde_json::json!({})))
    }

    pub fn connectivity_error(to: &str, sid: &str, room_type: &str) -> Self {
        Self::to_peer(to, "connectivityError", Some(room_type), Some(sid), None)
    }

    /// `mute` (`on` false) or `unmute` of `audio` or `video`.
    pub fn media_state(to: &str, media: &str, on: bool) -> Self {
        Self::to_peer(to, if on { "unmute" } else { "mute" }, Some(ROOM_VIDEO), None, Some(serde_json::json!({ "name": media })))
    }

    pub fn nick_changed(to: &str, name: &str) -> Self {
        Self::to_peer(to, "nickChanged", Some(ROOM_VIDEO), None, Some(serde_json::json!({ "name": name })))
    }

    pub fn raise_hand(to: &str, raised: bool, timestamp_ms: i64) -> Self {
        Self::to_peer(to, "raiseHand", Some(ROOM_VIDEO), None, Some(serde_json::json!({ "state": raised, "timestamp": timestamp_ms })))
    }

    pub fn reaction(to: &str, emoji: &str) -> Self {
        Self::to_peer(to, "reaction", Some(ROOM_VIDEO), None, Some(serde_json::json!({ "reaction": emoji })))
    }

    /// `startedTyping` or `stoppedTyping`, to one session in the conversation.
    pub fn typing(to: &str, typing: bool) -> Self {
        Self::to_peer(to, if typing { "startedTyping" } else { "stoppedTyping" }, None, None, None)
    }

    pub fn force_mute(to: &str, peer_id: &str) -> Self {
        Self::to_peer(to, "control", Some(ROOM_VIDEO), None, Some(serde_json::json!({ "action": "forceMute", "peerId": peer_id })))
    }

    /// HPB only: ask a publisher's session for an offer of its media.
    pub fn request_offer(to: &str, room_type: &str) -> Self {
        Self::to_peer(to, "requestoffer", Some(room_type), None, None)
    }

    /// HPB only: the screen sharer asks the HPB to send `to` an offer of the shared screen.
    pub fn send_offer(to: &str, room_type: &str) -> Self {
        Self::to_peer(to, "sendoffer", Some(room_type), None, None)
    }

    /// HPB only: what the media server sends on this client's receiving connection `sid` from `to`'s publisher: a
    /// simulcast layer (`substream`, `temporal`; 0 the lowest), where the HPB has `simulcast`, and the video paused
    /// or resumed (`video`), where it has `update-sdp`. Either may be left out.
    pub fn select_stream(to: &str, sid: &str, room_type: &str, layer: Option<(u8, u8)>, video: Option<bool>) -> Self {
        let mut payload = serde_json::Map::new();
        if let Some((substream, temporal)) = layer {
            payload.insert("substream".into(), substream.into());
            payload.insert("temporal".into(), temporal.into());
        }
        if let Some(video) = video {
            payload.insert("video".into(), video.into());
        }
        Self::to_peer(to, "selectStream", Some(room_type), Some(sid), Some(payload.into()))
    }

    /// Screen sharing stopped: to each receiver (mesh, with the sharer as `broadcaster`), or to the room and the own
    /// publisher connection (HPB, `to` empty for the room).
    pub fn unshare_screen(to: Option<&str>, sid: Option<&str>, broadcaster: Option<&str>) -> Self {
        PeerMessage {
            to: to.map(str::to_string),
            from: None,
            kind: "unshareScreen".to_string(),
            room_type: Some(ROOM_SCREEN.to_string()),
            sid: sid.map(str::to_string),
            broadcaster: broadcaster.map(str::to_string),
            payload: None,
            videocodec: None,
        }
    }

    pub fn room_type(&self) -> &str {
        self.room_type.as_deref().unwrap_or(ROOM_VIDEO)
    }

    /// What the message says.
    pub fn signal(&self) -> Signal {
        let payload = self.payload.as_ref();
        let text = |key: &str| payload.and_then(|value| value.get(key)).and_then(|value| value.as_str()).map(str::to_string);
        match self.kind.as_str() {
            "offer" => text("sdp").map_or(Signal::Other, |sdp| Signal::Offer { sdp, nick: text("nick") }),
            "answer" => text("sdp").map_or(Signal::Other, |sdp| Signal::Answer { sdp, nick: text("nick") }),
            "candidate" => payload
                .and_then(|value| value.get("candidate"))
                .and_then(|value| serde_json::from_value::<Candidate>(value.clone()).ok())
                .filter(|candidate| !candidate.candidate.is_empty())
                .map_or(Signal::EndOfCandidates, Signal::Candidate),
            "endOfCandidates" => Signal::EndOfCandidates,
            "connectivityError" => Signal::ConnectivityError,
            "mute" => text("name").map_or(Signal::Other, Signal::Mute),
            "unmute" => text("name").map_or(Signal::Other, Signal::Unmute),
            "nickChanged" => text("name").map_or(Signal::Other, Signal::NickChanged),
            "raiseHand" => Signal::RaiseHand {
                raised: payload.and_then(|value| value.get("state")).and_then(|value| value.as_bool()).unwrap_or(false),
                // Milliseconds since the epoch (JavaScript's `Date.now()`), which a client may send as a float.
                timestamp: payload.and_then(|value| value.get("timestamp")).and_then(|value| value.as_i64().or_else(|| value.as_f64().map(|float| float as i64))).unwrap_or(0),
            },
            "reaction" => text("reaction").map_or(Signal::Other, Signal::Reaction),
            "unshareScreen" => Signal::UnshareScreen,
            "startedTyping" => Signal::StartedTyping,
            "stoppedTyping" => Signal::StoppedTyping,
            "control" if text("action").as_deref() == Some("forceMute") => {
                text("peerId").map_or(Signal::Other, |peer_id| Signal::ForceMute { peer_id })
            }
            _ => Signal::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_selected_as_talk_documents_it() {
        let layer = serde_json::to_value(PeerMessage::select_stream("alice", "17", ROOM_VIDEO, Some((0, 1)), None)).unwrap();
        assert_eq!(layer, serde_json::json!({ "to": "alice", "type": "selectStream", "roomType": "video", "sid": "17", "payload": { "substream": 0, "temporal": 1 } }));
        let paused = serde_json::to_value(PeerMessage::select_stream("alice", "17", ROOM_SCREEN, None, Some(false))).unwrap();
        assert_eq!(paused["payload"], serde_json::json!({ "video": false }));
        assert_eq!(paused["roomType"], "screen");
    }

    #[test]
    fn messages_round_trip_as_talk_writes_them() {
        let offer = PeerMessage::offer("bob", "1729500000000", ROOM_VIDEO, "v=0\r\n", "Alice");
        let text = serde_json::to_string(&offer).unwrap();
        assert!(text.contains(r#""type":"offer""#) && text.contains(r#""roomType":"video""#) && !text.contains("from"));
        let read: PeerMessage = serde_json::from_str(&text).unwrap();
        assert_eq!(read.signal(), Signal::Offer { sdp: "v=0\r\n".into(), nick: Some("Alice".into()) });
    }

    #[test]
    fn an_offer_to_the_media_server_asks_for_its_codecs_only_when_given() {
        let plain = serde_json::to_string(&PeerMessage::offer("me", "1", ROOM_VIDEO, "v=0\r\n", "Alice")).unwrap();
        assert!(!plain.contains("videocodec"));
        let asking = PeerMessage { videocodec: Some("av1,vp8".into()), ..PeerMessage::offer("me", "1", ROOM_VIDEO, "v=0\r\n", "Alice") };
        assert!(serde_json::to_string(&asking).unwrap().contains(r#""videocodec":"av1,vp8""#));
    }

    #[test]
    fn reads_candidates_and_their_end() {
        let message: PeerMessage = serde_json::from_str(
            r#"{"to":"b","from":"a","sid":"1","roomType":"video","type":"candidate",
                "payload":{"candidate":{"candidate":"candidate:1 1 udp 1 10.0.0.1 5000 typ host","sdpMid":"0","sdpMLineIndex":0}}}"#,
        )
        .unwrap();
        let Signal::Candidate(candidate) = message.signal() else { panic!("not a candidate") };
        assert_eq!((candidate.sdp_mid.as_deref(), candidate.sdp_mline_index), (Some("0"), Some(0)));
        let end: PeerMessage = serde_json::from_str(r#"{"type":"candidate","payload":{"candidate":{"candidate":""}}}"#).unwrap();
        assert_eq!(end.signal(), Signal::EndOfCandidates);
    }

    #[test]
    fn reads_controls_and_ignores_the_unknown() {
        let mute = PeerMessage::force_mute("b", "carol");
        assert_eq!(mute.signal(), Signal::ForceMute { peer_id: "carol".into() });
        let unknown: PeerMessage = serde_json::from_str(r#"{"type":"somethingNew","payload":1}"#).unwrap();
        assert_eq!(unknown.signal(), Signal::Other);
        assert_eq!(PeerMessage::typing("b", true).signal(), Signal::StartedTyping);
    }

    #[test]
    fn status_messages_read_and_write_as_talks_web_client_does() {
        assert_eq!(StatusMessage::parse(r#"{"type":"speaking"}"#), Some(StatusMessage::Speaking));
        assert_eq!(StatusMessage::parse(r#"{"type":"audioOff","payload":null}"#), Some(StatusMessage::AudioOff));
        assert_eq!(StatusMessage::parse(r#"{"type":"nickChanged","payload":"Guest"}"#), Some(StatusMessage::NickChanged { name: "Guest".into(), user_id: None }));
        let user = StatusMessage::parse(r#"{"type":"nickChanged","payload":{"name":"Bob","userid":"bob"}}"#).unwrap();
        assert_eq!(user, StatusMessage::NickChanged { name: "Bob".into(), user_id: Some("bob".into()) });
        assert_eq!(StatusMessage::parse(&user.to_json()), Some(user));
        assert_eq!(StatusMessage::Speaking.to_json(), r#"{"type":"speaking"}"#);
        assert_eq!(StatusMessage::parse(r#"{"type":"somethingNew"}"#), None);
        assert_eq!(StatusMessage::parse("not json"), None);
    }

    #[test]
    fn websocket_urls_follow_talks_rule() {
        let settings = |server: &str| SignalingSettings {
            signaling_mode: "external".into(),
            user_id: None,
            server: server.into(),
            ticket: String::new(),
            stunservers: vec![],
            turnservers: vec![],
            hello_auth_params: serde_json::Value::Null,
        };
        assert_eq!(settings("https://signal.example.com/standalone-signaling/").websocket_url().unwrap(), "wss://signal.example.com/standalone-signaling/spreed");
        assert_eq!(settings("ws://127.0.0.1:8281/spreed").websocket_url().unwrap(), "ws://127.0.0.1:8281/spreed");
        let internal = SignalingSettings { signaling_mode: "internal".into(), ..settings("") };
        assert!(internal.websocket_url().is_none());
    }

    #[test]
    fn sessions_publish_only_with_media_in_the_call() {
        let session = |in_call| SignalingSession { session_id: "s".into(), in_call, ..Default::default() };
        assert!(session(flags::IN_CALL | flags::WITH_AUDIO).publishes());
        assert!(!session(flags::IN_CALL).publishes());
        assert!(!session(flags::WITH_AUDIO).publishes());
    }
}
