//! One conversation's messages, as the app shows them: a pure state machine, with no network in it, so every rule
//! is tested without a server. [`crate::session`] feeds it.
//!
//! What it merges:
//! - **History** (older pages, newest first): messages as they are now, edits and reactions already in them.
//! - **New messages** (oldest first): shown, and changes to earlier ones applied (an edit, a deletion, a reaction:
//!   the system message's parent replaces the message), `history_cleared` drops what came before it.
//! - **The outbox:** messages being sent. Each has a reference id; when a message with that id arrives, from the
//!   send's answer or from anyone's timeline, it replaces the pending one (PRINCIPLES.md, 1 and 2). A send whose
//!   outcome is unknown (the connection dropped after the request left) is **unconfirmed**, never resent blindly:
//!   it is resent only once the server's recent messages have been checked for its echo ([`Timeline::unconfirmed`]).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use talk_api::chat::{Change, ChatPage, Message};

/// A message waiting to go, or that went and is not confirmed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outgoing {
    pub reference_id: String,
    pub content: OutgoingContent,
    pub reply_to: Option<i64>,
    pub silent: bool,
    /// When it was queued, seconds since the epoch.
    pub queued_at: i64,
    pub state: OutgoingState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutgoingContent {
    Text(String),
    /// A file to attach. `source` is the app's own handle on the file (a path, a document id); the core never
    /// reads files itself.
    File {
        name: String,
        source: String,
        size: Option<u64>,
        caption: Option<String>,
        /// A voice message: a recording, shown as a player (capability `voice-message-sharing`).
        #[serde(default)]
        voice: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutgoingState {
    /// Waiting its turn.
    Queued,
    /// The request is on its way.
    Sending,
    /// The request may or may not have reached the server: check for its echo before sending again.
    Unconfirmed,
    /// The server refused it, for a reason a retry will not fix by itself (too long, read-only, no permission).
    Failed { reason: String },
}

/// What the app shows, in order.
#[derive(Clone, Debug)]
pub enum Entry<'a> {
    Message(&'a Message),
    Pending(&'a Outgoing),
}

/// What applying a page changed, for the app to refresh only that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Messages shown for the first time.
    pub added: Vec<i64>,
    /// Messages replaced (edited, deleted, reacted to).
    pub changed: Vec<i64>,
    /// Outgoing messages confirmed, by reference id.
    pub confirmed: Vec<String>,
    /// Messages dropped (a cleared history).
    pub removed: Vec<i64>,
}

impl Applied {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.confirmed.is_empty() && self.removed.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    messages: BTreeMap<i64, Message>,
    outbox: Vec<Outgoing>,
    /// The offset for older history; `None` before the first page.
    history_offset: Option<i64>,
    has_older: bool,
    /// The newest message id seen, shown or not: where waiting continues.
    newest_seen: Option<i64>,
    last_common_read: Option<i64>,
}

impl Timeline {
    pub fn new() -> Self {
        Self { has_older: true, ..Self::default() }
    }

    /// Server messages then pending ones: the order the app shows.
    pub fn entries(&self) -> Vec<Entry<'_>> {
        self.messages
            .values()
            .map(Entry::Message)
            .chain(self.outbox.iter().map(Entry::Pending))
            .collect()
    }

    pub fn message(&self, id: i64) -> Option<&Message> {
        self.messages.get(&id)
    }

    pub fn outbox(&self) -> &[Outgoing] {
        &self.outbox
    }

    /// Where to wait for new messages from: the newest seen.
    pub fn newest_seen(&self) -> Option<i64> {
        self.newest_seen
    }

    /// Where the read marker goes when the person has seen the timeline: the newest message it holds, its own sent
    /// ones too. A send's answer adds the message without moving [`Timeline::newest_seen`] (waiting must still bring
    /// what others wrote before it), and Talk has put the marker on one's own message as it took it, so marking
    /// read at `newest_seen` alone would move the marker back and count one's own message as unread.
    pub fn read_marker(&self) -> Option<i64> {
        let newest_held = self.messages.keys().next_back().copied();
        self.newest_seen.max(newest_held)
    }

    /// Where older history continues, and whether there is more.
    pub fn older_offset(&self) -> Option<i64> {
        self.history_offset
    }

    pub fn has_older(&self) -> bool {
        self.has_older
    }

    /// The last message everyone with public read status has read: own messages up to it show as read.
    pub fn last_common_read(&self) -> Option<i64> {
        self.last_common_read
    }

    /// Whether one's own message has been read by everyone who shares it.
    pub fn is_read_by_all(&self, message_id: i64) -> bool {
        self.last_common_read.is_some_and(|read| message_id <= read)
    }

    /// The read marker to send once the person has seen up to message `seen` (PRINCIPLES.md, 2): `seen` itself while
    /// newer messages are shown below it, and the newest the server gave once the newest shown is seen, so messages
    /// the timeline does not show (reactions, edits) are read with it, and never behind one's own sent message
    /// ([`Timeline::read_marker`]). `None` before the server has given anything.
    pub fn read_marker_for(&self, seen: i64) -> Option<i64> {
        self.newest_seen?;
        let newest = self.read_marker()?;
        let newest_shown = self.messages.keys().next_back().copied().unwrap_or(0);
        Some(if seen >= newest_shown { newest } else { seen.min(newest) })
    }

    /// Where the read marker goes when the person marks the conversation unread from message `id` (Mark Unread from
    /// Here): the message the timeline holds before it, or the id just below it when none is loaded before it (Talk
    /// counts what comes after the marker by id, and takes any id up to the newest). `None` for a message it does not
    /// hold.
    pub fn marker_before(&self, id: i64) -> Option<i64> {
        self.messages.contains_key(&id).then(|| self.messages.range(..id).next_back().map_or(id - 1, |(before, _)| *before))
    }

    /// How many messages after `after` someone else wrote: what the person has not seen yet. One's own messages and
    /// system messages do not count.
    pub fn unread_after(&self, after: i64, own_user: &str) -> usize {
        count_unread(self.messages.values(), after, own_user)
    }

    /// An older page (newest first). `limit` is what was asked for: fewer means there is no more.
    pub fn apply_history(&mut self, page: ChatPage, limit: usize) -> Applied {
        let mut applied = Applied::default();
        let count = page.messages.len();
        let lowest = page.messages.iter().map(|message| message.id).min();
        let highest = page.messages.iter().map(|message| message.id).max();
        for message in page.messages {
            if !message.is_visible() {
                continue;
            }
            self.confirm(&message, &mut applied);
            let id = message.id;
            if self.messages.insert(id, message).is_none() {
                applied.added.push(id);
            }
        }
        self.history_offset = page.last_given.or(lowest).or(self.history_offset);
        if count < limit {
            self.has_older = false;
        }
        if self.newest_seen.is_none() || highest > self.newest_seen {
            self.newest_seen = highest.or(self.newest_seen);
        }
        self.update_common_read(page.last_common_read);
        applied
    }

    /// New messages (oldest first), from waiting or from the send's answer.
    pub fn apply_new(&mut self, page: ChatPage) -> Applied {
        let mut applied = Applied::default();
        for message in page.messages {
            self.newest_seen = Some(self.newest_seen.map_or(message.id, |seen| seen.max(message.id)));
            self.apply_one(message, &mut applied);
        }
        if let Some(given) = page.last_given {
            self.newest_seen = Some(self.newest_seen.map_or(given, |seen| seen.max(given)));
        }
        self.update_common_read(page.last_common_read);
        applied
    }

    /// A message's reactions as the server's answer to reacting gives them, all of them: each emoji's count, and those
    /// that are one's own. Shown at once, as the reaction's system message comes only with the next wait.
    pub fn set_reactions(&mut self, message_id: i64, reactions: std::collections::BTreeMap<String, u32>, own: Vec<String>) -> Applied {
        let mut applied = Applied::default();
        if let Some(message) = self.messages.get_mut(&message_id) {
            if message.reactions != reactions || message.reactions_self != own {
                message.reactions = reactions;
                message.reactions_self = own;
                applied.changed.push(message_id);
            }
        }
        applied
    }

    /// One message from the server that is not part of a page: the answer to a send, an edit or a deletion.
    pub fn apply_message(&mut self, message: Message) -> Applied {
        let mut applied = Applied::default();
        self.apply_one(message, &mut applied);
        applied
    }

    fn apply_one(&mut self, message: Message, applied: &mut Applied) {
        match message.change() {
            Some(Change::Replace(parent)) => {
                if let Some(existing) = self.messages.get_mut(&parent.id) {
                    *existing = parent.clone();
                    applied.changed.push(parent.id);
                }
                if message.system_message == "thread_renamed" {
                    self.retitle_thread(parent, applied);
                }
            }
            Some(Change::HistoryCleared) => {
                let before: Vec<i64> = self.messages.range(..message.id).map(|(id, _)| *id).collect();
                for id in before {
                    self.messages.remove(&id);
                    applied.removed.push(id);
                }
                self.has_older = false;
            }
            None => {}
        }
        if message.is_visible() {
            self.confirm(&message, applied);
            let id = message.id;
            if self.messages.insert(id, message).is_none() {
                applied.added.push(id);
            }
        }
    }

    /// A renamed thread's messages carry its title too: they take the new one.
    fn retitle_thread(&mut self, root: &Message, applied: &mut Applied) {
        let Some(thread_id) = root.thread() else { return };
        for (id, message) in self.messages.iter_mut() {
            if message.thread() == Some(thread_id) && *id != root.id && message.thread_title != root.thread_title {
                message.thread_title = root.thread_title.clone();
                applied.changed.push(*id);
            }
        }
    }

    /// The messages shown that are pinned and still hold at `now`, newest pin first (capability `pinned-messages`).
    pub fn pinned(&self, now: i64) -> Vec<&Message> {
        let mut pinned: Vec<(&Message, i64)> = self
            .messages
            .values()
            .filter_map(|message| message.pin().filter(|pin| pin.holds_at(now)).map(|pin| (message, pin.pinned_at)))
            .collect();
        pinned.sort_by_key(|(message, pinned_at)| std::cmp::Reverse((*pinned_at, message.id)));
        pinned.into_iter().map(|(message, _)| message).collect()
    }

    /// The messages shown that belong to a thread, oldest first: for a thread view built from what is loaded.
    pub fn thread_messages(&self, thread_id: i64) -> Vec<&Message> {
        self.messages.values().filter(|message| message.thread() == Some(thread_id)).collect()
    }

    /// Drops the pending message this one is the echo of.
    fn confirm(&mut self, message: &Message, applied: &mut Applied) {
        let Some(reference) = &message.reference_id else { return };
        if let Some(position) = self.outbox.iter().position(|outgoing| &outgoing.reference_id == reference) {
            let confirmed = self.outbox.remove(position);
            applied.confirmed.push(confirmed.reference_id);
        }
    }

    fn update_common_read(&mut self, read: Option<i64>) {
        if let Some(read) = read {
            self.last_common_read = Some(self.last_common_read.map_or(read, |known| known.max(read)));
        }
    }

    /// Drops messages that have expired (a conversation's message expiration), as Talk asks: without a word.
    pub fn prune_expired(&mut self, now: i64) -> Vec<i64> {
        let expired: Vec<i64> = self
            .messages
            .iter()
            .filter(|(_, message)| message.expiration_timestamp > 0 && message.expiration_timestamp <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in &expired {
            self.messages.remove(id);
        }
        expired
    }

    /// Queues a message; returns its reference id.
    pub fn queue(&mut self, content: OutgoingContent, reply_to: Option<i64>, silent: bool, now: i64) -> String {
        let reference_id = crate::new_reference_id();
        self.outbox.push(Outgoing { reference_id: reference_id.clone(), content, reply_to, silent, queued_at: now, state: OutgoingState::Queued });
        reference_id
    }

    /// Puts back an outbox saved before (after a restart), so nothing typed is lost.
    pub fn restore_outbox(&mut self, outbox: Vec<Outgoing>) {
        for mut outgoing in outbox {
            if outgoing.state == OutgoingState::Sending {
                // It was on its way when the app stopped: its outcome is unknown.
                outgoing.state = OutgoingState::Unconfirmed;
            }
            if !self.outbox.iter().any(|known| known.reference_id == outgoing.reference_id) {
                self.outbox.push(outgoing);
            }
        }
    }

    pub fn set_state(&mut self, reference_id: &str, state: OutgoingState) {
        if let Some(outgoing) = self.outbox.iter_mut().find(|outgoing| outgoing.reference_id == reference_id) {
            outgoing.state = state;
        }
    }

    /// Marks when a pending message last left (a file's post), so its wait for the echo counts from there.
    pub fn touch(&mut self, reference_id: &str, now: i64) {
        if let Some(outgoing) = self.outbox.iter_mut().find(|outgoing| outgoing.reference_id == reference_id) {
            outgoing.queued_at = now;
        }
    }

    /// Takes a message out of the outbox: the person discarded it.
    pub fn discard(&mut self, reference_id: &str) -> Option<Outgoing> {
        let position = self.outbox.iter().position(|outgoing| outgoing.reference_id == reference_id)?;
        Some(self.outbox.remove(position))
    }

    /// The next message to send: the oldest queued, so messages go in the order they were written. Nothing while one
    /// is sending or unconfirmed, so an unconfirmed one is settled before anything overtakes it.
    pub fn next_to_send(&self) -> Option<&Outgoing> {
        if self.outbox.iter().any(|outgoing| matches!(outgoing.state, OutgoingState::Sending | OutgoingState::Unconfirmed)) {
            return None;
        }
        self.outbox.iter().find(|outgoing| outgoing.state == OutgoingState::Queued)
    }

    /// Unconfirmed messages: to look for in the server's recent messages before sending again.
    pub fn unconfirmed(&self) -> Vec<&Outgoing> {
        self.outbox.iter().filter(|outgoing| outgoing.state == OutgoingState::Unconfirmed).collect()
    }

    /// After the server's recent messages were checked and these were not among them: send them again.
    pub fn requeue_unconfirmed(&mut self) {
        for outgoing in &mut self.outbox {
            if outgoing.state == OutgoingState::Unconfirmed {
                outgoing.state = OutgoingState::Queued;
            }
        }
    }

    /// A failed message the person asked to try again.
    pub fn retry(&mut self, reference_id: &str) {
        self.set_state(reference_id, OutgoingState::Queued);
    }
}

/// [`Timeline::unread_after`] over messages as an app holds them.
pub fn count_unread<'a>(messages: impl IntoIterator<Item = &'a Message>, after: i64, own_user: &str) -> usize {
    messages.into_iter().filter(|message| message.id > after && message.actor_id != own_user && !message.is_system()).count()
}

/// Whether Mark Unread from Here is offered on a message: one someone else wrote, not deleted. One's own messages
/// never count as unread in the app, so the "New Messages" line, which goes before the first message from someone
/// else, could not stand on one; a system message or a deleted one is not counted by Talk either.
pub fn offers_unread_from_here(message: &Message, own_user: &str) -> bool {
    message.actor_id != own_user && !message.is_system() && !message.is_deleted()
}

/// What the person has seen of a conversation, and what the server was told (PRINCIPLES.md, 2): the marker moves
/// forward only as far as the person has looked. The app says what came into view ([`ReadMarker::see`]); the marker
/// to send is what was seen and not yet confirmed.
///
/// The person may put it back themselves (Mark Unread from Here, [`ReadMarker::hold`]). Then it is held where they
/// put it, as Slack holds it: what is on screen, and what arrives and is seen, does not read the conversation again
/// until the person leaves it and comes back (a new `ReadMarker`, or [`ReadMarker::release`] where the view stays), or
/// writes in it. Jumping to the newest does not release it either: it is a scroll like any other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadMarker {
    seen: i64,
    confirmed: i64,
    held: bool,
}

impl ReadMarker {
    /// Starting from the server's read marker for the account.
    pub fn new(server: i64) -> Self {
        Self { seen: server, confirmed: server, held: false }
    }

    /// The person marked the conversation unread from a message: nothing is sent until [`ReadMarker::release`]. The
    /// marker the server had, for Undo.
    pub fn hold(&mut self) -> i64 {
        self.held = true;
        self.confirmed
    }

    /// The server took the marker the person put back, behind what was seen.
    pub fn moved_back(&mut self, id: i64) {
        self.confirmed = id;
    }

    /// The person left the conversation and came back, wrote in it, or took Mark Unread from Here back: what they
    /// see reads it again.
    pub fn release(&mut self) {
        self.held = false;
    }

    pub fn is_held(&self) -> bool {
        self.held
    }

    /// The newest message the person has seen; whether that moved the marker.
    pub fn see(&mut self, id: i64) -> bool {
        if id > self.seen {
            self.seen = id;
            true
        } else {
            false
        }
    }

    pub fn seen(&self) -> i64 {
        self.seen
    }

    /// What to send: the newest seen, while the server has an older marker and the person has not held it back.
    pub fn to_send(&self) -> Option<i64> {
        (!self.held && self.seen > self.confirmed).then_some(self.seen)
    }

    /// The server took a marker (it may be past what was seen: messages the timeline does not show).
    pub fn confirmed(&mut self, id: i64) {
        self.confirmed = self.confirmed.max(id);
        self.seen = self.seen.max(id);
    }
}

/// A change to a list: at `position`, `removed` items go and the items at `added` in the new list come in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splice {
    pub position: usize,
    pub removed: usize,
    pub added: std::ops::Range<usize>,
}

/// The splices that turn `old` into `new`, items compared by identity (each one at most once in a list), so a view
/// changes only what changed and keeps the rest (its focus, a screen reader's place, an open menu). The longest run
/// of items both lists have in the same order stays; everything else is removed or inserted. The splices come last
/// first: applied in that order, each position is still right in the list the ones before left.
pub fn splices<T: Eq + std::hash::Hash>(old: &[T], new: &[T]) -> Vec<Splice> {
    let in_new: std::collections::HashMap<&T, usize> = new.iter().enumerate().map(|(index, item)| (item, index)).collect();
    // Items in both, by their place in the old list: (old, new).
    let both: Vec<(usize, usize)> = old.iter().enumerate().filter_map(|(index, item)| in_new.get(item).map(|found| (index, *found))).collect();
    // The longest run whose places in the new list rise (patience: the smallest tail of each length).
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; both.len()];
    for (at, (_, place)) in both.iter().enumerate() {
        let length = tails.partition_point(|tail| both[*tail].1 < *place);
        before[at] = length.checked_sub(1).map(|shorter| tails[shorter]);
        if length == tails.len() {
            tails.push(at);
        } else {
            tails[length] = at;
        }
    }
    let mut kept = Vec::new();
    let mut at = tails.last().copied();
    while let Some(current) = at {
        kept.push(both[current]);
        at = before[current];
    }
    kept.reverse();
    // Between two kept items, what was there goes and what is there comes.
    let mut result = Vec::new();
    let (mut old_from, mut new_from) = (0, 0);
    for (old_at, new_at) in kept.into_iter().chain(std::iter::once((old.len(), new.len()))) {
        if old_at > old_from || new_at > new_from {
            result.push(Splice { position: old_from, removed: old_at - old_from, added: new_from..new_at });
        }
        old_from = old_at + 1;
        new_from = new_at + 1;
    }
    result.reverse();
    result
}

/// Talk's usual quick reactions, offered first in a message's menu until the person has favourites of their own.
pub const DEFAULT_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The quick reactions to offer, `count` of them: those the person used most on the messages given (their own
/// reactions, most used first, ties in the order first met), then the defaults not among them.
pub fn quick_reactions<'a>(messages: impl IntoIterator<Item = &'a Message>, defaults: &[&str], count: usize) -> Vec<String> {
    let mut used: Vec<(String, usize)> = Vec::new();
    for message in messages {
        for emoji in &message.reactions_self {
            match used.iter_mut().find(|(known, _)| known == emoji) {
                Some((_, times)) => *times += 1,
                None => used.push((emoji.clone(), 1)),
            }
        }
    }
    // A stable sort keeps ties in the order first met.
    used.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
    let mut chosen: Vec<String> = used.into_iter().map(|(emoji, _)| emoji).take(count).collect();
    for emoji in defaults {
        if chosen.len() >= count {
            break;
        }
        if !chosen.iter().any(|known| known == emoji) {
            chosen.push(emoji.to_string());
        }
    }
    chosen
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn quick_reactions_put_the_most_used_first() {
        let mut first = message(1, "a");
        first.reactions_self = vec!["🚀".into(), "👍".into()];
        let mut second = message(2, "b");
        second.reactions_self = vec!["🚀".into(), "🙏".into()];
        let messages = [first, second];
        assert_eq!(quick_reactions(&messages, &DEFAULT_REACTIONS, 6), vec!["🚀", "👍", "🙏", "❤️", "😂", "😮"]);
        assert_eq!(quick_reactions(&[], &DEFAULT_REACTIONS, 6), DEFAULT_REACTIONS.to_vec());
        assert_eq!(quick_reactions(&messages, &DEFAULT_REACTIONS, 2), vec!["🚀", "👍"]);
    }

    fn spliced(old: &[&'static str], new: &[&'static str]) -> (Vec<&'static str>, usize) {
        let mut list = old.to_vec();
        let changes = splices(old, new);
        for splice in &changes {
            list.splice(splice.position..splice.position + splice.removed, new[splice.added.clone()].iter().copied());
        }
        (list, changes.len())
    }

    #[test]
    fn splices_change_only_what_changed() {
        // A new message at the foot, older ones above, one replaced in the middle: three splices, the rest kept.
        assert_eq!(spliced(&["a", "b", "c"], &["a", "b", "c", "d"]), (vec!["a", "b", "c", "d"], 1));
        assert_eq!(spliced(&["c", "d"], &["a", "b", "c", "d"]), (vec!["a", "b", "c", "d"], 1));
        assert_eq!(spliced(&["a", "b", "c", "d"], &["z", "a", "x", "c", "d", "e"]), (vec!["z", "a", "x", "c", "d", "e"], 3));
        assert_eq!(splices(&["a", "b"], &["a", "b"]), vec![]);
        assert_eq!(splices(&["a", "b", "c"], &["a", "c"]), vec![Splice { position: 1, removed: 1, added: 1..1 }]);
        // A move is a removal and an insertion; everything else stays.
        assert_eq!(spliced(&["a", "b", "c", "d"], &["b", "c", "d", "a"]), (vec!["b", "c", "d", "a"], 2));
        assert_eq!(spliced(&[], &["a", "b"]), (vec!["a", "b"], 1));
        assert_eq!(spliced(&["a", "b"], &[]), (vec![], 1));
        assert_eq!(spliced(&["a", "b", "c"], &["x", "y", "z"]), (vec!["x", "y", "z"], 1));
    }

    #[test]
    fn the_read_marker_follows_what_was_seen() {
        let mut marker = ReadMarker::new(10);
        assert_eq!(marker.to_send(), None);
        // Scrolled up: older messages in view move nothing.
        assert!(!marker.see(8));
        assert!(marker.see(12));
        assert_eq!(marker.to_send(), Some(12));
        marker.confirmed(12);
        assert_eq!(marker.to_send(), None);
        // The server took more than was seen (hidden messages after the newest shown): nothing more to send.
        marker.see(14);
        marker.confirmed(16);
        assert_eq!((marker.seen(), marker.to_send()), (16, None));
    }

    #[test]
    fn marked_unread_from_a_message_stays_unread_until_released() {
        let mut marker = ReadMarker::new(10);
        marker.see(40);
        marker.confirmed(40);
        marker.see(45);
        // Mark Unread from Here on 25: the server had 40, and takes 20, the message before 25. The answer to the
        // marker sent before it (45) comes first, and does not release it.
        assert_eq!(marker.hold(), 40);
        marker.confirmed(45);
        marker.moved_back(20);
        assert!(marker.is_held());
        // What is on screen, a scroll, new messages seen, a jump to the newest: nothing goes.
        marker.see(40);
        marker.see(55);
        assert_eq!(marker.to_send(), None);
        // Coming back (or writing, or Undo): what was seen is read.
        marker.release();
        assert_eq!(marker.to_send(), Some(55));
        // Leaving makes a new marker from the server's, which holds nothing.
        assert!(!ReadMarker::new(20).is_held());
    }

    #[test]
    fn unread_from_here_goes_before_the_chosen_message() {
        let mut timeline = Timeline::new();
        let mut theirs = message(30, "c");
        theirs.actor_id = "bob".into();
        timeline.apply_new(page(vec![message(10, "a"), message(20, "b"), theirs.clone()], None));
        assert_eq!(timeline.marker_before(30), Some(20));
        // The oldest loaded: the id below it, as Talk counts by id.
        assert_eq!(timeline.marker_before(10), Some(9));
        assert_eq!(timeline.marker_before(25), None);
        // Offered on others' messages only, not deleted ones or system messages.
        assert!(offers_unread_from_here(&theirs, "alice"));
        assert!(!offers_unread_from_here(&message(20, "b"), "alice"));
        let mut deleted = theirs.clone();
        deleted.message_type = talk_api::chat::MessageType::CommentDeleted;
        assert!(!offers_unread_from_here(&deleted, "alice"));
        let mut joined = system(40, "user_added", None);
        joined.actor_id = "bob".into();
        assert!(!offers_unread_from_here(&joined, "alice"));
    }

    #[test]
    fn the_marker_sent_is_what_was_seen() {
        let mut timeline = Timeline::new();
        assert_eq!(timeline.read_marker_for(5), None);
        let mut others = message(30, "c");
        others.actor_id = "bob".into();
        // 40 is a reaction, which the timeline does not show.
        timeline.apply_new(page(vec![message(10, "a"), message(20, "b"), others, system(40, "reaction", None)], None));
        // Seen up to 20 with 30 below: 20. The newest shown seen: the newest given, past what is not shown.
        assert_eq!(timeline.read_marker_for(20), Some(20));
        assert_eq!(timeline.read_marker_for(30), Some(40));
        // Only others' messages count as unread.
        assert_eq!(timeline.unread_after(10, "alice"), 1);
        assert_eq!(timeline.unread_after(30, "alice"), 0);
    }

    pub(crate) fn message(id: i64, text: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "abc", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
            "timestamp": 1_765_990_000 + id, "messageType": "comment", "message": text, "messageParameters": []
        }))
        .unwrap()
    }

    fn with_reference(mut message: Message, reference: &str) -> Message {
        message.reference_id = Some(reference.into());
        message
    }

    fn system(id: i64, kind: &str, parent: Option<Message>) -> Message {
        let mut message = message(id, "system");
        message.system_message = kind.into();
        message.message_type = talk_api::chat::MessageType::System;
        message.parent = parent.map(|parent| talk_api::chat::Parent::Message(Box::new(parent)));
        message
    }

    fn page(messages: Vec<Message>, last_given: Option<i64>) -> ChatPage {
        ChatPage { messages, last_given, last_common_read: None }
    }

    #[test]
    fn history_pages_fill_backwards_and_end() {
        let mut timeline = Timeline::new();
        let applied = timeline.apply_history(page(vec![message(30, "c"), message(20, "b")], Some(20)), 2);
        assert_eq!(applied.added, vec![30, 20]);
        assert_eq!((timeline.older_offset(), timeline.has_older(), timeline.newest_seen()), (Some(20), true, Some(30)));
        timeline.apply_history(page(vec![message(10, "a")], Some(10)), 2);
        assert!(!timeline.has_older());
        let order: Vec<i64> = timeline.entries().iter().map(|entry| match entry { Entry::Message(message) => message.id, Entry::Pending(_) => 0 }).collect();
        assert_eq!(order, vec![10, 20, 30]);
    }

    #[test]
    fn an_echo_confirms_its_pending_message() {
        let mut timeline = Timeline::new();
        let reference = timeline.queue(OutgoingContent::Text("hi".into()), None, false, 0);
        assert!(matches!(timeline.entries()[0], Entry::Pending(_)));
        let applied = timeline.apply_new(page(vec![with_reference(message(40, "hi"), &reference)], Some(40)));
        assert_eq!(applied.confirmed, vec![reference]);
        assert!(timeline.outbox().is_empty());
        assert_eq!(timeline.entries().len(), 1);
        // The same message again (the send's answer, then the wait) changes nothing.
        assert!(timeline.apply_new(page(vec![message(40, "hi")], Some(40))).is_empty());
    }

    #[test]
    fn the_read_marker_never_falls_behind_ones_own_sent_message() {
        let mut timeline = Timeline::new();
        assert_eq!(timeline.read_marker(), None);
        timeline.apply_new(page(vec![message(60, "theirs")], Some(60)));
        // The send's answer: held, but waiting still continues from what was seen.
        timeline.apply_message(message(61, "mine"));
        assert_eq!(timeline.newest_seen(), Some(60));
        assert_eq!(timeline.read_marker(), Some(61));
        assert_eq!(timeline.read_marker_for(61), Some(61));
        // Hidden messages seen while waiting (a reaction) move it on too.
        timeline.apply_new(page(vec![], Some(63)));
        assert_eq!(timeline.read_marker(), Some(63));
    }

    #[test]
    fn edits_and_reactions_replace_and_hide() {
        let mut timeline = Timeline::new();
        timeline.apply_new(page(vec![message(50, "helo")], None));
        let mut edited = message(50, "hello");
        edited.last_edit_timestamp = Some(1);
        let applied = timeline.apply_new(page(vec![system(51, "message_edited", Some(edited))], None));
        assert_eq!(applied.changed, vec![50]);
        assert!(applied.added.is_empty());
        assert_eq!(timeline.message(50).unwrap().message, "hello");
        assert_eq!(timeline.newest_seen(), Some(51));
        // A change to a message not loaded is ignored, not shown.
        assert!(timeline.apply_new(page(vec![system(52, "reaction", Some(message(5, "old")))], None)).is_empty());
    }

    #[test]
    fn a_reaction_shows_at_once_from_the_answer() {
        let mut timeline = Timeline::new();
        timeline.apply_new(page(vec![message(50, "hello")], None));
        let reactions = std::collections::BTreeMap::from([("👍".to_string(), 2)]);
        let applied = timeline.set_reactions(50, reactions.clone(), vec!["👍".into()]);
        assert_eq!(applied.changed, vec![50]);
        assert_eq!(timeline.message(50).unwrap().reactions, reactions);
        assert_eq!(timeline.message(50).unwrap().reactions_self, vec!["👍".to_string()]);
        assert!(timeline.set_reactions(50, reactions, vec!["👍".into()]).is_empty(), "nothing changed");
        assert!(timeline.set_reactions(7, Default::default(), vec![]).is_empty(), "a message not loaded");
    }

    #[test]
    fn a_cleared_history_drops_what_came_before() {
        let mut timeline = Timeline::new();
        timeline.apply_new(page(vec![message(1, "a"), message(2, "b")], None));
        let applied = timeline.apply_new(page(vec![system(3, "history_cleared", None)], None));
        assert_eq!(applied.removed, vec![1, 2]);
        assert_eq!(applied.added, vec![3]);
        assert!(!timeline.has_older());
    }

    #[test]
    fn messages_go_in_order_and_an_unconfirmed_one_blocks() {
        let mut timeline = Timeline::new();
        let first = timeline.queue(OutgoingContent::Text("1".into()), None, false, 0);
        let second = timeline.queue(OutgoingContent::Text("2".into()), None, false, 0);
        assert_eq!(timeline.next_to_send().unwrap().reference_id, first);
        timeline.set_state(&first, OutgoingState::Unconfirmed);
        assert!(timeline.next_to_send().is_none());
        assert_eq!(timeline.unconfirmed().len(), 1);
        timeline.requeue_unconfirmed();
        assert_eq!(timeline.next_to_send().unwrap().reference_id, first);
        timeline.discard(&first);
        assert_eq!(timeline.next_to_send().unwrap().reference_id, second);
    }

    #[test]
    fn a_restored_outbox_treats_in_flight_as_unconfirmed() {
        let mut timeline = Timeline::new();
        let reference = timeline.queue(OutgoingContent::Text("x".into()), None, false, 0);
        timeline.set_state(&reference, OutgoingState::Sending);
        let saved = serde_json::to_string(timeline.outbox()).unwrap();
        let mut restarted = Timeline::new();
        restarted.restore_outbox(serde_json::from_str(&saved).unwrap());
        assert_eq!(restarted.outbox()[0].state, OutgoingState::Unconfirmed);
    }

    #[test]
    fn expired_messages_go_without_a_word() {
        let mut timeline = Timeline::new();
        let mut expiring = message(7, "soon gone");
        expiring.expiration_timestamp = 100;
        timeline.apply_new(page(vec![expiring, message(8, "stays")], None));
        assert_eq!(timeline.prune_expired(100), vec![7]);
        assert!(timeline.message(8).is_some());
    }

    #[test]
    fn pins_and_thread_renames_apply_and_show() {
        let mut timeline = Timeline::new();
        let mut root = message(60, "root");
        root.is_thread = true;
        root.thread_id = Some(60);
        root.thread_title = Some("Old".into());
        let mut reply = message(61, "reply");
        reply.is_thread = true;
        reply.thread_id = Some(60);
        reply.thread_title = Some("Old".into());
        timeline.apply_new(page(vec![root.clone(), reply], None));

        let mut pinned = root.clone();
        pinned.meta_data = Some(talk_api::chat::MessageMeta { pinned_at: Some(5), ..Default::default() });
        let applied = timeline.apply_new(page(vec![system(62, "message_pinned", Some(pinned))], None));
        assert_eq!((applied.changed.clone(), applied.added.clone()), (vec![60], vec![62]), "applied and shown");
        assert_eq!(timeline.pinned(10).iter().map(|message| message.id).collect::<Vec<_>>(), vec![60]);

        let mut renamed = timeline.message(60).unwrap().clone();
        renamed.thread_title = Some("New".into());
        let applied = timeline.apply_new(page(vec![system(63, "thread_renamed", Some(renamed))], None));
        assert_eq!(applied.changed, vec![60, 61]);
        assert_eq!(timeline.message(61).unwrap().thread_title.as_deref(), Some("New"));
        assert_eq!(timeline.thread_messages(60).len(), 2);
    }

    #[test]
    fn read_marks_only_move_forward() {
        let mut timeline = Timeline::new();
        timeline.apply_new(ChatPage { messages: vec![], last_given: None, last_common_read: Some(10) });
        timeline.apply_new(ChatPage { messages: vec![], last_given: None, last_common_read: Some(5) });
        assert!(timeline.is_read_by_all(10) && !timeline.is_read_by_all(11));
    }
}
