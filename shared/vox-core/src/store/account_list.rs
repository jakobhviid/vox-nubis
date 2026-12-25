//! The conversation list as this client keeps it while the account runs: the server's lists, with what was done here
//! and has not reached a list yet. Pure: [`crate::driver`] fetches and feeds the answers in, and the apps read it.
//! The first part of the store ([`crate::store`]): its holds become per field pending values in stage 1
//! (docs/store.md, 3.3).
//!
//! **Rules.**
//! - One list is asked for at a time. Asked for while one is on its way (which may have left before a change), another
//!   follows once it is back.
//! - A change made here (marking read, a setting, a conversation made here) is held against lists asked for no later
//!   than it: such a list shows the conversation as the change left it. A conversation left or deleted here stays out
//!   of such a list. A list asked for later is the server's word.
//! - A read mark the open conversation set holds where a list was answered before the server took it: the row counts
//!   what the timeline has left unread, unless the list has something newer. Marks of conversations no longer open
//!   are dropped, as the server has them by then.
//! - The open conversation's row follows its timeline's newest message (Talk keeps some out of the list's last
//!   message, an unpin's notice), until the list has something newer.

use super::clock::Clock;
use crate::conversations::{follow_timeline, ConversationList, ListChanges};
use std::collections::HashMap;
use std::sync::Arc;
use talk_api::chat::Message;
use talk_api::conversations::{Conversation, ConversationList as Fetched};

/// A read marker the open conversation set: the marker, the messages from others the timeline still has unread after
/// it, and the newest message the timeline held then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadMark {
    pub marker: i64,
    pub left: u32,
    pub newest: i64,
}

impl ReadMark {
    /// Whether this mark knows better than the list: the server had not taken it, the list has nothing newer than
    /// the timeline had, and it counts more unread than the timeline.
    pub fn lowers(&self, conversation: &Conversation) -> bool {
        let last = conversation.last_message.as_ref().map(|message| message.id).unwrap_or(0);
        conversation.last_read_message < self.marker
            && last <= self.newest
            && (conversation.unread_messages > self.left || (self.left == 0 && conversation.unread_mention))
    }

    pub fn apply(&self, conversation: &mut Conversation) {
        conversation.unread_messages = self.left;
        if self.left == 0 {
            conversation.unread_mention = false;
        }
        conversation.last_read_message = self.marker;
    }
}

/// A list asked for: give it back with the answer ([`AccountList::answered`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// The account's request clock as it left, in ticks ([`Request::sent`]): lists asked for so far, this one
    /// included.
    pub number: u64,
    /// The `modified_since` to ask with; `None` for a full list.
    pub since: Option<i64>,
    /// When it was asked for, in seconds since the epoch.
    pub now: i64,
}

impl Request {
    /// The clock's reading as this list left.
    pub fn sent(&self) -> Clock {
        Clock::from_ticks(self.number)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AccountList {
    /// Shared with readers, copied only when changed while one holds it.
    list: Arc<ConversationList>,
    refreshing: bool,
    again: bool,
    /// The account's request clock: it ticks as each list leaves.
    clock: Clock,
    /// Conversations as changes made here left them, with the clock read then.
    changed_here: HashMap<String, (Clock, Conversation)>,
    /// Conversations left or deleted here, with the clock read then.
    gone_here: HashMap<String, Clock>,
    read_marks: HashMap<String, ReadMark>,
    /// The open conversation's thread replies not seen yet ([`AccountList::threads_unread`]): its row counts at least
    /// that many.
    thread_floors: HashMap<String, u32>,
    followed: HashMap<String, Message>,
    open: Option<String>,
}

impl AccountList {
    /// The list as it is now. Cheap: a shared snapshot that later changes do not touch.
    pub fn list(&self) -> Arc<ConversationList> {
        self.list.clone()
    }

    pub fn get(&self, token: &str) -> Option<&Conversation> {
        self.list.get(token)
    }

    fn list_mut(&mut self) -> &mut ConversationList {
        Arc::make_mut(&mut self.list)
    }

    /// Whether a list is on its way.
    pub fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    /// The account's request clock as it reads now.
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// A new sign-in: a list on its way for the last one no longer counts.
    pub fn signed_in(&mut self) {
        self.refreshing = false;
        self.again = false;
    }

    /// The next list is a full one (after leaving a conversation, say, which an incremental list would miss).
    pub fn force_full_refresh(&mut self) {
        self.list_mut().force_full_refresh();
    }

    /// The window came back into use: the next list is a full one when the last is a minute old
    /// ([`ConversationList::due_on_return`]). True when one is to be asked for.
    pub fn coming_back(&mut self, now: i64) -> bool {
        let due = self.list.due_on_return(now);
        if due {
            self.list_mut().force_full_refresh();
        }
        due
    }

    /// Asks for a list at `now` (seconds since the epoch). `None` while one is on its way: another follows it.
    pub fn request(&mut self, now: i64) -> Option<Request> {
        if self.refreshing {
            self.again = true;
            return None;
        }
        self.refreshing = true;
        let number = self.clock.tick().ticks();
        Some(Request { number, since: self.list.next_since(now), now })
    }

    /// The list asked for came back, answered or not. True when another was asked for meanwhile: ask again.
    pub fn back(&mut self) -> bool {
        self.refreshing = false;
        std::mem::take(&mut self.again)
    }

    /// Applies the answer to `request` ([`AccountList::back`] first), keeping what was done here since. The changes'
    /// `removed` leaves out what a change here brought back.
    pub fn answered(&mut self, request: Request, fetched: Fetched) -> ListChanges {
        let mut changes = self.list_mut().apply(fetched, request.since, request.now);
        self.keep_read_marks();
        self.keep_thread_floors();
        self.keep_changes_made_here(request.sent());
        changes.removed.retain(|token| self.list.get(token).is_none());
        changes
    }

    /// A conversation as a change made here left it (the server's answer): into the list, and held against lists asked
    /// for before it.
    pub fn hold_change(&mut self, conversation: Conversation) {
        let requested = self.clock.now();
        self.gone_here.remove(&conversation.token);
        self.changed_here.insert(conversation.token.clone(), (requested, conversation.clone()));
        self.list_mut().upsert(conversation);
    }

    /// A conversation the account is no longer in, left or deleted here: out of the list, and kept out of lists asked
    /// for before it went.
    pub fn gone(&mut self, token: &str) {
        let requested = self.clock.now();
        self.gone_here.insert(token.to_string(), requested);
        self.changed_here.remove(token);
        self.list_mut().remove(token);
    }

    /// Replaces a conversation without holding it (what the server said, in passing).
    pub fn upsert(&mut self, conversation: Conversation) {
        self.list_mut().upsert(conversation);
    }

    /// The conversation open in the app, whose read marks and newest message the list follows.
    pub fn set_open(&mut self, token: Option<&str>) {
        self.open = token.map(str::to_string);
    }

    pub fn open(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// The open conversation was marked read up to `mark`: its row counts what the timeline has left, at once and in
    /// lists answered before the server took the mark. A newer mark known already wins. True when the row changed.
    pub fn read(&mut self, token: &str, mark: ReadMark) -> bool {
        let mark = match self.read_marks.get(token) {
            Some(known) if known.marker > mark.marker => *known,
            _ => mark,
        };
        self.read_marks.insert(token.to_string(), mark);
        let before = self.list.get(token).map(|conversation| conversation.unread_messages);
        match self.list.get(token).cloned() {
            Some(mut conversation) if mark.lowers(&conversation) => {
                mark.apply(&mut conversation);
                self.list_mut().upsert(conversation);
                self.floor_threads(token);
                self.list.get(token).map(|conversation| conversation.unread_messages) != before
            }
            _ => false,
        }
    }

    /// The open conversation's threads hold `replies` new replies the person has not seen (`crate::threads`): its row
    /// counts at least that many while it is open, whatever the server counts. The timeline follows its newest message
    /// into the row without counting it, as a message at the foot is read at once; a reply folded into a summary off
    /// screen is not, and Talk's one read marker passes it as soon as a newer message is read. True when the row
    /// changed.
    pub fn threads_unread(&mut self, token: &str, replies: u32) -> bool {
        let before = if replies == 0 { self.thread_floors.remove(token) } else { self.thread_floors.insert(token.to_string(), replies) };
        // Fewer than it counted: the timeline's own count again, where it has one, as the replies seen are read.
        let fewer = before.is_some_and(|before| before > replies);
        let mark = self.read_marks.get(token).copied();
        if let (true, Some(mark), Some(mut conversation)) = (fewer, mark, self.list.get(token).cloned()) {
            let newest = conversation.last_message.as_ref().map_or(0, |message| message.id);
            let unread = mark.left.max(replies);
            if newest <= mark.newest && conversation.unread_messages > unread {
                conversation.unread_messages = unread;
                self.list_mut().upsert(conversation);
                return true;
            }
        }
        self.floor_threads(token)
    }

    /// The row raised to its threads' unseen replies, where it counts fewer. True when it changed.
    fn floor_threads(&mut self, token: &str) -> bool {
        let Some(&replies) = self.thread_floors.get(token) else { return false };
        let Some(mut conversation) = self.list.get(token).cloned() else { return false };
        if conversation.unread_messages >= replies {
            return false;
        }
        conversation.unread_messages = replies;
        self.list_mut().upsert(conversation);
        true
    }

    /// Only the open conversation's threads count: once it is left, the server's count is the row's again.
    fn keep_thread_floors(&mut self) {
        let open = self.open.clone();
        self.thread_floors.retain(|token, _| Some(token) == open.as_ref());
        if let Some(token) = open {
            self.floor_threads(&token);
        }
    }

    /// The person marked the conversation unread: its count is the server's again.
    pub fn forget_read_mark(&mut self, token: &str) {
        self.read_marks.remove(token);
    }

    /// The open conversation's newest message: its row's last message and place follow it. True when the row changed.
    pub fn timeline_newest(&mut self, token: &str, newest: &Message) -> bool {
        let Some(conversation) = self.list.get(token).and_then(|conversation| follow_timeline(conversation, newest)) else { return false };
        self.followed.insert(token.to_string(), newest.clone());
        self.list_mut().upsert(conversation);
        true
    }

    fn keep_changes_made_here(&mut self, request: Clock) {
        let held: Vec<Conversation> = self.changed_here.values().filter(|(at, _)| *at >= request).map(|(_, conversation)| conversation.clone()).collect();
        self.changed_here.retain(|_, (at, _)| *at >= request);
        for conversation in held {
            self.list_mut().upsert(conversation);
        }
        let gone: Vec<String> = self.gone_here.iter().filter(|(_, at)| **at >= request).map(|(token, _)| token.clone()).collect();
        self.gone_here.retain(|_, at| *at >= request);
        for token in gone {
            self.list_mut().remove(&token);
        }
    }

    fn keep_read_marks(&mut self) {
        let followed: Vec<(String, Message)> = self.followed.iter().map(|(token, message)| (token.clone(), message.clone())).collect();
        for (token, message) in followed {
            let conversation = self.list.get(&token).cloned();
            let newer = conversation.as_ref().is_none_or(|conversation| conversation.last_message.as_ref().is_some_and(|last| last.id > message.id));
            if newer {
                self.followed.remove(&token);
            } else if let Some(conversation) = conversation.and_then(|conversation| follow_timeline(&conversation, &message)) {
                self.list_mut().upsert(conversation);
            }
        }
        let open = self.open.clone();
        self.read_marks.retain(|token, _| Some(token) == open.as_ref());
        let Some((token, mark)) = self.read_marks.iter().next().map(|(token, mark)| (token.clone(), *mark)) else { return };
        let Some(mut conversation) = self.list.get(&token).cloned() else { return };
        if mark.lowers(&conversation) {
            mark.apply(&mut conversation);
            self.list_mut().upsert(conversation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(token: &str, unread: u32, last: i64) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": last,
            "unreadMessages": unread, "lastReadMessage": 0,
            "lastMessage": {"id": last, "token": token, "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob",
                "timestamp": last, "message": "Hi", "systemMessage": "", "messageType": "comment"}
        }))
        .unwrap()
    }

    fn full(conversations: Vec<Conversation>) -> Fetched {
        Fetched { conversations, talk_hash: Some("h".into()), modified_before: Some(100) }
    }

    #[test]
    fn one_list_at_a_time_and_another_after_it() {
        let mut list = AccountList::default();
        let first = list.request(10).unwrap();
        assert_eq!(first.number, 1);
        assert_eq!(first.since, None, "the first list is a full one");
        assert!(list.request(11).is_none());
        assert!(list.back(), "asked for meanwhile: ask again");
        assert!(!list.is_refreshing());
        list.answered(first, full(vec![conversation("a", 1, 5)]));
        let second = list.request(12).unwrap();
        assert_eq!((second.number, second.since), (2, Some(100)));
        assert!(!list.back());
    }

    #[test]
    fn a_change_made_here_holds_against_a_list_asked_for_before_it() {
        let mut list = AccountList::default();
        let request = list.request(10).unwrap();
        let mut read = conversation("a", 0, 5);
        read.is_favorite = true;
        list.hold_change(read);
        list.back();
        list.answered(request, full(vec![conversation("a", 3, 5)]));
        assert!(list.get("a").unwrap().is_favorite, "the list asked for before the change does not undo it");
        // A list asked for after it is the server's word.
        let later = list.request(20).unwrap();
        list.back();
        list.answered(later, full(vec![conversation("a", 3, 5)]));
        assert!(!list.get("a").unwrap().is_favorite);
    }

    #[test]
    fn a_conversation_left_here_stays_out_and_one_made_here_stays_in() {
        let mut list = AccountList::default();
        let first = list.request(0).unwrap();
        list.back();
        list.answered(first, full(vec![conversation("a", 0, 5), conversation("b", 0, 5)]));
        let request = list.request(10).unwrap();
        list.gone("a");
        list.hold_change(conversation("new", 0, 6));
        list.back();
        let changes = list.answered(request, full(vec![conversation("a", 0, 5), conversation("b", 0, 5)]));
        assert!(list.get("a").is_none());
        assert!(list.get("new").is_some());
        assert!(changes.removed.is_empty(), "the one made here is not gone: {changes:?}");
    }

    #[test]
    fn the_open_conversations_read_mark_holds_until_the_server_has_it() {
        let mut list = AccountList::default();
        let first = list.request(0).unwrap();
        list.back();
        list.answered(first, full(vec![conversation("a", 3, 5)]));
        list.set_open(Some("a"));
        assert!(list.read("a", ReadMark { marker: 5, left: 0, newest: 5 }));
        assert_eq!(list.get("a").unwrap().unread_messages, 0);
        // A list answered before the server took the mark still counts 3: the mark holds.
        let request = list.request(10).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("a", 3, 5)]));
        assert_eq!(list.get("a").unwrap().unread_messages, 0);
        // Something newer in the list: the server's count.
        let request = list.request(20).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("a", 4, 7)]));
        assert_eq!(list.get("a").unwrap().unread_messages, 4);
        // Closed, the mark is dropped at the next list.
        list.set_open(None);
        let request = list.request(30).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("a", 3, 5)]));
        assert_eq!(list.get("a").unwrap().unread_messages, 3);
    }

    #[test]
    fn the_row_follows_the_timeline_until_the_list_has_newer() {
        let mut list = AccountList::default();
        let first = list.request(0).unwrap();
        list.back();
        list.answered(first, full(vec![conversation("a", 0, 5)]));
        let mut newest = conversation("a", 0, 6).last_message.unwrap();
        newest.message = "Bob unpinned a message".into();
        assert!(list.timeline_newest("a", &newest));
        let request = list.request(10).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("a", 0, 5)]));
        assert_eq!(list.get("a").unwrap().last_message.as_ref().unwrap().id, 6, "kept against an older list");
        let request = list.request(20).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("a", 0, 9)]));
        assert_eq!(list.get("a").unwrap().last_message.as_ref().unwrap().id, 9);
    }

    #[test]
    fn a_snapshot_does_not_change_under_its_reader() {
        let mut list = AccountList::default();
        let first = list.request(0).unwrap();
        list.back();
        list.answered(first, full(vec![conversation("a", 0, 5)]));
        let snapshot = list.list();
        list.gone("a");
        assert!(snapshot.get("a").is_some());
        assert!(list.get("a").is_none());
    }

    #[test]
    fn a_threads_unseen_replies_count_in_its_row() {
        let mut list = AccountList::default();
        let request = list.request(10).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("t", 0, 20)]));
        assert!(list.threads_unread("t", 1), "a reply folded off screen counts");
        assert_eq!(list.get("t").unwrap().unread_messages, 1);
        assert!(!list.threads_unread("t", 1), "already counted");
        // A newer message read moves Talk's one marker past the reply: the row still counts it.
        list.set_open(Some("t"));
        list.read("t", ReadMark { marker: 25, left: 0, newest: 25 });
        assert_eq!(list.get("t").unwrap().unread_messages, 1);
        let request = list.request(20).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("t", 0, 25)]));
        assert_eq!(list.get("t").unwrap().unread_messages, 1, "a list from the server does not lower it either");
        // Seen: the timeline's count again, at once.
        assert!(list.threads_unread("t", 0));
        assert_eq!(list.get("t").unwrap().unread_messages, 0);
        let request = list.request(30).unwrap();
        list.back();
        list.answered(request, full(vec![conversation("t", 0, 25)]));
        assert_eq!(list.get("t").unwrap().unread_messages, 0);
        assert!(!list.threads_unread("gone", 2));
    }
}
