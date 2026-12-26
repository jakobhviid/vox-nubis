//! The account's notifications as the store keeps them (docs/store.md, 8.1): which to alert, which to withdraw, and
//! which to dismiss once a conversation is read. Pure: the account's driver fetches (`Client::notifications`) and feeds
//! the answers in; their words are [`crate::notifications`]'s.
//!
//! **Rules.**
//! - The first list after start alerts nothing: what was there before the app ran shows in the list, not as a burst
//!   of banners.
//! - After that, a notification alerts once: when its id is new, the server says it should (`shouldNotify`), and it
//!   is not about the conversation the person is looking at.
//! - Only Talk's own notifications alert, and not a call's: a call's rings ([`InboxChanges::rings`], the store's
//!   rings, [`crate::store::calls`]) and its going stops the ring ([`InboxChanges::calls_gone`]). Other apps'
//!   notifications are theirs to show.
//! - A call notification rings once, as a new one after the first list does: a new one for a call already known is
//!   Talk's ring again. One gone from the server (Talk processes it as the account joins the call on any device, or
//!   the conversation goes) is a call gone, unless another for the same conversation is still listed.
//! - The same thing never alerts twice: two notifications about one Talk message (a mention and a reply, say) alert
//!   as one, by what they point at. Reactions are each their own: two people reacting to one message are two alerts.
//! - A notification gone from the server (dismissed on another device, or read there) is withdrawn from the desktop.
//!   The server lists only its newest [`PAGE_LIMIT`]: when a list is full, those older than its oldest have fallen off
//!   it, not gone, and stay (so a burst of messages does not withdraw an unread mention). One that comes back from
//!   below when the list shrinks is older than what has been seen, and does not alert (ids only grow).
//! - When the person reads a conversation, its notifications are dismissed on the server too
//!   ([`Inbox::for_conversation`]), as history and waiting never mark them read (ARCHITECTURE.md, "Chat").
//! - The diff names the conversations to fetch alone ([`InboxChanges::stale`], docs/store.md, 4.2): those a
//!   notification was added about after the first list (its unread count, mention or call changed), and those one
//!   went from (read, dismissed or joined on another device). Not one dismissed here, nor one a read marker already
//!   settled ([`Inbox::settled_by_read`]): the snapshot that showed the marker had the conversation.

use std::collections::{BTreeMap, HashSet};
use talk_api::notifications::{Notification, NotificationKind, NotificationsPage};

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
    /// Withdrawn as a read marker settled them, still listed until the server drops them: their going names no
    /// conversation.
    settled: HashSet<i64>,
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
    /// New call notifications, oldest first: each rings, once checked.
    pub rings: Vec<CallNotice>,
    /// The conversations whose call notifications went from the server: their rings stop, answered elsewhere.
    pub calls_gone: Vec<String>,
    /// The conversations to fetch alone, by token, in order: a notification about each was added or went.
    pub stale: Vec<String>,
}

/// A new call notification ([`InboxChanges::rings`]): its id, its conversation, and when the server made it (seconds
/// since the epoch), which is when the call started, or when a moderator rang again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallNotice {
    pub id: i64,
    pub token: String,
    pub at: Option<i64>,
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
        let mut stale = |token: String| {
            if !changes.stale.contains(&token) {
                changes.stale.push(token);
            }
        };
        for id in &changes.withdraw {
            if !self.settled.contains(id) {
                if let Some(target) = self.known.get(id).and_then(Notification::talk_target) {
                    stale(target.token);
                }
            }
        }
        if !first {
            for (id, notification) in &fresh {
                if !self.known.contains_key(id) {
                    if let Some(target) = notification.talk_target() {
                        stale(target.token);
                    }
                }
            }
        }
        for id in &changes.withdraw {
            let Some(notification) = self.known.get(id).filter(|notification| notification.kind() == NotificationKind::Call) else { continue };
            let Some(target) = notification.talk_target() else { continue };
            let still = fresh.values().any(|other| other.kind() == NotificationKind::Call && other.talk_target().is_some_and(|other| other.token == target.token));
            if !still && !changes.calls_gone.contains(&target.token) {
                changes.calls_gone.push(target.token);
            }
        }
        for (id, notification) in &fresh {
            if self.known.contains_key(id) {
                continue;
            }
            changes.added.push(*id);
            if notification.kind() == NotificationKind::Call && !first && *id > newest {
                if let Some(target) = notification.talk_target() {
                    changes.rings.push(CallNotice { id: *id, token: target.token, at: notification.timestamp() });
                }
            }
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
        let known = &self.known;
        self.settled.retain(|id| known.contains_key(id));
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
    pub fn settled_by_read(&mut self, read_further: &[(String, i64)]) -> Vec<i64> {
        if read_further.is_empty() {
            return Vec::new();
        }
        let settled: Vec<i64> = self
            .known
            .values()
            .filter(|notification| matches!(notification.kind(), NotificationKind::Message | NotificationKind::Mention))
            .filter(|notification| {
                notification.talk_target().is_some_and(|target| {
                    read_further.iter().any(|(token, marker)| target.token == *token && target.message_id.is_some_and(|message| message <= *marker))
                })
            })
            .map(|notification| notification.notification_id)
            .collect();
        self.settled.extend(settled.iter().copied());
        settled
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
    fn the_diff_names_the_conversations_to_fetch() {
        let mut inbox = Inbox::default();
        let first = inbox.apply(page(vec![notification(1, "chat", "a/10", true), notification(2, "chat", "b/20", true)]), None);
        assert!(first.stale.is_empty(), "the first list: the list fetched at start has them");
        let mut other = notification(9, "chat", "x/1", true);
        other.app = "files".into();
        let added = inbox.apply(page(vec![notification(1, "chat", "a/10", true), notification(2, "chat", "b/20", true), notification(3, "chat", "c/30", true), notification(4, "mention", "c/31", false), other.clone()]), None);
        assert_eq!(added.stale, ["c"], "added about c, once; another app's names no conversation");
        let gone = inbox.apply(page(vec![notification(2, "chat", "b/20", true), notification(3, "chat", "c/30", true), notification(4, "mention", "c/31", false), other.clone()]), None);
        assert_eq!(gone.stale, ["a"], "read or dismissed elsewhere");
        inbox.dismissed(2);
        let settled = inbox.settled_by_read(&[("c".into(), 30)]);
        assert_eq!(settled, [3]);
        let quiet = inbox.apply(page(vec![notification(4, "mention", "c/31", false), other]), None);
        assert_eq!(quiet.withdraw, [3]);
        assert!(quiet.stale.is_empty(), "dismissed here, or settled by a marker a snapshot already had: {quiet:?}");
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


    fn call(id: i64, token: &str) -> Notification {
        notification(id, "call", token, true)
    }

    #[test]
    fn the_first_notifications_list_rings_nothing() {
        let mut inbox = Inbox::default();
        let first = inbox.apply(page(vec![call(1, "a")]), None);
        assert!(first.rings.is_empty() && first.alert.is_empty(), "a call on before the app ran shows in the list, and does not ring");
        let second = inbox.apply(page(vec![call(1, "a"), call(2, "b")]), None);
        assert_eq!(second.rings, vec![CallNotice { id: 2, token: "b".into(), at: Some(1_797_549_648) }]);
        assert!(second.alert.is_empty(), "a call's notification rings, it does not alert as a message");
    }

    #[test]
    fn a_call_notification_rings_and_its_removal_stops_it() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![]), None);
        assert_eq!(inbox.apply(page(vec![call(3, "a")]), None).rings.len(), 1);
        // Joined on another device: Talk processes the account's call notification.
        let gone = inbox.apply(page(vec![notification(4, "chat", "b/9", true)]), None);
        assert_eq!(gone.calls_gone, vec!["a".to_string()]);
        assert!(gone.rings.is_empty());
        // A message's notification gone is no call gone.
        assert!(inbox.apply(page(vec![]), None).calls_gone.is_empty());
    }

    #[test]
    fn ring_again_is_a_new_call_notification() {
        let mut inbox = Inbox::default();
        inbox.apply(page(vec![call(3, "a")]), None);
        // A moderator rings again: Talk replaces the account's call notification with a new one.
        let again = inbox.apply(page(vec![call(5, "a")]), None);
        assert_eq!(again.rings.iter().map(|notice| notice.id).collect::<Vec<_>>(), [5]);
        assert!(again.calls_gone.is_empty(), "another call notification of the conversation is still listed");
    }
}
