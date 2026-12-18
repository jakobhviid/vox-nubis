//! The High Performance Backend's signaling (nextcloud-spreed-signaling's "standalone signaling API v1"): a WebSocket
//! that carries the same [`PeerMessage`]s as the internal signaling, plus the HPB's own events (participants,
//! room list, chat refresh, and `switchto`, which moves a session to another conversation).
//!
//! The handshake: `hello` with protocol 2.0 and the token from the signaling settings' `helloAuthParams`, checked
//! by the HPB against Nextcloud (`auth.url`, the signaling backend); then `room` with the Nextcloud session id from
//! joining the conversation. The connection is split: [`HpbSender`] sends from anywhere, [`HpbReceiver`] reads the
//! events in order.

use crate::signaling::{PeerMessage, SignalingSession, SignalingSettings};
use crate::{Client, Error, Result};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// What the HPB announced in its `welcome` and `hello`.
#[derive(Clone, Debug, Default)]
pub struct HpbSession {
    pub session_id: String,
    pub resume_id: String,
    pub user_id: Option<String>,
    /// `mcu`, `simulcast`, `update-sdp`, `switchto`, `incall-all`, ...
    pub features: Vec<String>,
}

impl HpbSession {
    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|known| known == feature)
    }
}

/// What the HPB brings.
#[derive(Clone, Debug)]
pub enum HpbEvent {
    /// A participant's message; `from` is the sender's HPB session id.
    Message { from: String, user_id: Option<String>, message: PeerMessage },
    /// Participants joined or left the call or changed: `changed` alone, or a full `users` snapshot.
    Participants { changed: Vec<SignalingSession>, users: Option<Vec<SignalingSession>> },
    /// A moderator ended the call for everyone.
    CallEndedForEveryone,
    /// The conversation's chat has new messages (fetch them), or one is relayed in full.
    ChatRefresh { message: Option<Value> },
    /// Sessions joined the room (the conversation): their HPB session ids, with the user id for users.
    RoomJoined(Vec<(String, Option<String>)>),
    /// Sessions left the room.
    RoomLeft(Vec<String>),
    /// The room list changed (invited, disinvited, updated): refresh the conversation list.
    RoomList { kind: String, room_id: String },
    /// Talk asks this session to move to another conversation (feature `switchto`): breakout rooms started (to the
    /// participant's room) or stopped (back to the parent), or a one-to-one became a group. `room_id` is the
    /// target's token; `details` is whatever Talk sent along, usually nothing. A client that does not follow may be
    /// disconnected.
    SwitchTo { room_id: String, details: Option<Value> },
    /// The HPB closed this session (`bye`) or the connection ended.
    Closed { reason: String },
    /// An error answer.
    Error { code: String, message: String },
    /// Anything else, as it came.
    Other(Value),
}

/// Sends on the HPB connection; cheap to clone.
#[derive(Clone)]
pub struct HpbSender {
    sink: Arc<Mutex<SplitSink<Stream, WsMessage>>>,
    next_id: Arc<AtomicU64>,
}

/// Reads the HPB connection's events, in order.
pub struct HpbReceiver {
    stream: SplitStream<Stream>,
}

/// Connects, says hello and joins the conversation's room. `nextcloud_session_id` is from
/// [`Client::join_conversation`].
/// How long the connection may stay silent (no message, no ping) before it counts as dead.
pub const READ_DEADLINE: std::time::Duration = std::time::Duration::from_secs(120);

/// How long connecting, the hello and joining the room may take (PRINCIPLES.md, 3).
pub const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

pub async fn connect(client: &Client, settings: &SignalingSettings, token: &str, nextcloud_session_id: &str) -> Result<(HpbSession, HpbSender, HpbReceiver)> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, connect_unbounded(client, settings, token, nextcloud_session_id))
        .await
        .map_err(|_| Error::Protocol { what: "connecting to the HPB", detail: "no answer in time".into() })?
}

async fn connect_unbounded(client: &Client, settings: &SignalingSettings, token: &str, nextcloud_session_id: &str) -> Result<(HpbSession, HpbSender, HpbReceiver)> {
    let url = settings
        .websocket_url()
        .ok_or(Error::Protocol { what: "signaling", detail: "the conversation does not use the HPB".into() })?;
    let (stream, _) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .map_err(|error| Error::Protocol { what: "connecting to the HPB", detail: error.to_string() })?;
    let (sink, stream) = stream.split();
    let sender = HpbSender { sink: Arc::new(Mutex::new(sink)), next_id: Arc::new(AtomicU64::new(1)) };
    let mut receiver = HpbReceiver { stream };

    let backend = client.endpoint("ocs/v2.php/apps/spreed/api/v3/signaling/backend")?;
    let params = settings.hello_auth_params.get("2.0").cloned().unwrap_or(Value::Null);
    let hello_id = sender
        .request("hello", json!({ "version": "2.0", "features": ["chat-relay"], "auth": { "url": backend.as_str(), "params": params } }))
        .await?;
    let mut session = HpbSession::default();
    loop {
        let value = receiver.next_raw().await?;
        match value.get("type").and_then(Value::as_str) {
            Some("welcome") => session.features = features(value.pointer("/welcome/features")),
            Some("hello") if id_of(&value) == Some(hello_id.as_str()) => {
                let hello = &value["hello"];
                session.session_id = hello["sessionid"].as_str().unwrap_or_default().to_string();
                session.resume_id = hello["resumeid"].as_str().unwrap_or_default().to_string();
                session.user_id = hello["userid"].as_str().map(str::to_string);
                if session.features.is_empty() {
                    session.features = features(hello.pointer("/server/features"));
                }
                break;
            }
            Some("error") => return Err(hpb_error("hello", &value)),
            _ => {}
        }
    }

    let room_id = sender.request("room", json!({ "roomid": token, "sessionid": nextcloud_session_id })).await?;
    loop {
        let value = receiver.next_raw().await?;
        match value.get("type").and_then(Value::as_str) {
            Some("room") if id_of(&value) == Some(room_id.as_str()) => break,
            Some("error") if id_of(&value) == Some(room_id.as_str()) => {
                if value.pointer("/error/code").and_then(Value::as_str) == Some("already_joined") {
                    break;
                }
                return Err(hpb_error("joining the room", &value));
            }
            _ => {}
        }
    }
    Ok((session, sender, receiver))
}

fn features(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

fn id_of(value: &Value) -> Option<&str> {
    value.get("id").and_then(Value::as_str)
}

fn hpb_error(what: &'static str, value: &Value) -> Error {
    let code = value.pointer("/error/code").and_then(Value::as_str).unwrap_or("unknown");
    let message = value.pointer("/error/message").and_then(Value::as_str).unwrap_or_default();
    Error::Protocol { what, detail: format!("HPB error {code}: {message}") }
}

impl HpbSender {
    async fn send_value(&self, value: Value) -> Result<()> {
        self.sink
            .lock()
            .await
            .send(WsMessage::text(value.to_string()))
            .await
            .map_err(|error| Error::Protocol { what: "the HPB connection", detail: error.to_string() })
    }

    async fn request(&self, kind: &str, body: Value) -> Result<String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let mut value = json!({ "id": id, "type": kind });
        value[kind] = body;
        self.send_value(value).await?;
        Ok(id)
    }

    /// Sends a participant message to its `to` session, or to the whole room when it has none. `control`
    /// messages go as the HPB's `control` type, with their payload as the data.
    pub async fn send(&self, message: &PeerMessage) -> Result<()> {
        let recipient = match &message.to {
            Some(session) => json!({ "type": "session", "sessionid": session }),
            None => json!({ "type": "room" }),
        };
        if message.kind == "control" {
            let data = message.payload.clone().unwrap_or(Value::Null);
            self.request("control", json!({ "recipient": recipient, "data": data })).await.map(|_| ())
        } else {
            let data = serde_json::to_value(message).expect("serialisable");
            self.request("message", json!({ "recipient": recipient, "data": data })).await.map(|_| ())
        }
    }

    /// Says goodbye and closes the connection.
    pub async fn bye(&self) -> Result<()> {
        let _ = self.request("bye", json!({})).await;
        let _ = self.sink.lock().await.close().await;
        Ok(())
    }
}

impl HpbReceiver {
    async fn next_raw(&mut self) -> Result<Value> {
        loop {
            // The signaling server pings every 45 seconds by default; nothing at all for longer means the connection is
            // dead, and the call hears of it rather than waiting forever (PRINCIPLES.md, 3).
            let Ok(next) = tokio::time::timeout(READ_DEADLINE, self.stream.next()).await else {
                return Err(Error::Protocol { what: "the HPB connection", detail: "closed: nothing heard for two minutes".into() });
            };
            match next {
                Some(Ok(WsMessage::Text(text))) => {
                    if let Ok(value) = serde_json::from_str::<Value>(&text) {
                        return Ok(value);
                    }
                }
                Some(Ok(WsMessage::Close(frame))) => {
                    let reason = frame.map(|frame| frame.reason.to_string()).unwrap_or_default();
                    return Err(Error::Protocol { what: "the HPB connection", detail: format!("closed: {reason}") });
                }
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(Error::Protocol { what: "the HPB connection", detail: error.to_string() }),
                None => return Err(Error::Protocol { what: "the HPB connection", detail: "closed".into() }),
            }
        }
    }

    /// The next event. A closed connection is [`HpbEvent::Closed`], once; after it, every call errors.
    pub async fn next(&mut self) -> Result<HpbEvent> {
        match self.next_raw().await {
            Ok(value) => Ok(parse_event(value)),
            Err(Error::Protocol { detail, .. }) if detail.starts_with("closed") => Ok(HpbEvent::Closed { reason: detail }),
            Err(error) => Err(error),
        }
    }
}

/// An HPB message made into an event.
pub fn parse_event(value: Value) -> HpbEvent {
    match value.get("type").and_then(Value::as_str) {
        Some("message") => {
            let from = value.pointer("/message/sender/sessionid").and_then(Value::as_str).unwrap_or_default().to_string();
            let user_id = value.pointer("/message/sender/userid").and_then(Value::as_str).map(str::to_string);
            match value.pointer("/message/data").cloned().map(serde_json::from_value::<PeerMessage>) {
                // Controls (force mute) count only in the HPB's control envelope, which it gives moderators alone.
                Some(Ok(message)) if message.kind == "control" => HpbEvent::Other(value),
                Some(Ok(mut message)) => {
                    message.from = Some(from.clone());
                    HpbEvent::Message { from, user_id, message }
                }
                _ => HpbEvent::Other(value),
            }
        }
        Some("control") => {
            let from = value.pointer("/control/sender/sessionid").and_then(Value::as_str).unwrap_or_default().to_string();
            let user_id = value.pointer("/control/sender/userid").and_then(Value::as_str).map(str::to_string);
            let message = PeerMessage {
                from: Some(from.clone()),
                kind: "control".into(),
                payload: value.pointer("/control/data").cloned(),
                ..Default::default()
            };
            HpbEvent::Message { from, user_id, message }
        }
        Some("event") => parse_server_event(value),
        Some("bye") => HpbEvent::Closed { reason: "bye".into() },
        Some("error") => HpbEvent::Error {
            code: value.pointer("/error/code").and_then(Value::as_str).unwrap_or_default().to_string(),
            message: value.pointer("/error/message").and_then(Value::as_str).unwrap_or_default().to_string(),
        },
        _ => HpbEvent::Other(value),
    }
}

fn parse_server_event(value: Value) -> HpbEvent {
    let target = value.pointer("/event/target").and_then(Value::as_str).unwrap_or_default();
    let kind = value.pointer("/event/type").and_then(Value::as_str).unwrap_or_default();
    match (target, kind) {
        ("participants", "update") => {
            let update = value.pointer("/event/update").cloned().unwrap_or(Value::Null);
            if update.get("all").and_then(Value::as_bool) == Some(true) && update.get("incall").and_then(Value::as_i64) == Some(0) {
                return HpbEvent::CallEndedForEveryone;
            }
            let sessions = |key: &str| update.get(key).cloned().and_then(|list| serde_json::from_value::<Vec<SignalingSession>>(list).ok());
            HpbEvent::Participants { changed: sessions("changed").unwrap_or_default(), users: sessions("users") }
        }
        ("room", "join") => HpbEvent::RoomJoined(
            value
                .pointer("/event/join")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|entry| {
                            let session = entry.get("sessionid")?.as_str()?.to_string();
                            Some((session, entry.get("userid").and_then(Value::as_str).filter(|user| !user.is_empty()).map(str::to_string)))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ),
        ("room", "leave") => HpbEvent::RoomLeft(
            value.pointer("/event/leave").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
        ),
        ("room", "switchto") => HpbEvent::SwitchTo {
            room_id: value.pointer("/event/switchto/roomid").and_then(Value::as_str).unwrap_or_default().to_string(),
            details: value.pointer("/event/switchto/details").cloned().filter(|details| !details.is_null()),
        },
        ("room", "message") => match value.pointer("/event/message/data/type").and_then(Value::as_str) {
            Some("chat") => HpbEvent::ChatRefresh { message: value.pointer("/event/message/data/chat/comment").cloned() },
            _ => HpbEvent::Other(value),
        },
        ("roomlist", kind) => {
            let room_id = value
                .pointer(&format!("/event/{kind}/roomid"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            HpbEvent::RoomList { kind: kind.to_string(), room_id }
        }
        _ => HpbEvent::Other(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signaling::Signal;

    #[test]
    fn a_relayed_message_takes_its_sender_from_the_envelope() {
        let event = parse_event(json!({"type":"message","message":{"sender":{"type":"session","sessionid":"alice-hpb","userid":"alice"},
            "data":{"to":"bob-hpb","roomType":"video","type":"mute","payload":{"name":"audio"}}}}));
        let HpbEvent::Message { from, user_id, message } = event else { panic!("not a message") };
        assert_eq!((from.as_str(), user_id.as_deref()), ("alice-hpb", Some("alice")));
        assert_eq!(message.from.as_deref(), Some("alice-hpb"));
        assert_eq!(message.signal(), Signal::Mute("audio".into()));
    }

    #[test]
    fn controls_become_control_messages() {
        let event = parse_event(json!({"type":"control","control":{"sender":{"type":"session","sessionid":"mod"},
            "data":{"action":"forceMute","peerId":"me"}}}));
        let HpbEvent::Message { message, .. } = event else { panic!("not a message") };
        assert_eq!(message.signal(), Signal::ForceMute { peer_id: "me".into() });
    }

    #[test]
    fn participant_updates_and_the_end_for_everyone() {
        let event = parse_event(json!({"type":"event","event":{"target":"participants","type":"update","update":{"roomid":"abc",
            "changed":[{"inCall":7,"lastPing":1,"sessionId":"alice-hpb","participantType":1,"participantPermissions":254,"userId":"alice"}]}}}));
        let HpbEvent::Participants { changed, users } = event else { panic!("not participants") };
        assert!(changed[0].publishes() && users.is_none());
        assert_eq!(changed[0].user_id, "alice");
        let ended = parse_event(json!({"type":"event","event":{"target":"participants","type":"update","update":{"roomid":"abc","incall":0,"all":true}}}));
        assert!(matches!(ended, HpbEvent::CallEndedForEveryone));
    }

    #[test]
    fn room_joins_and_leaves() {
        let joined = parse_event(json!({"type":"event","event":{"target":"room","type":"join","join":[
            {"sessionid":"s1","userid":"alice","user":{"displayname":"Alice"}},{"sessionid":"s2","userid":""}]}}));
        let HpbEvent::RoomJoined(sessions) = joined else { panic!("not a join") };
        assert_eq!(sessions, vec![("s1".to_string(), Some("alice".to_string())), ("s2".to_string(), None)]);
        let left = parse_event(json!({"type":"event","event":{"target":"room","type":"leave","leave":["s1"]}}));
        assert!(matches!(left, HpbEvent::RoomLeft(ref sessions) if sessions == &vec!["s1".to_string()]));
    }

    #[test]
    fn switchto_names_the_target_conversation() {
        let switch = parse_event(json!({"type":"event","event":{"target":"room","type":"switchto","switchto":{"roomid":"qq95d89o"}}}));
        assert!(matches!(switch, HpbEvent::SwitchTo { ref room_id, details: None } if room_id == "qq95d89o"));
        let with_details = parse_event(json!({"type":"event","event":{"target":"room","type":"switchto","switchto":{"roomid":"abc","details":{"reason":"x"}}}}));
        let HpbEvent::SwitchTo { details: Some(details), .. } = with_details else { panic!("not a switch with details") };
        assert_eq!(details["reason"], "x");
    }

    #[test]
    fn chat_refresh_and_room_list() {
        let refresh = parse_event(json!({"type":"event","event":{"target":"room","type":"message","message":{"roomid":"abc","data":{"type":"chat","chat":{"refresh":true}}}}}));
        assert!(matches!(refresh, HpbEvent::ChatRefresh { message: None }));
        let invite = parse_event(json!({"type":"event","event":{"target":"roomlist","type":"invite","invite":{"roomid":"xyz","properties":{}}}}));
        assert!(matches!(invite, HpbEvent::RoomList { ref kind, ref room_id } if kind == "invite" && room_id == "xyz"));
    }
}
