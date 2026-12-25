//! Stale marks and the fetch planner (docs/store.md, 4): an event marks a conversation stale, and the account's driver
//! fetches it alone (`GET /room/{token}`), rather than wait for the list's next poll.
//!
//! Stage 1 has the planner's smallest part and the events that need it now:
//! - **A refusal** fetches the conversation it was about, not the whole list (docs/store.md, F5).
//! - **A message from someone else in an archived conversation** marks it stale: Talk unarchives as the message is
//!   posted, by the account's Unarchive on New Messages, and the store fetches what Talk decided rather than predict it
//!   (PRINCIPLES.md, 5). This is the archived lag (docs/store.md, 1.3).
//! - **A system message that changes the conversation** (`conversations::changes_conversation`: read-only, the lobby,
//!   a moderator, a call) marks it stale, so its composer, menus and call buttons follow at once in both apps.
//!
//! One fetch per conversation at a time; a mark made while one is on its way asks for another after it, as the list's
//! requests do. The budget (a few conversations, then one list instead) and the quarter-second coalescing come with
//! stage 5, with the events that can mark many conversations at once.

use super::keys::ConversationKey;
use crate::conversations::changes_conversation;
use std::collections::{BTreeSet, HashMap};
use talk_api::chat::{ActorType, Message};
use talk_api::conversations::Conversation;

/// What is stale and what is being fetched.
#[derive(Clone, Debug, Default)]
pub struct Refresh {
    stale: BTreeSet<ConversationKey>,
    fetching: BTreeSet<ConversationKey>,
    again: BTreeSet<ConversationKey>,
    /// The newest message of each conversation's timeline already looked at ([`Refresh::arrived`]).
    looked: HashMap<ConversationKey, i64>,
}

impl Refresh {
    /// Marks a conversation stale.
    pub fn mark(&mut self, conversation: ConversationKey) {
        if self.fetching.contains(&conversation) {
            self.again.insert(conversation);
        } else {
            self.stale.insert(conversation);
        }
    }

    /// The conversations to fetch now: every stale one not already on its way.
    pub fn take(&mut self) -> Vec<ConversationKey> {
        let due: Vec<ConversationKey> = std::mem::take(&mut self.stale).into_iter().collect();
        self.fetching.extend(due.iter().cloned());
        due
    }

    /// A conversation's fetch came back, answered or not. True when it was marked again meanwhile: fetch it again.
    pub fn back(&mut self, conversation: &ConversationKey) -> bool {
        self.fetching.remove(conversation);
        let again = self.again.remove(conversation);
        if again {
            self.stale.insert(conversation.clone());
        }
        again
    }

    /// Signed out or in again: nothing is stale, nothing on its way counts.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The timeline of `conversation` (as the list shows it, `listed`) holds `messages`: those newer than what was
    /// looked at last mark it stale where they change it ([`arrival_marks_stale`]). `own_user` is the account's
    /// user id. True when it was marked.
    pub fn arrived<'a>(&mut self, conversation: &ConversationKey, listed: Option<&Conversation>, messages: impl IntoIterator<Item = &'a Message>, own_user: &str) -> bool {
        let looked = self.looked.get(conversation).copied().unwrap_or(0);
        let new: Vec<&Message> = messages.into_iter().filter(|message| message.id > looked).collect();
        let Some(newest) = new.iter().map(|message| message.id).max() else { return false };
        self.looked.insert(conversation.clone(), newest);
        let stale = arrival_marks_stale(listed, &new, own_user);
        if stale {
            self.mark(conversation.clone());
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
pub fn arrival_marks_stale(listed: Option<&Conversation>, new: &[&Message], own_user: &str) -> bool {
    let known = listed.and_then(|listed| listed.last_message.as_ref()).map_or(0, |last| last.id);
    if new.iter().any(|message| message.id > known && changes_conversation(&message.system_message)) {
        return true;
    }
    let Some(_) = listed.filter(|listed| listed.is_archived) else { return false };
    new.iter().any(|message| {
        let own = message.actor_type == ActorType::Users && message.actor_id == own_user;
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

    #[test]
    fn one_fetch_at_a_time_and_another_after_it() {
        let mut refresh = Refresh::default();
        refresh.mark(key("a"));
        refresh.mark(key("a"));
        assert_eq!(refresh.take(), [key("a")]);
        assert!(refresh.take().is_empty(), "on its way");
        refresh.mark(key("a"));
        assert!(refresh.take().is_empty(), "marked again while on its way: after it");
        assert!(refresh.back(&key("a")));
        assert_eq!(refresh.take(), [key("a")]);
        assert!(!refresh.back(&key("a")));
    }

    #[test]
    fn what_marks_a_conversation_stale() {
        let listed = archived(5);
        let others = message(6, "ben", "");
        let own = message(7, "ann", "");
        assert!(arrival_marks_stale(Some(&listed), &[&others], "ann"), "someone else wrote in an archived one");
        assert!(!arrival_marks_stale(Some(&listed), &[&own], "ann"), "one's own message");
        assert!(!arrival_marks_stale(Some(&listed), &[&message(5, "ben", "")], "ann"), "the list has it already");
        let mut open = archived(5);
        open.is_archived = false;
        assert!(!arrival_marks_stale(Some(&open), &[&others], "ann"), "not archived");
        assert!(arrival_marks_stale(Some(&open), &[&message(8, "ben", "read_only")], "ann"), "made read-only");
        assert!(!arrival_marks_stale(Some(&open), &[&message(4, "ben", "read_only")], "ann"), "the list has it already");
        assert!(arrival_marks_stale(None, &[&message(8, "ben", "call_started")], "ann"), "a call");
        assert!(!arrival_marks_stale(Some(&listed), &[&message(8, "ben", "reaction")], "ann"), "a reaction is no message");
    }

    #[test]
    fn a_timeline_is_looked_at_once() {
        let mut refresh = Refresh::default();
        let listed = archived(5);
        let page = [message(5, "ben", ""), message(6, "ben", "")];
        assert!(refresh.arrived(&key("a"), Some(&listed), &page, "ann"));
        assert!(!refresh.arrived(&key("a"), Some(&listed), &page, "ann"), "the same messages again mark nothing");
        assert_eq!(refresh.take(), [key("a")]);
    }
}
