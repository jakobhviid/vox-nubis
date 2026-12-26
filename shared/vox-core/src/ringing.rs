//! Whether a call rings, as Talk would make a call notification for it (SPEC.md, "Calls"): the gate a new call
//! passes before it rings, who started a call, and whether a stop is the account's. Pure, and used by the store's
//! rings ([`crate::store::calls`]), which the account's driver feeds and the apps draw.
//!
//! **Rules.**
//! - **The gate** ([`ring_decision`]): a call does not ring when the account started it (on any device, also when it
//!   left again), when the account is in it on another device, when it is silent, when it is a file's conversation,
//!   when its calls are turned off, or when this client is in it. Talk makes no call notification for any of these.
//!   The chat's notification level does not matter, Off included: calls follow their own switch
//!   (`notificationCalls`), as Talk's call notifications do. The list says what it can at once (the starter, where
//!   its last message is the call's start). Then the driver checks before the ring is told
//!   ([`crate::store::calls::Rings::checked`]): it reads the chat where the list's last message is not the call's
//!   start, and asks the server at once (`notification-state`). A stop (404) means "in it elsewhere" only where the
//!   chat shows the account started, joined or left this call ([`stopped_by_the_account`]): a session an earlier run
//!   left in a call gets the same 404. A call the gate holds back is never a missed call.
//! - **How the end is heard:** the server is asked every [`crate::sounds::RING_CHECK_SECONDS`] while a call rings, as
//!   Talk's own clients do. Talk also writes a call's end and a join into the conversation's chat at once
//!   (`call_left`, `call_missed`, `call_ended`, `call_joined`), so the driver waits on that chat too, and a message
//!   about the call ([`about_the_call`]) has it ask at once.
//! - **Who is calling** comes from the conversation's last message, Talk's "started a call"
//!   ([`crate::calls::announce`]). Where the list's last message is something else (someone joined before the list
//!   came, a message was written, or a list Client Push asked for raced the call's start), the check finds that
//!   message in the chat ([`call_start`]), a few seconds at most, so a ring names the caller however the list came;
//!   not found, the ring is told without a name.

use talk_api::chat::Message;
use talk_api::conversations::Conversation;
use talk_api::ringing::Ringing;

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
pub fn ring_decision(conversation: &Conversation, own: &crate::store::identities::Own, start: Option<&Message>, state: Option<Ringing>, account_acted: bool) -> Result<(), Quiet> {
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
        if own.is_account(start) {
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
pub(crate) fn listed_start(conversation: &Conversation) -> Option<&Message> {
    call_start(conversation.last_message.as_slice(), conversation.call_start_time)
}

/// Whether the list already says who started the conversation's call (its last message is the call's start), so the
/// check need not read the chat for it.
pub fn start_known(conversation: &Conversation) -> bool {
    listed_start(conversation).is_some()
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
pub fn stopped_by_the_account(messages: &[Message], own: &crate::store::identities::Own, call_start_time: i64) -> bool {
    let reaches_the_start = messages.iter().any(|message| message.timestamp <= call_start_time);
    !reaches_the_start
        || messages.iter().any(|message| {
            own.is_account(message)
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

    fn message(id: i64, system: &str, name: &str, timestamp: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "a", "actorType": "users", "actorId": name.to_lowercase(), "actorDisplayName": name,
            "timestamp": timestamp, "message": "", "messageParameters": {}, "systemMessage": system, "messageType": "system"
        }))
        .unwrap()
    }

    #[test]
    fn a_stop_the_account_did_not_cause_leaves_the_ring() {
        // Newest first. Ann's run was killed in the call at 40, which ended at 60 without her leaving it; Ben's call
        // started at 100.
        let earlier = [message(9, "call_ended", "Ben", 60), message(8, "call_joined", "Ann", 41), message(7, "call_started", "Ben", 40)];
        let mut chat = vec![message(11, "call_started", "Ben", 100), message(10, "", "Ben", 70)];
        chat.extend(earlier.iter().cloned());
        assert!(!stopped_by_the_account(&chat, &crate::store::identities::Own::user("ann"), 100), "a session left behind in the earlier call");
        let mut joined = vec![message(12, "call_joined", "Ann", 104)];
        joined.extend(chat.iter().cloned());
        assert!(stopped_by_the_account(&joined, &crate::store::identities::Own::user("ann"), 100), "answered on another device");
        let mut left = vec![message(13, "call_left", "Ann", 110)];
        left.extend(joined[1..].iter().cloned());
        assert!(stopped_by_the_account(&left, &crate::store::identities::Own::user("ann"), 100), "answered there and left again");
        let busy = [message(30, "", "Ben", 120), message(29, "", "Cy", 119)];
        assert!(stopped_by_the_account(&busy, &crate::store::identities::Own::user("ann"), 100), "the newest messages do not reach the call's start");
        assert!(!stopped_by_the_account(&chat[..1], &crate::store::identities::Own::user("ann"), 100), "the call's start alone reaches it");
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
}
