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

/// The orders the conversation list can be in (SPEC.md, "The conversation list"); favourites come first in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    LatestActivity,
    OldestActivity,
    Name,
    /// Unread first, those that mention the account before the rest, then by latest activity.
    UnreadFirst,
    /// The person's own order, by dragging.
    Manual,
}

impl SortOrder {
    pub const ALL: [SortOrder; 5] = [Self::LatestActivity, Self::OldestActivity, Self::Name, Self::UnreadFirst, Self::Manual];

    /// Its name in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::LatestActivity => "latest",
            Self::OldestActivity => "oldest",
            Self::Name => "name",
            Self::UnreadFirst => "unread",
            Self::Manual => "manual",
        }
    }

    /// From its name in the settings; the default for anything else.
    pub fn parse(key: &str) -> Self {
        Self::ALL.into_iter().find(|order| order.key() == key).unwrap_or_default()
    }
}

/// The last message in one line, as the conversation list shows it under the name: "You: ..." for the account's own,
/// "Name: ..." for someone else's in a group, the text alone in a one-to-one; a system message names people without
/// the `@` of a mention, and a call's start, end or miss begins with a telephone.
pub fn last_message_preview(conversation: &Conversation, own_user: &str) -> String {
    use talk_api::conversations::ConversationType;
    let Some(message) = conversation.last_message.as_ref() else { return String::new() };
    let one_line = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    if message.is_system() {
        let text = one_line(talk_api::rich::names_text(&message.message, &message.message_parameters));
        return if message.system_message.starts_with("call_") { format!("\u{1F4DE} {text}") } else { text };
    }
    let text = one_line(talk_api::rich::plain_text(&message.message, &message.message_parameters));
    if message.actor_id == own_user && message.actor_type == talk_api::chat::ActorType::Users {
        format!("You: {text}")
    } else if conversation.kind == ConversationType::OneToOne || message.actor_display_name.is_empty() {
        text
    } else {
        format!("{}: {text}", message.actor_display_name)
    }
}

/// An unread count in words, for a badge's accessible label: "1 unread message", "4 unread messages, mentioned".
pub fn unread_words(count: u32, mentioned: bool) -> String {
    let words = if count == 1 { "1 unread message".to_string() } else { format!("{count} unread messages") };
    if mentioned { format!("{words}, mentioned") } else { words }
}

/// What a screen reader says for a conversation's row, in the order the eye reads it: "Carol, 08:56: can you check
/// the notes. 4 unread messages, mentioned. A call is on". `time` and `preview` as the row shows them.
pub fn row_label(name: &str, time: &str, preview: &str, unread: u32, mentioned: bool, has_call: bool) -> String {
    let mut label = name.to_string();
    if !time.is_empty() {
        label.push_str(&format!(", {time}"));
    }
    if !preview.is_empty() {
        label.push_str(&format!(": {preview}"));
    }
    if unread > 0 {
        label.push_str(&format!(". {}", unread_words(unread, mentioned)));
    }
    if has_call {
        label.push_str(". A call is on");
    }
    label
}

/// The manual order after moving `moved` to just before `before` (or to the end), given the order shown: what is
/// shown becomes the manual order, with the move applied.
pub fn move_in_order(shown: &[String], moved: &str, before: Option<&str>) -> Vec<String> {
    // Dropped on itself: nothing moves.
    if before == Some(moved) {
        return shown.to_vec();
    }
    let mut order: Vec<String> = shown.iter().filter(|token| *token != moved).cloned().collect();
    let at = before.and_then(|before| order.iter().position(|token| token == before)).unwrap_or(order.len());
    order.insert(at, moved.to_string());
    order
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
        self.sorted_by(archived, SortOrder::LatestActivity, &[])
    }

    /// The conversations not archived, in a chosen order; favourites first in every order. `manual` is the
    /// person's own order, by token, for [`SortOrder::Manual`].
    pub fn ordered_by(&self, order: SortOrder, manual: &[String]) -> Vec<&Conversation> {
        self.sorted_by(false, order, manual)
    }

    fn sorted_by(&self, archived: bool, order: SortOrder, manual: &[String]) -> Vec<&Conversation> {
        let mut list: Vec<&Conversation> = self.by_token.values().filter(|conversation| conversation.is_archived == archived).collect();
        let place = |conversation: &Conversation| manual.iter().position(|token| *token == conversation.token);
        let by_name = |left: &&Conversation, right: &&Conversation| left.display_name.to_lowercase().cmp(&right.display_name.to_lowercase());
        list.sort_by(|left, right| {
            let then = match order {
                SortOrder::LatestActivity => right.last_activity.cmp(&left.last_activity),
                SortOrder::OldestActivity => left.last_activity.cmp(&right.last_activity),
                SortOrder::Name => by_name(left, right),
                SortOrder::UnreadFirst => (right.unread_messages > 0)
                    .cmp(&(left.unread_messages > 0))
                    .then(right.unread_mention.cmp(&left.unread_mention))
                    .then(right.last_activity.cmp(&left.last_activity)),
                // Those not placed yet (new ones) first, newest first, so a new conversation is not buried.
                SortOrder::Manual => match (place(left), place(right)) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    (None, Some(_)) => std::cmp::Ordering::Less,
                    (Some(_), None) => std::cmp::Ordering::Greater,
                    (None, None) => right.last_activity.cmp(&left.last_activity),
                },
            };
            right.is_favorite.cmp(&left.is_favorite).then(then).then_with(|| by_name(left, right))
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
    fn rows_and_badges_read_as_words() {
        assert_eq!(unread_words(1, false), "1 unread message");
        assert_eq!(unread_words(4, true), "4 unread messages, mentioned");
        assert_eq!(row_label("Carol", "08:56", "can you check", 4, false, false), "Carol, 08:56: can you check. 4 unread messages");
        assert_eq!(row_label("Design", "", "", 0, false, true), "Design. A call is on");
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
    fn every_order_keeps_favourites_first() {
        let mut list = ConversationList::default();
        let mut quiet = conversation("Bravo", 5, false);
        quiet.unread_messages = 0;
        list.apply(fetched(vec![conversation("alpha", 1, false), quiet, conversation("charlie", 9, false), conversation("fav", 0, true)], "h"), None, 0);
        let order = |sort: SortOrder, manual: &[String]| -> Vec<String> { list.ordered_by(sort, manual).iter().map(|conversation| conversation.token.clone()).collect() };
        assert_eq!(order(SortOrder::LatestActivity, &[]), ["fav", "charlie", "Bravo", "alpha"]);
        assert_eq!(order(SortOrder::OldestActivity, &[]), ["fav", "alpha", "Bravo", "charlie"]);
        assert_eq!(order(SortOrder::Name, &[]), ["fav", "alpha", "Bravo", "charlie"]);
        assert_eq!(order(SortOrder::UnreadFirst, &[]), ["fav", "charlie", "alpha", "Bravo"]);
        // Placed ones in the person's order; one not placed yet goes first.
        let manual = vec!["alpha".to_string(), "Bravo".to_string()];
        assert_eq!(order(SortOrder::Manual, &manual), ["fav", "charlie", "alpha", "Bravo"]);
    }

    #[test]
    fn the_last_message_reads_in_one_line() {
        let with = |message: serde_json::Value, kind: i64| -> Conversation {
            serde_json::from_value(serde_json::json!({
                "id": 1, "token": "t", "type": kind, "displayName": "Group", "participantType": 3, "lastActivity": 1,
                "lastMessage": message
            }))
            .unwrap()
        };
        let message = |actor: &str, name: &str, text: &str, system: &str| serde_json::json!({
            "id": 5, "token": "t", "actorType": "users", "actorId": actor, "actorDisplayName": name, "timestamp": 1,
            "message": text, "messageParameters": {"user1": {"type": "user", "id": "alice", "name": "Alice"}},
            "systemMessage": system, "messageType": if system.is_empty() { "comment" } else { "system" }
        });
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "Hello\nthere", ""), 2), "alice"), "Bob: Hello there");
        assert_eq!(last_message_preview(&with(message("alice", "Alice", "Mine", ""), 2), "alice"), "You: Mine");
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "Hi", ""), 1), "alice"), "Hi");
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "Call with {user1} ended", "call_ended"), 2), "alice"), "\u{1F4DE} Call with Alice ended");
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "{user1} joined", "user_added"), 2), "alice"), "Alice joined");
    }

    #[test]
    fn a_move_makes_the_shown_order_the_manual_one() {
        let shown: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(move_in_order(&shown, "d", Some("b")), ["a", "d", "b", "c"]);
        assert_eq!(move_in_order(&shown, "a", None), ["b", "c", "d", "a"]);
        assert_eq!(move_in_order(&shown, "b", Some("b")), ["a", "b", "c", "d"]);
        for order in SortOrder::ALL {
            assert_eq!(SortOrder::parse(order.key()), order);
        }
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
