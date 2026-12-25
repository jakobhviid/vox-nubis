//! Which calls ring, and how a ring ends (SPEC.md, "Calls"): read off the conversation list, as Talk sends a call's
//! notification only to phones. Pure: [`crate::driver`] feeds it each list and the server's answers, and the platform
//! shows the ring (a notification, a dialog, a sound) and stops it when told.
//!
//! **Rules.**
//! - A call rings when a conversation's call starts, after the first list (what was on before the app ran does not
//!   ring), also when one call ended and the next began between two lists (its start time differs), unless this client is in it, the conversation's notifications are off, or its calls are turned off
//!   (`notificationCalls`, as Talk sends those no notification). Archived conversations ring too.
//! - A ring stops when the call is answered or declined here, when the server says to stop (the account joined on
//!   another device) or that the call was missed, after [`RING_SECONDS`], or when the call ends.
//! - **How the end is heard:** Client Push says nothing when a call ends or is joined elsewhere (Talk changes no
//!   notification then), but Talk writes it into the conversation's chat at once (`call_left`, `call_missed`,
//!   `call_ended`, `call_joined`). So while a call rings, the driver waits on that chat, and a message about the call
//!   ([`about_the_call`]) has it ask the server at once (`notification-state`, which reads the room's call flag);
//!   it also asks every [`crate::sounds::RING_CHECK_SECONDS`], in case the wait fails.
//! - A call that ends while it rings, or that the server calls missed, is a missed call. So is a ring that rings out,
//!   but its call goes on and can still be joined: when that call ends, it is a missed call like the others.
//! - **Who is calling** comes from the conversation's last message, Talk's "started a call" ([`announce`]). Where the
//!   list's last message is something else (someone joined before the list came, a message was written, or a list
//!   Client Push asked for raced the call's start), the driver looks for that message in the chat first
//!   ([`call_start`]), a few seconds at most, so a ring names the caller however the list came; not found, the ring
//!   is told without a name.

use crate::calls::{announce, Announcement};
use crate::sounds::RING_SECONDS;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use talk_api::chat::{ActorType, Message};
use talk_api::conversations::Conversation;
use talk_api::ringing::Ringing;

/// What changed for the calls that ring.
#[derive(Clone, Debug)]
pub enum RingChange {
    /// A call started in this conversation: announce it, and ring.
    Ring { conversation: Box<Conversation> },
    /// The conversation's call is over: its announcement goes. `missed`: it rang out here and went on; told as a
    /// missed call one could join, it is now a missed call like the others.
    Over { token: String, missed: Option<Missed> },
    /// The ring stopped, and why.
    Stopped { token: String, why: RingEnd },
}

/// Why a ring stopped by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingEnd {
    /// It rang for [`RING_SECONDS`] and nobody answered: a missed call, which can still be joined while the call goes
    /// on ([`RingChange::Over`] tells when it ends).
    RangOut(Missed),
    /// The server said to stop: the account answered or declined on another device. What shows it goes.
    Elsewhere,
    /// The call ended while it rang, or the server calls it missed: it is shown as missed.
    Missed(Missed),
}

/// A missed call, as it was announced: who called, and when it rang (seconds since the epoch), for
/// [`Announcement::missed_body`] in the platform's clock format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missed {
    pub announcement: Announcement,
    pub rang_at: i64,
}

#[derive(Clone, Debug)]
struct Ring {
    started: Instant,
    missed: Missed,
}

#[derive(Clone, Debug, Default)]
pub struct Ringer {
    /// Conversations known, with the start time of their call where they have one, so a call is announced once.
    known: HashMap<String, Option<i64>>,
    rings: HashMap<String, Ring>,
    /// Calls that rang out here and go on, as they were announced.
    rang_out: HashMap<String, Missed>,
}

impl Ringer {
    /// A list came: what starts and stops ringing. `calling`: the conversation whose call this client is in.
    /// `now` and `rang_at` (seconds since the epoch) are when.
    pub fn list<'a>(&mut self, conversations: impl IntoIterator<Item = &'a Conversation>, calling: Option<&str>, now: Instant, rang_at: i64) -> Vec<RingChange> {
        let first = self.known.is_empty();
        let mut changes = Vec::new();
        for conversation in conversations {
            let call = conversation.has_call.then_some(conversation.call_start_time);
            let before = self.known.insert(conversation.token.clone(), call).flatten();
            let next_call = !first && call.is_some() && before.is_some() && call != before;
            if next_call {
                // One call ended and the next began between two lists: the first is over.
                let missed = self.rang_out.remove(&conversation.token);
                changes.push(RingChange::Over { token: conversation.token.clone(), missed });
                if let Some(ring) = self.rings.remove(&conversation.token) {
                    changes.push(RingChange::Stopped { token: conversation.token.clone(), why: RingEnd::Missed(ring.missed) });
                }
            }
            let was = before.is_some() && !next_call;
            if !conversation.has_call {
                if was {
                    let missed = self.rang_out.remove(&conversation.token);
                    changes.push(RingChange::Over { token: conversation.token.clone(), missed });
                    // It ended while it rang: missed.
                    if let Some(ring) = self.rings.remove(&conversation.token) {
                        changes.push(RingChange::Stopped { token: conversation.token.clone(), why: RingEnd::Missed(ring.missed) });
                    }
                }
                continue;
            }
            if first || was || conversation.notification_level == 3 || conversation.notification_calls == 0 || conversation.in_call() || calling == Some(conversation.token.as_str()) {
                continue;
            }
            self.rang_out.remove(&conversation.token);
            if !self.rings.contains_key(&conversation.token) {
                let missed = Missed { announcement: announce(conversation), rang_at };
                self.rings.insert(conversation.token.clone(), Ring { started: now, missed });
            }
            changes.push(RingChange::Ring { conversation: Box::new(conversation.clone()) });
        }
        changes
    }

    /// Who started the call ringing in `token` was found after its ring began (`conversation`, its last message the
    /// call's start): its missed call names them too. False when it no longer rings.
    pub fn caller_found(&mut self, token: &str, conversation: &Conversation) -> bool {
        match self.rings.get_mut(token) {
            Some(ring) => {
                ring.missed.announcement = announce(conversation);
                true
            }
            None => false,
        }
    }

    /// The ring in `token` rang out by `now`: it stops, missed, while its call goes on.
    pub fn rang_out(&mut self, token: &str, now: Instant) -> Option<RingChange> {
        let ring = self.rings.get(token)?;
        if now.duration_since(ring.started) < Duration::from_secs(RING_SECONDS) {
            return None;
        }
        let ring = self.rings.remove(token)?;
        self.rang_out.insert(token.to_string(), ring.missed.clone());
        Some(RingChange::Stopped { token: token.to_string(), why: RingEnd::RangOut(ring.missed) })
    }

    /// The server said whether the call in `token` should still ring.
    pub fn server_said(&mut self, token: &str, ringing: Ringing) -> Option<RingChange> {
        match ringing {
            Ringing::Ring => None,
            Ringing::Missed => self.rings.remove(token).map(|ring| RingChange::Stopped { token: token.to_string(), why: RingEnd::Missed(ring.missed) }),
            Ringing::Stop => self.rings.remove(token).map(|_| RingChange::Stopped { token: token.to_string(), why: RingEnd::Elsewhere }),
        }
    }

    /// Stopped here (answered, declined, dismissed): whether it rang. A call that rang out stays missed: the incoming
    /// call dialog, closing as it rings out, dismisses it too.
    pub fn stop(&mut self, token: &str) -> bool {
        self.rings.remove(token).is_some()
    }

    /// The missed call of a call that rang out is done with: joined here, or opened from its notification, which the
    /// desktop then takes away. Its call's end says nothing of it, rather than bring it back.
    pub fn forget_missed(&mut self, token: &str) {
        self.rang_out.remove(token);
    }

    /// Whether the call in `token` rang out here and goes on: its missed call can still be joined.
    pub fn missed_goes_on(&self, token: &str) -> bool {
        self.rang_out.contains_key(token)
    }

    pub fn is_ringing(&self, token: &str) -> bool {
        self.rings.contains_key(token)
    }

    /// The conversations whose calls ring.
    pub fn ringing(&self) -> Vec<String> {
        self.rings.keys().cloned().collect()
    }
}

/// Whether a ring's announcement still needs its caller: a group's call whose list did not say who started it (a
/// one-to-one's caller is the conversation).
pub fn needs_caller(conversation: &Conversation) -> bool {
    announce(conversation).conversation.is_some() && announce(conversation).caller.is_none()
}

/// The message that started the conversation's current call, among the chat's newest `messages`: its "started a
/// call", no older than the call (`call_start_time`, seconds; Talk writes both in the same second, a second of slack
/// allowed). The newest such message where there are several.
pub fn call_start(messages: &[Message], call_start_time: i64) -> Option<&Message> {
    messages
        .iter()
        .filter(|message| message.system_message == "call_started" && !message.actor_display_name.is_empty() && message.timestamp + 1 >= call_start_time)
        .max_by_key(|message| message.id)
}

/// Whether the server's "stop" for the call that started at `call_start_time` (seconds) is the account's doing: among
/// the chat's newest `messages`, the account (`user_id`) started, joined or left this call. Talk also says stop while
/// a session the account left behind in an earlier call (the app killed in it) still counts as in a call, until Talk
/// drops it, minutes on; that session wrote nothing in this call, so the ring goes on ([module docs](self)). Where
/// the newest messages do not reach back to the call's start, it cannot be told, and the stop is believed.
pub fn stopped_by_the_account(messages: &[Message], user_id: &str, call_start_time: i64) -> bool {
    let reaches_the_start = messages.iter().any(|message| message.timestamp <= call_start_time);
    !reaches_the_start
        || messages.iter().any(|message| {
            message.actor_type == ActorType::Users
                && message.actor_id == user_id
                && matches!(message.system_message.as_str(), "call_started" | "call_joined" | "call_left")
                && message.timestamp + 1 >= call_start_time
        })
}

/// Whether a message in a ringing conversation's chat is about its call (someone joined, left, or it ended or was
/// missed), so the server is asked at once whether it still rings ([module docs](self)).
pub fn about_the_call(message: &Message) -> bool {
    message.system_message.starts_with("call_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(token: &str, call: bool) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 1,
            "hasCall": call, "notificationLevel": 0, "notificationCalls": 1
        }))
        .unwrap()
    }

    fn rings(changes: &[RingChange]) -> Vec<&str> {
        changes.iter().filter_map(|change| if let RingChange::Ring { conversation } = change { Some(conversation.token.as_str()) } else { None }).collect()
    }

    fn message(id: i64, system: &str, name: &str, timestamp: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "a", "actorType": "users", "actorId": name.to_lowercase(), "actorDisplayName": name,
            "timestamp": timestamp, "message": "", "messageParameters": {}, "systemMessage": system, "messageType": "system"
        }))
        .unwrap()
    }

    #[test]
    fn a_ring_the_list_did_not_name_finds_who_started_the_call() {
        let mut joined = conversation("a", true);
        joined.call_start_time = 100;
        joined.last_message = Some(message(12, "call_joined", "Cy", 101));
        assert!(needs_caller(&joined), "a group's list that says someone joined");
        let mut one_to_one = joined.clone();
        one_to_one.kind = talk_api::conversations::ConversationType::OneToOne;
        assert!(!needs_caller(&one_to_one), "a one-to-one's caller is the conversation");
        // Newest first, as Talk sends the history: an older call's start is not this call's.
        let chat = [message(12, "call_joined", "Cy", 101), message(11, "call_started", "Ben", 100), message(8, "call_started", "Ann", 40)];
        assert_eq!(call_start(&chat, 100).map(|message| message.actor_display_name.as_str()), Some("Ben"));
        assert!(call_start(&chat[2..], 100).is_none(), "only an older call's start");
        // Found after the ring began: the missed call names them.
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], None, now, 0);
        assert_eq!(rings(&ringer.list(&[joined.clone()], None, now, 1000)), ["a"]);
        joined.last_message = Some(chat[1].clone());
        assert!(!needs_caller(&joined));
        assert!(ringer.caller_found("a", &joined));
        let Some(RingChange::Stopped { why: RingEnd::RangOut(missed), .. }) = ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS)) else { panic!("rang out") };
        assert_eq!(missed.announcement.heading, "Ben started a call");
        assert!(!ringer.caller_found("a", &joined), "no longer rings");
    }

    #[test]
    fn a_stop_the_account_did_not_cause_leaves_the_ring() {
        // Newest first. Ann's run was killed in the call at 40, which ended at 60 without her leaving it; Ben's call
        // started at 100.
        let earlier = [message(9, "call_ended", "Ben", 60), message(8, "call_joined", "Ann", 41), message(7, "call_started", "Ben", 40)];
        let mut chat = vec![message(11, "call_started", "Ben", 100), message(10, "", "Ben", 70)];
        chat.extend(earlier.iter().cloned());
        assert!(!stopped_by_the_account(&chat, "ann", 100), "a session left behind in the earlier call");
        let mut joined = vec![message(12, "call_joined", "Ann", 104)];
        joined.extend(chat.iter().cloned());
        assert!(stopped_by_the_account(&joined, "ann", 100), "answered on another device");
        let mut left = vec![message(13, "call_left", "Ann", 110)];
        left.extend(joined[1..].iter().cloned());
        assert!(stopped_by_the_account(&left, "ann", 100), "answered there and left again");
        let busy = [message(30, "", "Ben", 120), message(29, "", "Cy", 119)];
        assert!(stopped_by_the_account(&busy, "ann", 100), "the newest messages do not reach the call's start");
        assert!(!stopped_by_the_account(&chat[..1], "ann", 100), "the call's start alone reaches it");
    }

    #[test]
    fn a_call_rings_once_and_not_from_the_first_list() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        assert!(ringer.list(&[conversation("a", true), conversation("b", false)], None, now, 0).is_empty(), "the first list rings nothing");
        let changes = ringer.list(&[conversation("a", true), conversation("b", true)], None, now, 0);
        assert_eq!(rings(&changes), ["b"]);
        assert!(ringer.list(&[conversation("a", true), conversation("b", true)], None, now, 0).is_empty(), "announced once");
        assert_eq!(ringer.ringing(), ["b"]);
    }

    #[test]
    fn the_next_call_between_two_lists_rings_again() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        let call = |start: i64| {
            let mut conversation = conversation("a", true);
            conversation.call_start_time = start;
            conversation
        };
        ringer.list(&[conversation("a", false)], None, now, 0);
        assert_eq!(rings(&ringer.list(&[call(100)], None, now, 1000)), ["a"]);
        assert!(ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS + 1)).is_some());
        let changes = ringer.list(&[call(200)], None, now, 2000);
        assert!(matches!(&changes[0], RingChange::Over { missed: Some(_), .. }), "the first call is over: {changes:?}");
        assert_eq!(rings(&changes), ["a"], "and the next rings");
        assert!(ringer.list(&[call(200)], None, now, 2000).is_empty(), "announced once");
    }

    #[test]
    fn calls_that_do_not_ring() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("quiet", false)], None, now, 0);
        let mut off = conversation("off", true);
        off.notification_level = 3;
        let mut no_calls = conversation("no-calls", true);
        no_calls.notification_calls = 0;
        let mut here = conversation("here", true);
        here.participant_flags = talk_api::signaling::flags::IN_CALL;
        let changes = ringer.list(&[off, no_calls, here, conversation("mine", true)], Some("mine"), now, 0);
        assert!(rings(&changes).is_empty(), "{changes:?}");
    }

    #[test]
    fn a_call_in_another_conversation_rings_during_a_call_and_answering_it_ends_the_first() {
        use crate::calls::{CallControls, Phase, Start};
        let mut ringer = Ringer::default();
        let mut controls = CallControls::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false), conversation("b", false)], None, now, 0);
        let Start::Begin { generation: first, .. } = controls.start("a", false) else { panic!("a new call") };
        assert!(controls.joined(first));
        // The call this client is in does not ring; another conversation's does.
        let changes = ringer.list(&[conversation("a", true), conversation("b", true)], Some("a"), now, 0);
        assert_eq!(rings(&changes), vec!["b"]);
        // Answering it (End & Answer): the ring stops and the call in "a" is the one replaced, hung up on the server.
        assert!(ringer.stop("b"));
        match controls.start("b", false) {
            Start::Begin { replaces: Some((token, generation, phase)), .. } => {
                assert_eq!((token.as_str(), generation, phase), ("a", first, Phase::InCall));
                assert!(phase.tells_server());
            }
            other => panic!("expected the call in a to be replaced, got {other:?}"),
        }
        assert!(controls.in_call("b") && !controls.in_call("a"));
    }

    #[test]
    fn a_call_that_ends_while_it_rings_is_missed() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], None, now, 0);
        ringer.list(&[conversation("a", true)], None, now, 1000);
        let changes = ringer.list(&[conversation("a", false)], None, now, 0);
        assert!(matches!(&changes[0], RingChange::Over { token, missed: None } if token == "a"));
        let RingChange::Stopped { why: RingEnd::Missed(missed), .. } = &changes[1] else { panic!("{changes:?}") };
        assert_eq!(missed.rang_at, 1000);
        assert!(!ringer.is_ringing("a"));
    }

    #[test]
    fn a_ring_stops_by_the_server_by_hand_or_by_ringing_out() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false), conversation("b", false), conversation("c", false), conversation("d", false)], None, now, 0);
        ringer.list(&[conversation("a", true), conversation("b", true), conversation("c", true), conversation("d", true)], None, now, 0);
        assert!(ringer.server_said("a", Ringing::Ring).is_none());
        assert!(matches!(ringer.server_said("a", Ringing::Missed), Some(RingChange::Stopped { why: RingEnd::Missed(_), .. })));
        assert!(matches!(ringer.server_said("b", Ringing::Stop), Some(RingChange::Stopped { why: RingEnd::Elsewhere, .. })));
        assert!(ringer.stop("c"));
        assert!(!ringer.stop("c"));
        assert!(ringer.rang_out("d", now + Duration::from_secs(RING_SECONDS - 1)).is_none());
        assert!(matches!(ringer.rang_out("d", now + Duration::from_secs(RING_SECONDS)), Some(RingChange::Stopped { token, why: RingEnd::RangOut(_) }) if token == "d"));
        assert!(ringer.ringing().is_empty());
    }

    #[test]
    fn a_call_that_rings_out_is_missed_and_can_be_joined_until_it_ends() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        let later = now + Duration::from_secs(RING_SECONDS);
        ringer.list(&[conversation("a", false), conversation("b", false)], None, now, 0);
        ringer.list(&[conversation("a", true), conversation("b", true)], None, now, 1000);
        let Some(RingChange::Stopped { why: RingEnd::RangOut(missed), .. }) = ringer.rang_out("a", later) else { panic!("rang out") };
        assert_eq!(missed.rang_at, 1000, "told as a missed call, from when it rang");
        assert!(!ringer.is_ringing("a"));
        assert!(ringer.missed_goes_on("a"), "its call goes on, and can be joined");
        // The server says nothing more of a ring that is over: no second missed call.
        assert!(ringer.server_said("a", Ringing::Missed).is_none());
        assert!(ringer.list(&[conversation("a", true), conversation("b", true)], None, now, 0).is_empty(), "nothing while it goes on");
        // It ends: over, with the missed call it was, and nothing else.
        let changes = ringer.list(&[conversation("a", false), conversation("b", true)], None, now, 0);
        let [RingChange::Over { token, missed: Some(over) }] = changes.as_slice() else { panic!("{changes:?}") };
        assert_eq!((token.as_str(), over), ("a", &missed));
        assert!(!ringer.missed_goes_on("a"));
        // The dialog closing as it rings out dismisses it: still missed. Joined here after: its end is a plain end.
        ringer.rang_out("b", later);
        assert!(!ringer.stop("b"), "it no longer rang");
        assert!(ringer.missed_goes_on("b"), "still missed, and can be joined");
        ringer.forget_missed("b");
        assert!(!ringer.missed_goes_on("b"));
        let changes = ringer.list(&[conversation("a", false), conversation("b", false)], None, now, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { token, missed: None }] if token == "b"), "{changes:?}");
        // Opened from its notification: its end says nothing either.
        ringer.list(&[conversation("c", true)], None, now, 0);
        ringer.rang_out("c", later);
        ringer.forget_missed("c");
        assert!(!ringer.missed_goes_on("c"));
        let changes = ringer.list(&[conversation("c", false)], None, now, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { token, missed: None }] if token == "c"), "{changes:?}");
    }

    #[test]
    fn a_calls_own_messages_have_the_server_asked() {
        let message = |system: &str| -> Message {
            serde_json::from_value(serde_json::json!({
                "id": 7, "token": "a", "actorType": "users", "actorId": "cat", "actorDisplayName": "Cat", "timestamp": 1,
                "message": "", "messageParameters": [], "systemMessage": system, "messageType": "system"
            }))
            .unwrap()
        };
        for system in ["call_left", "call_missed", "call_ended", "call_ended_everyone", "call_joined", "call_tried"] {
            assert!(about_the_call(&message(system)), "{system}");
        }
        for system in ["", "reaction", "conversation_renamed", "message_deleted"] {
            assert!(!about_the_call(&message(system)), "{system:?}");
        }
    }

    #[test]
    fn answered_elsewhere_is_told_apart_from_ringing_out() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("phone", false), conversation("nobody", false)], None, now, 0);
        ringer.list(&[conversation("phone", true), conversation("nobody", true)], None, now, 0);
        let elsewhere = ringer.server_said("phone", Ringing::Stop);
        let rang_out = ringer.rang_out("nobody", now + Duration::from_secs(RING_SECONDS));
        assert!(matches!(elsewhere, Some(RingChange::Stopped { why: RingEnd::Elsewhere, .. })), "{elsewhere:?}");
        assert!(matches!(rang_out, Some(RingChange::Stopped { why: RingEnd::RangOut(_), .. })), "{rang_out:?}");
        // Told once: a second Stop, or ringing out after it, says nothing.
        assert!(ringer.server_said("phone", Ringing::Stop).is_none());
        assert!(ringer.rang_out("phone", now + Duration::from_secs(RING_SECONDS)).is_none());
    }
}
