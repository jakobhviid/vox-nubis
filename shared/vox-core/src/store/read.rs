//! Read state: what the person has seen of each conversation, what the server was told, and what Talk cannot hold
//! (docs/store.md, 2.4; stage 3). One [`ConversationRead`] per conversation, whatever the number of views showing it
//! (the main window's timeline, a call's chat): each view reports what it has on screen ([`Reads::saw`]), and the
//! store merges. So a reply seen in the call's chat is seen in the main window, and both apps count alike.
//!
//! **What it holds per conversation.**
//! - The read marker (`timeline::ReadMarker`): the newest message seen, the marker the server took, and the hold Mark
//!   Unread from Here puts on it until the person writes or comes back. A new one each time the conversation opens.
//! - What was seen of its threads (`threads::Seen`): Talk keeps one read marker per conversation and none per thread,
//!   so a reply folded into its summary far up is new until its summary or the thread is seen, though Talk's marker
//!   passes it as soon as a newer message is read. This is what Talk cannot hold; it is kept on disk while a thread has
//!   a reply not seen ([`Kept`], the `thread_seen` table), so it holds after the conversation closes and after a
//!   restart.
//! - While a view has it open, what the read rules need of its timeline ([`Held`], from each snapshot); once it
//!   closes, the replies from others not yet seen, by thread.
//!
//! **The rules.**
//! - The marker moves forward only as far as the person has looked (PRINCIPLES.md, 2): [`Reads::to_send`] is the
//!   marker for what was seen and not yet asked for, as [`Held::marker_for`] gives it (the newest the server gave
//!   once the newest shown is seen), and nothing while held. The driver sends it as an intent of the person's
//!   (`Gesture::Seen`).
//! - At the foot, everything shown on its own is seen, and a folded reply only as far as its thread was seen: the
//!   marker never passes a reply folded far up that way. A summary on screen sees its replies and reads the
//!   conversation only up to its first message (S2).
//! - The row counts the server's unread messages (or what the timeline has left after a mark the server has not
//!   taken), plus the replies from others not seen at or before the marker: those the server no longer counts.
//! - A marker that rose on the server beyond any this device asked for was moved on another device: while no view
//!   has the conversation open here, the replies up to it count as read too, as the other device showed them.

use crate::rows::Item;
use crate::threads::{Seen, Unread};
use crate::timeline::ReadMarker;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What the read rules need of an open conversation's timeline, from one of its snapshots: every message held (a
/// thread's folded replies too) and whether it counts as unread (someone else's, not a system message), those shown
/// on their own, each thread's summary, and the newest message the server gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    messages: BTreeMap<i64, bool>,
    shown: BTreeMap<i64, bool>,
    threads: BTreeMap<i64, HeldThread>,
    newest: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HeldThread {
    title: String,
    /// Its replies held, and whether each counts as unread.
    replies: BTreeMap<i64, bool>,
    /// The newest message the summary stands for: seeing it sees the replies held.
    newest: i64,
}

impl Held {
    /// From a snapshot's items, for the account whose messages `own` names; `newest`, the timeline's newest message as the server gave
    /// it (`Timeline::read_marker`), none before the server gave anything (a cached view).
    pub fn of(items: &[Item], own: &crate::store::identities::Own, newest: Option<i64>) -> Self {
        let counts = |message: &talk_api::chat::Message| !own.is_mine(message) && !message.is_system();
        let mut held = Held { newest, ..Held::default() };
        for item in items {
            match item {
                Item::Message(message) => {
                    held.messages.insert(message.id, counts(message));
                    held.shown.insert(message.id, counts(message));
                }
                Item::ThreadReply(message) => {
                    held.shown.insert(message.id, counts(message));
                }
                Item::Thread(thread) => {
                    let replies: BTreeMap<i64, bool> = thread.held.iter().map(|reply| (reply.id, counts(reply))).collect();
                    held.messages.extend(replies.iter().map(|(id, counts)| (*id, *counts)));
                    held.threads.insert(thread.root, HeldThread { title: thread.title.clone(), replies, newest: thread.newest });
                }
                _ => {}
            }
        }
        held
    }

    /// The newest message held.
    fn newest_held(&self) -> i64 {
        self.messages.keys().next_back().copied().unwrap_or(0)
    }

    /// The marker to send once the person has seen up to `seen`: `seen` while newer
    /// messages are held, and the newest the server gave once the newest held is seen (never behind one's own sent
    /// message). None before the server gave anything.
    pub fn marker_for(&self, seen: i64) -> Option<i64> {
        let newest = self.newest?.max(self.newest_held());
        Some(if seen >= self.newest_held() { newest } else { seen.min(newest) })
    }

    /// Where Mark Unread from Here puts the marker: the message held before `id`, or the id just below it. None for a message not held.
    pub fn marker_before(&self, id: i64) -> Option<i64> {
        self.messages.contains_key(&id).then(|| self.messages.range(..id).next_back().map_or(id - 1, |(before, _)| *before))
    }

    /// Messages held after `marker` that count as unread, folded replies too: what the row counts after a mark.
    fn left_after(&self, marker: i64) -> u32 {
        self.messages.range(marker.saturating_add(1)..).filter(|(_, counts)| **counts).count() as u32
    }

    /// Messages shown on their own after `seen` that count: the jump button's, as a folded reply is not below.
    fn below(&self, seen: i64) -> u32 {
        self.shown.range(seen.saturating_add(1)..).filter(|(_, counts)| **counts).count() as u32
    }

    /// The newest message seen with the timeline at its foot: every message shown on its own, and a folded reply only
    /// as far as its thread was seen.
    fn newest_at_foot(&self, seen: &Seen) -> i64 {
        let shown = self.shown.keys().next_back().copied().unwrap_or(0);
        let folded = self.threads.iter().filter_map(|(root, thread)| thread.replies.keys().filter(|id| **id <= seen.seen(*root)).max().copied()).max().unwrap_or(0);
        shown.max(folded)
    }

    /// The rows on screen, by their keys (`rows::Row::key`), see what they show of the threads: a summary (`t<root>`)
    /// every reply it holds, a reply under its open summary (`m<id>`) its thread up to itself. Whether that changed
    /// anything.
    fn see_keys(&self, seen: &mut Seen, keys: &[&str]) -> bool {
        let mut changed = false;
        for key in keys {
            if let Some(root) = key.strip_prefix('t').and_then(|root| root.parse::<i64>().ok()) {
                if let Some(thread) = self.threads.get(&root) {
                    changed |= seen.see(root, thread.newest);
                }
            } else if let Some(id) = key.strip_prefix('m').and_then(|id| id.parse::<i64>().ok()) {
                if let Some((root, _)) = self.threads.iter().find(|(_, thread)| thread.replies.contains_key(&id)) {
                    changed |= seen.see(*root, id);
                }
            }
        }
        changed
    }
}

/// What the store keeps on disk of a conversation's read state (the `thread_seen` table): what was seen of its
/// threads, the replies from others known and not seen, by thread, and the newest marker this device asked for (so a
/// marker that rose meanwhile is told apart from one's own). Kept only while a reply is not seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    pub seen: Seen,
    pub replies: BTreeMap<i64, Vec<i64>>,
    pub told: i64,
}

/// One conversation's read state ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct ConversationRead {
    marker: ReadMarker,
    seen: Seen,
    /// The newest marker asked of the server for what was seen, not yet answered or refused.
    asked: i64,
    /// The newest marker this device told the server, by any route (what was seen, a row, writing, Undo).
    told: i64,
    /// Before Mark Unread from Here: the marker and the "New Messages" line, for Undo and for its failure, until the
    /// person writes or comes back.
    undo: Option<(i64, i64)>,
    /// While a view has it open: its timeline as the read rules need it.
    held: Option<Held>,
    /// Replies from others known, by thread, from timelines closed or the disk: counted while not seen.
    known: BTreeMap<i64, BTreeSet<i64>>,
    open: bool,
    /// Rises with every change a view draws, so a view lays out again only when it changed.
    version: u64,
}

impl ConversationRead {
    /// Each thread's replies from others not seen: the timeline's while open, and those known from before.
    fn unseen(&self) -> BTreeMap<i64, BTreeSet<i64>> {
        let mut unseen: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for (root, replies) in &self.known {
            unseen.entry(*root).or_default().extend(replies.iter().copied());
        }
        if let Some(held) = &self.held {
            for (root, thread) in &held.threads {
                unseen.entry(*root).or_default().extend(thread.replies.iter().filter(|(_, counts)| **counts).map(|(id, _)| *id));
            }
        }
        for (root, replies) in &mut unseen {
            let seen = self.seen.seen(*root);
            replies.retain(|id| *id > seen);
        }
        unseen.retain(|_, replies| !replies.is_empty());
        unseen
    }

    fn changed(&mut self) {
        self.version += 1;
    }
}

/// What a view of a conversation draws of its read state ([`Reads::reading`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// What was seen of the threads, for the summaries' "2 new replies" (`rows::Layout::seen_threads`).
    pub seen: Seen,
    /// Messages from others shown below what was seen: the jump button's count.
    pub unread_below: u32,
    /// The threads with new replies, the newest reply first: the pill at the foot, the threads' list.
    pub threads: Vec<Unread>,
    /// Their replies together: the Threads count.
    pub replies: u32,
    /// Mark Unread from Here holds the marker: what is on screen does not read the conversation.
    pub held: bool,
    /// Rises with every change ([`Reads::version`]).
    pub version: u64,
}

/// Every conversation's read state for one account ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct Reads {
    by_token: HashMap<String, ConversationRead>,
}

impl Reads {
    /// What the disk kept, read back at a start, for conversations not open yet.
    pub fn restore(&mut self, kept: HashMap<String, Kept>) {
        for (token, kept) in kept {
            let entry = self.by_token.entry(token).or_default();
            if entry.open {
                continue;
            }
            entry.seen = kept.seen;
            entry.told = entry.told.max(kept.told);
            entry.known = kept.replies.into_iter().map(|(root, replies)| (root, replies.into_iter().collect())).collect();
        }
    }

    /// A view opened the conversation, whose read marker shows at `marker`: a new read marker from there (the hold of
    /// Mark Unread from Here goes, as the person came back); what was seen of its threads stays. False where a view
    /// has it open already.
    pub fn open(&mut self, token: &str, marker: i64) -> bool {
        let entry = self.by_token.entry(token.to_string()).or_insert_with(|| ConversationRead { seen: Seen::new(marker), ..ConversationRead::default() });
        if entry.open {
            return false;
        }
        entry.open = true;
        entry.marker = ReadMarker::new(marker);
        entry.asked = marker;
        entry.told = entry.told.max(marker);
        entry.undo = None;
        entry.changed();
        true
    }

    /// No view has it open any more: its replies from others not seen are known from now on; the rest goes until it
    /// opens again. The entry goes where nothing is left to count.
    pub fn close(&mut self, token: &str) {
        let Some(entry) = self.by_token.get_mut(token) else { return };
        entry.known = entry.unseen();
        entry.held = None;
        entry.open = false;
        entry.undo = None;
        entry.changed();
    }

    pub fn is_open(&self, token: &str) -> bool {
        self.by_token.get(token).is_some_and(|entry| entry.open)
    }

    /// The open conversation's timeline changed. True when what it counts changed.
    pub fn held(&mut self, token: &str, held: Held) -> bool {
        let Some(entry) = self.by_token.get_mut(token).filter(|entry| entry.open) else { return false };
        if entry.held.as_ref() == Some(&held) {
            return false;
        }
        entry.held = Some(held);
        entry.changed();
        true
    }

    /// A view has these rows on screen while its window is in use: `newest`, the newest message they stand for,
    /// `keys` their keys, `at_foot` whether the newest row shows. True when anything it draws changed.
    pub fn saw(&mut self, token: &str, newest: i64, keys: &[&str], at_foot: bool) -> bool {
        let Some(entry) = self.by_token.get_mut(token).filter(|entry| entry.open) else { return false };
        let Some(held) = entry.held.as_ref() else { return false };
        let threads = held.see_keys(&mut entry.seen, keys);
        let foot = if at_foot { held.newest_at_foot(&entry.seen) } else { 0 };
        let moved = entry.marker.see(newest.max(foot));
        if threads || moved {
            entry.changed();
        }
        threads || moved
    }

    /// A thread's own view shows it up to this reply: its summary no longer counts it. The conversation's marker does
    /// not move for it, as the timeline may hold unread messages before it. True when that changed anything.
    pub fn saw_thread(&mut self, token: &str, root: i64, up_to: i64) -> bool {
        let Some(entry) = self.by_token.get_mut(token) else { return false };
        let changed = entry.seen.see(root, up_to);
        if changed {
            entry.changed();
        }
        changed
    }

    /// The marker to ask the server for, for what was seen: none while held, while nothing new was seen, or before the
    /// server gave the timeline anything.
    pub fn to_send(&self, token: &str) -> Option<i64> {
        let entry = self.by_token.get(token).filter(|entry| entry.open)?;
        let seen = entry.marker.to_send()?;
        let marker = entry.held.as_ref()?.marker_for(seen)?;
        (marker > entry.asked).then_some(marker)
    }

    /// The marker is asked for.
    pub fn asking(&mut self, token: &str, marker: i64) {
        if let Some(entry) = self.by_token.get_mut(token) {
            entry.asked = entry.asked.max(marker);
            entry.told = entry.told.max(marker);
        }
    }

    /// The server took a marker this device asked for (it may be past what was seen: messages not shown).
    pub fn answered(&mut self, token: &str, marker: i64) -> bool {
        let Some(entry) = self.by_token.get_mut(token) else { return false };
        entry.told = entry.told.max(marker);
        if entry.open {
            entry.marker.confirmed(marker);
            entry.changed();
            return true;
        }
        false
    }

    /// Asking for the marker failed: it is asked again with what is seen next, or when the connection is back.
    pub fn failed(&mut self, token: &str) {
        if let Some(entry) = self.by_token.get_mut(token) {
            entry.asked = entry.marker.confirmed_marker();
        }
    }

    /// Mark Unread from Here on message `message`, with the "New Messages" line at `line` before it: the marker is held
    /// (what is on screen does not read again), and Undo keeps the marker the server had and the line, the first of
    /// several not yet undone. Where the marker goes, and the marker Undo goes back to; none for a message the timeline
    /// does not hold.
    pub fn mark_unread_from(&mut self, token: &str, message: i64, line: i64) -> Option<(i64, i64)> {
        let entry = self.by_token.get_mut(token).filter(|entry| entry.open)?;
        let to = entry.held.as_ref()?.marker_before(message)?;
        let before = entry.marker.hold();
        let (before, _) = *entry.undo.get_or_insert((before, line));
        entry.changed();
        Some((to, before))
    }

    /// The server took the marker moved by hand (Mark Unread from Here, Undo, a row's Mark Unread's answer): it is
    /// the server's from now on, behind what was seen.
    pub fn moved_to(&mut self, token: &str, marker: i64) {
        if let Some(entry) = self.by_token.get_mut(token) {
            entry.told = entry.told.max(marker);
            entry.asked = marker;
            entry.marker.moved_back(marker);
            entry.changed();
        }
    }

    /// Mark Unread from Here failed: the hold and the line as they were. The line to draw again.
    pub fn unread_from_failed(&mut self, token: &str) -> Option<i64> {
        let entry = self.by_token.get_mut(token)?;
        let (_, line) = entry.undo.take()?;
        entry.marker.release();
        entry.changed();
        Some(line)
    }

    /// Undo after Mark Unread from Here: the marker to move back to and the line, and what is on screen reads again.
    /// None where there is nothing to take back (the person wrote or came back since).
    pub fn take_undo(&mut self, token: &str) -> Option<(i64, i64)> {
        let entry = self.by_token.get_mut(token)?;
        let undo = entry.undo.take()?;
        entry.marker.release();
        entry.changed();
        Some(undo)
    }

    /// The person came back to the conversation, or wrote in it: what is on screen reads it again.
    pub fn release(&mut self, token: &str) {
        if let Some(entry) = self.by_token.get_mut(token) {
            if entry.marker.is_held() || entry.undo.is_some() {
                entry.marker.release();
                entry.undo = None;
                entry.changed();
            }
        }
    }

    /// The server's marker rose to `marker` in a snapshot (a list, the conversation fetched alone, an answer). Open,
    /// the marker takes it; not open and beyond what this device told, it moved on another device, which showed the
    /// threads' replies up to it too. True when what a view draws changed.
    pub fn rose(&mut self, token: &str, marker: i64) -> bool {
        let Some(entry) = self.by_token.get_mut(token) else { return false };
        if entry.open {
            entry.asked = entry.asked.max(marker);
            let before = entry.marker.seen();
            entry.marker.confirmed(marker);
            if entry.marker.seen() != before {
                entry.changed();
                return true;
            }
            return false;
        }
        if marker > entry.told && entry.seen.read_to(marker) {
            entry.told = marker;
            entry.changed();
            return true;
        }
        false
    }

    /// What a view of the conversation draws.
    pub fn reading(&self, token: &str) -> Reading {
        let Some(entry) = self.by_token.get(token) else { return Reading::default() };
        let held = entry.held.as_ref();
        let unseen = entry.unseen();
        let mut threads: Vec<Unread> = unseen
            .iter()
            .map(|(root, replies)| Unread {
                root: *root,
                title: held.and_then(|held| held.threads.get(root)).map(|thread| thread.title.clone()).unwrap_or_default(),
                replies: replies.len() as u32,
                newest: replies.iter().next_back().copied().unwrap_or(0),
            })
            .collect();
        // Only threads whose summary the timeline holds point anywhere: those known from before wait for it.
        if let Some(held) = held {
            threads.retain(|thread| held.threads.contains_key(&thread.root));
        }
        threads.sort_by_key(|thread| std::cmp::Reverse(thread.newest));
        Reading {
            seen: entry.seen.clone(),
            unread_below: held.map_or(0, |held| held.below(entry.marker.seen())),
            replies: threads.iter().map(|thread| thread.replies).sum(),
            threads,
            held: entry.marker.is_held(),
            version: entry.version,
        }
    }

    /// The replies from others not seen in the conversation's threads: the Threads count, open or not.
    pub fn replies(&self, token: &str) -> u32 {
        self.by_token.get(token).map_or(0, |entry| entry.unseen().values().map(|replies| replies.len() as u32).sum())
    }

    /// Every conversation's Threads count where it has one, for the list's rows.
    pub fn all_replies(&self) -> HashMap<String, u32> {
        self.by_token.keys().map(|token| (token.clone(), self.replies(token))).filter(|(_, replies)| *replies > 0).collect()
    }

    /// The replies from others not seen at or before `marker`: those the server's unread count no longer has, which
    /// the row counts besides.
    pub fn passed(&self, token: &str, marker: i64) -> u32 {
        self.by_token.get(token).map_or(0, |entry| entry.unseen().values().flatten().filter(|id| **id <= marker).count() as u32)
    }

    /// While open: what the timeline has left unread after `marker`, and its newest message, for a mark the server has
    /// not taken.
    pub fn left_after(&self, token: &str, marker: i64) -> Option<(u32, i64)> {
        let held = self.by_token.get(token)?.held.as_ref()?;
        Some((held.left_after(marker), held.newest_held().max(held.newest.unwrap_or(0))))
    }

    /// What changed in the conversation's read state counts up from here.
    pub fn version(&self, token: &str) -> u64 {
        self.by_token.get(token).map_or(0, |entry| entry.version)
    }

    /// The conversation is gone: nothing of it is kept.
    pub fn gone(&mut self, token: &str) {
        self.by_token.remove(token);
    }

    /// What the disk keeps of each conversation: those with a reply not seen.
    pub fn kept(&self) -> HashMap<String, Kept> {
        self.by_token
            .iter()
            .filter_map(|(token, entry)| {
                let unseen = entry.unseen();
                (!unseen.is_empty()).then(|| {
                    let replies = unseen.into_iter().map(|(root, replies)| (root, replies.into_iter().collect())).collect();
                    (token.clone(), Kept { seen: entry.seen.clone(), replies, told: entry.told })
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::chat::Message;

    fn by(actor: &str, id: i64, thread: Option<i64>) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": actor, "timestamp": 1000 + id,
            "messageType": "comment", "systemMessage": "", "message": "x",
            "threadId": thread.unwrap_or(id), "isThread": thread.is_some()
        }))
        .unwrap()
    }

    /// Alice's thread 10 with Carol's reply 13 and Bob's own 15 folded into it, and Carol's 14 after it in the
    /// conversation; the read marker was at 12 as it opened. Bob is the account.
    fn timeline_with_a_thread(open: bool) -> Vec<Item> {
        let root = by("alice", 10, Some(10));
        let replies = vec![by("carol", 13, Some(10)), by("bob", 15, Some(10))];
        let thread = crate::rows::ThreadItem {
            root: 10,
            root_actor: "alice".into(),
            title: "Plans".into(),
            replies: 2,
            last: Some(("Bob".into(), 1015)),
            held: replies.clone(),
            open,
            not_shown: 0,
            newest: 15,
            unread: 0,
        };
        let mut items = vec![Item::Message(Box::new(root)), Item::Thread(Box::new(thread))];
        if open {
            items.extend(replies.into_iter().map(|reply| Item::ThreadReply(Box::new(reply))));
        }
        items.push(Item::Message(Box::new(by("carol", 14, None))));
        items
    }

    fn opened(items: &[Item]) -> Reads {
        let mut reads = Reads::default();
        assert!(reads.open("t", 12));
        reads.held("t", Held::of(items, &crate::store::identities::Own::user("bob"), Some(15)));
        reads
    }

    #[test]
    fn a_folded_reply_is_new_until_its_summary_is_seen() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        let reading = reads.reading("t");
        assert_eq!(reading.threads, vec![Unread { root: 10, title: "Plans".into(), replies: 1, newest: 13 }], "Carol's reply; Bob's own is not new");
        assert_eq!(crate::threads::attention_line(&reading.threads).as_deref(), Some("New reply in Plans"));
        assert_eq!(reading.unread_below, 1, "Carol's 14: the folded reply is the summary's, not below");
        // At the foot, the conversation is read up to Carol's 14, not past the reply folded far up.
        assert!(reads.saw("t", 14, &["m10", "m14"], true));
        assert_eq!(reads.to_send("t"), Some(14));
        // The summary on screen sees every reply it holds: no longer new, and the foot reads up to them.
        assert!(reads.saw("t", 14, &["m10", "t10"], true));
        assert!(reads.reading("t").threads.is_empty());
        assert_eq!(reads.to_send("t"), Some(15), "the newest the server gave");
        assert!(!reads.saw("t", 14, &["t10"], true), "seen already");
    }

    #[test]
    fn a_summary_reads_up_to_its_root_only() {
        // S2: scrolled up to the summary (Carol's 14 under it, off screen): its replies are seen, up to Bob's 15, and
        // the read marker goes no further than its first message, so Carol's 14 stays unread.
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        let summary_reads = match &items[1] {
            Item::Thread(thread) => thread.reads(),
            _ => unreachable!(),
        };
        assert!(reads.saw("t", summary_reads, &["m10", "t10"], false));
        assert_eq!(reads.reading("t").seen.seen(10), 15);
        assert_eq!(reads.to_send("t"), None, "the root 10 is below the marker 12: nothing to send");
        assert_eq!(reads.reading("t").unread_below, 1, "Carol's 14");
    }

    #[test]
    fn a_reply_open_under_its_summary_sees_its_thread_up_to_itself() {
        let items = timeline_with_a_thread(true);
        let mut reads = opened(&items);
        assert!(reads.saw("t", 13, &["m13"], false));
        assert_eq!(reads.reading("t").seen.seen(10), 13);
        assert!(reads.reading("t").threads.is_empty());
        // The thread open in its own view sees it too; an older reply seen later changes nothing.
        assert!(reads.saw_thread("t", 10, 15));
        assert!(!reads.saw_thread("t", 10, 13));
    }

    #[test]
    fn a_reply_seen_in_the_calls_chat_is_seen_in_the_main_window() {
        // Both views report into one state: the call's chat sees the summary, the main window's count follows.
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        assert!(!reads.open("t", 12), "the call's chat joins the open conversation");
        let before = reads.reading("t");
        assert_eq!(before.replies, 1);
        assert!(reads.saw("t", 10, &["t10"], false), "the call's chat has the summary on screen");
        let after = reads.reading("t");
        assert_eq!(after.replies, 0, "the main window draws it seen");
        assert!(after.version > before.version, "and lays out again");
        assert_eq!(reads.replies("t"), 0);
    }

    #[test]
    fn a_folded_reply_passed_by_the_marker_stays_new_after_reopening() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        // A newer message read at the foot: Talk's one marker passes Carol's folded 13.
        reads.saw("t", 14, &["m14"], true);
        let marker = reads.to_send("t").unwrap();
        reads.asking("t", marker);
        reads.answered("t", marker);
        assert_eq!(reads.passed("t", marker), 1, "the row counts it besides the server's count");
        reads.close("t");
        // The echo: the server's marker as this device asked, in a later list, is not another device's.
        assert!(!reads.rose("t", marker));
        assert_eq!(reads.replies("t"), 1, "closed, still new");
        assert!(reads.open("t", marker));
        reads.held("t", Held::of(&items, &crate::store::identities::Own::user("bob"), Some(15)));
        assert_eq!(reads.reading("t").threads.len(), 1, "reopened, still new");
    }

    #[test]
    fn a_folded_reply_passed_by_the_marker_stays_new_after_a_restart() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        reads.saw("t", 14, &["m14"], true);
        reads.asking("t", 14);
        reads.answered("t", 14);
        reads.close("t");
        let kept = reads.kept();
        assert_eq!(kept["t"].replies, BTreeMap::from([(10, vec![13])]));
        // Through the disk's JSON, as a restart reads it.
        let json = serde_json::to_string(&kept["t"]).unwrap();
        let mut restarted = Reads::default();
        restarted.restore(HashMap::from([("t".to_string(), serde_json::from_str(&json).unwrap())]));
        assert_eq!(restarted.replies("t"), 1);
        assert_eq!(restarted.passed("t", 14), 1, "the row counts it before the conversation opens");
        assert!(!restarted.rose("t", 14), "its own marker, kept");
        // Seen at last: nothing is kept any more.
        assert!(restarted.open("t", 14));
        restarted.held("t", Held::of(&items, &crate::store::identities::Own::user("bob"), Some(15)));
        assert!(restarted.saw("t", 10, &["t10"], false));
        assert!(restarted.kept().is_empty());
    }

    #[test]
    fn a_read_on_another_device_reads_the_threads_of_a_conversation_not_open() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        reads.saw("t", 14, &["m14"], true);
        reads.asking("t", 14);
        reads.answered("t", 14);
        reads.close("t");
        assert_eq!(reads.replies("t"), 1);
        // Another device read up to 20, past what this one told: it showed the reply.
        assert!(reads.rose("t", 20));
        assert_eq!(reads.replies("t"), 0);
        assert!(reads.kept().is_empty());
    }

    #[test]
    fn a_read_on_another_device_moves_the_open_conversations_marker() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        assert_eq!(reads.reading("t").unread_below, 1);
        assert!(reads.rose("t", 14), "read up to 14 elsewhere while open here");
        assert_eq!(reads.reading("t").unread_below, 0, "the jump button follows");
        assert_eq!(reads.reading("t").replies, 1, "the folded reply stays the summary's to show");
        reads.saw("t", 14, &["m14"], true);
        assert_eq!(reads.to_send("t"), None, "nothing to send: the server has it");
    }

    #[test]
    fn mark_unread_from_here_holds_every_views_marks() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        reads.saw("t", 14, &["m14"], true);
        reads.asking("t", 14);
        reads.answered("t", 14);
        // One view marks unread from Carol's 14: the marker goes to the message before it, and is held.
        assert_eq!(reads.mark_unread_from("t", 14, 12), Some((13, 14)));
        assert!(reads.reading("t").held);
        reads.moved_to("t", 13);
        // Whichever view looks, nothing is sent: one state for both.
        reads.saw("t", 14, &["m14"], true);
        assert_eq!(reads.to_send("t"), None);
        // A second Mark Unread from Here before Undo keeps the first's marker for Undo.
        assert_eq!(reads.mark_unread_from("t", 13, 11), Some((10, 14)), "Undo still goes back to 14");
        reads.moved_to("t", 10);
        assert_eq!(reads.take_undo("t"), Some((14, 12)));
        assert!(!reads.reading("t").held);
        assert_eq!(reads.take_undo("t"), None, "taken");
        // Coming back after a hold reads again.
        reads.mark_unread_from("t", 14, 12);
        reads.release("t");
        reads.saw("t", 14, &["m14"], true);
        assert_eq!(reads.to_send("t"), Some(14));
        assert_eq!(reads.mark_unread_from("t", 99, 0), None, "a message not held");
    }

    #[test]
    fn a_failed_mark_is_asked_again_and_a_failed_mark_unread_puts_the_line_back() {
        let items = timeline_with_a_thread(false);
        let mut reads = opened(&items);
        reads.saw("t", 14, &["m14"], true);
        let marker = reads.to_send("t").unwrap();
        reads.asking("t", marker);
        assert_eq!(reads.to_send("t"), None, "asked once, not again while on its way");
        // Offline: the request failed. The next look asks again.
        reads.failed("t");
        assert_eq!(reads.to_send("t"), Some(marker));
        assert_eq!(reads.mark_unread_from("t", 14, 12), Some((13, 12)), "Undo goes back to what the server has");
        assert_eq!(reads.unread_from_failed("t"), Some(12));
        assert!(!reads.reading("t").held);
    }

    #[test]
    fn nothing_is_sent_before_the_server_gave_the_timeline_anything() {
        let items = timeline_with_a_thread(false);
        let mut reads = Reads::default();
        reads.open("t", 12);
        reads.held("t", Held::of(&items, &crate::store::identities::Own::user("bob"), None));
        reads.saw("t", 14, &["m14"], true);
        assert_eq!(reads.to_send("t"), None, "a cached view");
        assert!(!reads.saw("u", 1, &[], true), "not open");
    }
}
