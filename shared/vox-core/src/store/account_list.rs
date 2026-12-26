//! The conversation list as this client keeps it while the account runs: the server's conversations, with what was
//! done here and has not reached the server's answers yet over them. Pure: [`crate::driver`] fetches and feeds the
//! answers in, and the apps read it. The first part of the store ([`crate::store`]).
//!
//! **What shows is worked out, never patched in place** (docs/store.md, 2.4): for each conversation, the server's
//! snapshot (the newest of the lists, the conversation fetched alone, a write's answer), then the open timeline's
//! newest message, then the intents' pending fields ([`crate::store::pending::Attendee`]), then the open
//! conversation's read mark, then its threads' unseen replies. A change to any of them works that conversation out
//! again, so none of them can drop another (docs/store.md, F2).
//!
//! **Rules.**
//! - One list is asked for at a time. Asked for while one is on its way (which may have left before a change), another
//!   follows once it is back.
//! - Every request that fetches or changes the account's state ticks the request clock as it leaves; an answer is
//!   taken with the reading its request left at. A conversation fetched alone, or in a write's answer, is the server's
//!   word against lists that left before it: such a list keeps the newer snapshot.
//! - A field an intent changed shows the intent's value until a fetch that left after the intent finished
//!   ([`crate::store::pending`]): a list asked for while a favourite is on its way never takes the star back
//!   (docs/store.md, F1).
//! - A conversation left or deleted here stays out of lists that left before it went; one made here stays in them.
//! - A read mark the open conversation set holds where a list was answered before the server took it: the row counts
//!   what the timeline has left unread, unless the list has something newer. Marks of conversations no longer open
//!   are dropped, as the server has them by then.
//! - The open conversation's row follows its timeline's newest message (Talk keeps some out of the list's last
//!   message, an unpin's notice), until the list has something newer.

use super::clock::Clock;
use super::intents::Intent;
use super::pending::Attendee;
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
    /// The account's request clock as it left, in ticks ([`Request::sent`]).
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
    /// The server's conversations as fetched, with the list's cursor.
    server: ConversationList,
    /// What shows: worked out from the rest on every change. Shared with readers, copied only when changed while one
    /// holds it.
    shown: Arc<ConversationList>,
    refreshing: bool,
    again: bool,
    /// The account's request clock: it ticks as each request leaves.
    clock: Clock,
    /// Conversations fetched alone or answered by a write, with the reading their request left at (an answer's: as it
    /// was applied): kept against lists that left before.
    held: HashMap<String, (Clock, Conversation)>,
    /// Conversations left or deleted here, with the clock read as the leave was answered.
    gone_here: HashMap<String, Clock>,
    /// The intents' pending fields, by conversation.
    pending: HashMap<String, Attendee>,
    read_marks: HashMap<String, ReadMark>,
    /// The open conversation's thread replies not seen yet ([`AccountList::threads_unread`]): its row counts at least
    /// that many.
    thread_floors: HashMap<String, u32>,
    followed: HashMap<String, Message>,
    open: Option<String>,
}

impl AccountList {
    /// The list as it shows now. Cheap: a shared snapshot that later changes do not touch.
    pub fn list(&self) -> Arc<ConversationList> {
        self.shown.clone()
    }

    /// A conversation as it shows.
    pub fn get(&self, token: &str) -> Option<&Conversation> {
        self.shown.get(token)
    }

    /// A conversation as the server last said, without what was done here over it.
    pub fn server(&self, token: &str) -> Option<&Conversation> {
        self.server.get(token)
    }

    /// Whether a list is on its way.
    pub fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    /// The account's request clock as it reads now.
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// A request other than a list leaves (a conversation fetched alone, an intent): its reading of the clock.
    pub fn tick(&mut self) -> Clock {
        self.clock.tick()
    }

    /// Every conversation as the server last said, without what was done here over it: what the cached list keeps
    /// (`files::AccountFiles::keep_list`).
    pub fn server_conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.server.all()
    }

    /// The list a start without the server shows (docs/store.md, 6.5): the conversations kept as the server last
    /// listed them, taken as a snapshot older than any request, so the first list replaces them whole. Only into an
    /// empty list: false where it already holds something.
    pub fn restore(&mut self, conversations: Vec<Conversation>) -> bool {
        if self.server.all().next().is_some() || conversations.is_empty() {
            return false;
        }
        for conversation in conversations {
            self.server.upsert(conversation);
        }
        self.server.force_full_refresh();
        self.work_out_all();
        true
    }

    /// A new sign-in: a list on its way for the last one no longer counts.
    pub fn signed_in(&mut self) {
        self.refreshing = false;
        self.again = false;
    }

    /// The next list is a full one (after leaving a conversation, say, which an incremental list would miss).
    pub fn force_full_refresh(&mut self) {
        self.server.force_full_refresh();
    }

    /// The window came back into use: the next list is a full one when the last is a minute old
    /// ([`ConversationList::due_on_return`]). True when one is to be asked for.
    pub fn coming_back(&mut self, now: i64) -> bool {
        let due = self.server.due_on_return(now);
        if due {
            self.server.force_full_refresh();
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
        Some(Request { number, since: self.server.next_since(now), now })
    }

    /// The list asked for came back, answered or not. True when another was asked for meanwhile: ask again.
    pub fn back(&mut self) -> bool {
        self.refreshing = false;
        std::mem::take(&mut self.again)
    }

    /// Applies the answer to `request` ([`AccountList::back`] first), keeping what was done here since. The changes'
    /// `removed` leaves out what is still shown (a conversation made here).
    pub fn answered(&mut self, request: Request, fetched: Fetched) -> ListChanges {
        let sent = request.sent();
        let tokens: Vec<String> = fetched.conversations.iter().map(|conversation| conversation.token.clone()).collect();
        let mut changes = self.server.apply(fetched, request.since, request.now);
        // Snapshots newer than this list stay; older ones are the list's now.
        self.held.retain(|_, (at, _)| *at >= sent);
        for (_, conversation) in self.held.values() {
            self.server.upsert(conversation.clone());
        }
        self.gone_here.retain(|_, at| *at >= sent);
        for token in self.gone_here.keys() {
            self.server.remove(token);
        }
        for token in tokens {
            if let (Some(attendee), Some(conversation)) = (self.pending.get_mut(&token), self.server.get(&token)) {
                attendee.fetched(conversation, sent);
            }
        }
        self.pending.retain(|_, attendee| !attendee.is_empty());
        let server = &self.server;
        self.followed.retain(|token, message| {
            server.get(token).is_some_and(|conversation| conversation.last_message.as_ref().is_none_or(|last| last.id <= message.id))
        });
        let open = self.open.clone();
        self.read_marks.retain(|token, _| Some(token) == open.as_ref());
        self.thread_floors.retain(|token, _| Some(token) == open.as_ref());
        self.work_out_all();
        changes.removed.retain(|token| self.shown.get(token).is_none());
        changes
    }

    /// A conversation fetched alone by a request that left at `sent`: `Some`, the server's snapshot, unless one
    /// newer is held; `None`, it is gone (the server answered 404: deleted, or the account removed). True when what
    /// shows changed.
    pub fn fetched_alone(&mut self, token: &str, sent: Clock, conversation: Option<Conversation>) -> bool {
        match conversation {
            Some(conversation) => self.take_snapshot(conversation, sent),
            None => {
                self.server.remove(token);
                self.held.remove(token);
                self.pending.remove(token);
                self.work_out(token)
            }
        }
    }

    /// A conversation a write answered with, outside the intents (a room setting in the details, a conversation
    /// made or opened from a link): the server's snapshot as of now. True when what shows changed.
    pub fn answer(&mut self, conversation: Conversation) -> bool {
        let now = self.clock.now();
        self.take_snapshot(conversation, now)
    }

    fn take_snapshot(&mut self, conversation: Conversation, at: Clock) -> bool {
        let token = conversation.token.clone();
        if self.held.get(&token).is_some_and(|(held, _)| *held > at) {
            return false;
        }
        if self.gone_here.get(&token).is_some_and(|gone| *gone < at) {
            self.gone_here.remove(&token);
        }
        if let Some(attendee) = self.pending.get_mut(&token) {
            attendee.fetched(&conversation, at);
            if attendee.is_empty() {
                self.pending.remove(&token);
            }
        }
        self.server.upsert(conversation.clone());
        self.held.insert(token.clone(), (at, conversation));
        self.work_out(&token)
    }

    // The intents.

    /// An intent is queued: the fields it shows at once show, waiting. True when what shows changed.
    pub fn change(&mut self, intent: &Intent) -> bool {
        let Some(token) = intent.action.conversation().map(|key| key.token.clone()) else { return false };
        let values = intent.action.pending();
        if values.is_empty() {
            return false;
        }
        let fetched = self.held.get(&token).map_or(Clock::START, |(at, _)| *at);
        let server = self.server.get(&token).cloned();
        self.pending.entry(token.clone()).or_default().change(intent.id, values, server.as_ref(), fetched);
        self.work_out(&token)
    }

    /// The intent's request left at `sent`.
    pub fn intent_sent(&mut self, intent: &Intent, sent: Clock) {
        if let Some(attendee) = intent.action.conversation().and_then(|key| self.pending.get_mut(&key.token)) {
            attendee.sent(intent.id, sent);
        }
    }

    /// The intent sent at `sent` was answered, with the conversation where the answer carries it: that is the
    /// server's snapshot as the answer is applied. Its pending fields go where the answer has them, and stay until a
    /// later fetch where it does not. The reading the answer was applied at.
    pub fn intent_answered(&mut self, intent: &Intent, sent: Clock, answer: Option<Conversation>) -> Clock {
        let finished = self.clock.now();
        if let Some(token) = intent.action.conversation().map(|key| key.token.clone()) {
            if let Some(attendee) = self.pending.get_mut(&token) {
                attendee.answered(intent.id, sent, finished, answer.as_ref());
                if attendee.is_empty() {
                    self.pending.remove(&token);
                }
            }
        }
        match answer {
            Some(conversation) => {
                self.take_snapshot(conversation, finished);
            }
            None => {
                if let Some(token) = intent.action.conversation().map(|key| key.token.clone()) {
                    self.work_out(&token);
                }
            }
        }
        finished
    }

    /// The intent was refused or failed: its pending fields go, and the server's values show again.
    pub fn intent_failed(&mut self, intent: &Intent) -> bool {
        let Some(token) = intent.action.conversation().map(|key| key.token.clone()) else { return false };
        if let Some(attendee) = self.pending.get_mut(&token) {
            attendee.failed(intent.id);
            if attendee.is_empty() {
                self.pending.remove(&token);
            }
        }
        self.work_out(&token)
    }

    /// A conversation the account is no longer in, left or deleted here: out of the list, and kept out of lists asked
    /// for before it went.
    pub fn gone(&mut self, token: &str) {
        let now = self.clock.now();
        self.gone_here.insert(token.to_string(), now);
        self.held.remove(token);
        self.pending.remove(token);
        self.server.remove(token);
        self.work_out(token);
    }

    /// Whether an intent's field is pending on the conversation.
    pub fn pending(&self, token: &str) -> Option<&Attendee> {
        self.pending.get(token)
    }

    // The open conversation.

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
        self.work_out(token)
    }

    /// The open conversation's threads hold `replies` new replies the person has not seen (`crate::threads`): its row
    /// counts at least that many while it is open, whatever the server counts. The timeline follows its newest message
    /// into the row without counting it, as a message at the foot is read at once; a reply folded into a summary off
    /// screen is not, and Talk's one read marker passes it as soon as a newer message is read. True when the row
    /// changed.
    pub fn threads_unread(&mut self, token: &str, replies: u32) -> bool {
        if replies == 0 {
            self.thread_floors.remove(token);
        } else {
            self.thread_floors.insert(token.to_string(), replies);
        }
        self.work_out(token)
    }

    /// The person marked the conversation unread: its count is the server's again.
    pub fn forget_read_mark(&mut self, token: &str) -> bool {
        self.read_marks.remove(token);
        self.work_out(token)
    }

    /// The open conversation's newest message: its row's last message and place follow it. True when the row changed.
    pub fn timeline_newest(&mut self, token: &str, newest: &Message) -> bool {
        let Some(conversation) = self.server.get(token) else { return false };
        if follow_timeline(conversation, newest).is_none() {
            return false;
        }
        self.followed.insert(token.to_string(), newest.clone());
        self.work_out(token)
    }

    // Working out what shows.

    /// The conversation as it shows: the server's snapshot with everything done here over it.
    fn worked_out(&self, token: &str) -> Option<Conversation> {
        let mut conversation = self.server.get(token)?.clone();
        if let Some(followed) = self.followed.get(token).and_then(|newest| follow_timeline(&conversation, newest)) {
            conversation = followed;
        }
        if let Some(attendee) = self.pending.get(token) {
            attendee.show(&mut conversation);
        }
        if let Some(mark) = self.read_marks.get(token).filter(|mark| mark.lowers(&conversation)) {
            mark.apply(&mut conversation);
        }
        if let Some(&replies) = self.thread_floors.get(token) {
            conversation.unread_messages = conversation.unread_messages.max(replies);
        }
        Some(conversation)
    }

    /// Works one conversation out again. True when what shows changed.
    fn work_out(&mut self, token: &str) -> bool {
        let worked = self.worked_out(token);
        if self.shown.get(token) == worked.as_ref() {
            return false;
        }
        let shown = Arc::make_mut(&mut self.shown);
        match worked {
            Some(conversation) => shown.upsert(conversation),
            None => {
                shown.remove(token);
            }
        }
        true
    }

    fn work_out_all(&mut self) {
        let mut shown = ConversationList::default();
        let tokens: Vec<String> = self.server.all().map(|conversation| conversation.token.clone()).collect();
        for token in tokens {
            if let Some(conversation) = self.worked_out(&token) {
                shown.upsert(conversation);
            }
        }
        self.shown = Arc::new(shown);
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

    use crate::store::intents::{Action, Gesture, IntentId, Origin};
    use crate::store::keys::AccountKey;

    fn intent(id: u64, action: Action) -> Intent {
        Intent { id: IntentId(id), origin: Origin::Person(Gesture::Menu), action }
    }

    fn key(token: &str) -> crate::store::ConversationKey {
        AccountKey::from_kept("ann@cloud.example.com").conversation(token)
    }

    /// A list with "a" in it, from a first full list.
    fn listed(conversations: Vec<Conversation>) -> AccountList {
        let mut list = AccountList::default();
        let first = list.request(0).unwrap();
        list.back();
        list.answered(first, full(conversations));
        list
    }

    #[test]
    fn a_list_sent_while_a_favourite_is_on_its_way_does_not_undo_it() {
        let mut list = listed(vec![conversation("a", 0, 5)]);
        let favourite = intent(1, Action::SetFavorite { conversation: key("a"), favorite: true });
        assert!(list.change(&favourite), "the star lights at once");
        let sent = list.tick();
        list.intent_sent(&favourite, sent);
        // A list leaves while the favourite is on its way, and the server answers it before it applied the favourite.
        let early = list.request(10).unwrap();
        list.back();
        list.answered(early, full(vec![conversation("a", 0, 5)]));
        assert!(list.get("a").unwrap().is_favorite, "a list sent while it was on its way does not undo it");
        // Talk's favourite answers no conversation; the list sent before the answer still does not undo it.
        list.intent_answered(&favourite, sent, None);
        list.answered(early, full(vec![conversation("a", 0, 5)]));
        assert!(list.get("a").unwrap().is_favorite, "docs/store.md, F1");
        assert!(!list.server("a").unwrap().is_favorite, "the server's snapshot underneath");
    }

    #[test]
    fn a_list_sent_after_the_favourite_finished_is_the_servers_word() {
        let mut list = listed(vec![conversation("a", 0, 5)]);
        let favourite = intent(1, Action::SetFavorite { conversation: key("a"), favorite: true });
        list.change(&favourite);
        let sent = list.tick();
        list.intent_sent(&favourite, sent);
        list.intent_answered(&favourite, sent, None);
        // Unfavourited on another device after it: the next list says so.
        let later = list.request(20).unwrap();
        list.back();
        list.answered(later, full(vec![conversation("a", 0, 5)]));
        assert!(!list.get("a").unwrap().is_favorite);
        assert!(list.pending("a").is_none());
    }

    #[test]
    fn a_setting_answered_keeps_the_rows_read_mark_and_thread_count() {
        let mut list = listed(vec![conversation("a", 3, 5)]);
        list.set_open(Some("a"));
        list.read("a", ReadMark { marker: 5, left: 0, newest: 5 });
        list.threads_unread("a", 1);
        assert_eq!(list.get("a").unwrap().unread_messages, 1, "the thread's reply, not the server's three");
        // The notifications set from the details: the answer is the conversation as the server has it, which has
        // not taken the read mark yet and counts three.
        let level = intent(1, Action::SetNotificationLevel { conversation: key("a"), level: talk_api::conversations::NotificationLevel::Always });
        list.change(&level);
        let sent = list.tick();
        list.intent_sent(&level, sent);
        let mut answer = conversation("a", 3, 5);
        answer.notification_level = 1;
        list.intent_answered(&level, sent, Some(answer));
        let shown = list.get("a").unwrap();
        assert_eq!((shown.notification_level, shown.unread_messages, shown.last_read_message), (1, 1, 5), "docs/store.md, F2");
        // A conversation fetched alone keeps them too.
        let sent = list.tick();
        list.fetched_alone("a", sent, Some(conversation("a", 3, 5)));
        assert_eq!(list.get("a").unwrap().unread_messages, 1);
        // So does an answer from outside the intents (a room setting).
        list.answer(conversation("a", 3, 5));
        assert_eq!(list.get("a").unwrap().unread_messages, 1);
    }

    #[test]
    fn a_conversation_left_here_stays_out_of_older_lists() {
        let mut list = listed(vec![conversation("a", 0, 5), conversation("b", 0, 5)]);
        let request = list.request(10).unwrap();
        list.gone("a");
        assert!(list.get("a").is_none(), "out at once");
        list.back();
        let changes = list.answered(request, full(vec![conversation("a", 0, 5), conversation("b", 0, 5)]));
        assert!(list.get("a").is_none(), "a full list that left before the leave keeps it out");
        assert!(changes.removed.is_empty() || changes.removed == ["a"], "{changes:?}");
        let later = list.request(400).unwrap();
        list.back();
        list.answered(later, full(vec![conversation("b", 0, 5)]));
        assert!(list.get("a").is_none());
    }

    #[test]
    fn a_conversation_made_here_stays_in_older_lists() {
        let mut list = listed(vec![conversation("a", 0, 5)]);
        let request = list.request(10).unwrap();
        let start = intent(1, Action::StartOneToOne { account: key("a").account, user_id: "bob".into() });
        let sent = list.tick();
        list.intent_sent(&start, sent);
        list.intent_answered(&start, sent, Some(conversation("new", 0, 6)));
        assert!(list.get("new").is_some(), "in at once");
        list.back();
        let changes = list.answered(request, full(vec![conversation("a", 0, 5)]));
        assert!(list.get("new").is_some(), "a full list that left before keeps it");
        assert!(changes.removed.is_empty(), "the one made here is not gone: {changes:?}");
    }

    #[test]
    fn a_refused_field_shows_the_server_value_again() {
        let mut list = listed(vec![conversation("a", 0, 5)]);
        let archive = intent(1, Action::SetArchived { conversation: key("a"), archived: true });
        list.change(&archive);
        assert!(list.get("a").unwrap().is_archived);
        list.intent_failed(&archive);
        assert!(!list.get("a").unwrap().is_archived);
        assert!(list.pending("a").is_none());
    }

    #[test]
    fn a_rows_mark_as_read_shows_at_once_until_the_server_has_it() {
        let mut list = listed(vec![conversation("a", 3, 5)]);
        let read = intent(1, Action::MarkRead { conversation: key("a"), up_to: 5 });
        list.change(&read);
        assert_eq!(list.get("a").unwrap().unread_messages, 0);
        let sent = list.tick();
        list.intent_sent(&read, sent);
        // Without federation-v1 the answer has no conversation: the row stays read against an older list.
        list.intent_answered(&read, sent, None);
        let early = Request { number: sent.ticks(), since: Some(100), now: 10 };
        list.answered(early, full(vec![conversation("a", 3, 5)]));
        assert_eq!(list.get("a").unwrap().unread_messages, 0);
        // A newer message in a later list: the server's count.
        let later = list.request(20).unwrap();
        list.back();
        list.answered(later, full(vec![conversation("a", 1, 7)]));
        assert_eq!(list.get("a").unwrap().unread_messages, 1);
    }

    #[test]
    fn a_conversation_fetched_alone_is_newer_than_a_list_that_left_before_it() {
        let mut list = listed(vec![conversation("a", 0, 5)]);
        let request = list.request(10).unwrap();
        let sent = list.tick();
        let mut fresh = conversation("a", 0, 5);
        fresh.is_archived = true;
        list.fetched_alone("a", sent, Some(fresh));
        list.back();
        list.answered(request, full(vec![conversation("a", 0, 5)]));
        assert!(list.get("a").unwrap().is_archived, "the list left before the fetch");
        // Gone on the server: the fetch answered 404.
        let sent = list.tick();
        assert!(list.fetched_alone("a", sent, None));
        assert!(list.get("a").is_none());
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
