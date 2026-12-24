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

use std::collections::HashMap;
use talk_api::chat::{Message, SendMessage};
use talk_api::conversations::NotificationLevel;
use talk_api::threads::{Thread, ThreadAttendee, ThreadInfo};

use crate::i18n::{fill, tr, tr_n};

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
}
