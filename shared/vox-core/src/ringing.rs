//! Which calls ring, and how a ring ends (SPEC.md, "Calls"): read off the conversation list (`hasCall`), each new call
//! checked before it rings. Pure: [`crate::driver`] feeds it each list and the server's answers, and the platform
//! shows the ring (a notification, a dialog, a sound) and stops it when told.
//!
//! **Rules.**
//! - A call may ring when a conversation's call starts, after the first list (what was on before the app ran does not
//!   ring), also when one call ended and the next began between two lists (its start time differs). Archived
//!   conversations ring too. The chat's notification level does not matter, Off included: calls follow their own
//!   switch (`notificationCalls`), as Talk's call notifications do.
//! - **The gate** ([`ring_decision`]): a call does not ring when the account started it (on any device, also when it
//!   left again), when the account is in it on another device, when it is silent, when it is a file's conversation,
//!   when its calls are turned off, or when this client is in it. Talk makes no call notification for any of these.
//!   The list says what it can at once (the starter, where its last message is the call's start). Then the driver
//!   checks before the ring is told ([`Ringer::checked`]): it reads the chat where the list's last message is not the
//!   call's start, and asks the server at once (`notification-state`). A stop (404) means "in it elsewhere" only where
//!   the chat shows the account started, joined or left this call ([`stopped_by_the_account`]): a session an earlier
//!   run left in a call gets the same 404. A call the gate holds back is never a missed call.
//! - A ring stops when the call is answered or declined here, when the server says to stop (the account joined on
//!   another device) or that the call was missed, after [`RING_SECONDS`], or when the call ends. Declining is this
//!   device's: Talk has no state for it, so the account's other devices ring on.
//! - **How the end is heard:** the server is asked every [`crate::sounds::RING_CHECK_SECONDS`] while a call rings, as
//!   Talk's own clients do. Talk also writes a call's end and a join into the conversation's chat at once
//!   (`call_left`, `call_missed`, `call_ended`, `call_joined`), so the driver waits on that chat too, and a message
//!   about the call ([`about_the_call`]) has it ask at once.
//! - A call that ends while it rings, or that the server calls missed, is a missed call. So is a ring that rings out,
//!   but its call goes on and can still be joined: when that call ends, it is a missed call like the others.
//! - **Who is calling** comes from the conversation's last message, Talk's "started a call" ([`announce`]). Where the
//!   list's last message is something else (someone joined before the list came, a message was written, or a list
//!   Client Push asked for raced the call's start), the check finds that message in the chat ([`call_start`]), a few
//!   seconds at most, so a ring names the caller however the list came; not found, the ring is told without a name.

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
    /// A call started in this conversation and passed what the list can tell ([`ring_decision`]): check it with the
    /// chat and the server, then give the answers to [`Ringer::checked`].
    Check { conversation: Box<Conversation> },
    /// A call started in this conversation and passed the check: announce it, and ring.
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

/// Why a call does not ring ([`ring_decision`]): Talk makes no call notification for it either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    /// The account started it, on this device or another, and may have left it again.
    StartedByAccount,
    /// The account is in it on another device.
    InCallElsewhere,
    /// This client is in it.
    InCallHere,
    /// Started as a silent call.
    Silent,
    /// The conversation of a file: Talk never rings for those.
    FileConversation,
    /// Its calls are turned off (`notificationCalls`).
    CallsOff,
    /// It ended before it could ring.
    Over,
}

/// Whether a new call in `conversation` rings, from what is known of it: `start`, its "started a call" message where
/// found ([`call_start`]); `state`, the server's answer where asked (`notification-state`); and `account_acted`,
/// whether the chat shows the account started, joined or left this call ([`stopped_by_the_account`]), which a stop
/// needs before it counts as "in it elsewhere". Unknown is no reason to hold a call back.
pub fn ring_decision(conversation: &Conversation, own_user: &str, start: Option<&Message>, state: Option<Ringing>, account_acted: bool) -> Result<(), Quiet> {
    if conversation.notification_calls == 0 {
        return Err(Quiet::CallsOff);
    }
    if conversation.object_type == "file" {
        return Err(Quiet::FileConversation);
    }
    if conversation.in_call() {
        return Err(Quiet::InCallHere);
    }
    if let Some(start) = start {
        if start.actor_type == ActorType::Users && start.actor_id == own_user {
            return Err(Quiet::StartedByAccount);
        }
        if start.silent {
            return Err(Quiet::Silent);
        }
    }
    match state {
        Some(Ringing::Stop) if account_acted => Err(Quiet::InCallElsewhere),
        Some(Ringing::Missed) => Err(Quiet::Over),
        _ => Ok(()),
    }
}

/// The conversation's "started a call" for its current call, where its last message is that.
fn listed_start(conversation: &Conversation) -> Option<&Message> {
    call_start(conversation.last_message.as_slice(), conversation.call_start_time)
}

/// Whether the list already says who started the conversation's call (its last message is the call's start), so the
/// check need not read the chat for it.
pub fn start_known(conversation: &Conversation) -> bool {
    listed_start(conversation).is_some()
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
    /// New calls being checked before they ring ([`RingChange::Check`]), with when they would ring (seconds since the
    /// epoch).
    checking: HashMap<String, i64>,
    /// Calls that rang out here and go on, as they were announced.
    rang_out: HashMap<String, Missed>,
}

impl Ringer {
    /// A list came: what is checked before it rings, and what stops ringing. `own_user`: the account's user id;
    /// `calling`: the conversation whose call this client is in. `rang_at` (seconds since the epoch) is when.
    pub fn list<'a>(&mut self, conversations: impl IntoIterator<Item = &'a Conversation>, own_user: &str, calling: Option<&str>, rang_at: i64) -> Vec<RingChange> {
        let first = self.known.is_empty();
        let mut changes = Vec::new();
        for conversation in conversations {
            let call = conversation.has_call.then_some(conversation.call_start_time);
            let before = self.known.insert(conversation.token.clone(), call).flatten();
            let next_call = !first && call.is_some() && before.is_some() && call != before;
            if next_call {
                // One call ended and the next began between two lists: the first is over.
                self.checking.remove(&conversation.token);
                let missed = self.rang_out.remove(&conversation.token);
                changes.push(RingChange::Over { token: conversation.token.clone(), missed });
                if let Some(ring) = self.rings.remove(&conversation.token) {
                    changes.push(RingChange::Stopped { token: conversation.token.clone(), why: RingEnd::Missed(ring.missed) });
                }
            }
            let was = before.is_some() && !next_call;
            if !conversation.has_call {
                if was {
                    self.checking.remove(&conversation.token);
                    let missed = self.rang_out.remove(&conversation.token);
                    changes.push(RingChange::Over { token: conversation.token.clone(), missed });
                    // It ended while it rang: missed.
                    if let Some(ring) = self.rings.remove(&conversation.token) {
                        changes.push(RingChange::Stopped { token: conversation.token.clone(), why: RingEnd::Missed(ring.missed) });
                    }
                }
                continue;
            }
            // Held back (the gate, or this client's own call): known, so it never rings nor is missed later.
            if first || was || calling == Some(conversation.token.as_str()) || ring_decision(conversation, own_user, listed_start(conversation), None, false).is_err() {
                continue;
            }
            self.rang_out.remove(&conversation.token);
            self.checking.insert(conversation.token.clone(), rang_at);
            changes.push(RingChange::Check { conversation: Box::new(conversation.clone()) });
        }
        changes
    }

    /// The check of a new call ([`RingChange::Check`]) is done: `conversation` with its last message the call's start
    /// where the chat had it, the server's `state` and whether the account acted in this call where asked
    /// ([`ring_decision`]). The ring to tell, from `now`; none where the gate holds it back, or the call ended or this
    /// client joined it (`calling`) meanwhile.
    pub fn checked(&mut self, conversation: &Conversation, own_user: &str, state: Option<Ringing>, account_acted: bool, calling: Option<&str>, now: Instant) -> Option<RingChange> {
        let token = conversation.token.as_str();
        let rang_at = self.checking.remove(token)?;
        if calling == Some(token) || ring_decision(conversation, own_user, listed_start(conversation), state, account_acted).is_err() {
            return None;
        }
        let missed = Missed { announcement: announce(conversation), rang_at };
        self.rings.insert(token.to_string(), Ring { started: now, missed });
        Some(RingChange::Ring { conversation: Box::new(conversation.clone()) })
    }

    /// Whether the call in `token` is being checked before it rings.
    pub fn is_checking(&self, token: &str) -> bool {
        self.checking.contains_key(token)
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

    /// A list, each call it checks passing the check with nothing more known (the server not asked).
    fn listed(ringer: &mut Ringer, conversations: &[Conversation], calling: Option<&str>, now: Instant, rang_at: i64) -> Vec<RingChange> {
        let mut changes = Vec::new();
        for change in ringer.list(conversations, "me", calling, rang_at) {
            match change {
                RingChange::Check { conversation } => changes.extend(ringer.checked(&conversation, "me", None, false, calling, now)),
                other => changes.push(other),
            }
        }
        changes
    }

    fn checks(changes: &[RingChange]) -> Vec<&str> {
        changes.iter().filter_map(|change| if let RingChange::Check { conversation } = change { Some(conversation.token.as_str()) } else { None }).collect()
    }

    #[test]
    fn a_ring_the_list_did_not_name_finds_who_started_the_call() {
        let mut joined = conversation("a", true);
        joined.call_start_time = 100;
        joined.last_message = Some(message(12, "call_joined", "Cy", 101));
        assert!(!start_known(&joined), "a list that says someone joined");
        // Newest first, as Talk sends the history: an older call's start is not this call's.
        let chat = [message(12, "call_joined", "Cy", 101), message(11, "call_started", "Ben", 100), message(8, "call_started", "Ann", 40)];
        assert_eq!(call_start(&chat, 100).map(|message| message.actor_display_name.as_str()), Some("Ben"));
        assert!(call_start(&chat[2..], 100).is_none(), "only an older call's start");
        // Checked with the chat's start: it rings, and its missed call names them.
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], "me", None, 0);
        assert_eq!(checks(&ringer.list(&[joined.clone()], "me", None, 1000)), ["a"]);
        assert!(ringer.is_checking("a") && !ringer.is_ringing("a"), "not told before the check");
        joined.last_message = Some(chat[1].clone());
        assert!(start_known(&joined));
        assert_eq!(rings(ringer.checked(&joined, "me", Some(Ringing::Ring), false, None, now).as_slice()), ["a"]);
        let Some(RingChange::Stopped { why: RingEnd::RangOut(missed), .. }) = ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS)) else { panic!("rang out") };
        assert_eq!((missed.announcement.heading.as_str(), missed.rang_at), ("Ben started a call", 1000));
        assert!(ringer.checked(&joined, "me", None, false, None, now).is_none(), "checked once");
    }

    /// A conversation whose call started at 100, its last message `last`.
    fn calling(token: &str, last: Option<Message>) -> Conversation {
        let mut conversation = conversation(token, true);
        conversation.call_start_time = 100;
        conversation.last_message = last;
        conversation
    }

    #[test]
    fn a_call_the_account_started_does_not_ring() {
        let mut ringer = Ringer::default();
        ringer.list(&[conversation("a", false)], "me", None, 0);
        // The list says so at once: nothing to check, nothing told.
        let mine = calling("a", Some(message(11, "call_started", "Me", 100)));
        assert!(ringer.list(std::slice::from_ref(&mine), "me", None, 1000).is_empty());
        assert_eq!(ring_decision(&mine, "me", listed_start(&mine), None, false), Err(Quiet::StartedByAccount));
        assert!(!ringer.is_checking("a") && !ringer.is_ringing("a"));
    }

    #[test]
    fn a_call_the_account_started_elsewhere_and_left_does_not_ring() {
        // The list came after someone joined; the chat shows the account started it. The server says ring (200): the
        // starter left their own call.
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], "me", None, 0);
        let listed = calling("a", Some(message(12, "call_left", "Me", 103)));
        assert_eq!(checks(&ringer.list(std::slice::from_ref(&listed), "me", None, 1000)), ["a"]);
        let chat = [message(12, "call_left", "Me", 103), message(11, "call_started", "Me", 100)];
        let found = Conversation { last_message: call_start(&chat, 100).cloned(), ..listed };
        assert!(ringer.checked(&found, "me", Some(Ringing::Ring), false, None, now).is_none());
        assert!(!ringer.is_ringing("a"));
    }

    #[test]
    fn a_call_the_account_is_in_elsewhere_does_not_ring() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], "me", None, 0);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        assert_eq!(checks(&ringer.list(std::slice::from_ref(&ben), "me", None, 1000)), ["a"]);
        // Answered on the phone before the check: the server says stop, and the chat shows the account joined.
        let chat = [message(12, "call_joined", "Me", 101), message(11, "call_started", "Ben", 100)];
        let acted = stopped_by_the_account(&chat, "me", 100);
        assert!(acted);
        assert!(ringer.checked(&ben, "me", Some(Ringing::Stop), acted, None, now).is_none());
        assert_eq!(ring_decision(&ben, "me", listed_start(&ben), Some(Ringing::Stop), acted), Err(Quiet::InCallElsewhere));
    }

    #[test]
    fn a_stale_session_does_not_silence_a_new_call() {
        // A run killed in an earlier call left its session there: the server says stop, but the account did nothing
        // in this call. It rings.
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], "me", None, 0);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        ringer.list(std::slice::from_ref(&ben), "me", None, 1000);
        let acted = stopped_by_the_account(&[message(11, "call_started", "Ben", 100), message(9, "call_ended", "Ben", 60)], "me", 100);
        assert!(!acted);
        assert_eq!(rings(ringer.checked(&ben, "me", Some(Ringing::Stop), acted, None, now).as_slice()), ["a"]);
    }

    #[test]
    fn a_silent_call_does_not_ring() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false), conversation("b", false)], "me", None, 0);
        let mut start = message(11, "call_started", "Ben", 100);
        start.silent = true;
        // Known from the list, or found in the chat by the check.
        assert!(ringer.list(&[calling("a", Some(start.clone())), conversation("b", false)], "me", None, 1000).is_empty());
        let joined = calling("b", Some(message(12, "call_joined", "Cy", 101)));
        assert_eq!(checks(&ringer.list(&[calling("a", Some(start.clone())), joined.clone()], "me", None, 1000)), ["b"]);
        let found = Conversation { last_message: Some(start), ..joined };
        assert!(ringer.checked(&found, "me", Some(Ringing::Ring), false, None, now).is_none(), "Talk says ring (200) for a silent call");
    }

    #[test]
    fn a_file_conversations_call_does_not_ring() {
        let mut ringer = Ringer::default();
        let mut file = conversation("a", false);
        file.object_type = "file".into();
        ringer.list(std::slice::from_ref(&file), "me", None, 0);
        file.has_call = true;
        assert!(ringer.list(std::slice::from_ref(&file), "me", None, 1000).is_empty());
        assert_eq!(ring_decision(&file, "me", None, None, false), Err(Quiet::FileConversation));
    }

    #[test]
    fn an_own_unanswered_call_ending_is_not_a_missed_call() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false), conversation("b", false)], "me", None, 0);
        // Started here: held back from the list, and its end is a plain end.
        let mine = calling("a", Some(message(11, "call_started", "Me", 100)));
        // Started elsewhere and hung up before the check: Talk wrote `call_tried` and says missed (201).
        let tried = calling("b", Some(message(13, "call_tried", "Me", 102)));
        assert_eq!(checks(&ringer.list(&[mine, tried.clone()], "me", None, 1000)), ["b"]);
        assert!(ringer.checked(&tried, "me", Some(Ringing::Missed), false, None, now).is_none(), "the start not found: missed still holds it back");
        let changes = ringer.list(&[conversation("a", false), conversation("b", false)], "me", None, 0);
        assert!(changes.iter().all(|change| matches!(change, RingChange::Over { missed: None, .. })), "{changes:?}");
        // One that ends while it is checked is over, and its check says nothing.
        ringer.list(&[conversation("a", false), calling("b", Some(message(20, "call_started", "Ben", 100)))], "me", None, 0);
        assert!(ringer.is_checking("b"));
        let changes = ringer.list(&[conversation("a", false), conversation("b", false)], "me", None, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { missed: None, .. }]), "{changes:?}");
        assert!(ringer.checked(&calling("b", Some(message(20, "call_started", "Ben", 100))), "me", None, false, None, now).is_none());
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
        assert!(listed(&mut ringer, &[conversation("a", true), conversation("b", false)], None, now, 0).is_empty(), "the first list rings nothing");
        let changes = listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 0);
        assert_eq!(rings(&changes), ["b"]);
        assert!(listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 0).is_empty(), "announced once");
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
        listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        assert_eq!(rings(&listed(&mut ringer, &[call(100)], None, now, 1000)), ["a"]);
        assert!(ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS + 1)).is_some());
        let changes = listed(&mut ringer, &[call(200)], None, now, 2000);
        assert!(matches!(&changes[0], RingChange::Over { missed: Some(_), .. }), "the first call is over: {changes:?}");
        assert_eq!(rings(&changes), ["a"], "and the next rings");
        assert!(listed(&mut ringer, &[call(200)], None, now, 2000).is_empty(), "announced once");
    }

    #[test]
    fn calls_that_do_not_ring() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("quiet", false)], None, now, 0);
        let mut no_calls = conversation("no-calls", true);
        no_calls.notification_calls = 0;
        let mut here = conversation("here", true);
        here.participant_flags = talk_api::signaling::flags::IN_CALL;
        let changes = listed(&mut ringer, &[no_calls, here, conversation("mine", true)], Some("mine"), now, 0);
        assert!(rings(&changes).is_empty(), "{changes:?}");
    }

    #[test]
    fn calls_ring_with_chat_notifications_off() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        let mut off = conversation("off", false);
        off.notification_level = 3;
        listed(&mut ringer, std::slice::from_ref(&off), None, now, 0);
        off.has_call = true;
        assert_eq!(rings(&listed(&mut ringer, std::slice::from_ref(&off), None, now, 0)), ["off"], "Talk rings by the Calls switch alone");
    }

    #[test]
    fn a_call_in_another_conversation_rings_during_a_call_and_answering_it_ends_the_first() {
        use crate::calls::{CallControls, Phase, Start};
        let mut ringer = Ringer::default();
        let mut controls = CallControls::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        let Start::Begin { generation: first, .. } = controls.start("a", false) else { panic!("a new call") };
        assert!(controls.joined(first));
        // The call this client is in does not ring; another conversation's does.
        let changes = listed(&mut ringer, &[conversation("a", true), conversation("b", true)], Some("a"), now, 0);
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
        listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true)], None, now, 1000);
        let changes = listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        assert!(matches!(&changes[0], RingChange::Over { token, missed: None } if token == "a"));
        let RingChange::Stopped { why: RingEnd::Missed(missed), .. } = &changes[1] else { panic!("{changes:?}") };
        assert_eq!(missed.rang_at, 1000);
        assert!(!ringer.is_ringing("a"));
    }

    #[test]
    fn a_ring_stops_by_the_server_by_hand_or_by_ringing_out() {
        let mut ringer = Ringer::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("a", false), conversation("b", false), conversation("c", false), conversation("d", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true), conversation("b", true), conversation("c", true), conversation("d", true)], None, now, 0);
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
        listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 1000);
        let Some(RingChange::Stopped { why: RingEnd::RangOut(missed), .. }) = ringer.rang_out("a", later) else { panic!("rang out") };
        assert_eq!(missed.rang_at, 1000, "told as a missed call, from when it rang");
        assert!(!ringer.is_ringing("a"));
        assert!(ringer.missed_goes_on("a"), "its call goes on, and can be joined");
        // The server says nothing more of a ring that is over: no second missed call.
        assert!(ringer.server_said("a", Ringing::Missed).is_none());
        assert!(listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 0).is_empty(), "nothing while it goes on");
        // It ends: over, with the missed call it was, and nothing else.
        let changes = listed(&mut ringer, &[conversation("a", false), conversation("b", true)], None, now, 0);
        let [RingChange::Over { token, missed: Some(over) }] = changes.as_slice() else { panic!("{changes:?}") };
        assert_eq!((token.as_str(), over), ("a", &missed));
        assert!(!ringer.missed_goes_on("a"));
        // The dialog closing as it rings out dismisses it: still missed. Joined here after: its end is a plain end.
        ringer.rang_out("b", later);
        assert!(!ringer.stop("b"), "it no longer rang");
        assert!(ringer.missed_goes_on("b"), "still missed, and can be joined");
        ringer.forget_missed("b");
        assert!(!ringer.missed_goes_on("b"));
        let changes = listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { token, missed: None }] if token == "b"), "{changes:?}");
        // Opened from its notification: its end says nothing either.
        listed(&mut ringer, &[conversation("c", true)], None, now, 0);
        ringer.rang_out("c", later);
        ringer.forget_missed("c");
        assert!(!ringer.missed_goes_on("c"));
        let changes = listed(&mut ringer, &[conversation("c", false)], None, now, 0);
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
        listed(&mut ringer, &[conversation("phone", false), conversation("nobody", false)], None, now, 0);
        listed(&mut ringer, &[conversation("phone", true), conversation("nobody", true)], None, now, 0);
        let elsewhere = ringer.server_said("phone", Ringing::Stop);
        let rang_out = ringer.rang_out("nobody", now + Duration::from_secs(RING_SECONDS));
        assert!(matches!(elsewhere, Some(RingChange::Stopped { why: RingEnd::Elsewhere, .. })), "{elsewhere:?}");
        assert!(matches!(rang_out, Some(RingChange::Stopped { why: RingEnd::RangOut(_), .. })), "{rang_out:?}");
        // Told once: a second Stop, or ringing out after it, says nothing.
        assert!(ringer.server_said("phone", Ringing::Stop).is_none());
        assert!(ringer.rang_out("phone", now + Duration::from_secs(RING_SECONDS)).is_none());
    }
}
