//! A conversation's threads as the apps show them: kept by id, newest activity first, and kept current by the
//! messages that arrive, so the list does not need fetching again for every reply.
//!
//! A message in a thread (`isThread`) moves its thread to the top, counts as its last message, and carries the
//! thread's reply count (`threadReplies`); `thread_renamed` carries the first message with the new title.

use std::collections::HashMap;
use talk_api::chat::Message;
use talk_api::threads::ThreadInfo;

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

    /// Follows a message from the chat. Answers the thread it changed, if any. A message of a thread not known yet
    /// changes nothing: the app fetches that thread when it wants it.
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
    }

    #[test]
    fn a_rename_carries_the_new_title() {
        let mut threads = ThreadList::default();
        threads.apply_infos(vec![info(10, "Old", 50)]);
        let root = serde_json::json!({ "id": 10, "token": "t", "actorType": "users", "actorId": "alice", "timestamp": 1,
            "messageType": "comment", "message": "root", "threadId": 10, "isThread": true, "threadTitle": "Renamed" });
        assert_eq!(threads.apply_message(&message(40, 10, 0, "thread_renamed", Some(root))), Some(10));
        assert_eq!(threads.get(10).unwrap().thread.title, "Renamed");
    }
}
