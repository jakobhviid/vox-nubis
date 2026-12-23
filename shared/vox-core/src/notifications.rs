//! The account's notifications as the apps use them: which to alert (a banner, a sound), which to withdraw, and
//! which to dismiss once a conversation is read. Pure: the app fetches (`Client::notifications`) and feeds the
//! answers in.
//!
//! **Rules.**
//! - The first list after start alerts nothing: what was there before the app ran shows in the list, not as a burst
//!   of banners.
//! - After that, a notification alerts once: when its id is new, the server says it should (`shouldNotify`), and it
//!   is not about the conversation the person is looking at.
//! - Only Talk's own notifications alert, and not a call's: a call rings from the conversation list, its notification
//!   coming and going with the ring (ARCHITECTURE.md, "Calls"). Other apps' notifications are theirs to show.
//! - The same thing never alerts twice: two notifications about one Talk message (a mention and a reply, say) alert
//!   as one, by what they point at.
//! - A notification gone from the server (dismissed on another device, or read there) is withdrawn from the desktop.
//! - When the person reads a conversation, its notifications are dismissed on the server too
//!   ([`Inbox::for_conversation`]), as history and waiting never mark them read (ARCHITECTURE.md, "Chat").

use crate::conversations::ConversationList;
use crate::sounds::SoundChoice;
use std::collections::{BTreeMap, HashSet};
use talk_api::conversations::ConversationType;
use talk_api::notifications::{Notification, NotificationsPage};
use talk_api::user_status::StatusType;

#[derive(Clone, Debug, Default)]
pub struct Inbox {
    known: BTreeMap<i64, Notification>,
    etag: Option<String>,
    loaded: bool,
    /// What has alerted, by what it points at, so the same thing does not alert twice.
    alerted: HashSet<String>,
}

/// What a list changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboxChanges {
    /// To alert, oldest first.
    pub alert: Vec<i64>,
    /// To take off the desktop: gone from the server.
    pub withdraw: Vec<i64>,
    /// New in the list, alerting or not.
    pub added: Vec<i64>,
}

impl Inbox {
    /// The ETag to send with the next fetch.
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    /// Applies a fetched list. `looking_at` is the conversation the person has open and in view, by token.
    pub fn apply(&mut self, page: NotificationsPage, looking_at: Option<&str>) -> InboxChanges {
        let NotificationsPage::Changed { notifications, etag } = page else { return InboxChanges::default() };
        let mut changes = InboxChanges::default();
        let first = !self.loaded;
        self.loaded = true;
        self.etag = etag;
        let fresh: BTreeMap<i64, Notification> = notifications.into_iter().map(|notification| (notification.notification_id, notification)).collect();
        changes.withdraw = self.known.keys().filter(|id| !fresh.contains_key(id)).copied().collect();
        for (id, notification) in &fresh {
            if self.known.contains_key(id) {
                continue;
            }
            changes.added.push(*id);
            let key = target_key(notification);
            let seen = !self.alerted.insert(key);
            let about_open = looking_at.is_some_and(|token| notification.talk_target().is_some_and(|target| target.token == token));
            if !first && !seen && notification.should_notify && !about_open && alerts_here(notification) {
                changes.alert.push(*id);
            }
        }
        self.known = fresh;
        changes
    }

    /// Newest first.
    pub fn list(&self) -> Vec<&Notification> {
        self.known.values().rev().collect()
    }

    pub fn get(&self, id: i64) -> Option<&Notification> {
        self.known.get(&id)
    }

    /// A conversation's notifications, to dismiss when it has been read.
    pub fn for_conversation(&self, token: &str) -> Vec<i64> {
        self.known
            .values()
            .filter(|notification| notification.talk_target().is_some_and(|target| target.token == token))
            .map(|notification| notification.notification_id)
            .collect()
    }

    /// A conversation's notifications that reading it up to `marker` settles, to dismiss: those about a message at
    /// or before the marker, and those about the conversation itself (an invitation). Not a call's, which goes with
    /// its ring, nor one about a message still unread.
    pub fn read_up_to(&self, token: &str, marker: i64) -> Vec<i64> {
        self.known
            .values()
            .filter(|notification| notification.object_type != "call")
            .filter(|notification| notification.talk_target().is_some_and(|target| target.token == token && target.message_id.is_none_or(|message| message <= marker)))
            .map(|notification| notification.notification_id)
            .collect()
    }

    /// Forgets one dismissed here, so the next list does not withdraw it again.
    pub fn dismissed(&mut self, id: i64) {
        self.known.remove(&id);
    }
}

/// Whether a notification alerts here: Talk's, other than a call's.
fn alerts_here(notification: &Notification) -> bool {
    notification.app == "spreed" && notification.object_type != "call"
}

/// What a notification says on the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub body: Option<String>,
}

/// What the conversation a notification is about is, as the list has it.
#[derive(Clone, Copy, Debug)]
pub struct About<'a> {
    pub name: &'a str,
    pub one_to_one: bool,
    /// Sensitive (Talk's `isSensitive`): its alerts carry no message text.
    pub sensitive: bool,
}

/// The words of an alert. A message in a conversation the list has reads as a message would in the list: the
/// conversation's name over the text, "Bob: ..." in a group; in a sensitive conversation, the server's subject
/// ("Bob sent a message in conversation ...") in place of the text. Anything else (an invitation, a reminder) is
/// the server's subject over its message.
pub fn alert(notification: &Notification, about: Option<About>) -> Alert {
    let one_line = |text: String| Some(text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|text| !text.is_empty());
    // The subject names people (no `@`), as a system message does; the message mentions them.
    let subject = if notification.subject_rich.is_empty() {
        notification.subject.clone()
    } else {
        talk_api::rich::names_text(&notification.subject_rich, &notification.subject_rich_parameters)
    };
    let subject = one_line(subject).unwrap_or_default();
    let message = one_line(if notification.message_rich.is_empty() {
        notification.message.clone()
    } else {
        talk_api::rich::plain_text(&notification.message_rich, &notification.message_rich_parameters)
    });
    match about {
        Some(about) if notification.object_type == "chat" => {
            let body = if about.sensitive {
                Some(subject).filter(|subject| !subject.is_empty())
            } else {
                let sender = notification.subject_rich_parameters.get("user").or_else(|| notification.subject_rich_parameters.get("guest")).map(|user| user.name.as_str());
                match (message, sender) {
                    (Some(message), Some(sender)) if !about.one_to_one => Some(format!("{sender}: {message}")),
                    (message, _) => message.or(Some(subject).filter(|subject| !subject.is_empty())),
                }
            };
            Alert { title: about.name.to_string(), body }
        }
        _ => match about.filter(|about| about.sensitive) {
            Some(_) => Alert { title: subject, body: None },
            None => Alert { title: subject, body: message },
        },
    }
}

/// What the person chose about alerts (SPEC.md, "Notifications" and "Sounds"): whether notifications show, and when
/// a message's sound and a call's ring play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerting {
    pub show: bool,
    pub message_sound: SoundChoice,
    pub call_sound: SoundChoice,
}

impl Default for Alerting {
    fn default() -> Self {
        Self { show: true, message_sound: SoundChoice::default(), call_sound: SoundChoice::default() }
    }
}

/// A notification to post, as the platform shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    /// The server's id, which withdrawing it uses.
    pub id: i64,
    pub alert: Alert,
    /// The conversation it opens, where it is about one.
    pub token: Option<String>,
    /// The conversation's picture version, where the list has the conversation: its picture is the notification's
    /// icon where the platform has it.
    pub avatar_version: Option<String>,
    /// An important conversation's: shown even through do not disturb, as Talk means "important".
    pub urgent: bool,
}

/// What a fetch of the notifications shows: the notifications, and whether a message sound plays (once, however
/// many).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Posting {
    pub posted: Vec<Posted>,
    pub sound: bool,
}

/// The notifications of `ids` to post ([`InboxChanges::alert`]), worded as the list shows a message ([`alert`]), and
/// whether the sound plays: as the person chose for the account's status, or for an important conversation's unless
/// the sound is off. Nothing while notifications are off.
pub fn posting(inbox: &Inbox, ids: &[i64], list: &ConversationList, alerting: &Alerting, status: Option<StatusType>) -> Posting {
    if ids.is_empty() || !alerting.show {
        return Posting::default();
    }
    let mut posting = Posting::default();
    let mut important = false;
    for id in ids {
        let Some(notification) = inbox.get(*id) else { continue };
        let target = notification.talk_target();
        let conversation = target.as_ref().and_then(|target| list.get(&target.token));
        let about = conversation.map(|conversation| About { name: &conversation.display_name, one_to_one: conversation.kind == ConversationType::OneToOne, sensitive: conversation.is_sensitive });
        let urgent = conversation.is_some_and(|conversation| conversation.is_important);
        important |= urgent;
        posting.posted.push(Posted {
            id: *id,
            alert: alert(notification, about),
            token: target.map(|target| target.token),
            avatar_version: conversation.map(|conversation| conversation.avatar_version.clone()),
            urgent,
        });
    }
    posting.sound = alerting.message_sound.plays(status) || (important && alerting.message_sound != SoundChoice::Never);
    posting
}

/// What a notification points at: for Talk the conversation and message, otherwise the app's object.
fn target_key(notification: &Notification) -> String {
    match notification.talk_target() {
        Some(talk_api::notifications::TalkTarget { token, message_id: Some(message_id) }) => format!("spreed/{token}/{message_id}"),
        _ => format!("{}/{}/{}/{}", notification.app, notification.object_type, notification.object_id, notification.notification_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(id: i64, object_type: &str, object_id: &str, should_notify: bool) -> Notification {
        serde_json::from_value(serde_json::json!({
            "notification_id": id, "app": "spreed", "user": "bob", "datetime": "2026-12-17T23:20:48+00:00",
            "object_type": object_type, "object_id": object_id, "shouldNotify": should_notify
        }))
        .unwrap()
    }

    fn page(notifications: Vec<Notification>) -> NotificationsPage {
        NotificationsPage::Changed { notifications, etag: Some("e".into()) }
    }

    #[test]
    fn the_first_list_alerts_nothing_and_later_ones_alert_once() {
        let mut inbox = Inbox::default();
        let first = inbox.apply(page(vec![notification(1, "chat", "a/10", true)]), None);
        assert!(first.alert.is_empty() && first.added == vec![1]);
        assert_eq!(inbox.etag(), Some("e"));
        let second = inbox.apply(page(vec![notification(1, "chat", "a/10", true), notification(2, "chat", "a/11", true)]), None);
        assert_eq!(second.alert, vec![2]);
        assert!(inbox.apply(NotificationsPage::Unchanged, None) == InboxChanges::default());
    }

    #[test]
    fn duplicates_quiet_ones_and_the_open_conversation_do_not_alert() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        let changes = inbox.apply(
            page(vec![
                notification(3, "chat", "a/12", true),
                notification(4, "chat", "a/12", true),
                notification(5, "chat", "b/1", false),
                notification(6, "chat", "open/7", true),
                notification(7, "room", "c", true),
            ]),
            Some("open"),
        );
        assert_eq!(changes.alert, vec![3, 7]);
        assert_eq!(inbox.for_conversation("a"), vec![3, 4]);
    }

    #[test]
    fn reading_settles_what_was_read() {
        let mut inbox = Inbox::default();
        inbox.apply(
            page(vec![notification(1, "chat", "a/10", true), notification(2, "chat", "a/12", true), notification(3, "room", "a", true), notification(4, "call", "a", true), notification(5, "chat", "b/9", true)]),
            None,
        );
        assert_eq!(inbox.read_up_to("a", 11), vec![1, 3]);
        assert_eq!(inbox.read_up_to("a", 12), vec![1, 2, 3]);
        inbox.dismissed(1);
        assert_eq!(inbox.read_up_to("a", 12), vec![2, 3]);
    }

    #[test]
    fn calls_and_other_apps_do_not_alert() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        let mut files = notification(9, "remote_share", "4", true);
        files.app = "files_sharing".into();
        let changes = inbox.apply(page(vec![notification(8, "call", "a", true), files, notification(10, "chat", "a/13", true)]), None);
        assert_eq!(changes.alert, vec![10]);
        assert_eq!(changes.added, vec![8, 9, 10]);
    }

    fn chat(sender: &str) -> Notification {
        serde_json::from_value(serde_json::json!({
            "notification_id": 11, "app": "spreed", "datetime": "2026-12-17T23:20:48+00:00", "object_type": "chat",
            "object_id": "a/14", "subject": "Bob mentioned you in conversation Design review",
            "subjectRich": "{user} mentioned you in conversation {call}",
            "subjectRichParameters": {"user": {"type": "user", "id": "bob", "name": sender}, "call": {"type": "call", "id": "a", "name": "Design review"}},
            "message": "Hi @alice, can you\ncheck", "messageRich": "Hi {mention-user1}, can you\ncheck",
            "messageRichParameters": {"mention-user1": {"type": "user", "id": "alice", "name": "Alice"}}
        }))
        .unwrap()
    }

    #[test]
    fn an_alert_reads_as_the_list_does() {
        let group = About { name: "Design review", one_to_one: false, sensitive: false };
        let alert_in_group = alert(&chat("Bob"), Some(group));
        assert_eq!(alert_in_group, Alert { title: "Design review".into(), body: Some("Bob: Hi @Alice, can you check".into()) });
        let one_to_one = About { name: "Bob", one_to_one: true, sensitive: false };
        assert_eq!(alert(&chat("Bob"), Some(one_to_one)).body.as_deref(), Some("Hi @Alice, can you check"));
        let sensitive = About { sensitive: true, ..group };
        assert_eq!(alert(&chat("Bob"), Some(sensitive)).body.as_deref(), Some("Bob mentioned you in conversation Design review"));
        let unknown = alert(&chat("Bob"), None);
        assert_eq!(unknown.title, "Bob mentioned you in conversation Design review");
        assert_eq!(unknown.body.as_deref(), Some("Hi @Alice, can you check"));
    }

    #[test]
    fn what_goes_from_the_server_is_withdrawn() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![notification(1, "chat", "a/10", true), notification(2, "chat", "a/11", true)]), None);
        let changes = inbox.apply(page(vec![notification(2, "chat", "a/11", true)]), None);
        assert_eq!(changes.withdraw, vec![1]);
        inbox.dismissed(2);
        assert!(inbox.list().is_empty());
    }

    #[test]
    fn posting_follows_the_choices_and_an_important_conversation_sounds_through_do_not_disturb() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        let mut mention = chat("Bob");
        mention.object_id = "abc/14".into();
        mention.should_notify = true;
        let changes = inbox.apply(page(vec![mention]), None);
        let mut list = ConversationList::default();
        let mut conversation: talk_api::conversations::Conversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "abc", "type": 2, "displayName": "Design review", "participantType": 3, "lastActivity": 1,
            "avatarVersion": "v2"
        }))
        .unwrap();
        list.upsert(conversation.clone());
        let alerting = Alerting::default();
        let dnd = Some(StatusType::Dnd);
        let posting = posting(&inbox, &changes.alert, &list, &alerting, dnd);
        assert_eq!(posting.posted.len(), 1, "{changes:?}");
        let posted = &posting.posted[0];
        assert_eq!((posted.token.as_deref(), posted.avatar_version.as_deref(), posted.urgent), (Some("abc"), Some("v2"), false));
        assert_eq!(posted.alert.title, "Design review");
        assert!(!posting.sound, "do not disturb silences it");
        conversation.is_important = true;
        list.upsert(conversation);
        let important = super::posting(&inbox, &changes.alert, &list, &alerting, dnd);
        assert!(important.sound && important.posted[0].urgent);
        let never = Alerting { message_sound: SoundChoice::Never, ..alerting };
        assert!(!super::posting(&inbox, &changes.alert, &list, &never, dnd).sound);
        let off = Alerting { show: false, ..alerting };
        assert_eq!(super::posting(&inbox, &changes.alert, &list, &off, None), Posting::default());
    }
}
