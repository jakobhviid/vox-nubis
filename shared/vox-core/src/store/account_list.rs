//! The conversation list as this client keeps it while the account runs: the server's conversations, with what was
//! done here and has not reached the server's answers yet over them. Pure: [`crate::driver`] fetches and feeds the
//! answers in, and the apps read it. The first part of the store ([`crate::store`]).
//!
//! **What shows is worked out, never patched in place** (docs/store.md, 2.4): for each conversation, the server's
//! snapshot (the newest of the lists, the conversation fetched alone, a write's answer), then the open timeline's
//! newest message, then the intents' pending fields ([`crate::store::pending::Attendee`]), then the read rules
//! ([`crate::store::read`]): a read marker the server has not taken counts what the timeline has left, and the
//! threads' replies not seen that the marker passed count besides. A change to any of them works that conversation
//! out again, so none of them can drop another (docs/store.md, F2).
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
//! - A read marker an intent set holds where a list was answered before the server took it: the row counts what the
//!   timeline has left unread after it (nothing, for a conversation not open), unless the list has something newer.
//! - A read marker that rose in any snapshot is told ([`AccountList::take_rises`]): the notifications it settles leave
//!   the desktop (docs/store.md, 4.5), and the read state follows it ([`Reads::rose`]).
//! - The open conversation's row follows its timeline's newest message (Talk keeps some out of the list's last
//!   message, an unpin's notice), until the list has something newer.
//! - A federated pair's copy shows sensitive where another copy is (`store::pairs`, [`AccountList::set_paired_sensitive`]):
//!   one conversation, sensitive once. Its own flag stays the server's ([`AccountList::own_sensitive`]).

use super::clock::Clock;
use super::intents::{AttendeeField, FieldValue, Intent};
use super::pending::Attendee;
use super::read::Reads;
use crate::conversations::{follow_timeline, ConversationList, ListChanges};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use talk_api::chat::Message;
use talk_api::conversations::{Conversation, ConversationList as Fetched};

/// A read marker the server has not taken yet: the marker, the messages from others the timeline has unread after it,
/// and the newest message the timeline holds.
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
    /// The reading the last list that carried each conversation left at, or a full list without it: a conversation
    /// fetched alone by a request that left before is older than what the list said.
    listed: HashMap<String, Clock>,
    /// Conversations left or deleted here, with the clock read as the leave was answered.
    gone_here: HashMap<String, Clock>,
    /// The intents' pending fields, by conversation.
    pending: HashMap<String, Attendee>,
    /// Every conversation's read state (`store::read`).
    reads: Reads,
    /// Read markers that rose in the snapshots taken since the driver last asked ([`AccountList::take_rises`]).
    rises: Vec<(String, i64)>,
    followed: HashMap<String, Message>,
    open: Option<String>,
    /// Copies of a federated pair that show sensitive because another copy is (`AppStore`'s rule, docs/store.md 9).
    paired_sensitive: HashSet<String>,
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
        let markers: HashMap<String, i64> = tokens.iter().filter_map(|token| Some((token.clone(), self.server.get(token)?.last_read_message))).collect();
        let mut changes = self.server.apply(fetched, request.since, request.now);
        for token in tokens.iter().chain(&changes.removed) {
            self.listed.insert(token.clone(), sent);
        }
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
        // A marker that rose against the snapshot held before, once the snapshots newer than this list are back.
        let mut rises: Vec<(String, i64)> = markers
            .iter()
            .filter_map(|(token, before)| self.server.get(token).map(|conversation| conversation.last_read_message).filter(|after| after > before).map(|after| (token.clone(), after)))
            .collect();
        rises.sort();
        for (token, marker) in &rises {
            self.reads.rose(token, *marker);
        }
        changes.read_further = rises.clone();
        self.rises.extend(rises);
        self.work_out_all();
        changes.removed.retain(|token| self.shown.get(token).is_none());
        changes
    }

    /// The read markers that rose in the snapshots taken since the last call, by conversation: the notifications they
    /// settle leave the desktop (docs/store.md, 4.5).
    pub fn take_rises(&mut self) -> Vec<(String, i64)> {
        std::mem::take(&mut self.rises)
    }

    /// A conversation fetched alone by a request that left at `sent`: `Some`, the server's snapshot, unless one
    /// newer is held; `None`, it is gone (the server answered 404: deleted, or the account removed). Either is older
    /// than a list that left after it and carried the conversation (or, full, left it out), and changes nothing. True
    /// when what shows changed.
    pub fn fetched_alone(&mut self, token: &str, sent: Clock, conversation: Option<Conversation>) -> bool {
        if self.listed.get(token).is_some_and(|listed| *listed > sent) {
            return false;
        }
        match conversation {
            Some(conversation) => self.take_snapshot(conversation, sent),
            None => {
                self.server.remove(token);
                self.held.remove(token);
                self.pending.remove(token);
                self.reads.gone(token);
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
        let before = self.server.get(&token).map(|known| known.last_read_message);
        let marker = conversation.last_read_message;
        self.server.upsert(conversation.clone());
        self.held.insert(token.clone(), (at, conversation));
        if before.is_some_and(|before| marker > before) {
            self.reads.rose(&token, marker);
            self.rises.push((token.clone(), marker));
        }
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
        self.reads.gone(token);
        self.server.remove(token);
        self.work_out(token);
    }

    /// The copies of federated pairs that show sensitive because another copy of their pair is (`AppStore`, which
    /// works them out over every account). True when what shows changed.
    pub fn set_paired_sensitive(&mut self, tokens: HashSet<String>) -> bool {
        if tokens == self.paired_sensitive {
            return false;
        }
        let touched: Vec<String> = tokens.symmetric_difference(&self.paired_sensitive).cloned().collect();
        self.paired_sensitive = tokens;
        let mut changed = false;
        for token in touched {
            changed |= self.work_out(&token);
        }
        changed
    }

    /// Whether conversation `token` is sensitive by its own flag (the server's, or an intent's on its way), not by
    /// its pair's.
    pub fn own_sensitive(&self, token: &str) -> bool {
        if self.paired_sensitive.contains(token) {
            self.worked_out_own(token).is_some_and(|conversation| conversation.is_sensitive)
        } else {
            self.shown.get(token).is_some_and(|conversation| conversation.is_sensitive)
        }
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

    /// The read state of every conversation (`store::read`), to ask.
    pub fn reads(&self) -> &Reads {
        &self.reads
    }

    /// Changes one conversation's read state, and works its row out again: what `change` answers, and whether the
    /// row changed (its unread count, or its threads' unseen replies).
    pub fn read_state<R>(&mut self, token: &str, change: impl FnOnce(&mut Reads) -> R) -> (R, bool) {
        let replies = self.reads.replies(token);
        let answer = change(&mut self.reads);
        // The row's Threads count is the store's too (`Reads::replies`).
        let threads_changed = self.reads.replies(token) != replies;
        (answer, self.work_out(token) | threads_changed)
    }

    /// What the disk kept of the read state, at a start.
    pub fn restore_reads(&mut self, kept: HashMap<String, super::read::Kept>) {
        self.reads.restore(kept);
        self.work_out_all();
    }

    /// The person moved the marker by hand (Mark Unread, Mark Unread from Here, its Undo): a read marker an earlier
    /// intent set no longer holds over the server's count. True when the row changed.
    pub fn forget_read_mark(&mut self, token: &str) -> bool {
        if let Some(attendee) = self.pending.get_mut(token) {
            attendee.drop(AttendeeField::ReadMarker);
            if attendee.is_empty() {
                self.pending.remove(token);
            }
        }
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

    /// The conversation as it shows: [`AccountList::worked_out_own`], sensitive where its pair is.
    fn worked_out(&self, token: &str) -> Option<Conversation> {
        let mut conversation = self.worked_out_own(token)?;
        if self.paired_sensitive.contains(token) {
            conversation.is_sensitive = true;
        }
        Some(conversation)
    }

    /// The conversation as its own account has it: the server's snapshot with everything done here over it.
    fn worked_out_own(&self, token: &str) -> Option<Conversation> {
        let mut conversation = self.server.get(token)?.clone();
        if let Some(followed) = self.followed.get(token).and_then(|newest| follow_timeline(&conversation, newest)) {
            conversation = followed;
        }
        if let Some(attendee) = self.pending.get(token) {
            attendee.show(&mut conversation);
            // A read marker the server has not taken: the row counts what the timeline has left after it.
            if let Some(FieldValue::Marker(marker)) = attendee.pending(AttendeeField::ReadMarker).map(|pending| &pending.value) {
                let (left, newest) = self.reads.left_after(token, *marker).unwrap_or((0, *marker));
                let mark = ReadMark { marker: *marker, left, newest };
                if mark.lowers(&conversation) {
                    mark.apply(&mut conversation);
                }
            }
        }
        // The threads' replies not seen that the marker passed: Talk no longer counts them.
        conversation.unread_messages += self.reads.passed(token, conversation.last_read_message);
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

    fn by(actor: &str, id: i64, thread: Option<i64>) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "a", "actorType": "users", "actorId": actor, "timestamp": id, "messageType": "comment",
            "systemMessage": "", "message": "x", "threadId": thread.unwrap_or(id), "isThread": thread.is_some()
        }))
        .unwrap()
    }

    /// Bob's thread 2 with Carol's reply 3 folded into it, then Bob's 4 and 5; the account is Ann.
    fn timeline(newest: i64) -> crate::store::read::Held {
        use crate::rows::{Item, ThreadItem};
        let thread = ThreadItem {
            root: 2,
            root_actor: "bob".into(),
            title: "Plans".into(),
            replies: 1,
            last: None,
            held: vec![by("carol", 3, Some(2))],
            open: false,
            not_shown: 0,
            newest: 3,
            unread: 0,
        };
        let mut items = vec![Item::Message(Box::new(by("bob", 2, Some(2)))), Item::Thread(Box::new(thread))];
        items.extend((4..=newest).map(|id| Item::Message(Box::new(by("bob", id, None)))));
        crate::store::read::Held::of(&items, &crate::store::identities::Own::user("ann"), Some(newest))
    }

    /// The conversation open, its timeline held, the person having seen it at the foot and the mark queued and sent.
    fn read_at_foot(list: &mut AccountList, id: u64, newest: i64) -> (Intent, Clock) {
        list.read_state("a", |reads| reads.held("a", timeline(newest)));
        list.read_state("a", |reads| reads.saw("a", newest, &["m2", &format!("m{newest}")], true));
        let up_to = list.reads().to_send("a").expect("a marker to send");
        let read = Intent { id: IntentId(id), origin: Origin::Person(Gesture::Seen), action: Action::MarkRead { conversation: key("a"), up_to } };
        list.change(&read);
        let sent = list.tick();
        list.intent_sent(&read, sent);
        (read, sent)
    }

    #[test]
    fn the_rows_thread_count_survives_a_setting_change_and_a_newer_read() {
        let mut list = listed(vec![conversation("a", 3, 5)]);
        list.set_open(Some("a"));
        list.read_state("a", |reads| reads.open("a", 0));
        let (read, read_sent) = read_at_foot(&mut list, 1, 5);
        assert_eq!(list.get("a").unwrap().unread_messages, 1, "Carol's folded reply, not the server's three");
        // The notifications set from the details: the answer is the conversation as the server has it, which has
        // not taken the read mark yet and counts three.
        let level = intent(2, Action::SetNotificationLevel { conversation: key("a"), level: talk_api::conversations::NotificationLevel::Always });
        list.change(&level);
        let sent = list.tick();
        list.intent_sent(&level, sent);
        let mut answer = conversation("a", 3, 5);
        answer.notification_level = 1;
        list.intent_answered(&level, sent, Some(answer));
        let shown = list.get("a").unwrap();
        assert_eq!((shown.notification_level, shown.unread_messages, shown.last_read_message), (1, 1, 5), "docs/store.md, F2");
        // The mark answered, then the server's word on it: the reply still counts, Talk's marker past it.
        list.intent_answered(&read, read_sent, None);
        let sent = list.tick();
        let mut fetched = conversation("a", 0, 5);
        fetched.last_read_message = 5;
        list.fetched_alone("a", sent, Some(fetched.clone()));
        assert_eq!(list.get("a").unwrap().unread_messages, 1);
        list.answer(fetched);
        assert_eq!(list.get("a").unwrap().unread_messages, 1, "an answer from outside the intents keeps it too");
        // A newer message read at the foot: the reply still counts.
        let (read, sent) = read_at_foot(&mut list, 3, 7);
        list.intent_answered(&read, sent, None);
        assert_eq!(list.get("a").unwrap().unread_messages, 1);
        // Its summary seen: the server's count again.
        list.read_state("a", |reads| reads.saw("a", 2, &["t2"], false));
        assert_eq!(list.get("a").unwrap().unread_messages, 0);
    }

    #[test]
    fn the_threads_count_is_there_for_a_conversation_opened_before_its_window() {
        // The count is the store's, from the timeline as it is held, not a side effect of a view laying it out.
        let mut list = listed(vec![conversation("a", 1, 5)]);
        list.read_state("a", |reads| reads.open("a", 0));
        list.read_state("a", |reads| reads.held("a", timeline(5)));
        assert_eq!(list.reads().replies("a"), 1);
        assert_eq!(list.reads().reading("a").threads.len(), 1);
        // Closed, the count stays with the row.
        list.read_state("a", |reads| reads.close("a"));
        assert_eq!(list.reads().replies("a"), 1);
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
    fn a_conversation_fetched_alone_is_older_than_a_list_that_left_after_it() {
        // The interleaving test's seed 739: a conversation fetched alone, answered after a list that left later.
        let mut list = listed(vec![conversation("a", 1, 5), conversation("b", 0, 5)]);
        let room = list.tick();
        // The server answered the fetch, then "a" was read on another device and "b" deleted, and a full list that
        // left after the fetch says so before the fetch's answer comes.
        let mut read = conversation("a", 0, 5);
        read.last_read_message = 5;
        let request = list.request(400).unwrap();
        assert_eq!(request.since, None, "a full list");
        list.back();
        list.answered(request, full(vec![read]));
        assert!(!list.fetched_alone("a", room, Some(conversation("a", 1, 5))), "the older snapshot changes nothing");
        assert_eq!((list.get("a").unwrap().unread_messages, list.get("a").unwrap().last_read_message), (0, 5));
        assert!(!list.fetched_alone("b", room, Some(conversation("b", 0, 5))));
        assert!(list.get("b").is_none(), "a full list that left after the fetch keeps it gone");
        // A fetch that left after the list is the server's word.
        let later = list.tick();
        assert!(list.fetched_alone("a", later, Some(conversation("a", 2, 7))));
        assert_eq!(list.get("a").unwrap().unread_messages, 2);
    }

    #[test]
    fn the_open_conversations_read_mark_holds_until_the_server_has_it() {
        let mut list = listed(vec![conversation("a", 3, 5)]);
        list.set_open(Some("a"));
        list.read_state("a", |reads| reads.open("a", 0));
        list.read_state("a", |reads| reads.held("a", timeline(5)));
        // Read up to Bob's 4, not the foot: the row counts what the timeline has left, his 5 (and Carol's reply).
        list.read_state("a", |reads| reads.saw("a", 4, &["m4"], false));
        let up_to = list.reads().to_send("a").unwrap();
        assert_eq!(up_to, 4);
        let read = Intent { id: IntentId(1), origin: Origin::Person(Gesture::Seen), action: Action::MarkRead { conversation: key("a"), up_to } };
        list.change(&read);
        assert_eq!(list.get("a").unwrap().unread_messages, 2, "Bob's 5 and Carol's folded 3");
        // A list answered before the server took the mark still counts 3: the mark holds.
        let request = list.request(10).unwrap();
        let sent = list.tick();
        list.intent_sent(&read, sent);
        list.back();
        list.answered(request, full(vec![conversation("a", 3, 5)]));
        assert_eq!(list.get("a").unwrap().unread_messages, 2);
        // Something newer in a list after the mark finished: the server's count, and the reply.
        list.intent_answered(&read, sent, None);
        let request = list.request(20).unwrap();
        list.back();
        let mut newer = conversation("a", 2, 7);
        newer.last_read_message = 4;
        list.answered(request, full(vec![newer]));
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
    fn a_marker_that_rose_in_any_snapshot_is_told() {
        let mut list = listed(vec![conversation("a", 3, 5), conversation("b", 1, 5)]);
        assert!(list.take_rises().is_empty(), "the first list moves nothing");
        // Read on another device: the next list, a conversation fetched alone and an answer each tell it.
        let mut read = conversation("a", 0, 5);
        read.last_read_message = 5;
        let request = list.request(10).unwrap();
        list.back();
        list.answered(request, full(vec![read, conversation("b", 1, 5)]));
        assert_eq!(list.take_rises(), vec![("a".to_string(), 5)]);
        let mut fetched = conversation("b", 0, 5);
        fetched.last_read_message = 5;
        let sent = list.tick();
        list.fetched_alone("b", sent, Some(fetched.clone()));
        assert_eq!(list.take_rises(), vec![("b".to_string(), 5)], "a room fetch with a higher marker too");
        list.answer(fetched);
        assert!(list.take_rises().is_empty(), "the same marker again");
        // A list that left before a newer snapshot does not tell a rise it does not keep.
        let request = list.request(20).unwrap();
        let mut newest = conversation("b", 0, 9);
        newest.last_read_message = 9;
        let sent = list.tick();
        list.fetched_alone("b", sent, Some(newest));
        list.take_rises();
        let mut older = conversation("b", 0, 7);
        older.last_read_message = 7;
        list.back();
        list.answered(request, full(vec![older]));
        assert!(list.take_rises().is_empty());
    }
}
