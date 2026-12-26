//! The words of the account's notifications and what the person chose about alerts: what an alert says, what is
//! posted and whether a sound plays, the actions' words. Which notifications alert, which are withdrawn and which a
//! read settles is the store's ([`crate::store::notifications`]).
//!
//! **Rules.**
//! - A reaction is worded as one ("Ben reacted with 👍 to “See you at 5”"): Talk's notification about it carries the
//!   account's own text as its message, which read as a message would put the account's words in the reactor's mouth.

use crate::conversations::ConversationList;
use crate::i18n::tr;
use crate::sounds::SoundChoice;
use crate::store::notifications::Inbox;
use talk_api::conversations::ConversationType;
use talk_api::notifications::{Notification, NotificationKind};
use talk_api::user_status::StatusType;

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
/// that says so (the store's message intent, `crate::store`). `name` is the conversation's.
pub fn reply_not_sent(name: &str, reason: Option<&str>) -> Alert {
    use crate::i18n::fill;
    // Translators: the title of a notification after a reply typed in a notification could not be sent. {name} is the
    // conversation's name.
    let title = fill(tr("Your reply to {name} was not sent"), &[("name", &name)]);
    let body = match reason {
        // Translators: why a reply typed in a notification was not sent; {reason} is the server's refusal in words.
        Some(reason) => fill(tr("Not sent: {reason}"), &[("reason", &reason)]),
        // Translators: a reply typed in a notification that could not go now: it waits in the outbox and goes by itself.
        None => tr("It waits in the conversation, and goes by itself once the server answers.").to_string(),
    };
    Alert { title, body: Some(body) }
}


#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::notifications::NotificationsPage;

    fn page(notifications: Vec<Notification>) -> NotificationsPage {
        NotificationsPage::Changed { notifications, etag: Some("e".into()) }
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
        assert_eq!(waiting.body.as_deref(), Some("It waits in the conversation, and goes by itself once the server answers."));
        assert_eq!(reply_not_sent("Bob", Some("you cannot write here")).body.as_deref(), Some("Not sent: you cannot write here"));
    }
}
