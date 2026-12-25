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
//!   as one, by what they point at. Reactions are each their own: two people reacting to one message are two alerts.
//! - A reaction is worded as one ("Ben reacted with 👍 to “See you at 5”"): Talk's notification about it carries the
//!   account's own text as its message, which read as a message would put the account's words in the reactor's mouth.
//! - A notification gone from the server (dismissed on another device, or read there) is withdrawn from the desktop.
//!   The server lists only its newest [`PAGE_LIMIT`]: when a list is full, those older than its oldest have fallen off
//!   it, not gone, and stay (so a burst of messages does not withdraw an unread mention). One that comes back from
//!   below when the list shrinks is older than what has been seen, and does not alert (ids only grow).
//! - When the person reads a conversation, its notifications are dismissed on the server too
//!   ([`Inbox::for_conversation`]), as history and waiting never mark them read (ARCHITECTURE.md, "Chat").

use crate::conversations::ConversationList;
use crate::i18n::tr;
use crate::sounds::SoundChoice;
use std::collections::{BTreeMap, HashSet};
use talk_api::conversations::ConversationType;
use talk_api::notifications::{Notification, NotificationKind, NotificationsPage};
use talk_api::user_status::StatusType;

/// How many notifications the server lists at most, newest first (the notifications app's own limit).
pub const PAGE_LIMIT: usize = 25;

#[derive(Clone, Debug, Default)]
pub struct Inbox {
    known: BTreeMap<i64, Notification>,
    etag: Option<String>,
    loaded: bool,
    /// What has alerted, by what it points at, so the same thing does not alert twice.
    alerted: HashSet<String>,
    /// The newest id seen: only one above it is new to the server, not one come back from below a full list.
    newest: i64,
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
        self.apply_looking(page, looking_at.as_slice())
    }

    /// [`Inbox::apply`] with every conversation the person looks at: the one open in a window in use, and the one
    /// shown beside a call (`AccountDriver::set_beside`).
    pub fn apply_looking(&mut self, page: NotificationsPage, looking_at: &[&str]) -> InboxChanges {
        let NotificationsPage::Changed { notifications, etag } = page else { return InboxChanges::default() };
        let mut changes = InboxChanges::default();
        let first = !self.loaded;
        self.loaded = true;
        self.etag = etag;
        let mut fresh: BTreeMap<i64, Notification> = notifications.into_iter().map(|notification| (notification.notification_id, notification)).collect();
        let oldest = (fresh.len() >= PAGE_LIMIT).then(|| fresh.keys().next().copied()).flatten();
        let off_page = |id: i64| oldest.is_some_and(|oldest| id < oldest);
        let newest = self.newest;
        self.newest = fresh.keys().next_back().copied().unwrap_or_default().max(newest);
        changes.withdraw = self.known.keys().filter(|id| !fresh.contains_key(id) && !off_page(**id)).copied().collect();
        for (id, notification) in &fresh {
            if self.known.contains_key(id) {
                continue;
            }
            changes.added.push(*id);
            let key = target_key(notification);
            let seen = !self.alerted.insert(key);
            let about_open = notification.talk_target().is_some_and(|target| looking_at.contains(&target.token.as_str()));
            if !first && !seen && *id > newest && notification.should_notify && !about_open && alerts_here(notification) {
                changes.alert.push(*id);
            }
        }
        let kept: Vec<(i64, Notification)> = std::mem::take(&mut self.known).into_iter().filter(|(id, _)| off_page(*id)).collect();
        fresh.extend(kept);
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

    /// The notifications that read markers moved elsewhere settle (`read_further`: conversations by token, with their
    /// new marker, [`crate::conversations::ListChanges::read_further`]): those about a message at or before the marker,
    /// which the server drops from the list the next time it is read, though no Client Push event says so. Not a
    /// reaction's, which the list keeps (Talk processes it, with a Client Push event, when the conversation is opened
    /// or read to its newest message), nor a call's or an invitation's. Where there are
    /// any, the list is fetched again at once, so they leave the desktop within seconds.
    pub fn settled_by_read(&self, read_further: &[(String, i64)]) -> Vec<i64> {
        if read_further.is_empty() {
            return Vec::new();
        }
        self.known
            .values()
            .filter(|notification| matches!(notification.kind(), NotificationKind::Message | NotificationKind::Mention))
            .filter(|notification| {
                notification.talk_target().is_some_and(|target| {
                    read_further.iter().any(|(token, marker)| target.token == *token && target.message_id.is_some_and(|message| message <= *marker))
                })
            })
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
    notification.app == "spreed" && notification.kind() != NotificationKind::Call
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
/// ("Bob sent a message in conversation ...") in place of the text. A reaction reads as one, under the conversation's
/// name ([`reacted`]), with who reacted in a group and without in a one-to-one conversation, whose name is theirs. Anything else (an invitation, a reminder) is the server's subject over its message.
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
        Some(about) if notification.kind() == NotificationKind::Reaction => {
            let text = message.filter(|_| !about.sensitive);
            Alert { title: about.name.to_string(), body: reacted(notification, text.as_deref(), !about.one_to_one).or(Some(subject).filter(|subject| !subject.is_empty())) }
        }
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

/// A reaction's words: "Ben reacted with 👍 to “See you at 5”", or "... to your message" without `text` (the message's,
/// left out in a sensitive conversation); without the name ("Reacted with 👍 ...") for a platform that names the
/// sender itself (`named`: false). None where the notification does not say who reacted with what.
fn reacted(notification: &Notification, text: Option<&str>, named: bool) -> Option<String> {
    use crate::i18n::fill;
    let parameters = &notification.subject_rich_parameters;
    let reaction = parameters.get("reaction").map(|reaction| reaction.name.as_str()).filter(|reaction| !reaction.is_empty())?;
    let name = parameters.get("user").or_else(|| parameters.get("guest")).map(|user| user.name.as_str()).filter(|name| !name.is_empty())?;
    let words = match (named, text) {
        // Translators: a notification: {name} reacted to one of your messages; {reaction} is the emoji, {message} the
        // message's text.
        (true, Some(message)) => fill(tr("{name} reacted with {reaction} to “{message}”"), &[("name", &name), ("reaction", &reaction), ("message", &message)]),
        // Translators: a notification: {name} reacted to one of your messages; {reaction} is the emoji.
        (true, None) => fill(tr("{name} reacted with {reaction} to your message"), &[("name", &name), ("reaction", &reaction)]),
        // Translators: a notification under the name of whoever reacted to one of your messages; {reaction} is the
        // emoji, {message} the message's text.
        (false, Some(message)) => fill(tr("Reacted with {reaction} to “{message}”"), &[("reaction", &reaction), ("message", &message)]),
        // Translators: a notification under the name of whoever reacted to one of your messages; {reaction} is the
        // emoji.
        (false, None) => fill(tr("Reacted with {reaction} to your message"), &[("reaction", &reaction)]),
    };
    Some(words)
}

/// What the person chose about alerts (SPEC.md, "Notifications" and "Sounds"): whether notifications show, and when
/// a message's sound and a call's ring play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerting {
    pub show: bool,
    pub message_sound: SoundChoice,
    pub call_sound: SoundChoice,
    /// The system's own quiet is on: a Focus on the Mac, where the app may read it. "Unless do not disturb" counts it
    /// too, for the ring (the Mac's Ring, "Unless a Focus or Do Not Disturb"); a message's sound is the notification's,
    /// which the system silences itself.
    pub focused: bool,
}

impl Default for Alerting {
    fn default() -> Self {
        Self { show: true, message_sound: SoundChoice::default(), call_sound: SoundChoice::default(), focused: false }
    }
}

impl Alerting {
    /// Whether an incoming call's ring plays, with the account's status as last known. An important conversation's
    /// rings through do not disturb and a Focus too, unless the ring is off (Never), as Talk makes its call
    /// notification a priority one.
    pub fn rings(&self, status: Option<StatusType>, important: bool) -> bool {
        match self.call_sound {
            SoundChoice::Never => false,
            _ if important => true,
            _ => self.call_sound.plays(status) && !(self.focused && self.call_sound == SoundChoice::UnlessDoNotDisturb),
        }
    }
}

/// Who sent the message a notification is about, from the server's subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    /// Their user id, for their picture; none for a guest.
    pub user_id: Option<String>,
    pub name: String,
}

/// A notification to post, as the platform shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    /// The server's id, which withdrawing it uses.
    pub id: i64,
    pub alert: Alert,
    /// The conversation it opens, where it is about one.
    pub token: Option<String>,
    /// The message it is about, which a click opens the conversation at.
    pub message_id: Option<i64>,
    /// Who sent it: the sender a platform names on the notification (the Mac's communication notifications).
    pub sender: Option<Sender>,
    /// The body without the sender's name ("Bob: "), for a platform that names the sender itself; with a sender only.
    pub said: Option<String>,
    /// The group conversation's name, where it is about a message in one; none in a one-to-one, whose sender is the
    /// conversation.
    pub group: Option<String>,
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
        let group = conversation.filter(|conversation| conversation.kind != ConversationType::OneToOne).map(|conversation| conversation.display_name.clone());
        let sender = sender(notification);
        let said = match notification.kind() {
            NotificationKind::Reaction => sender.as_ref().and(about).and_then(|about| {
                let text = alert(notification, None).body.filter(|_| !about.sensitive);
                reacted(notification, text.as_deref(), false)
            }),
            _ => sender.as_ref().and(about).and_then(|about| alert(notification, Some(About { one_to_one: true, ..about })).body),
        };
        posting.posted.push(Posted {
            id: *id,
            alert: alert(notification, about),
            message_id: target.as_ref().and_then(|target| target.message_id),
            sender,
            said,
            group,
            token: target.map(|target| target.token),
            avatar_version: conversation.map(|conversation| conversation.avatar_version.clone()),
            urgent,
        });
    }
    posting.sound = alerting.message_sound.plays(status) || (important && alerting.message_sound != SoundChoice::Never);
    posting
}

/// Who sent the message a notification is about: the subject's user or guest.
fn sender(notification: &Notification) -> Option<Sender> {
    if notification.object_type != "chat" {
        return None;
    }
    let parameters = &notification.subject_rich_parameters;
    let (user, guest) = (parameters.get("user").filter(|user| user.kind == "user"), parameters.get("guest"));
    match (user, guest) {
        (Some(user), _) => Some(Sender { user_id: Some(user.id.clone()).filter(|id| !id.is_empty()), name: user.name.clone() }),
        (None, Some(guest)) => Some(Sender { user_id: None, name: guest.name.clone() }),
        _ => None,
    }
    .filter(|sender| !sender.name.is_empty())
}

/// The words of a notification's actions where the platform offers them (the Mac's): Reply with its field, Mark as
/// Read, and a missed call's Call Back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionWords {
    pub reply: String,
    /// Reply's button, which sends what was typed.
    pub send: String,
    /// The placeholder of Reply's field.
    pub reply_placeholder: String,
    pub mark_read: String,
    pub call_back: String,
}

pub fn action_words() -> ActionWords {
    ActionWords {
        // Translators: a message notification's action, which opens a field to answer in.
        reply: tr("Reply").to_string(),
        send: tr("Send").to_string(),
        // Translators: the placeholder of the field a message notification's Reply opens.
        reply_placeholder: tr("Reply").to_string(),
        mark_read: tr("Mark as Read").to_string(),
        // Translators: a missed call's notification action, which calls the person (or the group) back.
        call_back: tr("Call Back").to_string(),
    }
}

/// What a reply typed in a notification became, where it did not go at once: the title and body of a notification
/// that says so (`crate::replying`). `name` is the conversation's.
pub fn reply_not_sent(name: &str, reason: Option<&str>) -> Alert {
    use crate::i18n::fill;
    // Translators: the title of a notification after a reply typed in a notification could not be sent. {name} is the
    // conversation's name.
    let title = fill(tr("Your reply to {name} was not sent"), &[("name", &name)]);
    let body = match reason {
        // Translators: why a reply typed in a notification was not sent; {reason} is the server's refusal in words.
        Some(reason) => fill(tr("Not sent: {reason}"), &[("reason", &reason)]),
        // Translators: a reply typed in a notification that could not go now: it waits in the conversation.
        None => tr("It waits in the conversation, and goes when you open it.").to_string(),
    };
    Alert { title, body: Some(body) }
}

/// What a notification points at: for Talk the conversation and message, otherwise the app's object. A reaction is
/// its own, by its id: it points at the account's message, which each reaction to it points at too.
fn target_key(notification: &Notification) -> String {
    if notification.kind() == NotificationKind::Reaction {
        return format!("spreed/reaction/{}", notification.notification_id);
    }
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
    fn a_full_list_keeps_those_that_fell_off_it() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![notification(1, "chat", "a/10", true), notification(2, "chat", "b/20", true)]), None);
        let burst: Vec<Notification> = (0..PAGE_LIMIT as i64).map(|n| notification(10 + n, "chat", &format!("c/{}", 100 + n), true)).collect();
        let changes = inbox.apply(page(burst.clone()), None);
        assert!(changes.withdraw.is_empty());
        assert_eq!(changes.alert.len(), PAGE_LIMIT);
        assert_eq!(inbox.for_conversation("a"), vec![1]);
        // Read elsewhere: the list drops below the limit without them, and then they go.
        let changes = inbox.apply(page(burst[..3].to_vec()), None);
        assert_eq!(changes.withdraw.first(), Some(&1));
        assert!(changes.withdraw.contains(&2) && changes.alert.is_empty());
        assert!(inbox.get(1).is_none());
        // One that was below the full list all along comes back without alerting.
        let mut back = burst[..3].to_vec();
        back.push(notification(5, "chat", "d/30", true));
        let changes = inbox.apply(page(back), None);
        assert_eq!((changes.added, changes.alert), (vec![5], vec![]));
    }

    #[test]
    fn older_ones_brought_up_from_below_a_full_list_do_not_alert() {
        // A conversation with 60 messages that notify fills the list: the server shows the newest of them, under a
        // one-to-one's. Reading the one-to-one here dismisses its notification, and the next list shows the next
        // older message's from below; so does one dismissed on another device while the app was away. Both are old,
        // so neither alerts.
        let mut inbox = Inbox::default();
        let long = |n: i64| notification(100 + n, "chat", &format!("long/{}", 1000 + n), true);
        let mut first: Vec<Notification> = (36..=59).map(long).collect();
        first.push(notification(200, "chat", "bob/2000", true));
        assert!(inbox.apply(page(first), None).alert.is_empty(), "the first list alerts nothing");
        assert_eq!(inbox.read_up_to("bob", 2000), vec![200]);
        inbox.dismissed(200);
        let changes = inbox.apply(page((35..=59).map(long).collect()), None);
        assert_eq!((changes.added, changes.alert), (vec![135], vec![]), "read here: the 35th comes up from below");
        let changes = inbox.apply(page((34..=58).map(long).collect()), None);
        assert_eq!((changes.withdraw, changes.added, changes.alert), (vec![159], vec![134], vec![]), "dismissed elsewhere: the 34th comes up");
        let mut shown: Vec<Notification> = (35..=58).map(long).collect();
        shown.push(notification(201, "chat", "bob/2001", true));
        assert_eq!(inbox.apply(page(shown), None).alert, vec![201], "a new one still alerts");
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
    fn the_conversation_beside_a_call_does_not_alert_either() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        let changes = inbox.apply_looking(page(vec![notification(3, "chat", "open/1", true), notification(4, "chat", "call/2", true), notification(5, "chat", "b/3", true)]), &["open", "call"]);
        assert_eq!(changes.alert, vec![5], "the open one and the one in the call window's chat are looked at");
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
    fn a_read_marker_moved_elsewhere_names_its_notifications() {
        let mut inbox = Inbox::default();
        inbox.apply(
            page(vec![
                notification(1, "chat", "a/10", true),
                notification(2, "chat", "a/12", true),
                notification(3, "room", "a", true),
                notification(4, "call", "a", true),
                notification(5, "chat", "b/9", true),
                reaction(6, "Ben", "👍"),
            ]),
            None,
        );
        assert_eq!(inbox.settled_by_read(&[("a".into(), 11)]), vec![1], "at or before the marker");
        assert_eq!(inbox.settled_by_read(&[("a".into(), 12), ("b".into(), 9)]), vec![1, 2, 5]);
        assert!(inbox.settled_by_read(&[("abc".into(), 700)]).is_empty(), "the list keeps a reaction's: Talk processes it, announced, on opening or reading to the newest message");
        assert!(inbox.settled_by_read(&[]).is_empty());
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

    /// Ben's reaction to the account's message 700, as Talk 35 sent it in the lab.
    fn reaction(id: i64, by: &str, emoji: &str) -> Notification {
        serde_json::from_value(serde_json::json!({
            "notification_id": id, "app": "spreed", "user": "ann", "datetime": "2026-12-25T15:04:19+00:00", "object_type": "chat",
            "object_id": "abc/700", "subject": format!("{by} reacted with {emoji} to your private message"),
            "subjectRich": "{user} reacted with {reaction} to your private message",
            "subjectRichParameters": {"user": {"type": "user", "id": by.to_lowercase(), "name": by}, "call": {"type": "call", "id": "70", "name": by},
                "reaction": {"type": "highlight", "id": emoji, "name": emoji}},
            "message": "See you at 5", "messageRich": "See you at 5", "messageRichParameters": [], "shouldNotify": true
        }))
        .unwrap()
    }

    #[test]
    fn a_reaction_is_worded_as_a_reaction_not_as_their_message() {
        let one_to_one = About { name: "Ben", one_to_one: true, sensitive: false };
        let words = alert(&reaction(1, "Ben", "👍"), Some(one_to_one));
        assert_eq!(words, Alert { title: "Ben".into(), body: Some("Reacted with 👍 to “See you at 5”".into()) }, "the title names Ben, as for a message");
        let group = About { name: "Design review", one_to_one: false, sensitive: false };
        assert_eq!(alert(&reaction(1, "Ben", "👍"), Some(group)).body.as_deref(), Some("Ben reacted with 👍 to “See you at 5”"), "never \"Ben: See you at 5\"");
        let sensitive = About { sensitive: true, ..group };
        assert_eq!(alert(&reaction(1, "Ben", "👍"), Some(sensitive)).body.as_deref(), Some("Ben reacted with 👍 to your message"));
    }

    #[test]
    fn a_reactions_said_is_the_reaction() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        let changes = inbox.apply(page(vec![reaction(5, "Ben", "👍")]), None);
        let mut list = ConversationList::default();
        list.upsert(serde_json::from_value(serde_json::json!({
            "id": 1, "token": "abc", "type": 1, "displayName": "Ben", "participantType": 1, "lastActivity": 1
        }))
        .unwrap());
        let posting = posting(&inbox, &changes.alert, &list, &Alerting::default(), None);
        let posted = &posting.posted[0];
        assert_eq!(posted.sender.as_ref().map(|sender| sender.name.as_str()), Some("Ben"), "the reactor, for their picture");
        assert_eq!(posted.said.as_deref(), Some("Reacted with 👍 to “See you at 5”"), "under Ben's name, never the account's text alone");
        assert_eq!(posted.alert.body.as_deref(), Some("Reacted with 👍 to “See you at 5”"), "under the one-to-one conversation's name, Ben's");
    }

    #[test]
    fn a_second_reaction_to_one_message_alerts() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        assert_eq!(inbox.apply(page(vec![reaction(5, "Ben", "👍")]), None).alert, vec![5]);
        assert_eq!(inbox.apply(page(vec![reaction(5, "Ben", "👍"), reaction(6, "Cy", "🎉")]), None).alert, vec![6], "each reaction is its own");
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
        assert_eq!(posted.message_id, Some(14));
        assert_eq!(posted.sender, Some(Sender { user_id: Some("bob".into()), name: "Bob".into() }));
        assert_eq!(posted.group.as_deref(), Some("Design review"), "a group's name, for the sender's group");
        let body = posted.alert.body.as_deref().unwrap_or_default();
        assert!(body.starts_with("Bob: "), "{body}");
        assert_eq!(posted.said.as_deref(), body.strip_prefix("Bob: "), "what was said, without the name");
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

    #[test]
    fn a_guest_sends_without_a_picture_and_an_invitation_has_no_sender() {
        let mut from_guest = chat("Bob");
        from_guest.subject_rich_parameters.remove("user");
        from_guest.subject_rich_parameters.insert("guest".into(), serde_json::from_value(serde_json::json!({"type": "guest", "id": "g1", "name": "Visitor"})).unwrap());
        assert_eq!(sender(&from_guest), Some(Sender { user_id: None, name: "Visitor".into() }));
        let mut invitation = chat("Bob");
        invitation.object_type = "room".into();
        assert_eq!(sender(&invitation), None);
    }

    #[test]
    fn a_focus_silences_the_ring_only_where_do_not_disturb_would() {
        let focused = Alerting { focused: true, ..Alerting::default() };
        assert!(!focused.rings(None, false), "Unless a Focus or Do Not Disturb");
        assert!(Alerting { call_sound: SoundChoice::Always, ..focused }.rings(None, false));
        assert!(Alerting::default().rings(Some(StatusType::Online), false));
        assert!(!Alerting::default().rings(Some(StatusType::Dnd), false));
    }

    #[test]
    fn an_important_conversations_ring_sounds_through_do_not_disturb() {
        let focused = Alerting { focused: true, ..Alerting::default() };
        assert!(focused.rings(None, true), "through a Focus");
        assert!(Alerting::default().rings(Some(StatusType::Dnd), true), "through do not disturb");
        let never = Alerting { call_sound: SoundChoice::Never, ..Alerting::default() };
        assert!(!never.rings(Some(StatusType::Online), true), "unless the ring is off");
    }

    #[test]
    fn the_actions_and_a_reply_not_sent_have_words() {
        let words = action_words();
        assert_eq!((words.reply.as_str(), words.send.as_str(), words.mark_read.as_str(), words.call_back.as_str()), ("Reply", "Send", "Mark as Read", "Call Back"));
        let waiting = reply_not_sent("Design review", None);
        assert_eq!(waiting.title, "Your reply to Design review was not sent");
        assert_eq!(waiting.body.as_deref(), Some("It waits in the conversation, and goes when you open it."));
        assert_eq!(reply_not_sent("Bob", Some("you cannot write here")).body.as_deref(), Some("Not sent: you cannot write here"));
    }
}
