//! The open conversation's timeline as rows (DESIGN.md, "The timeline"): what each platform's list shows, in order,
//! each row with a key that names it across changes and a fingerprint of what it shows, so a view keeps a row while it
//! shows the same, changes it in place where it changed (a reaction, an edit), and inserts or removes only the rest.
//!
//! [`Item`]s are the timeline's entries, owned, as [`crate::conversation::ConversationDriver`] hands them to the app;
//! [`layout`] makes them rows: days apart, the "New Messages" line, one person's messages within a few minutes
//! grouped, system messages in a row folded, pictures sent one after another in one bubble, threads' summaries, gaps,
//! messages on their way, and the typing line at the foot. [`changes`] is what a list that applies diffs (the Mac's
//! `NSTableView`) does to go from one layout to the next.

use crate::timeline::{Gap, Outgoing, Timeline};
use crate::i18n::tr;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use talk_api::chat::Message;

/// What the timeline shows: its entries ([`crate::timeline::Entry`]), owned.
#[derive(Clone, Debug)]
pub enum Item {
    Message(Box<Message>),
    Pending(Outgoing),
    /// Messages not loaded between two runs ([`Gap`]).
    Gap(Gap),
    /// A thread's summary under its first message, with the replies held.
    Thread(Box<ThreadItem>),
    /// A reply under its open thread's summary.
    ThreadReply(Box<Message>),
    /// A reply on its way into an open thread, under its replies.
    ThreadPending(Outgoing),
}

/// A thread's summary, as [`crate::timeline::ThreadSummary`] gives it.
#[derive(Clone, Debug)]
pub struct ThreadItem {
    pub root: i64,
    /// Who wrote the first message: under one's own, the summary keeps to one's own side.
    pub root_actor: String,
    pub title: String,
    pub replies: u32,
    /// The newest reply's author and time.
    pub last: Option<(String, i64)>,
    /// The replies held, which count as unread like any message.
    pub held: Vec<Message>,
    pub open: bool,
    pub not_shown: u32,
    pub newest: i64,
    /// Replies held that are new ([`crate::threads::Seen::unread`]): filled in by [`layout`], 0 before.
    pub unread: u32,
}

impl ThreadItem {
    /// The message the summary's row reads for the conversation's read marker when it is seen: the thread's first
    /// message, never its newest reply. Talk has one marker, and a reply may be newer than main messages under the
    /// summary not yet seen, which the marker would pass; the replies are [`crate::threads::Seen`]'s.
    pub fn reads(&self) -> i64 {
        self.root
    }

    pub fn from_summary(summary: &crate::timeline::ThreadSummary) -> Self {
        Self {
            root: summary.root.id,
            root_actor: summary.root.actor_id.clone(),
            title: summary.title.clone(),
            replies: summary.replies,
            last: summary.last.map(|last| (author_name(last), last.timestamp)),
            held: summary.held.iter().map(|message| (*message).clone()).collect(),
            open: summary.open,
            not_shown: summary.not_shown,
            newest: summary.newest(),
            unread: 0,
        }
    }
}

/// A message's author as shown: their name, or "Guest" for a guest who gave none.
pub fn author_name(message: &Message) -> String {
    // Translators: the name of a guest who gave none.
    if message.actor_display_name.is_empty() { tr("Guest").to_string() } else { message.actor_display_name.clone() }
}

/// The timeline's entries as items.
pub fn items_of(timeline: &Timeline) -> Vec<Item> {
    use crate::timeline::Entry;
    // The person's changes the server has not answered show over its messages (docs/store.md, 3.3).
    let changes = timeline.changes();
    let shown = |message: &Message| {
        let mut message = message.clone();
        crate::store::intents::apply_changes(&mut message, changes);
        Box::new(message)
    };
    timeline
        .entries()
        .into_iter()
        .map(|entry| match entry {
            Entry::Message(message) => Item::Message(shown(message)),
            Entry::Thread(summary) => {
                let mut thread = ThreadItem::from_summary(&summary);
                for message in &mut thread.held {
                    crate::store::intents::apply_changes(message, changes);
                }
                Item::Thread(Box::new(thread))
            }
            Entry::ThreadReply(message) => Item::ThreadReply(shown(message)),
            Entry::Gap(gap) => Item::Gap(gap),
            Entry::Pending(outgoing) => Item::Pending(outgoing.clone()),
            Entry::ThreadPending(outgoing) => Item::ThreadPending(outgoing.clone()),
        })
        .collect()
}

/// The messages the items hold, a thread's folded replies among them (once each): for counting what is unread.
pub fn held_messages(items: &[Item]) -> impl Iterator<Item = &Message> {
    items.iter().flat_map(|item| -> Box<dyn Iterator<Item = &Message> + '_> {
        match item {
            Item::Message(message) => Box::new(std::iter::once(message.as_ref())),
            Item::Thread(thread) => Box::new(thread.held.iter()),
            _ => Box::new(std::iter::empty()),
        }
    })
}

/// The messages the timeline shows on their own (a reply under an open summary too), not a thread's folded replies:
/// the jump button's count is of these, as a folded reply is not below; the summary and the pill at the foot say it
/// ([`crate::threads`]).
pub fn shown_messages(items: &[Item]) -> impl Iterator<Item = &Message> {
    items.iter().filter_map(|item| match item {
        Item::Message(message) | Item::ThreadReply(message) => Some(message.as_ref()),
        _ => None,
    })
}

/// The message whose foot carries one's read state (DESIGN.md, "The timeline"): one's own newest that the server has
/// (in the timeline or an open thread). Talk's read marker is the conversation's common read, so a mark on an older
/// message of one's own says nothing the newest does not; a message on its way and one that failed keep their own
/// marks, as they are not the server's.
pub fn state_shown_on(items: &[Item], own: &crate::store::identities::Own) -> Option<i64> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Message(message) | Item::ThreadReply(message) => Some(message.as_ref()),
            _ => None,
        })
        .filter(|message| own.is_account(message) && message.system_message.is_empty())
        .map(|message| message.id)
        .max()
}

/// The polls whose end the items hold notice of (`poll_closed`).
pub fn ended_polls(items: &[Item]) -> std::collections::HashSet<i64> {
    held_messages(items).filter(|message| message.system_message == "poll_closed").filter_map(Message::poll_id).collect()
}

/// Messages from one person this close together share one header.
pub const GROUP_SECONDS: i64 = 300;
/// This many system messages in a row, or more, fold into one line.
pub const SYSTEM_RUN: usize = 3;
/// Pictures sent alone this close together share one bubble.
pub const PICTURE_RUN_SECONDS: i64 = 120;

/// A calendar day where the person is, as the platform reckons it from a timestamp: year, month, day.
pub type DayKey = (i32, i32, i32);

/// A row of the timeline: its key, a fingerprint of what it shows, and what it shows.
#[derive(Clone, Debug)]
pub struct Row {
    /// The row's name across layouts: `m<id>` for a message, `g<id>` for a run of pictures (its first message),
    /// `s<id>` for a folded run of system messages, `t<root>` for a thread's summary, `p<reference>` for a message on
    /// its way, `d<y>-<m>-<d>` for a day, `gap<after>-<before>`, `new-messages` and `typing`.
    pub key: String,
    /// Changes when what the row shows changes; the state mark of one's own message (sent, read) is not in it, as that
    /// changes in place.
    pub fingerprint: u64,
    /// The messages a run holds, its first among them (pictures, system messages): a search hit or a reply's jump to
    /// one of them finds the run. Empty for other rows.
    pub members: Vec<i64>,
    pub kind: RowKind,
}

/// What a row shows.
#[derive(Clone, Debug)]
pub enum RowKind {
    /// The line before the first unread message from someone else.
    NewMessages,
    /// A day's heading; the platform words it ("Today", "Monday 21 December").
    Day { timestamp: i64, day: DayKey },
    /// System messages one after another, folded into one line.
    SystemRun(Vec<Message>),
    System(Box<Message>),
    /// `grouped`: under the previous message's header (same author, a few minutes apart).
    Message { message: Box<Message>, grouped: bool, own: bool },
    /// Pictures sent one after another, each alone, as tiles in one bubble.
    Pictures { run: Vec<Message>, grouped: bool, own: bool },
    Pending { outgoing: Outgoing, in_thread: bool },
    Gap(Gap),
    Thread(Box<ThreadItem>),
    ThreadReply { message: Box<Message>, own: bool },
    /// The timeline's last row: who is typing, there whether or not anyone is.
    Typing,
}

/// What [`layout`] needs to know beyond the items.
pub struct Layout<'a> {
    /// Whose messages are one's own (`store::identities`): the account's, and one's other accounts' as federated
    /// actors.
    pub own: &'a crate::store::identities::Own,
    /// The newest message read when the conversation was opened (or before the one Mark Unread from Here was chosen
    /// on): "New Messages" goes before the first message from someone else after it. 0 for none.
    pub unread_from: i64,
    /// The day a timestamp falls on where the person is.
    pub day: &'a dyn Fn(i64) -> DayKey,
    /// Whether a message is one picture or video and nothing else (no text, reply or reactions): such messages from
    /// one person a moment apart share a bubble. The platform knows which pictures it can show ([`is_lone_picture`]).
    pub lone_picture: &'a dyn Fn(&Message) -> bool,
    /// What the person has seen of the threads: a summary says how many of its replies are new.
    pub seen_threads: &'a crate::threads::Seen,
}

/// Whether a message is one picture or video and nothing else, as the server previews it: no text but the file, no
/// reply, no reactions, not a system message. A platform that decodes more (HEIC without the server's preview) adds
/// its own.
pub fn is_lone_picture(message: &Message) -> bool {
    if message.is_system() || message.is_deleted() || message.parent.is_some() || !message.reactions.is_empty() {
        return false;
    }
    let files = message.files();
    files.len() == 1
        && files[0].preview_available
        && (files[0].is_image() || files[0].is_video())
        && talk_api::rich::plain_text(&message.message, &message.message_parameters).trim() == files[0].name.trim()
}

fn hash_of(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// What a message's row shows: its state mark (sent, read) is not in it, as that changes in place.
pub fn fingerprint_message(message: &Message, grouped: bool) -> u64 {
    let mut hasher = DefaultHasher::new();
    message.id.hash(&mut hasher);
    message.message.hash(&mut hasher);
    message.last_edit_timestamp.hash(&mut hasher);
    format!("{:?}{:?}", message.reactions, message.reactions_self).hash(&mut hasher);
    // Who reacted, in a chip's tooltip, can change while the counts stay.
    message.reactions_seen.hash(&mut hasher);
    message.is_deleted().hash(&mut hasher);
    message.pin().map(|pin| (pin.pinned_at, pin.until)).hash(&mut hasher);
    grouped.hash(&mut hasher);
    hasher.finish()
}

/// The rows for the items, in order.
pub fn layout(items: &[Item], context: &Layout) -> Vec<Row> {
    let row = |key: String, fingerprint: u64, kind: RowKind| Row { key, fingerprint, members: Vec::new(), kind };
    let mut rows = Vec::new();
    let mut previous: Option<(String, i64, bool)> = None;
    let mut last_day = None;
    let mut line_drawn = false;
    // A poll's card says whether it ended, so its row is made again when the notice of its end comes.
    let ended_polls = ended_polls(items);
    let mut index = 0;
    while index < items.len() {
        let item = &items[index];
        index += 1;
        match item {
            Item::Message(message) => {
                // "New messages" before the first message someone else wrote since the conversation was last read.
                if !line_drawn && context.unread_from > 0 && message.id > context.unread_from && !context.own.is_mine(message) {
                    line_drawn = true;
                    rows.push(row("new-messages".into(), 1, RowKind::NewMessages));
                    previous = None;
                }
                let day = (context.day)(message.timestamp);
                if last_day != Some(day) {
                    last_day = Some(day);
                    rows.push(row(format!("d{}-{}-{}", day.0, day.1, day.2), hash_of(day), RowKind::Day { timestamp: message.timestamp, day }));
                    previous = None;
                }
                // A poll is shown as a card even where Talk sends it as a system message.
                let system = message.is_system() && message.poll_id().is_none();
                let grouped = previous.as_ref().is_some_and(|(author, time, was_system)| {
                    !system && !was_system && *author == message.actor_id && message.timestamp - time < GROUP_SECONDS
                });
                previous = Some((message.actor_id.clone(), message.timestamp, system));
                // System messages one after another (a call's joins and leaves, people added) fold into one line.
                if system {
                    let mut events = vec![message.as_ref()];
                    while let Some(Item::Message(next)) = items.get(index) {
                        if !(next.is_system() && next.poll_id().is_none()) || (context.day)(next.timestamp) != day {
                            break;
                        }
                        events.push(next.as_ref());
                        index += 1;
                    }
                    if events.len() >= SYSTEM_RUN {
                        let fingerprint = hash_of(events.iter().map(|event| event.id).collect::<Vec<_>>());
                        let mut run = row(format!("s{}", message.id), fingerprint, RowKind::SystemRun(events.iter().map(|event| (*event).clone()).collect()));
                        run.members = events.iter().map(|event| event.id).collect();
                        rows.push(run);
                        continue;
                    }
                    // Too few to fold: each on its line.
                    index -= events.len() - 1;
                }
                let own = context.own.is_mine(message);
                // Pictures sent one after another, each alone, share one bubble.
                let mut run = vec![message.as_ref()];
                while (context.lone_picture)(run[0]) {
                    let Some(Item::Message(next)) = items.get(index) else { break };
                    let last = run[run.len() - 1];
                    if !(context.lone_picture)(next) || next.actor_id != message.actor_id || next.timestamp - last.timestamp >= PICTURE_RUN_SECONDS || (context.day)(next.timestamp) != day {
                        break;
                    }
                    run.push(next.as_ref());
                    index += 1;
                }
                if run.len() > 1 {
                    let last = run[run.len() - 1];
                    previous = Some((last.actor_id.clone(), last.timestamp, false));
                    let fingerprint = hash_of(run.iter().map(|member| fingerprint_message(member, grouped)).collect::<Vec<_>>());
                    let mut pictures = row(format!("g{}", message.id), fingerprint, RowKind::Pictures { run: run.iter().map(|member| (*member).clone()).collect(), grouped, own });
                    pictures.members = run.iter().map(|member| member.id).collect();
                    rows.push(pictures);
                    continue;
                }
                let ended = message.poll_id().is_some_and(|poll| ended_polls.contains(&poll));
                let fingerprint = fingerprint_message(message, grouped).wrapping_add(u64::from(ended));
                let kind = if system { RowKind::System(message.clone()) } else { RowKind::Message { message: message.clone(), grouped, own } };
                rows.push(row(format!("m{}", message.id), fingerprint, kind));
            }
            Item::Thread(thread) => {
                let mut thread = thread.clone();
                thread.unread = context.seen_threads.unread(thread.root, &thread.held, context.own);
                let fingerprint = hash_of((&thread.title, thread.replies, thread.open, thread.not_shown, thread.newest, thread.unread));
                rows.push(row(format!("t{}", thread.root), fingerprint, RowKind::Thread(thread)));
                previous = None;
            }
            Item::ThreadReply(message) => {
                let own = context.own.is_mine(message);
                // Its own fingerprint, as the same message is drawn otherwise where its thread is not held.
                let fingerprint = fingerprint_message(message, true).wrapping_add(1);
                rows.push(row(format!("m{}", message.id), fingerprint, RowKind::ThreadReply { message: message.clone(), own }));
                previous = None;
            }
            Item::Gap(gap) => {
                rows.push(row(format!("gap{}-{}", gap.after, gap.before), 0, RowKind::Gap(*gap)));
                previous = None;
                last_day = None;
            }
            Item::Pending(outgoing) | Item::ThreadPending(outgoing) => {
                let in_thread = matches!(item, Item::ThreadPending(_));
                let fingerprint = hash_of((format!("{:?}", outgoing.state), in_thread));
                rows.push(row(format!("p{}", outgoing.reference_id), fingerprint, RowKind::Pending { outgoing: outgoing.clone(), in_thread }));
                previous = None;
            }
        }
    }
    // Who is typing has a line of its own at the foot, there while nobody is, so the timeline does not move when
    // someone starts or stops.
    rows.push(row("typing".into(), 0, RowKind::Typing));
    rows
}

/// What a list that applies diffs does to go from one layout to the next ([`changes`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Rows removed, by their place in the old list.
    pub removed: Vec<usize>,
    /// Rows inserted, by their place in the new list (applied after the removals, in rising order).
    pub inserted: Vec<usize>,
    /// Rows changed in place, by their place in the new list: the same row of the list shows what the new row shows.
    pub changed: Vec<usize>,
    /// For each row of the new list, the row of the old list it is (by its old place), if any: the rows kept and those
    /// changed in place. A view keeps its identities through this.
    pub from_old: Vec<Option<usize>>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.inserted.is_empty() && self.changed.is_empty()
    }
}

/// The changes from `old` to `new`, rows as (key, fingerprint): the rows both have in the same order stay, those
/// whose fingerprint changed are changed in place; where rows are dropped and new ones come in their place (a message
/// on its way that arrived, a run of pictures split by a deletion), each dropped row is changed in place into the new
/// one, one for one in order ([`crate::timeline::replacements`]), so the list keeps its place where removing one row
/// and inserting another would move it by the row's height. Everything else is removed or inserted.
pub fn changes(old: &[(String, u64)], new: &[(String, u64)]) -> Changes {
    let old_keys: Vec<&String> = old.iter().map(|(key, _)| key).collect();
    let new_keys: Vec<&String> = new.iter().map(|(key, _)| key).collect();
    let mut from_old: Vec<Option<usize>> = vec![None; new.len()];
    let in_old: std::collections::HashMap<&String, usize> = old_keys.iter().enumerate().map(|(index, key)| (*key, index)).collect();
    let mut changed = Vec::new();
    let mut kept_old = vec![false; old.len()];
    // The rows kept, as `splices` keeps them: those outside every splice.
    let splices = crate::timeline::splices(&old_keys, &new_keys);
    let mut in_splice_new = vec![false; new.len()];
    for splice in &splices {
        for inside in &mut in_splice_new[splice.added.clone()] {
            *inside = true;
        }
    }
    for (new_at, key) in new_keys.iter().enumerate() {
        if in_splice_new[new_at] {
            continue;
        }
        let old_at = in_old[key];
        from_old[new_at] = Some(old_at);
        kept_old[old_at] = true;
        if old[old_at].1 != new[new_at].1 {
            changed.push(new_at);
        }
    }
    for (old_at, new_at) in crate::timeline::replacements(&old_keys, &new_keys) {
        from_old[new_at] = Some(old_at);
        kept_old[old_at] = true;
        changed.push(new_at);
    }
    changed.sort_unstable();
    let removed = (0..old.len()).filter(|at| !kept_old[*at]).collect();
    let inserted = (0..new.len()).filter(|at| from_old[*at].is_none()).collect();
    Changes { removed, inserted, changed, from_old }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i64, actor: &str, timestamp: i64, text: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": actor, "actorDisplayName": actor,
            "timestamp": timestamp, "messageType": "comment", "message": text, "messageParameters": {}
        }))
        .unwrap()
    }

    fn system(id: i64, timestamp: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
            "timestamp": timestamp, "messageType": "system", "systemMessage": "call_joined", "message": "Alice joined the call",
            "messageParameters": {}
        }))
        .unwrap()
    }

    #[test]
    fn the_read_state_shows_on_ones_own_newest_message_alone() {
        let items = vec![
            Item::Message(Box::new(message(1, "alice", 10, "first"))),
            Item::Message(Box::new(message(2, "bob", 20, "reply"))),
            Item::Message(Box::new(message(3, "alice", 30, "second"))),
            Item::Message(Box::new(system(5, 50))),
            Item::Message(Box::new(message(4, "bob", 40, "later"))),
        ];
        assert_eq!(state_shown_on(&items, &crate::store::identities::Own::user("alice")), Some(3), "a system message by one's own hand is not a message sent");
        assert_eq!(state_shown_on(&items, &crate::store::identities::Own::user("carol")), None);
        let mut in_thread = items.clone();
        in_thread.push(Item::ThreadReply(Box::new(message(6, "alice", 60, "in a thread"))));
        assert_eq!(state_shown_on(&in_thread, &crate::store::identities::Own::user("alice")), Some(6));
    }

    fn keys(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.key.as_str()).collect()
    }

    const DAY: i64 = 86_400;

    fn context(unread_from: i64) -> (impl Fn(i64) -> DayKey, impl Fn(&Message) -> bool, i64) {
        (|timestamp: i64| (0, 0, (timestamp / DAY) as i32), |_: &Message| false, unread_from)
    }

    #[test]
    fn days_the_line_groups_and_system_runs_lay_out() {
        let items = vec![
            Item::Message(Box::new(message(1, "bob", DAY, "mine"))),
            Item::Message(Box::new(message(2, "alice", DAY + 10, "one"))),
            Item::Message(Box::new(message(3, "alice", DAY + 20, "two"))),
            Item::Message(Box::new(system(4, 2 * DAY))),
            Item::Message(Box::new(system(5, 2 * DAY + 1))),
            Item::Message(Box::new(system(6, 2 * DAY + 2))),
            Item::Message(Box::new(message(7, "alice", 2 * DAY + 3, "three"))),
        ];
        let (day, lone, unread_from) = context(1);
        let seen = crate::threads::Seen::new(unread_from);
        let rows = layout(&items, &Layout { own: &crate::store::identities::Own::user("bob"), unread_from, day: &day, lone_picture: &lone, seen_threads: &seen });
        assert_eq!(keys(&rows), ["d0-0-1", "m1", "new-messages", "m2", "m3", "d0-0-2", "s4", "m7", "typing"]);
        assert!(matches!(rows[1].kind, RowKind::Message { own: true, grouped: false, .. }));
        assert!(matches!(rows[3].kind, RowKind::Message { own: false, grouped: false, .. }), "the line starts a group");
        assert!(matches!(rows[4].kind, RowKind::Message { grouped: true, .. }));
        assert_eq!(rows[6].members, [4, 5, 6]);
        assert!(matches!(rows[7].kind, RowKind::Message { grouped: false, .. }), "after a system run");
    }

    #[test]
    fn a_reaction_changes_its_row_in_place_and_an_arrival_replaces_its_pending_row() {
        let old = vec![("m1".to_string(), 1), ("p-ref".to_string(), 2), ("typing".to_string(), 0)];
        let new = vec![("m1".to_string(), 9), ("m2".to_string(), 3), ("typing".to_string(), 0)];
        let changes = changes(&old, &new);
        assert_eq!(changes.removed, Vec::<usize>::new());
        assert_eq!(changes.inserted, Vec::<usize>::new());
        assert_eq!(changes.changed, [0, 1]);
        assert_eq!(changes.from_old, [Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn older_messages_are_inserted_above_and_gone_rows_removed() {
        let old = vec![("m5".to_string(), 1), ("m6".to_string(), 1), ("typing".to_string(), 0)];
        let new = vec![("m3".to_string(), 1), ("m4".to_string(), 1), ("m5".to_string(), 1), ("typing".to_string(), 0)];
        let changes = changes(&old, &new);
        assert_eq!(changes.removed, [1]);
        assert_eq!(changes.inserted, [0, 1]);
        assert!(changes.changed.is_empty());
        assert_eq!(changes.from_old, [None, None, Some(0), Some(2)]);
        assert!(super::changes(&new, &new).is_empty());
    }
}
