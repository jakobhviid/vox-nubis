//! The conversation list: kept by token, updated from full and incremental lists, in the order the app shows.
//!
//! Order: favourites first, then by last activity, newest first, as Talk's web app has it; archived conversations
//! apart, in the same order. An incremental list (`modifiedSince`) misses conversations the account left or was
//! removed from, so a full list replaces the known set now and then ([`ConversationList::needs_full_refresh`]).

use std::collections::HashMap;
use talk_api::conversations::{Conversation, ConversationList as Fetched};

/// How often a full list replaces incremental ones, in seconds.
pub const FULL_REFRESH_EVERY: i64 = 300;

#[derive(Clone, Debug, Default)]
pub struct ConversationList {
    by_token: HashMap<String, Conversation>,
    modified_before: Option<i64>,
    talk_hash: Option<String>,
    last_full: Option<i64>,
}

/// What a list changed, beyond the conversations themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListChanges {
    /// The capabilities changed on the server: fetch them again.
    pub capabilities_changed: bool,
    /// Conversations gone (left, removed, deleted), by token.
    pub removed: Vec<String>,
}

impl ConversationList {
    /// The `modified_since` for the next list, or `None` when a full one is due.
    pub fn next_since(&self, now: i64) -> Option<i64> {
        if self.needs_full_refresh(now) {
            None
        } else {
            self.modified_before
        }
    }

    /// The next list is a full one (after leaving a conversation, say, which an incremental list would miss).
    pub fn force_full_refresh(&mut self) {
        self.last_full = None;
    }

    pub fn needs_full_refresh(&self, now: i64) -> bool {
        self.last_full.is_none_or(|last| now - last >= FULL_REFRESH_EVERY)
    }

    /// Applies a list fetched with `since` (`None`: a full list, which replaces the set).
    pub fn apply(&mut self, fetched: Fetched, since: Option<i64>, now: i64) -> ListChanges {
        let mut changes = ListChanges::default();
        if let Some(hash) = &fetched.talk_hash {
            changes.capabilities_changed = self.talk_hash.as_ref().is_some_and(|known| known != hash);
            self.talk_hash = Some(hash.clone());
        }
        if since.is_none() {
            let fresh: HashMap<String, Conversation> =
                fetched.conversations.into_iter().map(|conversation| (conversation.token.clone(), conversation)).collect();
            changes.removed = self.by_token.keys().filter(|token| !fresh.contains_key(*token)).cloned().collect();
            changes.removed.sort();
            self.by_token = fresh;
            self.last_full = Some(now);
        } else {
            for conversation in fetched.conversations {
                self.by_token.insert(conversation.token.clone(), conversation);
            }
        }
        self.modified_before = fetched.modified_before.or(self.modified_before);
        changes
    }

    /// Replaces one conversation (after marking it read, say).
    pub fn upsert(&mut self, conversation: Conversation) {
        self.by_token.insert(conversation.token.clone(), conversation);
    }

    pub fn remove(&mut self, token: &str) -> Option<Conversation> {
        self.by_token.remove(token)
    }

    pub fn get(&self, token: &str) -> Option<&Conversation> {
        self.by_token.get(token)
    }

    /// Every conversation, archived or not, in no order.
    pub fn all(&self) -> impl Iterator<Item = &Conversation> {
        self.by_token.values()
    }

    /// The list as shown: not archived, favourites first, then newest activity first.
    pub fn ordered(&self) -> Vec<&Conversation> {
        self.sorted(false)
    }

    pub fn archived(&self) -> Vec<&Conversation> {
        self.sorted(true)
    }

    fn sorted(&self, archived: bool) -> Vec<&Conversation> {
        let mut list: Vec<&Conversation> = self.by_token.values().filter(|conversation| conversation.is_archived == archived).collect();
        list.sort_by(|left, right| {
            right
                .is_favorite
                .cmp(&left.is_favorite)
                .then(right.last_activity.cmp(&left.last_activity))
                .then(left.display_name.cmp(&right.display_name))
        });
        list
    }

    /// Unread messages across the list, for a badge.
    pub fn unread_total(&self) -> u32 {
        self.by_token.values().filter(|conversation| !conversation.is_archived).map(|conversation| conversation.unread_messages).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(token: &str, activity: i64, favorite: bool) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3,
            "lastActivity": activity, "isFavorite": favorite, "unreadMessages": 1
        }))
        .unwrap()
    }

    fn fetched(conversations: Vec<Conversation>, hash: &str) -> Fetched {
        Fetched { conversations, talk_hash: Some(hash.into()), modified_before: Some(1000) }
    }

    #[test]
    fn favourites_first_then_newest() {
        let mut list = ConversationList::default();
        list.apply(fetched(vec![conversation("old", 1, false), conversation("new", 9, false), conversation("fav", 0, true)], "h"), None, 0);
        let order: Vec<&str> = list.ordered().iter().map(|conversation| conversation.token.as_str()).collect();
        assert_eq!(order, vec!["fav", "new", "old"]);
        assert_eq!(list.unread_total(), 3);
    }

    #[test]
    fn a_full_list_removes_what_is_gone_and_incremental_ones_add() {
        let mut list = ConversationList::default();
        list.apply(fetched(vec![conversation("a", 1, false), conversation("b", 1, false)], "h"), None, 0);
        assert_eq!(list.next_since(10), Some(1000));
        let changes = list.apply(fetched(vec![conversation("c", 2, false)], "h"), Some(1000), 10);
        assert!(changes.removed.is_empty() && list.get("c").is_some());
        assert!(list.next_since(FULL_REFRESH_EVERY).is_none());
        let changes = list.apply(fetched(vec![conversation("a", 3, false)], "h2"), None, FULL_REFRESH_EVERY);
        assert_eq!(changes.removed, vec!["b".to_string(), "c".to_string()]);
        assert!(changes.capabilities_changed);
    }
}
