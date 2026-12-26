//! Stale marks and the fetch planner (docs/store.md, 4): an event marks a conversation stale, and the account's driver
//! fetches it alone (`GET /room/{token}`), or one incremental list where many went stale at once, rather than wait for
//! the list's next poll.
//!
//! **What marks a conversation** (docs/store.md, 4.2; the driver makes each mark):
//! - **A refusal** fetches the conversation it was about, not the whole list (docs/store.md, F5); so does an answer
//!   that does not carry the conversation where its fields changed (Mark Unread without `federation-v1`, an agent's
//!   message).
//! - **The notifications' diff:** a notification added about a conversation (a message, a mention, an invitation, a
//!   call) or gone from the server (read, dismissed or joined on another device), after the first list. Client Push
//!   names nothing, so its notification event fetches the notifications alone, and their diff names the conversations.
//! - **A message from someone else in an archived conversation**, in the open timeline or the ring's chat: Talk
//!   unarchives as the message is posted, by the account's Unarchive on New Messages, and the store fetches what Talk
//!   decided rather than predict it (PRINCIPLES.md, 5). This is the archived lag (docs/store.md, 1.3).
//! - **A system message that changes the conversation** (`conversations::changes_conversation`: read-only, the lobby,
//!   a moderator, a call's start and end), in the open timeline or the ring's chat, so its composer, menus, call
//!   buttons and row follow at once in both apps.
//! - **A ring the server stopped,** for the row's call.
//!
//! **The planner.** Marks gather for [`GATHER`] (a quarter second) from the first, and are then fetched together; a
//! mark of the open conversation is due at once. Up to [`ROOMS_AT_MOST`] conversations due together are fetched alone;
//! more fetch one incremental list instead, which carries every conversation with activity or an attendee change
//! (Talk's `modifiedSince`). One fetch per conversation at a time; a mark made while one is on its way asks for another
//! after it, as the list's requests do. The planner never moves the timed polls (`updates`): a group message without a
//! mention and a conversation gone are heard no other way.

use super::keys::ConversationKey;
use crate::conversations::changes_conversation;
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};
use talk_api::chat::Message;
use talk_api::conversations::Conversation;

/// How long marks gather before they are fetched, from the first: a burst of events (a notifications list naming
/// several conversations, a page of messages) is one plan.
pub const GATHER: Duration = Duration::from_millis(250);

/// How many conversations due together are fetched alone at most; more fetch one incremental list instead.
pub const ROOMS_AT_MOST: usize = 4;

/// What is stale and what is being fetched.
#[derive(Clone, Debug, Default)]
pub struct Refresh {
    stale: BTreeSet<ConversationKey>,
    fetching: BTreeSet<ConversationKey>,
    again: BTreeSet<ConversationKey>,
    /// When the marks gathered so far are due.
    due: Option<Instant>,
    /// When the driver's timer for them fires, while one is set.
    timer: Option<Instant>,
    /// The newest message of each conversation's timeline already looked at ([`Refresh::arrived`]).
    looked: HashMap<ConversationKey, i64>,
}

/// What to fetch now ([`Refresh::plan`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Each fetched alone.
    pub rooms: Vec<ConversationKey>,
    /// An incremental list, for more than [`ROOMS_AT_MOST`] at once.
    pub list: bool,
    /// When to plan again: a timer to set, where none is set for then or sooner.
    pub wake: Option<Instant>,
}

impl Refresh {
    /// Marks a conversation stale at `now`: due a quarter second after the first mark gathered, or at once
    /// (`at_once`: the open conversation, which the person is looking at).
    pub fn mark(&mut self, conversation: ConversationKey, at_once: bool, now: Instant) {
        if self.fetching.contains(&conversation) {
            self.again.insert(conversation);
            return;
        }
        self.stale.insert(conversation);
        self.due_by(if at_once { now } else { now + GATHER });
    }

    fn due_by(&mut self, at: Instant) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// What to fetch at `now`: nothing before the marks are due, but the time to look again; then every stale one not
    /// on its way, alone while they are few, as one list where they are more.
    pub fn plan(&mut self, now: Instant) -> Plan {
        if self.stale.is_empty() {
            self.due = None;
            return Plan::default();
        }
        let due = self.due.unwrap_or(now);
        if due > now {
            let wake = self.timer.is_none_or(|timer| timer > due).then(|| {
                self.timer = Some(due);
                due
            });
            return Plan { wake, ..Plan::default() };
        }
        self.due = None;
        let due: Vec<ConversationKey> = std::mem::take(&mut self.stale).into_iter().collect();
        if due.len() > ROOMS_AT_MOST {
            return Plan { list: true, ..Plan::default() };
        }
        self.fetching.extend(due.iter().cloned());
        Plan { rooms: due, ..Plan::default() }
    }

    /// The driver's timer set for `at` fired.
    pub fn woke(&mut self, at: Instant) {
        if self.timer == Some(at) {
            self.timer = None;
        }
    }

    /// Whether anything is stale and not yet asked for.
    pub fn is_waiting(&self) -> bool {
        !self.stale.is_empty()
    }

    /// A conversation's fetch came back at `now`, answered or not. True when it was marked again meanwhile: it is due
    /// again at once, as its mark has waited for the fetch.
    pub fn back(&mut self, conversation: &ConversationKey, now: Instant) -> bool {
        self.fetching.remove(conversation);
        let again = self.again.remove(conversation);
        if again {
            self.stale.insert(conversation.clone());
            self.due_by(now);
        }
        again
    }

    /// Signed out or in again: nothing is stale, nothing on its way counts.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The timeline of `conversation` (as the list shows it, `listed`) holds `messages`: those newer than what was
    /// looked at last mark it stale where they change it ([`arrival_marks_stale`]), at `now`, at once where `at_once`
    /// (the open conversation). `own_user` is the account's user id. True when it was marked.
    pub fn arrived<'a>(&mut self, conversation: &ConversationKey, listed: Option<&Conversation>, messages: impl IntoIterator<Item = &'a Message>, own: &crate::store::identities::Own, at_once: bool, now: Instant) -> bool {
        let looked = self.looked.get(conversation).copied().unwrap_or(0);
        let new: Vec<&Message> = messages.into_iter().filter(|message| message.id > looked).collect();
        let Some(newest) = new.iter().map(|message| message.id).max() else { return false };
        self.looked.insert(conversation.clone(), newest);
        let stale = arrival_marks_stale(listed, &new, own);
        if stale {
            self.mark(conversation.clone(), at_once, now);
        }
        stale
    }
}

/// Whether messages newly in a conversation's timeline make the list's copy of it stale: a system message newer than
/// the list's last message that changes the conversation ([`changes_conversation`]; an older one the list has
/// already, so opening a conversation fetches nothing for it), or, while the list has it archived, a message from
/// someone else that the list does not have yet (Talk may have unarchived it as it was posted). One's own messages
/// never do: what the
/// person sends from the app unarchives through its own write (`AccountDriver::wrote`), and Talk never unarchives on
/// them.
pub fn arrival_marks_stale(listed: Option<&Conversation>, new: &[&Message], own: &crate::store::identities::Own) -> bool {
    let known = listed.and_then(|listed| listed.last_message.as_ref()).map_or(0, |last| last.id);
    if new.iter().any(|message| message.id > known && changes_conversation(&message.system_message)) {
        return true;
    }
    let Some(_) = listed.filter(|listed| listed.is_archived) else { return false };
    new.iter().any(|message| {
        let own = own.is_mine(message);
        message.id > known && message.system_message.is_empty() && !own
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::keys::AccountKey;

    fn key(token: &str) -> ConversationKey {
        AccountKey::from_kept("ann@cloud.example.com").conversation(token)
    }

    pub(crate) fn message(id: i64, actor: &str, system: &str) -> Message {
        serde_json::from_value(serde_json::json!({ "id": id, "token": "a", "actorType": "users", "actorId": actor, "actorDisplayName": actor,
            "timestamp": id, "message": "Hi", "systemMessage": system, "messageType": if system.is_empty() { "comment" } else { "system" } }))
        .unwrap()
    }

    fn archived(last: i64) -> Conversation {
        serde_json::from_value(serde_json::json!({ "id": 1, "token": "a", "type": 2, "displayName": "a", "participantType": 3,
            "lastActivity": last, "isArchived": true, "lastMessage": message(last, "ben", "") }))
        .unwrap()
    }

    /// Marks due at `now`, planned at once.
    fn due_now(refresh: &mut Refresh, now: Instant) -> Plan {
        refresh.plan(now + GATHER)
    }

    #[test]
    fn one_fetch_at_a_time_and_another_after_it() {
        let now = Instant::now();
        let mut refresh = Refresh::default();
        refresh.mark(key("a"), false, now);
        refresh.mark(key("a"), false, now);
        assert_eq!(due_now(&mut refresh, now).rooms, [key("a")]);
        assert_eq!(due_now(&mut refresh, now), Plan::default(), "on its way");
        refresh.mark(key("a"), false, now);
        assert_eq!(due_now(&mut refresh, now), Plan::default(), "marked again while on its way: after it");
        assert!(refresh.back(&key("a"), now));
        assert_eq!(refresh.plan(now).rooms, [key("a")], "due at once: its mark waited for the fetch");
        assert!(!refresh.back(&key("a"), now));
    }

    #[test]
    fn stale_marks_coalesce_within_a_quarter_second() {
        let start = Instant::now();
        let mut refresh = Refresh::default();
        refresh.mark(key("a"), false, start);
        let plan = refresh.plan(start);
        assert_eq!(plan, Plan { wake: Some(start + GATHER), ..Plan::default() }, "a timer for the quarter second");
        refresh.mark(key("b"), false, start + Duration::from_millis(200));
        let plan = refresh.plan(start + Duration::from_millis(200));
        assert_eq!(plan, Plan::default(), "the timer set already covers it, from the first mark");
        refresh.woke(start + GATHER);
        assert_eq!(refresh.plan(start + GATHER).rooms, [key("a"), key("b")], "fetched together");
        assert!(!refresh.is_waiting());
        assert_eq!(refresh.plan(start + GATHER * 4), Plan::default(), "nothing left");
    }

    #[test]
    fn the_open_conversation_is_fetched_at_once_with_what_gathered() {
        let start = Instant::now();
        let mut refresh = Refresh::default();
        refresh.mark(key("a"), false, start);
        assert!(refresh.plan(start).wake.is_some());
        let soon = start + Duration::from_millis(50);
        refresh.mark(key("open"), true, soon);
        assert_eq!(refresh.plan(soon).rooms, [key("a"), key("open")]);
        refresh.woke(start + GATHER);
        assert_eq!(refresh.plan(start + GATHER), Plan::default(), "the timer finds nothing left");
    }

    #[test]
    fn more_than_four_due_together_plan_one_list() {
        let now = Instant::now();
        let mut refresh = Refresh::default();
        for token in ["a", "b", "c", "d"] {
            refresh.mark(key(token), false, now);
        }
        assert_eq!(due_now(&mut refresh, now).rooms.len(), ROOMS_AT_MOST, "four alone");
        let mut refresh = Refresh::default();
        for token in ["a", "b", "c", "d", "e"] {
            refresh.mark(key(token), false, now);
        }
        let plan = due_now(&mut refresh, now);
        assert_eq!(plan, Plan { list: true, ..Plan::default() }, "five: one list, no room");
        assert!(!refresh.is_waiting());
        refresh.mark(key("a"), false, now);
        assert_eq!(due_now(&mut refresh, now).rooms, [key("a")], "nothing was left on its way");
    }

    #[test]
    fn what_marks_a_conversation_stale() {
        let listed = archived(5);
        let others = message(6, "ben", "");
        let own = message(7, "ann", "");
        assert!(arrival_marks_stale(Some(&listed), &[&others], &crate::store::identities::Own::user("ann")), "someone else wrote in an archived one");
        assert!(!arrival_marks_stale(Some(&listed), &[&own], &crate::store::identities::Own::user("ann")), "one's own message");
        assert!(!arrival_marks_stale(Some(&listed), &[&message(5, "ben", "")], &crate::store::identities::Own::user("ann")), "the list has it already");
        let mut open = archived(5);
        open.is_archived = false;
        assert!(!arrival_marks_stale(Some(&open), &[&others], &crate::store::identities::Own::user("ann")), "not archived");
        assert!(arrival_marks_stale(Some(&open), &[&message(8, "ben", "read_only")], &crate::store::identities::Own::user("ann")), "made read-only");
        assert!(!arrival_marks_stale(Some(&open), &[&message(4, "ben", "read_only")], &crate::store::identities::Own::user("ann")), "the list has it already");
        assert!(arrival_marks_stale(None, &[&message(8, "ben", "call_started")], &crate::store::identities::Own::user("ann")), "a call");
        assert!(!arrival_marks_stale(Some(&listed), &[&message(8, "ben", "reaction")], &crate::store::identities::Own::user("ann")), "a reaction is no message");
    }

    #[test]
    fn a_timeline_is_looked_at_once() {
        let mut refresh = Refresh::default();
        let listed = archived(5);
        let page = [message(5, "ben", ""), message(6, "ben", "")];
        let now = Instant::now();
        assert!(refresh.arrived(&key("a"), Some(&listed), &page, &crate::store::identities::Own::user("ann"), true, now));
        assert!(!refresh.arrived(&key("a"), Some(&listed), &page, &crate::store::identities::Own::user("ann"), true, now), "the same messages again mark nothing");
        assert_eq!(refresh.plan(now).rooms, [key("a")], "the open conversation, at once");
    }
}
