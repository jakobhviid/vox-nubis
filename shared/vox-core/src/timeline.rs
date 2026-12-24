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
//! - **Runs and gaps:** a jump to a message older than those loaded (a search hit, a pinned message, a quote) loads the
//!   messages around it ([`Timeline::apply_context`]) as a run of their own. Between two runs is a [`Gap`], shown as
//!   such, which pages fill from either side ([`Timeline::apply_gap`]) until the runs meet. The timeline knows which
//!   stretches of ids it holds all of (its spans), so a page that reaches the next run closes the gap.
//! - **The cache:** the runs are kept between starts as they are, with their gaps ([`Timeline::cached_runs`], within
//!   [`CACHED_RUN`] and [`CACHED_RUNS`]), and put back as a conversation opens ([`Timeline::restore`]). Runs from the
//!   cache are **stale** until a page from the server reaches them: the server's newest page replaces the cached newest
//!   run (what it does not reach of that run goes, as before there was a cache of several runs), and each older one is
//!   asked for again once ([`Timeline::stale_runs`], [`Timeline::apply_refresh`]). In a stale stretch, a page drops
//!   the messages it should have brought and did not: the server has them no more.
//! - **Threads** (capability `threads`): a thread's replies are folded under its first message, as one summary
//!   ([`Entry::Thread`]), and shown under it while the thread is open ([`Timeline::set_thread_open`]). A reply whose
//!   first message is not held shows where it is, as itself.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use talk_api::chat::{Change, ChatPage, Message};

/// A message waiting to go, or that went and is not confirmed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outgoing {
    pub reference_id: String,
    pub content: OutgoingContent,
    pub reply_to: Option<i64>,
    /// With `reply_to`, a private reply's group conversation, where the message replied to is
    /// (`talk_api::chat::SendMessage::reply_to_token`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_from: Option<String>,
    pub silent: bool,
    /// When it was queued, seconds since the epoch.
    pub queued_at: i64,
    pub state: OutgoingState,
}

impl Outgoing {
    /// Whether it can still be taken back to change it ([`Timeline::take_back`]): text that has not left.
    pub fn can_take_back(&self) -> bool {
        matches!(self.content, OutgoingContent::Text(_)) && matches!(self.state, OutgoingState::Queued | OutgoingState::Failed { .. })
    }

    /// Whether Discard is offered: not while its request is on its way, as its outcome is not known yet.
    pub fn can_discard(&self) -> bool {
        self.state != OutgoingState::Sending
    }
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
    /// A thread's summary, just after its first message.
    Thread(ThreadSummary<'a>),
    /// A reply shown under its thread's summary while the thread is open, oldest first.
    ThreadReply(&'a Message),
    /// Messages not loaded between two runs.
    Gap(Gap),
    Pending(&'a Outgoing),
    /// A reply being sent into an open thread, under the thread's replies, where it will show once it arrives.
    ThreadPending(&'a Outgoing),
}

/// Messages the timeline does not hold between two runs it does: every message with an id after `after` and before
/// `before`. It closes as pages fill it from either side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Gap {
    pub after: i64,
    pub before: i64,
}

/// The side of a gap a page fills it from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapEdge {
    /// From the older run's end, forwards (scrolling down into it): newer messages after [`Gap::after`].
    Older,
    /// From the newer run's start, backwards (scrolling up into it): older messages before [`Gap::before`].
    Newer,
}

/// The most replies shown under an open thread's summary in the timeline; a longer thread is read whole in the thread
/// view (DESIGN.md, "Threads").
pub const INLINE_REPLIES: usize = 10;

/// A thread under its first message: what its summary says.
#[derive(Clone, Debug)]
pub struct ThreadSummary<'a> {
    pub root: &'a Message,
    pub title: String,
    /// Its replies, as the server counts them (at least those held).
    pub replies: u32,
    /// The newest reply held.
    pub last: Option<&'a Message>,
    /// The replies held, oldest first: they count as unread like any message.
    pub held: Vec<&'a Message>,
    pub open: bool,
    /// While open: replies not shown under it, read in the thread view.
    pub not_shown: u32,
}

impl ThreadSummary<'_> {
    /// The newest message the summary stands for: seeing it sees the thread's replies held.
    pub fn newest(&self) -> i64 {
        self.last.map_or(self.root.id, |last| last.id.max(self.root.id))
    }
}

/// A stretch of ids the timeline holds every message of, both ends included; `i64::MIN` from the first message,
/// `i64::MAX` to the newest (the run waiting continues).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    from: i64,
    to: i64,
}

/// `spans` without the ids from `from` to `to`.
fn without(spans: &[Span], from: i64, to: i64) -> Vec<Span> {
    let mut left = Vec::new();
    for span in spans {
        if span.to < from || span.from > to {
            left.push(*span);
            continue;
        }
        if span.from < from {
            left.push(Span { from: span.from, to: from - 1 });
        }
        if span.to > to {
            left.push(Span { from: to + 1, to: span.to });
        }
    }
    left
}

/// The most messages of one run the cache keeps: as many as it kept of the newest run alone before it kept several,
/// a little more than a page and a half (DESIGN.md, "The timeline").
pub const CACHED_RUN: usize = 100;
/// The most runs the cache keeps of a conversation: the newest, the one with the place the conversation was left at,
/// and one more ([`Timeline::cached_runs`]). At most 400 messages (300 but where the place is just above the newest
/// run's newest), a few hundred kilobytes, written at most every ten seconds while it changes.
pub const CACHED_RUNS: usize = 3;

/// A run as the cache keeps it ([`Timeline::cached_runs`]): the stretch of ids it holds every message of, as the
/// timeline has it (`i64::MIN` from the first message, `i64::MAX` to the newest), and its messages, oldest first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CachedRun {
    pub from: i64,
    pub to: i64,
    pub messages: Vec<Message>,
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
    /// Everyone read further ([`Timeline::last_common_read`] moved): one's own messages' marks change. A page can
    /// bring this alone, with no message in it.
    pub read: bool,
}

impl Applied {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.confirmed.is_empty() && self.removed.is_empty() && !self.read
    }
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    messages: BTreeMap<i64, Message>,
    outbox: Vec<Outgoing>,
    /// What the timeline holds all of, oldest first, never touching; empty before the first page.
    spans: Vec<Span>,
    /// The newest message id seen, shown or not: where waiting continues.
    newest_seen: Option<i64>,
    last_common_read: Option<i64>,
    /// The threads shown open, by id.
    open_threads: BTreeSet<i64>,
    /// What came from the cache and no page from the server has reached since ([`Timeline::restore`]).
    stale: Vec<Span>,
    /// The cached newest run, until the server's newest page replaces it ([`Timeline::apply_latest`]).
    cached_newest: Option<Span>,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Server messages then pending ones, in the order the app shows them: a gap between runs, a thread's replies
    /// folded into its summary under its first message (and shown under that while it is open).
    pub fn entries(&self) -> Vec<Entry<'_>> {
        let mut gaps = self.gaps().into_iter().peekable();
        let mut entries = Vec::new();
        let in_thread = |outgoing: &Outgoing| outgoing.reply_to.and_then(|reply_to| self.thread_for_reply(reply_to)).filter(|thread| self.open_threads.contains(thread));
        for message in self.messages.values() {
            while let Some(gap) = gaps.next_if(|gap| message.id >= gap.before) {
                entries.push(Entry::Gap(gap));
            }
            if self.is_folded(message) {
                continue;
            }
            entries.push(Entry::Message(message));
            if let Some(summary) = self.thread_summary(message.id) {
                let shown = if summary.open { summary.held.len().saturating_sub(INLINE_REPLIES)..summary.held.len() } else { 0..0 };
                let replies: Vec<&Message> = summary.held[shown].to_vec();
                let open = summary.open;
                entries.push(Entry::Thread(summary));
                entries.extend(replies.into_iter().map(Entry::ThreadReply));
                if open {
                    entries.extend(self.outbox.iter().filter(|outgoing| in_thread(outgoing) == Some(message.id)).map(Entry::ThreadPending));
                }
            }
        }
        entries.extend(gaps.map(Entry::Gap));
        entries.extend(self.outbox.iter().filter(|outgoing| in_thread(outgoing).is_none()).map(Entry::Pending));
        entries
    }

    /// The thread a reply to message `reply_to` goes into, when that thread's first message is held: Talk puts a reply
    /// to any message of a thread into the thread.
    pub fn thread_for_reply(&self, reply_to: i64) -> Option<i64> {
        let message = self.messages.get(&reply_to)?;
        let thread = if message.starts_thread() { message.id } else { message.thread()? };
        self.messages.contains_key(&thread).then_some(thread)
    }

    /// The gaps between the runs held, oldest first.
    pub fn gaps(&self) -> Vec<Gap> {
        self.spans.windows(2).map(|pair| Gap { after: pair[0].to, before: pair[1].from }).collect()
    }

    /// What the cache keeps of the timeline, oldest run first, within the bound ([`CACHED_RUN`], [`CACHED_RUNS`]): the
    /// newest run's newest messages; then the messages around `keep` (the place the conversation was left at), in
    /// whichever run holds it (the newest too, where the place is above its newest messages: just above, the two
    /// join, up to twice [`CACHED_RUN`]); then the newest of the other runs, at their newest end. A run cut short ends
    /// where its messages do, so a gap shows what it lost. Messages that belong to no run (a thread's, fetched for its
    /// summary) are not kept.
    pub fn cached_runs(&self, keep: Option<i64>) -> Vec<CachedRun> {
        let Some(newest) = self.spans.last() else { return Vec::new() };
        let holds = |span: &Span, id: i64| span.from <= id && id <= span.to;
        let messages_of = |span: &Span| -> Vec<&Message> { self.messages.range(span.from..=span.to).map(|(_, message)| message).collect() };
        // The messages to keep around the place, by their places among a run's messages.
        let around = |messages: &[&Message], keep: i64| -> (usize, usize) {
            let end = (messages.partition_point(|message| message.id < keep) + CACHED_RUN / 2).clamp(CACHED_RUN.min(messages.len()), messages.len());
            (end.saturating_sub(CACHED_RUN), end)
        };
        // A run's messages from `start` to `end`: cut short at a side, the run ends where the messages kept do.
        let piece = |span: &Span, messages: &[&Message], start: usize, end: usize| -> Option<CachedRun> {
            let kept = &messages[start..end];
            let (first, last) = (kept.first()?.id, kept.last()?.id);
            Some(CachedRun {
                from: if start > 0 { first } else { span.from },
                to: if end < messages.len() { last } else { span.to },
                messages: kept.iter().map(|message| (*message).clone()).collect(),
            })
        };
        let newest_messages = messages_of(newest);
        let mut newest_start = newest_messages.len().saturating_sub(CACHED_RUN);
        let mut place = None;
        if let Some(keep) = keep.filter(|keep| holds(newest, *keep)) {
            match around(&newest_messages, keep) {
                (start, end) if end >= newest_start => newest_start = newest_start.min(start),
                window => place = Some(window),
            }
        }
        let mut runs: Vec<CachedRun> = Vec::new();
        runs.extend(piece(newest, &newest_messages, newest_start, newest_messages.len()));
        runs.extend(place.and_then(|(start, end)| piece(newest, &newest_messages, start, end)));
        let mut older: Vec<&Span> = self.spans[..self.spans.len() - 1].iter().rev().collect();
        if let Some(at) = keep.and_then(|keep| older.iter().position(|span| holds(span, keep))) {
            let holding = older.remove(at);
            older.insert(0, holding);
        }
        let room = CACHED_RUNS - 1 - usize::from(place.is_some());
        for span in older.into_iter().take(room) {
            let messages = messages_of(span);
            let (start, end) = match keep.filter(|keep| holds(span, *keep)) {
                Some(keep) => around(&messages, keep),
                None => (messages.len().saturating_sub(CACHED_RUN), messages.len()),
            };
            runs.extend(piece(span, &messages, start, end));
        }
        runs.sort_by_key(|run| run.from);
        runs
    }

    /// Puts the runs the cache kept into a new timeline ([`Timeline::cached_runs`]), stale until the server's pages
    /// reach them. The newest run holds up to its newest message: what came after the cache was written is not known.
    /// A run that makes no sense (no message, its ends crossed) is left out.
    pub fn restore(&mut self, runs: Vec<CachedRun>) {
        for run in runs {
            let Some(newest) = run.messages.iter().map(|message| message.id).max() else { continue };
            let to = if run.to == i64::MAX { newest } else { run.to };
            if run.from > to {
                continue;
            }
            let mut applied = Applied::default();
            for message in run.messages {
                if (run.from..=to).contains(&message.id) && message.is_visible() {
                    self.put(message, &mut applied);
                }
            }
            self.cover(run.from, to);
        }
        self.stale = self.spans.clone();
        self.cached_newest = self.spans.last().copied();
    }

    /// The runs from the cache no page from the server has reached since, other than the newest (which the server's
    /// newest page replaces): to ask for again ([`Timeline::apply_refresh`]), each as its newest id and how many
    /// messages it holds.
    pub fn stale_runs(&self) -> Vec<(i64, usize)> {
        let newest = self.cached_newest;
        self.stale
            .iter()
            .filter(|span| newest.is_none_or(|newest| span.to < newest.from || span.from > newest.to))
            .map(|span| (span.to, self.messages.range(span.from..=span.to).count()))
            .filter(|(_, held)| *held > 0)
            .collect()
    }

    /// A reply in a thread whose first message is held: shown in the thread's summary rather than on its own.
    fn is_folded(&self, message: &Message) -> bool {
        message.thread().is_some_and(|thread| thread != message.id && self.messages.contains_key(&thread))
    }

    /// The summary of the thread `id` starts, when the message is held and starts one.
    pub fn thread_summary(&self, id: i64) -> Option<ThreadSummary<'_>> {
        let root = self.messages.get(&id).filter(|message| message.starts_thread())?;
        let held: Vec<&Message> =
            self.messages.range(id + 1..).map(|(_, message)| message).filter(|message| message.thread() == Some(id) && !message.is_system()).collect();
        let counted = held.iter().chain(std::iter::once(&root)).filter_map(|message| message.thread_replies).max().unwrap_or(0);
        let replies = counted.max(held.len() as u32);
        let open = self.open_threads.contains(&id);
        let shown = if open { held.len().min(INLINE_REPLIES) as u32 } else { 0 };
        Some(ThreadSummary {
            root,
            title: root.thread_title.clone().unwrap_or_default(),
            replies,
            last: held.last().copied(),
            not_shown: if open { replies - shown } else { 0 },
            held,
            open,
        })
    }

    /// The thread whose summary message `id` is folded into, when it is held so.
    pub fn folded_into(&self, id: i64) -> Option<i64> {
        self.messages.get(&id).filter(|message| self.is_folded(message)).and_then(Message::thread)
    }

    /// Opens or closes a thread under its first message; whether that changed anything.
    pub fn set_thread_open(&mut self, id: i64, open: bool) -> bool {
        if open {
            self.open_threads.insert(id)
        } else {
            self.open_threads.remove(&id)
        }
    }

    pub fn is_thread_open(&self, id: i64) -> bool {
        self.open_threads.contains(&id)
    }

    /// A thread's replies wanted under it and not held: its history is to be fetched.
    pub fn thread_wants_replies(&self, id: i64) -> bool {
        self.thread_summary(id).is_some_and(|summary| (summary.held.len() as u32) < summary.replies && summary.held.len() < INLINE_REPLIES)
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

    /// Where older history continues (above the oldest run), and whether there is more.
    pub fn older_offset(&self) -> Option<i64> {
        self.spans.first().map(|span| span.from).filter(|from| *from != i64::MIN)
    }

    pub fn has_older(&self) -> bool {
        self.spans.first().is_none_or(|span| span.from != i64::MIN)
    }

    /// Records that every message from `from` to `to` is held, joining the spans it meets or touches.
    fn cover(&mut self, from: i64, to: i64) {
        if from > to {
            return;
        }
        let (mut from, mut to) = (from, to);
        self.spans.retain(|span| {
            let meets = span.from <= to.saturating_add(1) && from <= span.to.saturating_add(1);
            if meets {
                from = from.min(span.from);
                to = to.max(span.to);
            }
            !meets
        });
        let at = self.spans.partition_point(|span| span.from < from);
        self.spans.insert(at, Span { from, to });
    }

    /// Forgets the messages from `from` to `to`, and that they were held.
    fn uncover(&mut self, from: i64, to: i64, applied: &mut Applied) {
        self.spans = without(&self.spans, from, to);
        self.stale = without(&self.stale, from, to);
        let gone: Vec<i64> = self.messages.range(from..=to).map(|(id, _)| *id).collect();
        for id in gone {
            self.messages.remove(&id);
            applied.removed.push(id);
        }
    }

    /// A page from the server holds every message from `from` to `to` (`given`): where that was stale, a message held
    /// there and not given has gone from the server (expired, or before a cleared history), and goes here too.
    fn settle_stale(&mut self, from: i64, to: i64, given: &BTreeSet<i64>, applied: &mut Applied) {
        if from > to {
            return;
        }
        let stale: Vec<Span> = self.stale.iter().map(|span| Span { from: span.from.max(from), to: span.to.min(to) }).filter(|span| span.from <= span.to).collect();
        for span in stale {
            let gone: Vec<i64> = self.messages.range(span.from..=span.to).map(|(id, _)| *id).filter(|id| !given.contains(id)).collect();
            for id in gone {
                self.messages.remove(&id);
                applied.removed.push(id);
            }
        }
        self.stale = without(&self.stale, from, to);
    }

    /// Puts a page's shown messages in, as they are now (what changed them already applied by the server). A cleared
    /// history in it drops what the timeline holds from before it, as it does arriving while waiting.
    fn insert_page(&mut self, messages: Vec<Message>, applied: &mut Applied) {
        let cleared = messages.iter().filter(|message| matches!(message.change(), Some(Change::HistoryCleared))).map(|message| message.id).max();
        for message in messages {
            if !message.is_visible() {
                continue;
            }
            self.confirm(&message, applied);
            self.put(message, applied);
        }
        if let Some(cleared) = cleared {
            self.uncover(i64::MIN, cleared - 1, applied);
            applied.added.retain(|id| *id >= cleared);
            self.cover(i64::MIN, cleared - 1);
        }
    }

    /// Puts a shown message in, as new or in place of the one held, which keeps its reactions' marker
    /// ([`Message::reactions_seen`]).
    fn put(&mut self, mut message: Message, applied: &mut Applied) {
        let id = message.id;
        match self.messages.get(&id) {
            Some(held) => message.reactions_seen = message.reactions_seen.max(held.reactions_seen),
            None => applied.added.push(id),
        }
        self.messages.insert(id, message);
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

    /// An older page (newest first), above the oldest run; the newest messages when the timeline holds none. `limit`
    /// is what was asked for: fewer means there is no more.
    pub fn apply_history(&mut self, page: ChatPage, limit: usize) -> Applied {
        let to = self.spans.first().map_or(i64::MAX, |span| span.from.saturating_sub(1));
        self.apply_before(page, to, limit)
    }

    /// The newest messages (newest first, [`talk_api::Client::history`] without an id): the newest run, whatever the
    /// timeline holds already, with a gap below it where it does not reach what is held. The first replaces the cached
    /// newest run: what it does not reach of that run goes.
    pub fn apply_latest(&mut self, page: ChatPage, limit: usize) -> Applied {
        let mut applied = self.apply_before(page, i64::MAX, limit);
        if let Some(cached) = self.cached_newest.take() {
            let left: Vec<Span> = self.stale.iter().map(|span| Span { from: span.from.max(cached.from), to: span.to.min(cached.to) }).filter(|span| span.from <= span.to).collect();
            for span in left {
                self.uncover(span.from, span.to, &mut applied);
            }
        }
        applied
    }

    /// A stale run from the cache asked for again ([`Timeline::stale_runs`]): a history page before the id after its
    /// newest, `to` (newest first), `limit` asked for.
    pub fn apply_refresh(&mut self, page: ChatPage, to: i64, limit: usize) -> Applied {
        self.apply_before(page, to, limit)
    }

    /// A history page (newest first) of every message up to `to`, from its oldest (from the first message when it has
    /// fewer than `limit`).
    fn apply_before(&mut self, page: ChatPage, to: i64, limit: usize) -> Applied {
        let mut applied = Applied::default();
        let count = page.messages.len();
        let lowest = page.messages.iter().map(|message| message.id).min();
        let highest = page.messages.iter().map(|message| message.id).max();
        let given: BTreeSet<i64> = page.messages.iter().map(|message| message.id).collect();
        let from = if count < limit { i64::MIN } else { page.last_given.or(lowest).unwrap_or(i64::MIN) };
        self.settle_stale(from, to, &given, &mut applied);
        self.insert_page(page.messages, &mut applied);
        self.cover(from, to);
        if self.newest_seen.is_none() || highest > self.newest_seen {
            self.newest_seen = highest.or(self.newest_seen);
        }
        applied.read = self.update_common_read(page.last_common_read);
        applied
    }

    /// The messages around `target` ([`talk_api::Client::message_context`], oldest first), `limit` asked for: a run
    /// of their own, with a gap to the runs they do not reach. A side with fewer than it could have reached the first
    /// or the newest message.
    pub fn apply_context(&mut self, page: ChatPage, target: i64, limit: usize) -> Applied {
        let mut applied = Applied::default();
        if page.messages.is_empty() {
            return applied;
        }
        let older = page.messages.iter().filter(|message| message.id < target).count();
        let newer = page.messages.iter().filter(|message| message.id > target).count();
        let lowest = page.messages.iter().map(|message| message.id).min().unwrap_or(target);
        let highest = page.messages.iter().map(|message| message.id).max().unwrap_or(target);
        let given: BTreeSet<i64> = page.messages.iter().map(|message| message.id).collect();
        let from = if older + 1 < limit { i64::MIN } else { lowest };
        let to = if newer < limit { i64::MAX } else { highest };
        self.settle_stale(from, to, &given, &mut applied);
        self.insert_page(page.messages, &mut applied);
        self.cover(from, to);
        applied.read = self.update_common_read(page.last_common_read);
        applied
    }

    /// A page into a gap: from its older side ([`talk_api::Client::messages_after`] from [`Gap::after`], oldest
    /// first) or its newer side ([`talk_api::Client::history`] before [`Gap::before`], newest first). `limit` is what
    /// was asked for: fewer means the page went as far as there is, so the gap closes.
    pub fn apply_gap(&mut self, page: ChatPage, gap: Gap, edge: GapEdge, limit: usize) -> Applied {
        let mut applied = Applied::default();
        let count = page.messages.len();
        let lowest = page.messages.iter().map(|message| message.id).min();
        let highest = page.messages.iter().map(|message| message.id).max();
        let given: BTreeSet<i64> = page.messages.iter().map(|message| message.id).collect();
        let (from, to) = match edge {
            GapEdge::Older => (gap.after.saturating_add(1), if count < limit { i64::MAX } else { page.last_given.or(highest).unwrap_or(gap.after) }),
            GapEdge::Newer => (if count < limit { i64::MIN } else { page.last_given.or(lowest).unwrap_or(gap.before) }, gap.before.saturating_sub(1)),
        };
        self.settle_stale(from, to, &given, &mut applied);
        self.insert_page(page.messages, &mut applied);
        self.cover(from, to);
        applied.read = self.update_common_read(page.last_common_read);
        applied
    }

    /// A thread's messages ([`talk_api::Client::thread_history`]), for its summary and its open replies. They belong
    /// to no run: shown under the thread's first message, not in the order of ids.
    pub fn apply_thread(&mut self, page: ChatPage) -> Applied {
        let mut applied = Applied::default();
        self.insert_page(page.messages, &mut applied);
        applied
    }

    /// New messages (oldest first), from waiting or from the send's answer.
    pub fn apply_new(&mut self, page: ChatPage) -> Applied {
        self.apply_new_keeping(page, &BTreeSet::new())
    }

    /// New messages, as [`Timeline::apply_new`], from a page that may be older than what the timeline holds of the
    /// messages in `keep`: the answers to the person's own changes (a reaction, an edit, a pin) that came after the
    /// page did. Those messages stay as the answers left them, so a page that was waiting behind the change does not
    /// undo it; the notices in it still show, and the next page has the messages as they are.
    pub fn apply_new_keeping(&mut self, page: ChatPage, keep: &BTreeSet<i64>) -> Applied {
        let mut applied = Applied::default();
        // New messages continue the newest run; a page of the recent ones (checking for an echo) may reach below its
        // start, and is as unbroken.
        if let (Some(lowest), Some(newest)) = (page.messages.iter().map(|message| message.id).min(), self.spans.last()) {
            if lowest < newest.from {
                self.cover(lowest, i64::MAX);
            }
        }
        for message in page.messages {
            self.newest_seen = Some(self.newest_seen.map_or(message.id, |seen| seen.max(message.id)));
            self.apply_one(message, keep, &mut applied);
        }
        if let Some(given) = page.last_given {
            self.newest_seen = Some(self.newest_seen.map_or(given, |seen| seen.max(given)));
        }
        applied.read = self.update_common_read(page.last_common_read);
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
        self.apply_one(message, &BTreeSet::new(), &mut applied);
        applied
    }

    fn apply_one(&mut self, message: Message, keep: &BTreeSet<i64>, applied: &mut Applied) {
        match message.change() {
            Some(Change::Replace(parent)) => {
                if let Some(existing) = self.messages.get_mut(&parent.id).filter(|_| !keep.contains(&parent.id)) {
                    // Talk sends the changed message without a parent of its own, so a reply that is edited or
                    // reacted to keeps the quote it had.
                    let quoted = existing.parent.take();
                    let seen = existing.reactions_seen;
                    *existing = parent.clone();
                    if existing.parent.is_none() {
                        existing.parent = quoted;
                    }
                    // A reaction marks who reacted as changed, even where the counts come back the same; any other
                    // change keeps the mark.
                    existing.reactions_seen = if message.is_reaction() { seen.max(message.id) } else { seen };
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
                // Nothing before it is left to load.
                self.cover(i64::MIN, message.id);
            }
            None => {}
        }
        if message.is_visible() && !(keep.contains(&message.id) && self.messages.contains_key(&message.id)) {
            self.confirm(&message, applied);
            self.put(message, applied);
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

    /// Takes a common read from the server, only forward; whether it moved.
    fn update_common_read(&mut self, read: Option<i64>) -> bool {
        let Some(read) = read else { return false };
        let before = self.last_common_read;
        self.last_common_read = Some(before.map_or(read, |known| known.max(read)));
        self.last_common_read != before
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
        self.outbox.push(Outgoing { reference_id: reference_id.clone(), content, reply_to, reply_from: None, silent, queued_at: now, state: OutgoingState::Queued });
        reference_id
    }

    /// Makes a queued reply a private one: the message it answers is in the group conversation `token`.
    pub fn set_reply_from(&mut self, reference_id: &str, token: String) {
        if let Some(outgoing) = self.outbox.iter_mut().find(|outgoing| outgoing.reference_id == reference_id && outgoing.reply_to.is_some()) {
            outgoing.reply_from = Some(token);
        }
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

    /// Takes a message back out of the outbox to change it (Edit on a pending or failed message): only while it has
    /// not left, waiting its turn or refused, so a message on its way or unconfirmed is never taken back and sent too.
    pub fn take_back(&mut self, reference_id: &str) -> Option<Outgoing> {
        let outgoing = self.outbox.iter().find(|outgoing| outgoing.reference_id == reference_id)?;
        if !outgoing.can_take_back() {
            return None;
        }
        self.discard(reference_id)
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

/// Where [`splices`] would drop items of `old` and put new ones in their place: each dropped item (one `new` does not
/// have) with the item (one `old` does not have) that comes where it was, one for one in order, as (old place, new
/// place). A view can let the dropped item stand for the new one, keeping its place on screen, where removing one item
/// and inserting another loses it.
pub fn replacements<T: Eq + std::hash::Hash>(old: &[T], new: &[T]) -> Vec<(usize, usize)> {
    let in_new: std::collections::HashSet<&T> = new.iter().collect();
    let in_old: std::collections::HashSet<&T> = old.iter().collect();
    let mut pairs = Vec::new();
    for splice in splices(old, new) {
        let dropped = (splice.position..splice.position + splice.removed).filter(|at| !in_new.contains(&old[*at]));
        let added = splice.added.filter(|at| !in_old.contains(&new[*at]));
        pairs.extend(dropped.zip(added));
    }
    pairs.sort_unstable();
    pairs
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
    fn replacements_pair_what_goes_with_what_comes_in_its_place() {
        // A pending message become sent, at the foot.
        assert_eq!(replacements(&["a", "b", "p1"], &["a", "b", "m1"]), vec![(2, 2)]);
        // A picture run split by a deletion: the run's place goes to the deleted message, the rest is inserted.
        assert_eq!(replacements(&["a", "g1", "z"], &["a", "m1", "g2", "z"]), vec![(1, 1)]);
        // Two lines folding into a run: the first's place goes to the run, the second goes.
        assert_eq!(replacements(&["a", "m1", "m2"], &["a", "s1"]), vec![(1, 1)]);
        // A row that moves is not dropped, and nothing changed pairs nothing.
        assert_eq!(replacements(&["line", "a", "b"], &["a", "line", "b"]), vec![]);
        assert_eq!(replacements(&["a", "b"], &["a", "b"]), vec![]);
        // Several places at once, each with its own.
        assert_eq!(replacements(&["x", "a", "y", "b"], &["x2", "a", "y2", "b", "c"]), vec![(0, 0), (2, 2)]);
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
        let order: Vec<i64> = timeline.entries().iter().map(|entry| match entry { Entry::Message(message) => message.id, _ => 0 }).collect();
        assert_eq!(order, vec![10, 20, 30]);
    }

    /// The entries as ids, a gap as `-1` and a thread's summary as `-2`.
    fn shown(timeline: &Timeline) -> Vec<i64> {
        timeline
            .entries()
            .iter()
            .map(|entry| match entry {
                Entry::Message(message) | Entry::ThreadReply(message) => message.id,
                Entry::Gap(_) => -1,
                Entry::Thread(_) => -2,
                Entry::Pending(_) | Entry::ThreadPending(_) => 0,
            })
            .collect()
    }

    fn ascending(ids: std::ops::RangeInclusive<i64>) -> Vec<Message> {
        ids.map(|id| message(id, "m")).collect()
    }

    #[test]
    fn a_jump_opens_a_run_with_a_gap_that_fills_until_it_closes() {
        let mut timeline = Timeline::new();
        // The newest: 91 to 100.
        timeline.apply_history(page(ascending(91..=100).into_iter().rev().collect(), Some(91)), 10);
        // Around 40, 3 each way: 38, 39, 40 and 41, 42, 43.
        let applied = timeline.apply_context(page(ascending(38..=43), Some(43)), 40, 3);
        assert_eq!(applied.added, vec![38, 39, 40, 41, 42, 43]);
        assert_eq!(timeline.gaps(), vec![Gap { after: 43, before: 91 }]);
        assert_eq!(shown(&timeline), [ascending(38..=43), vec![message(-1, "")], ascending(91..=100)].concat().iter().map(|message| message.id).collect::<Vec<_>>());
        // Above the jump, older history goes on from it; waiting goes on from the newest.
        assert_eq!((timeline.older_offset(), timeline.has_older(), timeline.newest_seen()), (Some(38), true, Some(100)));
        let runs = timeline.cached_runs(None);
        assert_eq!(runs.iter().map(|run| (run.from, run.to, run.messages.len())).collect::<Vec<_>>(), vec![(38, 43, 6), (91, i64::MAX, 10)]);

        // Scrolling down into it: 44 to 53.
        let gap = timeline.gaps()[0];
        timeline.apply_gap(page(ascending(44..=53), Some(53)), gap, GapEdge::Older, 10);
        assert_eq!(timeline.gaps(), vec![Gap { after: 53, before: 91 }]);
        // Scrolling up into it, past where the other side reached: it closes.
        let gap = timeline.gaps()[0];
        timeline.apply_gap(page(ascending(50..=90).into_iter().rev().collect(), Some(50)), gap, GapEdge::Newer, 41);
        assert!(timeline.gaps().is_empty());
        assert_eq!(timeline.cached_runs(None).iter().map(|run| (run.from, run.messages.len())).collect::<Vec<_>>(), vec![(38, 63)], "one run again, from 38");
        // A gap gone already is not filled twice.
        assert!(timeline.apply_gap(page(vec![], None), gap, GapEdge::Newer, 10).is_empty());
    }


    fn descending(ids: std::ops::RangeInclusive<i64>) -> Vec<Message> {
        ascending(ids).into_iter().rev().collect()
    }

    /// The runs as (from, to, how many messages).
    fn runs_of(runs: &[CachedRun]) -> Vec<(i64, i64, usize)> {
        runs.iter().map(|run| (run.from, run.to, run.messages.len())).collect()
    }

    /// Through the cache's JSON and back into a new timeline, as a new start does.
    fn restarted(timeline: &Timeline, keep: Option<i64>) -> Timeline {
        let json = serde_json::to_string(&timeline.cached_runs(keep)).unwrap();
        let mut restarted = Timeline::new();
        restarted.restore(serde_json::from_str(&json).unwrap());
        restarted
    }

    #[test]
    fn the_cache_keeps_the_runs_and_their_gaps() {
        let mut timeline = Timeline::new();
        timeline.apply_latest(page(descending(91..=100), Some(91)), 10);
        timeline.apply_context(page(ascending(38..=43), Some(43)), 40, 3);
        let restored = restarted(&timeline, None);
        assert_eq!(shown(&restored), shown(&timeline), "the older run, the gap, the newest run");
        // What came after the cache was written is not known: the newest run holds up to its newest message.
        assert_eq!(restored.gaps(), vec![Gap { after: 43, before: 91 }]);
        assert_eq!((restored.older_offset(), restored.has_older(), restored.newest_seen()), (Some(38), true, None));
        assert_eq!(restored.read_marker_for(100), None, "nothing from the server yet: nothing to mark");
        // A gap from the cache fills from the server as any.
        let mut filling = restored.clone();
        filling.apply_gap(page(ascending(44..=53), Some(53)), Gap { after: 43, before: 91 }, GapEdge::Older, 10);
        assert_eq!(filling.gaps(), vec![Gap { after: 53, before: 91 }]);
        // Started from the first message, it knows there is nothing older.
        let mut whole = Timeline::new();
        whole.apply_latest(page(descending(1..=5), Some(1)), 10);
        assert!(!restarted(&whole, None).has_older());
    }

    #[test]
    fn the_servers_newest_page_replaces_the_cached_newest_run() {
        let mut timeline = Timeline::new();
        timeline.apply_latest(page(descending(51..=100), Some(51)), 50);
        timeline.apply_context(page(ascending(18..=22), Some(22)), 20, 2);
        let mut restored = restarted(&timeline, None);
        assert_eq!(restored.stale_runs(), vec![(22, 5)], "the older run is to be asked for again, not the newest");
        // The server's newest 30, two of them new: what they do not reach of the cached newest run goes, as without a
        // cache, and the run left above it keeps its gap.
        let applied = restored.apply_latest(page(descending(73..=102), Some(73)), 30);
        assert_eq!(applied.removed, (51..=72).collect::<Vec<_>>());
        assert_eq!(restored.gaps(), vec![Gap { after: 22, before: 73 }]);
        assert_eq!(restored.newest_seen(), Some(102));
        assert_eq!(restored.stale_runs(), vec![(22, 5)]);

        // Many new: the page does not reach the cached newest run, which goes whole.
        let mut restored = restarted(&timeline, None);
        restored.apply_latest(page(descending(301..=330), Some(301)), 30);
        assert_eq!(restored.gaps(), vec![Gap { after: 22, before: 301 }]);
        assert!(restored.message(100).is_none());
    }

    #[test]
    fn a_stale_run_asked_again_takes_what_the_server_has() {
        let mut timeline = Timeline::new();
        timeline.apply_latest(page(descending(91..=100), Some(91)), 10);
        timeline.apply_context(page(ascending(38..=43), Some(43)), 40, 3);
        let mut restored = restarted(&timeline, None);
        restored.apply_latest(page(descending(91..=100), Some(91)), 10);
        let (to, held) = restored.stale_runs()[0];
        assert_eq!((to, held), (43, 6));
        // While away, 41 was edited and 40 expired: the server gives the run without 40, 41 as it is now.
        let mut edited = message(41, "edited");
        edited.last_edit_timestamp = Some(1);
        let mut given: Vec<Message> = ascending(36..=43).into_iter().filter(|message| message.id != 40 && message.id != 41).collect();
        given.push(edited);
        given.sort_by_key(|message| std::cmp::Reverse(message.id));
        let limit = given.len();
        let applied = restored.apply_refresh(page(given, Some(36)), to, limit);
        assert_eq!(applied.removed, vec![40]);
        assert_eq!(restored.message(41).unwrap().message, "edited");
        assert!(restored.stale_runs().is_empty(), "asked once");
        assert_eq!(restored.gaps(), vec![Gap { after: 43, before: 91 }]);
        assert_eq!(restored.older_offset(), Some(36));
    }

    #[test]
    fn the_cache_is_bounded() {
        let mut timeline = Timeline::new();
        // The newest run, 250 long: its newest 100 are kept, and the run starts where they do.
        timeline.apply_latest(page(descending(1751..=2000), Some(1751)), 250);
        // Four older runs, the one at 1000 read further: 150 long.
        for target in [200, 400, 600] {
            timeline.apply_context(page(ascending(target - 2..=target + 3), Some(target + 3)), target, 3);
        }
        timeline.apply_context(page(ascending(925..=1074), Some(1074)), 1000, 74);
        let runs = timeline.cached_runs(None);
        assert_eq!(runs_of(&runs), vec![(598, 603, 6), (975, 1074, 100), (1901, i64::MAX, 100)], "the newest, then the newest others, at their newest end");
        // The place left at, in an older run: that run first, around the place.
        let runs = timeline.cached_runs(Some(200));
        assert_eq!(runs_of(&runs), vec![(198, 203, 6), (975, 1074, 100), (1901, i64::MAX, 100)]);
        let runs = timeline.cached_runs(Some(940));
        assert_eq!(runs_of(&runs), vec![(598, 603, 6), (925, 1024, 100), (1901, i64::MAX, 100)]);
        assert!(runs.iter().all(|run| run.messages.len() <= CACHED_RUN) && runs.len() <= CACHED_RUNS);
        // The place in the newest run, above its newest 100: the messages around it as a run of their own, and one
        // older run fewer.
        let runs = timeline.cached_runs(Some(1800));
        assert_eq!(runs_of(&runs), vec![(975, 1074, 100), (1751, 1850, 100), (1901, i64::MAX, 100)]);
        // Just above them: the newest run's kept messages reach down to it.
        let runs = timeline.cached_runs(Some(1880));
        assert_eq!(runs_of(&runs), vec![(598, 603, 6), (975, 1074, 100), (1830, i64::MAX, 171)]);
        // Restored, a run cut short shows a gap where it lost messages.
        let restored = restarted(&timeline, Some(940));
        assert_eq!(restored.gaps(), vec![Gap { after: 603, before: 925 }, Gap { after: 1024, before: 1901 }]);
    }

    #[test]
    fn a_restore_leaves_out_what_makes_no_sense() {
        let mut timeline = Timeline::new();
        timeline.restore(vec![
            CachedRun { from: 50, to: 40, messages: ascending(40..=50) },
            CachedRun { from: 60, to: 70, messages: Vec::new() },
            // A message outside its run's ends is not the run's.
            CachedRun { from: 80, to: i64::MAX, messages: [ascending(80..=82), vec![message(5, "stray")]].concat() },
        ]);
        assert_eq!(shown(&timeline), vec![80, 81, 82]);
        assert!(timeline.gaps().is_empty());
        assert!(Timeline::new().cached_runs(None).is_empty());
    }

    #[test]
    fn a_cleared_history_in_a_page_drops_what_came_before() {
        let mut timeline = Timeline::new();
        timeline.restore(vec![CachedRun { from: 1, to: i64::MAX, messages: ascending(1..=10) }]);
        let mut newest = descending(11..=14);
        newest.insert(1, system(12, "history_cleared", None));
        newest.retain(|message| message.id != 12 || message.is_system());
        let applied = timeline.apply_latest(page(newest, Some(11)), 10);
        assert_eq!(shown(&timeline), vec![12, 13, 14]);
        assert!(applied.removed.contains(&1) && !applied.added.contains(&11));
        assert!(!timeline.has_older());
    }

    #[test]
    fn a_gap_closes_when_a_side_runs_out() {
        let mut timeline = Timeline::new();
        timeline.apply_history(page(ascending(91..=100).into_iter().rev().collect(), Some(91)), 10);
        timeline.apply_context(page(ascending(38..=43), Some(43)), 40, 3);
        let gap = timeline.gaps()[0];
        // Fewer than asked for, forwards: the page reached the newest, so the runs meet.
        timeline.apply_gap(page(ascending(44..=60), Some(60)), gap, GapEdge::Older, 50);
        assert!(timeline.gaps().is_empty());

        // A jump near the start: fewer before it than asked for, so there is nothing older.
        let mut timeline = Timeline::new();
        timeline.apply_history(page(ascending(91..=100).into_iter().rev().collect(), Some(91)), 10);
        timeline.apply_context(page(ascending(1..=8), Some(8)), 3, 5);
        assert!(!timeline.has_older() && timeline.older_offset().is_none());
        assert_eq!(timeline.gaps(), vec![Gap { after: 8, before: 91 }]);
    }

    #[test]
    fn a_jump_that_reaches_the_newest_leaves_no_gap() {
        let mut timeline = Timeline::new();
        timeline.apply_history(page(ascending(91..=100).into_iter().rev().collect(), Some(91)), 10);
        // Around 88, 5 each way: only 89 and 90 are newer before the newest run... and the run itself.
        timeline.apply_context(page(ascending(84..=93), Some(93)), 88, 5);
        assert!(timeline.gaps().is_empty());
        assert_eq!(timeline.older_offset(), Some(84));
        // Fewer newer than asked for: it reached the newest.
        let mut timeline = Timeline::new();
        timeline.apply_history(page(ascending(91..=100).into_iter().rev().collect(), Some(91)), 10);
        timeline.apply_context(page(ascending(60..=70), Some(70)), 65, 20);
        assert!(timeline.gaps().is_empty(), "the newer side ran out, so nothing lies between");
    }

    #[test]
    fn new_messages_and_a_cleared_history_keep_the_runs_right() {
        let mut timeline = Timeline::new();
        timeline.apply_history(page(ascending(91..=100).into_iter().rev().collect(), Some(91)), 10);
        timeline.apply_context(page(ascending(38..=43), Some(43)), 40, 3);
        timeline.apply_new(page(vec![message(101, "new")], Some(101)));
        assert_eq!(timeline.gaps(), vec![Gap { after: 43, before: 91 }]);
        // The recent messages, checking an echo, reach below the newest run: as unbroken.
        let mut recent = ascending(80..=101);
        recent.retain(|message| message.id != 85);
        timeline.apply_new(page(recent, None));
        assert_eq!(timeline.gaps(), vec![Gap { after: 43, before: 80 }]);
        let applied = timeline.apply_new(page(vec![system(102, "history_cleared", None)], Some(102)));
        assert!(applied.removed.contains(&40) && applied.removed.contains(&101));
        assert!(timeline.gaps().is_empty() && !timeline.has_older());
    }

    fn in_thread(mut message: Message, root: i64, replies: u32) -> Message {
        message.is_thread = true;
        message.thread_id = Some(root);
        message.thread_title = Some("Plans".into());
        message.thread_replies = Some(replies);
        message
    }

    #[test]
    fn a_threads_replies_fold_under_its_first_message() {
        let mut timeline = Timeline::new();
        let mut messages = vec![in_thread(message(10, "root"), 10, 2), message(11, "between")];
        let mut created = in_thread(system(12, "thread_created", None), 10, 2);
        created.message_type = talk_api::chat::MessageType::System;
        messages.push(created);
        messages.push(in_thread(message(13, "first reply"), 10, 2));
        messages.push(message(14, "after"));
        messages.push(in_thread(message(15, "second reply"), 10, 2));
        // A reply in a thread whose first message is not held shows as itself.
        messages.push(in_thread(message(16, "elsewhere"), 3, 7));
        timeline.apply_history(page(messages.into_iter().rev().collect(), Some(10)), 50);
        assert_eq!(shown(&timeline), vec![10, -2, 11, 14, 16]);
        let Entry::Thread(summary) = &timeline.entries()[1] else { panic!("a summary") };
        assert_eq!((summary.title.as_str(), summary.replies, summary.newest(), summary.open), ("Plans", 2, 15, false));
        assert_eq!(summary.held.iter().map(|message| message.id).collect::<Vec<_>>(), vec![13, 15], "its notice is not a reply");

        // Open, its replies show under it.
        assert!(timeline.set_thread_open(10, true));
        assert_eq!(shown(&timeline), vec![10, -2, 13, 15, 11, 14, 16]);
        assert!(!timeline.thread_wants_replies(10));
        assert_eq!((timeline.folded_into(13), timeline.folded_into(16), timeline.folded_into(10)), (Some(10), None, None));
        // A reply arrives: counted, shown in the thread, not at the foot.
        timeline.apply_new(page(vec![in_thread(message(17, "third"), 10, 3)], Some(17)));
        assert_eq!(shown(&timeline), vec![10, -2, 13, 15, 17, 11, 14, 16]);
        // A reply on its way into the open thread waits under it, not at the foot.
        timeline.queue(OutgoingContent::Text("mine".into()), Some(13), false, 0);
        assert_eq!(timeline.thread_for_reply(13), Some(10));
        assert!(matches!(timeline.entries()[5], Entry::ThreadPending(_)));
        assert!(timeline.set_thread_open(10, false));
        assert_eq!(shown(&timeline), vec![10, -2, 11, 14, 16, 0], "closed, at the foot as any");
    }

    #[test]
    fn a_long_thread_shows_its_newest_replies_and_wants_the_rest() {
        let mut timeline = Timeline::new();
        let mut messages = vec![in_thread(message(1, "root"), 1, 30)];
        messages.extend((20..=24).map(|id| in_thread(message(id, "reply"), 1, 30)));
        timeline.apply_history(page(messages.into_iter().rev().collect(), Some(1)), 50);
        timeline.set_thread_open(1, true);
        assert!(timeline.thread_wants_replies(1), "5 of 30 held");
        timeline.apply_thread(page((25..=40).rev().map(|id| in_thread(message(id, "reply"), 1, 30)).collect(), Some(25)));
        assert!(!timeline.thread_wants_replies(1));
        let entries = timeline.entries();
        let Entry::Thread(summary) = &entries[1] else { panic!("a summary") };
        assert_eq!((summary.replies, summary.not_shown), (30, 20));
        assert_eq!(shown(&timeline)[2..], (31..=40).collect::<Vec<_>>()[..]);
        assert!(timeline.gaps().is_empty(), "a thread's history belongs to no run");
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
    fn a_reply_keeps_its_quote_when_it_changes() {
        // A reply from Talk Desktop and the reaction to it, as Talk 25.0.10 sent them (trimmed): the reaction's
        // parent is the reply without its own parent.
        let reply: Message = serde_json::from_value(serde_json::json!({
            "id": 1860, "token": "ksmt6bu9", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob",
            "timestamp": 1_798_018_380, "message": "Talk Desktop replies to your Vox heading.", "messageParameters": [],
            "systemMessage": "", "messageType": "comment", "isReplyable": true, "markdown": true,
            "parent": {
                "id": 1844, "token": "ksmt6bu9", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
                "timestamp": 1_798_018_120, "message": "# Heading edited in Vox", "messageParameters": [],
                "systemMessage": "", "messageType": "comment", "isReplyable": true, "markdown": true
            }
        }))
        .unwrap();
        let reaction: Message = serde_json::from_value(serde_json::json!({
            "id": 1861, "token": "ksmt6bu9", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
            "timestamp": 1_798_018_400, "message": "👍", "messageParameters": [], "systemMessage": "reaction",
            "messageType": "system", "isReplyable": false, "markdown": false,
            "parent": {
                "id": 1860, "token": "ksmt6bu9", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob",
                "timestamp": 1_798_018_380, "message": "Talk Desktop replies to your Vox heading.",
                "messageParameters": [], "systemMessage": "", "messageType": "comment", "isReplyable": true,
                "reactions": {"👍": 1}, "markdown": true, "reactionsSelf": ["👍"]
            }
        }))
        .unwrap();
        let mut timeline = Timeline::new();
        timeline.apply_new(page(vec![reply], None));
        let applied = timeline.apply_new(page(vec![reaction], None));
        assert_eq!(applied.changed, vec![1860]);
        let shown = timeline.message(1860).unwrap();
        assert_eq!(shown.reactions.get("👍"), Some(&1));
        assert_eq!(shown.parent.as_ref().map(talk_api::chat::Parent::id), Some(1844), "the quote stays");
        // A change that does carry a parent takes it.
        let mut edited = message(1860, "edited");
        edited.parent = Some(talk_api::chat::Parent::Deleted { id: 1844, deleted: true });
        timeline.apply_new(page(vec![system(1862, "message_edited", Some(edited))], None));
        assert!(matches!(timeline.message(1860).unwrap().parent, Some(talk_api::chat::Parent::Deleted { id: 1844, .. })));
    }

    #[test]
    fn who_reacted_changes_where_the_counts_stay() {
        let reacted = |id: i64, count: u32| {
            let mut message = message(50, "hello");
            message.reactions.insert("👍".into(), count);
            message.id = id;
            message
        };
        let fingerprints = |timeline: &Timeline| {
            let message = timeline.message(50).unwrap();
            (crate::reactions::fingerprint(message), crate::rows::fingerprint_message(message, false))
        };
        let mut timeline = Timeline::new();
        timeline.apply_new(page(vec![reacted(50, 1)], None));
        let before = fingerprints(&timeline);
        // Bob takes his back and Carol gives the same one: the counts are as they were.
        let applied = timeline.apply_new(page(vec![system(51, "reaction_revoked", Some(reacted(50, 0))), system(52, "reaction", Some(reacted(50, 1)))], None));
        assert_eq!(applied.changed, vec![50, 50]);
        assert_eq!(timeline.message(50).unwrap().reactions.get("👍"), Some(&1));
        assert_eq!(timeline.message(50).unwrap().reactions_seen, 52);
        let after = fingerprints(&timeline);
        assert_ne!(before.0, after.0, "who reacted is asked again");
        assert_ne!(before.1, after.1, "the row is drawn again");
        // An edit afterwards, and the message again in a history page, keep the mark.
        let mut edited = reacted(50, 1);
        edited.message = "hello there".into();
        timeline.apply_new(page(vec![system(53, "message_edited", Some(edited))], None));
        assert_eq!(timeline.message(50).unwrap().reactions_seen, 52);
        assert_eq!(crate::reactions::fingerprint(timeline.message(50).unwrap()), after.0, "an edit is not a reaction");
        timeline.apply_history(page(vec![reacted(50, 1)], Some(50)), 1);
        assert_eq!(timeline.message(50).unwrap().reactions_seen, 52);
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
    fn a_page_from_before_ones_own_change_does_not_undo_it() {
        let mut timeline = Timeline::new();
        timeline.apply_new(page(vec![message(50, "hello")], None));
        // The person reacts; the server's answer shows it.
        let mine = std::collections::BTreeMap::from([("👍".to_string(), 1)]);
        timeline.set_reactions(50, mine.clone(), vec!["👍".into()]);
        // A page that came before the answer: someone's earlier reaction, the message as it was then.
        let mut then = message(50, "hello");
        then.reactions = std::collections::BTreeMap::from([("🎉".to_string(), 1)]);
        let mut pinned = message(50, "hello");
        pinned.reactions = then.reactions.clone();
        let stale = page(vec![system(51, "reaction", Some(then.clone())), system(52, "message_pinned", Some(pinned))], None);
        let applied = timeline.apply_new_keeping(stale.clone(), &BTreeSet::from([50]));
        assert_eq!(timeline.message(50).unwrap().reactions, mine, "the answer stays");
        assert!(timeline.message(52).is_some(), "a notice in it still shows");
        assert!(applied.changed.is_empty());
        assert_eq!(timeline.newest_seen(), Some(52), "waiting goes on after it");
        // Without the change to keep, the page is the message as it is.
        timeline.apply_new(stale);
        assert_eq!(timeline.message(50).unwrap().reactions, then.reactions);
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
    fn only_text_that_has_not_left_is_taken_back() {
        let mut timeline = Timeline::new();
        let queued = timeline.queue(OutgoingContent::Text("queued".into()), Some(5), false, 0);
        let sending = timeline.queue(OutgoingContent::Text("sending".into()), None, false, 0);
        let failed = timeline.queue(OutgoingContent::Text("failed".into()), None, false, 0);
        let file = timeline.queue(OutgoingContent::File { name: "a.png".into(), source: "/a.png".into(), size: None, caption: None, voice: false }, None, false, 0);
        timeline.set_state(&sending, OutgoingState::Sending);
        timeline.set_state(&failed, OutgoingState::Failed { reason: "too long".into() });
        assert_eq!(timeline.take_back(&sending), None, "on its way: it may arrive");
        timeline.set_state(&sending, OutgoingState::Unconfirmed);
        assert_eq!(timeline.take_back(&sending), None, "unconfirmed: it may have arrived");
        assert_eq!(timeline.take_back(&file), None, "a file is not text to change");
        let taken = timeline.take_back(&queued).expect("queued");
        assert_eq!((taken.content, taken.reply_to), (OutgoingContent::Text("queued".into()), Some(5)));
        assert!(timeline.take_back(&failed).is_some());
        assert_eq!(timeline.outbox().len(), 2);
        assert_eq!(timeline.take_back("unknown"), None);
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
        // A wait's answer with no message, only the header (another participant read further): it is a change.
        let applied = timeline.apply_new(ChatPage { messages: vec![], last_given: None, last_common_read: Some(10) });
        assert!(applied.read && !applied.is_empty());
        let applied = timeline.apply_new(ChatPage { messages: vec![], last_given: None, last_common_read: Some(5) });
        assert!(applied.is_empty(), "an older common read changes nothing");
        assert!(timeline.apply_new(ChatPage { messages: vec![], last_given: None, last_common_read: Some(10) }).is_empty());
        assert!(timeline.is_read_by_all(10) && !timeline.is_read_by_all(11));
    }
}
