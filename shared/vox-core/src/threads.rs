//! A conversation's threads as the apps show them: kept by id, newest activity first, and kept current by the
//! messages that arrive, so the list does not need fetching again for every reply.
//!
//! A message in a thread (`isThread`) moves its thread to the top, counts as its last message, and carries the
//! thread's reply count (`threadReplies`); `thread_renamed` carries the first message with the new title. Talk sends
//! that notice as a message of the thread (`threadId`), so a timeline that folds a thread's messages under its first
//! one holds the first message renamed rather than the notice: [`ThreadList::apply_title`] follows that.
//!
//! **Starting a thread** is sending its first message with a title (`talk_api::chat::SendMessage::thread_title`):
//! both are needed ([`start_refusal`]); Talk keeps a title to 255 characters.
//!
//! **Renaming a thread** (`talk_api::Client::rename_thread`) is for its first message's author, and for owners and
//! moderators (`allowed::Here::rename_thread`, with [`own_first`]). The server answers the thread renamed, and posts
//! `thread_renamed`, which every client follows as it follows another's rename. It cuts a title longer than 203
//! characters to 200 and an ellipsis.
//!
//! **What is new in a thread** ([`Seen`]): Talk keeps one read marker per conversation and none per thread, and a
//! reply folds into its summary under the thread's first message, which may be far up. So a reply counts as seen only
//! once its summary is on screen, its replies are open under it and on screen, or the thread itself is open
//! (DESIGN.md, "Threads"); until then its summary says "2 new replies" with an accent dot, a pill at the timeline's
//! foot points at it ([`attention_line`]), and the timeline at its foot does not read it ([`newest_at_foot`]). Both
//! apps keep a [`Seen`] per open conversation, as they keep its read marker, so they agree on what is unread.
//!
//! **Following a thread** is its notification level ([`THREAD_LEVELS`]), Talk's four: Default (as the conversation
//! notifies), All Messages, Mentions Only and Off.

use std::collections::{HashMap, HashSet};
use talk_api::chat::{Message, SendMessage};
use talk_api::conversations::NotificationLevel;
use talk_api::threads::{Thread, ThreadAttendee, ThreadInfo};

use crate::i18n::{fill, to_translate, tr, tr_n};
use crate::rows::Item;

/// The longest title Talk keeps.
pub const TITLE_MAX: usize = 255;

/// A thread's replies counted, as its row in the list says them ("3 replies").
pub fn replies_line(count: u32) -> String {
    // Translators: under a thread's title in the list of threads, before the time of its last reply.
    fill(tr_n("{count} reply", "{count} replies", u64::from(count)), &[("count", &count)])
}

/// Why a thread cannot be started with this title and first message, where it cannot.
pub fn start_refusal(title: &str, text: &str) -> Option<&'static str> {
    if title.trim().is_empty() {
        // Translators: in the window that starts a thread, while it has no title.
        Some(tr("Give the thread a title."))
    } else if title.trim().chars().count() > TITLE_MAX {
        // Translators: in the window that starts a thread, when its title is longer than Talk keeps.
        Some(tr("The title is too long."))
    } else if text.trim().is_empty() {
        // Translators: in the window that starts a thread, while its first message is empty.
        Some(tr("Write the thread's first message."))
    } else {
        None
    }
}

/// Why a thread cannot be renamed to this title, where it cannot: the same words as starting one.
pub fn rename_refusal(title: &str) -> Option<&'static str> {
    if title.trim().is_empty() {
        Some(tr("Give the thread a title."))
    } else if title.trim().chars().count() > TITLE_MAX {
        Some(tr("The title is too long."))
    } else {
        None
    }
}

/// The title a rename sends: the one typed, trimmed, where it may be sent ([`rename_refusal`]) and is not the title
/// the thread has.
pub fn new_title(title: &str, current: &str) -> Option<String> {
    let title = title.trim();
    (rename_refusal(title).is_none() && title != current.trim()).then(|| title.to_string())
}

/// Whether the account wrote the thread's first message, as the server gave it: false where that message is gone,
/// and only owners and moderators may rename the thread.
pub fn own_first(info: &ThreadInfo, own_user: &str) -> bool {
    info.first.as_ref().is_some_and(|first| first.actor_type == talk_api::chat::ActorType::Users && first.actor_id == own_user && !first.is_deleted())
}

/// The first message of a new thread, where it may be started ([`start_refusal`]).
pub fn first_message(title: &str, text: &str) -> Result<SendMessage, &'static str> {
    if let Some(why) = start_refusal(title, text) {
        return Err(why);
    }
    Ok(SendMessage {
        message: text.trim().to_string(),
        thread_title: Some(title.trim().to_string()),
        reference_id: Some(crate::new_reference_id()),
        ..Default::default()
    })
}

/// A reply into a thread, by its id, without quoting a message.
pub fn reply(thread_id: i64, text: &str) -> Option<SendMessage> {
    let text = text.trim();
    (!text.is_empty()).then(|| SendMessage { message: text.to_string(), thread_id: Some(thread_id), reference_id: Some(crate::new_reference_id()), ..Default::default() })
}

/// How a thread notifies the account, as Talk offers it, in its order: Default follows the conversation's level.
// Translators: how a thread notifies: Default is as its conversation notifies; the others as a conversation's levels.
pub const THREAD_LEVELS: [(&str, NotificationLevel); 4] = [
    (to_translate("Default"), NotificationLevel::Default),
    (to_translate("All Messages"), NotificationLevel::Always),
    (to_translate("Mentions Only"), NotificationLevel::Mention),
    (to_translate("Off"), NotificationLevel::Never),
];

/// Which of [`THREAD_LEVELS`] a thread notifies at.
pub fn thread_level_index(level: NotificationLevel) -> usize {
    THREAD_LEVELS.iter().position(|(_, each)| *each == level).unwrap_or(0)
}

/// What the person has seen of each thread's replies in one open conversation (the module's docs): a reply is new
/// while it is newer than the read marker the conversation opened with and than what was seen of its thread, and
/// someone else wrote it. Kept by the view beside its read marker, and made anew when the conversation opens again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// The read marker as the conversation opened: replies up to it were read before.
    from: i64,
    /// Each thread, by its first message, seen up to this reply.
    threads: HashMap<i64, i64>,
}

impl Seen {
    /// Starting from the server's read marker for the account, as [`crate::timeline::ReadMarker::new`].
    pub fn new(from: i64) -> Self {
        Self { from, threads: HashMap::new() }
    }

    /// The thread's replies up to `up_to` are seen: its summary on screen, or the thread open. Whether that changed
    /// anything.
    pub fn see(&mut self, root: i64, up_to: i64) -> bool {
        if up_to <= self.seen(root) {
            return false;
        }
        self.threads.insert(root, up_to);
        true
    }

    /// The newest reply of the thread seen.
    pub fn seen(&self, root: i64) -> i64 {
        self.threads.get(&root).copied().unwrap_or(0).max(self.from)
    }

    /// The thread's replies held that are new: after what was seen of it, from someone else.
    pub fn unread<'a>(&self, root: i64, replies: impl IntoIterator<Item = &'a Message>, own_user: &str) -> u32 {
        crate::timeline::count_unread(replies, self.seen(root), own_user) as u32
    }

    /// The rows on screen, by their keys ([`crate::rows::Row::key`]), see what they show of the threads: a summary
    /// (`t<root>`) every reply it holds, a reply shown under its open summary (`m<id>`) its thread up to itself.
    /// Whether that changed anything, so the summaries are laid out again.
    pub fn see_rows<'a>(&mut self, items: &[Item], keys: impl IntoIterator<Item = &'a str>) -> bool {
        let keys: HashSet<&str> = keys.into_iter().collect();
        let mut changed = false;
        for item in items {
            match item {
                Item::Thread(thread) if keys.contains(format!("t{}", thread.root).as_str()) => changed |= self.see(thread.root, thread.newest),
                Item::ThreadReply(message) if keys.contains(format!("m{}", message.id).as_str()) => {
                    if let Some(root) = message.thread() {
                        changed |= self.see(root, message.id);
                    }
                }
                _ => {}
            }
        }
        changed
    }
}

/// The newest message the person has seen with the timeline at its foot: every message shown on its own (a reply
/// under an open summary too), and a folded reply only as far as its thread was seen. A reply that came into a
/// thread far up stays unread, on the server too, until its summary or the thread is seen.
pub fn newest_at_foot(items: &[Item], seen: &Seen) -> i64 {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Message(message) | Item::ThreadReply(message) => Some(message.id),
            Item::Thread(thread) => {
                let up_to = seen.seen(thread.root);
                thread.held.iter().map(|reply| reply.id).filter(|id| *id <= up_to).max()
            }
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// A thread with new replies ([`unread_threads`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    pub root: i64,
    pub title: String,
    pub replies: u32,
    /// The newest new reply.
    pub newest: i64,
}

/// The threads whose summaries have new replies, as [`crate::rows::layout`] counted them, the newest reply first.
pub fn unread_threads(rows: &[crate::rows::Row]) -> Vec<Unread> {
    let mut unread: Vec<Unread> = rows
        .iter()
        .filter_map(|row| match &row.kind {
            crate::rows::RowKind::Thread(thread) if thread.unread > 0 => Some(Unread { root: thread.root, title: thread.title.clone(), replies: thread.unread, newest: thread.newest }),
            _ => None,
        })
        .collect();
    unread.sort_by_key(|thread| std::cmp::Reverse(thread.newest));
    unread
}

/// The pill at the timeline's foot while threads have new replies: "New reply in Release date", "New replies in 2
/// threads". `None` for none.
pub fn attention_line(unread: &[Unread]) -> Option<String> {
    match unread {
        [] => None,
        [thread] if thread.title.is_empty() => {
            // Translators: the pill at the foot of the timeline while a thread without a title has new replies.
            Some(tr_n("New reply in a thread", "New replies in a thread", u64::from(thread.replies)).to_string())
        }
        // Translators: the pill at the foot of the timeline while a thread has new replies; {title} is its title.
        [thread] => Some(fill(tr_n("New reply in {title}", "New replies in {title}", u64::from(thread.replies)), &[("title", &thread.title)])),
        // Translators: the pill at the foot of the timeline while several threads have new replies.
        several => Some(fill(tr_n("New replies in {count} thread", "New replies in {count} threads", several.len() as u64), &[("count", &several.len())])),
    }
}

/// Over a reply whose thread's first message is not loaded: "In thread “Release date”".
pub fn in_thread_line(title: &str) -> String {
    if title.is_empty() {
        // Translators: above a message that is a reply in a thread without a title.
        tr("In a thread").to_string()
    } else {
        // Translators: above a message that is a reply in a thread; {title} is the thread's title.
        fill(tr("In thread “{title}”"), &[("title", &title)])
    }
}

/// A summary's new replies counted: "2 new replies".
pub fn new_replies_line(count: u32) -> String {
    // Translators: on a thread's summary in the timeline and its row in the threads list: replies not seen yet.
    fill(tr_n("{count} new reply", "{count} new replies", u64::from(count)), &[("count", &count)])
}

#[derive(Clone, Debug, Default)]
pub struct ThreadList {
    by_id: HashMap<i64, ThreadInfo>,
}

impl ThreadList {
    /// Adds or replaces threads from the server (`Client::recent_threads`, `Client::thread`).
    pub fn apply_infos(&mut self, infos: Vec<ThreadInfo>) {
        for info in infos {
            self.by_id.insert(info.thread.id, info);
        }
    }

    /// Follows a message from the chat. Answers the thread it changed, if any. A thread's first message not known yet
    /// adds the thread (a thread just started, here or by someone else); a reply in a thread not known yet changes
    /// nothing: the app fetches that thread when it wants it.
    pub fn apply_message(&mut self, message: &Message) -> Option<i64> {
        if message.system_message == "thread_renamed" || message.system_message == "thread_created" {
            let parent = match &message.parent {
                Some(talk_api::chat::Parent::Message(parent)) => parent,
                _ => return None,
            };
            let info = self.by_id.get_mut(&parent.thread()?)?;
            if let Some(title) = parent.thread_title.clone() {
                info.thread.title = title;
            }
            info.first = Some((**parent).clone());
            return Some(info.thread.id);
        }
        let thread_id = message.thread()?;
        if !message.system_message.is_empty() {
            return None;
        }
        if message.starts_thread() && !self.by_id.contains_key(&thread_id) {
            let thread = Thread {
                id: thread_id,
                room_token: message.token.clone(),
                title: message.thread_title.clone().unwrap_or_default(),
                last_message_id: message.id,
                last_activity: message.timestamp,
                num_replies: message.thread_replies.unwrap_or(0),
            };
            let attendee = ThreadAttendee { notification_level: NotificationLevel::Default };
            self.by_id.insert(thread_id, ThreadInfo { thread, attendee, first: Some(message.clone()), last: None });
            return Some(thread_id);
        }
        let info = self.by_id.get_mut(&thread_id)?;
        if message.id >= info.thread.last_message_id {
            info.thread.last_message_id = message.id;
            info.thread.last_activity = info.thread.last_activity.max(message.timestamp);
            info.last = Some(message.clone());
        }
        if let Some(replies) = message.thread_replies {
            info.thread.num_replies = replies;
        }
        Some(thread_id)
    }

    /// Follows a thread's first message as the timeline holds it, renamed there by the server's `thread_renamed`.
    /// Answers the thread whose title it changed, if any.
    pub fn apply_title(&mut self, first: &Message) -> Option<i64> {
        if !first.starts_thread() || !first.system_message.is_empty() {
            return None;
        }
        let title = first.thread_title.as_ref().filter(|title| !title.is_empty())?;
        let info = self.by_id.get_mut(&first.id)?;
        if info.thread.title == *title {
            return None;
        }
        info.thread.title = title.clone();
        info.first = Some(first.clone());
        Some(first.id)
    }

    pub fn get(&self, thread_id: i64) -> Option<&ThreadInfo> {
        self.by_id.get(&thread_id)
    }

    /// Newest activity first.
    pub fn ordered(&self) -> Vec<&ThreadInfo> {
        let mut list: Vec<&ThreadInfo> = self.by_id.values().collect();
        list.sort_by_key(|info| std::cmp::Reverse((info.thread.last_activity, info.thread.last_message_id)));
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: i64, title: &str, last_activity: i64) -> ThreadInfo {
        serde_json::from_value(serde_json::json!({
            "thread": { "id": id, "roomToken": "t", "title": title, "lastMessageId": id, "lastActivity": last_activity, "numReplies": 0 },
            "attendee": { "notificationLevel": 0 }
        }))
        .unwrap()
    }

    fn message(id: i64, thread: i64, replies: u32, system: &str, parent: Option<serde_json::Value>) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "bob", "timestamp": 1000 + id,
            "messageType": if system.is_empty() { "comment" } else { "system" }, "systemMessage": system,
            "message": "x", "threadId": thread, "isThread": true, "threadReplies": replies, "parent": parent
        }))
        .unwrap()
    }

    #[test]
    fn a_reply_moves_its_thread_up_and_counts() {
        let mut threads = ThreadList::default();
        threads.apply_infos(vec![info(10, "Old", 50), info(20, "New", 60)]);
        assert_eq!(threads.apply_message(&message(30, 10, 1, "", None)), Some(10));
        let order: Vec<i64> = threads.ordered().iter().map(|info| info.thread.id).collect();
        assert_eq!(order, vec![10, 20]);
        let old = threads.get(10).unwrap();
        assert_eq!((old.thread.num_replies, old.thread.last_message_id), (1, 30));
        assert_eq!(threads.apply_message(&message(31, 99, 1, "", None)), None, "an unknown thread");
        // A thread's first message, just started: the thread shows at once, newest first.
        let mut started = message(32, 32, 0, "", None);
        started.thread_title = Some("Holiday rota".into());
        assert_eq!(threads.apply_message(&started), Some(32));
        let new = threads.ordered()[0];
        assert_eq!((new.thread.id, new.thread.title.as_str(), new.thread.num_replies), (32, "Holiday rota", 0));
    }

    #[test]
    fn a_thread_needs_a_title_and_a_first_message() {
        assert_eq!(start_refusal(" ", "Hello"), Some("Give the thread a title."));
        assert_eq!(start_refusal("Plans", "  "), Some("Write the thread's first message."));
        assert_eq!(start_refusal(&"x".repeat(TITLE_MAX + 1), "Hello"), Some("The title is too long."));
        let first = first_message(" Plans ", " Hello ").unwrap();
        assert_eq!((first.message.as_str(), first.thread_title.as_deref(), first.thread_id), ("Hello", Some("Plans"), None));
        assert!(first.reference_id.is_some());
        let into = reply(42, " Sure ").unwrap();
        assert_eq!((into.message.as_str(), into.thread_id, into.thread_title), ("Sure", Some(42), None));
        assert!(reply(42, " ").is_none());
        assert_eq!(replies_line(1), "1 reply");
        assert_eq!(replies_line(3), "3 replies");
    }

    #[test]
    fn a_rename_needs_a_new_title_and_knows_whose_thread_it_is() {
        assert_eq!(rename_refusal("  "), Some("Give the thread a title."));
        assert_eq!(rename_refusal(&"x".repeat(TITLE_MAX + 1)), Some("The title is too long."));
        assert_eq!(new_title(" Budget 2027 ", "Budget"), Some("Budget 2027".into()));
        assert_eq!(new_title(" Budget ", "Budget"), None, "the same title");
        assert_eq!(new_title(" ", "Budget"), None);
        let mut first = info(10, "Budget", 50);
        assert!(!own_first(&first, "alice"), "the first message is gone");
        first.first = Some(message(10, 10, 0, "", None));
        assert!(own_first(&first, "bob") && !own_first(&first, "alice"));
    }

    #[test]
    fn a_rename_carries_the_new_title() {
        let mut threads = ThreadList::default();
        threads.apply_infos(vec![info(10, "Old", 50)]);
        let root = serde_json::json!({ "id": 10, "token": "t", "actorType": "users", "actorId": "alice", "timestamp": 1,
            "messageType": "comment", "message": "root", "threadId": 10, "isThread": true, "threadTitle": "Renamed" });
        assert_eq!(threads.apply_message(&message(40, 10, 0, "thread_renamed", Some(root.clone()))), Some(10));
        assert_eq!(threads.get(10).unwrap().thread.title, "Renamed");
        // The first message as the timeline holds it once renamed again; a reply or the same title changes nothing.
        let mut again: Message = serde_json::from_value(root).unwrap();
        again.thread_title = Some("Again".into());
        assert_eq!(threads.apply_title(&again), Some(10));
        assert_eq!(threads.get(10).unwrap().thread.title, "Again");
        assert_eq!(threads.apply_title(&again), None, "already so");
        assert_eq!(threads.apply_title(&message(41, 10, 0, "", None)), None, "a reply is not the first message");
    }

    fn by(actor: &str, id: i64, thread: Option<i64>) -> Message {
        let mut message = message(id, thread.unwrap_or(id), 0, "", None);
        message.actor_id = actor.into();
        message.is_thread = thread.is_some();
        message
    }

    /// Alice's thread 10 with Carol's reply 13 and Bob's own 15 folded into it, and Carol's 14 after it in the
    /// conversation; the read marker was at 12 as it opened.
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

    fn laid_out(items: &[Item], seen: &Seen) -> Vec<crate::rows::Row> {
        let (day, lone) = (|_: i64| (0, 0, 1), |_: &Message| false);
        crate::rows::layout(items, &crate::rows::Layout { own_user: "bob", unread_from: 12, day: &day, lone_picture: &lone, seen_threads: seen })
    }

    fn summary(rows: &[crate::rows::Row]) -> (crate::rows::ThreadItem, u64) {
        rows.iter()
            .find_map(|row| match &row.kind {
                crate::rows::RowKind::Thread(thread) => Some(((**thread).clone(), row.fingerprint)),
                _ => None,
            })
            .expect("a summary")
    }

    #[test]
    fn a_folded_reply_is_new_until_its_summary_is_seen() {
        let items = timeline_with_a_thread(false);
        let mut seen = Seen::new(12);
        // Carol's reply is new; Bob's own is not.
        let (thread, before) = summary(&laid_out(&items, &seen));
        assert_eq!(thread.unread, 1);
        // At the foot, the conversation is read up to Carol's 14, not past the reply folded far up.
        assert_eq!(newest_at_foot(&items, &seen), 14);
        let unread = unread_threads(&laid_out(&items, &seen));
        assert_eq!(unread, vec![Unread { root: 10, title: "Plans".into(), replies: 1, newest: 15 }]);
        assert_eq!(attention_line(&unread).as_deref(), Some("New reply in Plans"));

        // Rows on screen other than the summary see nothing of the thread.
        assert!(!seen.see_rows(&items, ["m10", "m14", "typing"]));
        // The summary on screen sees every reply it holds: no longer new, and the foot reads up to them.
        assert!(seen.see_rows(&items, ["m10", "t10"]));
        let (thread, after) = summary(&laid_out(&items, &seen));
        assert_eq!(thread.unread, 0);
        assert_ne!(before, after, "the summary is drawn again");
        assert_eq!(newest_at_foot(&items, &seen), 15);
        assert!(unread_threads(&laid_out(&items, &seen)).is_empty());
        assert!(!seen.see_rows(&items, ["t10"]), "seen already");
    }

    #[test]
    fn seeing_a_summary_reads_no_main_message_after_its_first() {
        let items = timeline_with_a_thread(false);
        let mut seen = Seen::new(12);
        let mut read = crate::timeline::ReadMarker::new(12);
        let (thread, _) = summary(&laid_out(&items, &seen));
        // Scrolled up to the summary (Carol's 14 under it, off screen): its replies are seen, up to Bob's 15, ...
        assert!(seen.see_rows(&items, ["m10", "t10"]));
        assert_eq!(seen.seen(10), 15);
        // ... and the read marker goes no further than its first message, so Carol's 14 stays unread.
        assert_eq!(thread.reads(), 10);
        read.see(thread.reads());
        assert_eq!(read.seen(), 12);
        assert_eq!(crate::timeline::count_unread(crate::rows::shown_messages(&items), read.seen(), "bob"), 1, "Carol's 14");
    }

    #[test]
    fn a_reply_open_under_its_summary_sees_its_thread_up_to_itself() {
        let items = timeline_with_a_thread(true);
        let mut seen = Seen::new(12);
        // Open in place, its replies are messages shown on their own: the foot reads them.
        assert_eq!(newest_at_foot(&items, &seen), 15);
        assert!(seen.see_rows(&items, ["m13"]));
        assert_eq!(seen.seen(10), 13);
        assert_eq!(summary(&laid_out(&items, &seen)).0.unread, 0);
        // The thread open in its own view sees it too; an older reply seen later changes nothing.
        assert!(seen.see(10, 15));
        assert!(!seen.see(10, 13));
        // Replies up to the marker the conversation opened with were read before.
        assert_eq!(Seen::new(20).seen(10), 20);
    }

    #[test]
    fn the_pill_names_one_thread_or_counts_several() {
        let one = |title: &str, replies: u32, root: i64| Unread { root, title: title.into(), replies, newest: root };
        assert_eq!(attention_line(&[]), None);
        assert_eq!(attention_line(&[one("Release date", 2, 1)]).as_deref(), Some("New replies in Release date"));
        assert_eq!(attention_line(&[one("", 1, 1)]).as_deref(), Some("New reply in a thread"));
        assert_eq!(attention_line(&[one("A", 1, 1), one("B", 3, 2)]).as_deref(), Some("New replies in 2 threads"));
        assert_eq!(new_replies_line(2), "2 new replies");
        assert_eq!(THREAD_LEVELS.map(|(_, level)| u8::from(level)), [0, 1, 2, 3]);
        assert_eq!(thread_level_index(NotificationLevel::Mention), 2);
    }

    #[test]
    fn the_jump_buttons_count_leaves_folded_replies_to_the_summary() {
        let items = timeline_with_a_thread(false);
        let shown: Vec<i64> = crate::rows::shown_messages(&items).map(|message| message.id).collect();
        assert_eq!(shown, vec![10, 14]);
        let held: Vec<i64> = crate::rows::held_messages(&items).map(|message| message.id).collect();
        assert_eq!(held, vec![10, 13, 15, 14], "the conversation's unread count still has the reply");
    }
}
