//! Notifications on the Mac (ROADMAP.md, M3, step 11; docs/mac-design.md, "Notifications"): what to post, withdraw
//! and ring, the actions' words, a reply typed in a notification, and the missed call's words in the Mac's clock.
//!
//! **The rules are the core's**, Linux's own: which notifications alert and when, their words, which are withdrawn
//! (read here or elsewhere), an important conversation's urgency, whether the sound plays (`vox_core::notifications`);
//! which calls ring and when they become missed (`vox_core::ringing`); a reply sent through the conversation's outbox
//! (`vox_core::replying`). The events come with the account's ([`crate::account::AccountEvent`]); Swift posts them
//! through `UNUserNotificationCenter` as they come.

use std::sync::{Arc, Weak};

use vox_core::calls::Announcement;
use vox_core::notifications::{self as core_notifications, Posting};
use vox_core::replying::{self, Replied};
use vox_core::store::calls::{CallEffect, CallsChanges, Missed};
use talk_api::conversations::Conversation as TalkConversation;

use crate::account::{Account, AccountEvent};
use crate::timeline::Conversation;
use crate::{cancellable, BridgeError};

/// A notification to post: a message (or an invitation, a reminder), as the core words it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PostedNotification {
    /// The server's id, by which it is withdrawn.
    pub id: i64,
    pub title: String,
    pub body: Option<String>,
    /// The conversation it is about, where it is about one: its thread on the Mac, and what a click opens.
    pub token: Option<String>,
    /// The message it is about, which a click opens the conversation at.
    pub message_id: Option<i64>,
    /// Who sent it, for a communication notification: their name, and their user id for their picture (none for a
    /// guest).
    pub sender_name: Option<String>,
    pub sender_user: Option<String>,
    /// The body without the sender's name, for a notification that names the sender itself.
    pub said: Option<String>,
    /// The group conversation's name; none in a one-to-one.
    pub group: Option<String>,
    /// An important conversation's: time-sensitive, which may break through a Focus.
    pub important: bool,
    /// Whether it plays the notification's sound: the core's rule (the account's status, an important conversation),
    /// once however many come together.
    pub sound: bool,
}

impl PostedNotification {
    fn of(posting: Posting) -> Vec<Self> {
        let mut sound = posting.sound;
        posting
            .posted
            .into_iter()
            .map(|posted| {
                let (sender_name, sender_user) = posted.sender.map_or((None, None), |sender| (Some(sender.name), sender.user_id));
                Self {
                    id: posted.id,
                    title: posted.alert.title,
                    body: posted.alert.body,
                    token: posted.token,
                    message_id: posted.message_id,
                    sender_name,
                    sender_user,
                    said: posted.said,
                    group: posted.group,
                    important: posted.urgent,
                    sound: std::mem::take(&mut sound),
                }
            })
            .collect()
    }
}

/// A call that rings here (`vox_core::store::calls`): what its notification says and offers, and what the ringing
/// panel will show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RingingCall {
    pub token: String,
    /// "Bob is calling"; in a group "Call in Design review".
    pub title: String,
    /// In a group, who started it: "Bob started a call.".
    pub body: Option<String>,
    /// Whether it rings aloud: the Ring setting, the account's status and the Focus allow it.
    pub audible: bool,
    /// An important conversation's.
    pub important: bool,
    /// The button that answers it: Answer for a person's call, Join for a group's.
    pub answer: String,
    /// The button that answers it with the camera on (the incoming call panel): Answer with Video, or Join with Video.
    pub answer_with_video: String,
    /// The button that stops the ring here: Decline for a person's call, Dismiss for a group's.
    pub decline: String,
    /// This client is in another call: it rings as call waiting.
    pub waiting: bool,
}

impl RingingCall {
    fn of(conversation: &TalkConversation, audible: bool, waiting: bool) -> Self {
        let announcement = vox_core::calls::announce(conversation);
        Self {
            token: conversation.token.clone(),
            title: announcement.notification_title(),
            body: announcement.notification_body(),
            audible,
            important: conversation.is_important,
            answer: announcement.buttons().0.to_string(),
            answer_with_video: announcement.buttons().1.to_string(),
            decline: announcement.buttons().2.to_string(),
            waiting,
        }
    }
}

/// What the Mac does with a missed call, in the order the store told it (`vox_core::store::calls::CallEffect`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MissedEffect {
    /// A missed call to post.
    Post { call: MissedCall },
    /// The call of a missed call that rang out was joined here: its notification goes.
    Joined { token: String },
}

/// What changed of the calls ringing here since the last take ([`Account::take_calls`]), drawn in this order: the
/// rings that stopped (their panel, notification and sound go), the missed calls, and the rings that started.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallsTake {
    pub stopped: Vec<String>,
    pub missed: Vec<MissedEffect>,
    pub started: Vec<RingingCall>,
}

impl CallsTake {
    fn of(changes: CallsChanges) -> Self {
        let missed = changes
            .effects
            .into_iter()
            .filter_map(|effect| match effect {
                CallEffect::Missed { token, missed, goes_on } => Some(MissedEffect::Post { call: MissedCall::of(token, &missed, goes_on) }),
                CallEffect::MissedJoined { token } => Some(MissedEffect::Joined { token }),
                // The Mac's missed call stays as it was when its call ends: Call Back starts a call where Join joined
                // one (docs/parity.md).
                CallEffect::MissedOver { .. } => None,
            })
            .collect();
        let started = changes.started.iter().map(|ring| RingingCall::of(&ring.conversation, ring.audible, ring.waiting)).collect();
        Self { stopped: changes.stopped, missed, started }
    }
}

/// A call nobody answered here (`vox_core::store::calls::Missed`): its notification's title, and what its body says once
/// the Mac's clock writes when it rang ([`missed_call_body`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MissedCall {
    pub token: String,
    /// "Missed call from Bob"; in a group "Missed call in Design review".
    pub title: String,
    /// Who started it, where known.
    pub caller: Option<String>,
    /// It rang in a group conversation.
    pub group: bool,
    /// When it rang, in seconds since the epoch.
    pub rang_at: i64,
    /// It rang out and the call goes on: Call Back joins it.
    pub goes_on: bool,
}

impl MissedCall {
    pub(crate) fn of(token: String, missed: &Missed, goes_on: bool) -> Self {
        Self {
            token,
            title: missed.announcement.missed_title(),
            caller: missed.announcement.caller.as_ref().map(|(_, name)| name.clone()),
            group: missed.announcement.conversation.is_some(),
            rang_at: missed.rang_at,
            goes_on,
        }
    }
}

/// The missed call's body, "At 14:05" (in a group "Bob started it at 14:05"), with `clock`, the time it rang as the
/// system writes it (`Date.FormatStyle`).
#[uniffi::export]
pub fn missed_call_body(call: MissedCall, clock: String) -> String {
    let announcement = Announcement {
        caller: call.caller.map(|name| (None, name)),
        heading: String::new(),
        conversation: call.group.then(String::new),
        partner: String::new(),
    };
    announcement.missed_body(&clock)
}

/// The notifications' actions in the person's language.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationWords {
    pub reply: String,
    pub send: String,
    pub reply_placeholder: String,
    pub mark_read: String,
    pub call_back: String,
}

#[uniffi::export]
pub fn notification_words() -> NotificationWords {
    let words = core_notifications::action_words();
    NotificationWords { reply: words.reply, send: words.send, reply_placeholder: words.reply_placeholder, mark_read: words.mark_read, call_back: words.call_back }
}

/// What became of a reply typed in a notification.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReplyOutcome {
    /// The server has it; the conversation is read up to it, and its notifications go.
    Sent,
    /// Given to the conversation open in a window, whose outbox sends it.
    Queued,
    /// Not sent now: a notification says so, with these words; it waits in the outbox, or was refused.
    NotSent { title: String, body: Option<String> },
}

impl AccountEvent {
    /// The core's notifications as the bridge's event; none when there is nothing to post.
    pub(crate) fn notify(posting: Posting) -> Option<Self> {
        let notifications = PostedNotification::of(posting);
        (!notifications.is_empty()).then_some(AccountEvent::Notify { notifications })
    }
}

impl Account {
    /// Tells Swift to take these notifications off the screen, where there are any.
    pub(crate) fn withdraw(&self, ids: Vec<i64>) {
        if !ids.is_empty() {
            self.listener.event(AccountEvent::Withdraw { ids });
        }
    }

    /// Keeps an open conversation, so a reply to it goes through its own outbox.
    pub(crate) fn conversation_opened(&self, token: &str, conversation: &Arc<Conversation>) {
        let mut open = crate::timeline::locked(&self.open_conversations);
        open.retain(|(_, kept)| kept.strong_count() > 0);
        open.push((token.to_string(), Arc::downgrade(conversation)));
    }

    /// The conversation open in a window for `token`, if one is.
    fn open_conversation_for(&self, token: &str) -> Option<Arc<Conversation>> {
        let open = crate::timeline::locked(&self.open_conversations);
        open.iter().filter(|(kept, _)| kept == token).find_map(|(_, conversation)| Weak::upgrade(conversation)).filter(|conversation| conversation.driver.is_open())
    }
}

#[uniffi::export]
impl Account {
    /// Sends a reply typed in a notification to `token`: through the conversation's outbox (its own, where it is open
    /// in a window), never lost. Sent, the conversation is read up to it on every device, and its notifications go.
    pub async fn reply(&self, token: String, text: String) -> Result<ReplyOutcome, BridgeError> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Ok(ReplyOutcome::Queued);
        }
        if let Some(conversation) = self.open_conversation_for(&token) {
            log::info!("a reply from a notification goes to the open conversation's outbox");
            conversation.send_text(text, None);
            return Ok(ReplyOutcome::Queued);
        }
        let name = self.driver.conversation(&token).map(|conversation| conversation.display_name).unwrap_or_default();
        let Some(session) = self.driver.session() else {
            // Not connected: kept in the outbox all the same, for the conversation's next opening.
            if let Some(account) = self.files.account().map(|account| account.key()) {
                let mut timeline = vox_core::timeline::Timeline::new();
                timeline.restore_outbox(self.files.outbox(&account, &token));
                timeline.queue(vox_core::timeline::OutgoingContent::Text(text), None, false, vox_core::now_seconds());
                if let Err(error) = self.files.save_outbox(&account, &token, timeline.outbox()) {
                    log::error!("a reply could not be kept in the outbox: {error}");
                }
            }
            let alert = core_notifications::reply_not_sent(&name, None);
            return Ok(ReplyOutcome::NotSent { title: alert.title, body: alert.body });
        };
        let (files, asked) = (self.files.clone(), token.clone());
        let replied = cancellable(None, async move { Ok(replying::reply(&session, &files, &asked, &text).await) }).await?;
        log::info!("a reply from a notification: {replied:?}");
        match replied {
            Replied::Sent { message_id } => {
                // Writing reads the conversation, as in its window: up to the reply, its notifications dismissed (the
                // store's Mark Read, as a consequence of the reply).
                if let Some(conversation) = self.driver.key(&token) {
                    let origin = vox_core::store::Origin::Consequence { of: None, rule: talk_api::ConsequenceRule::ReadAfterWriting };
                    self.driver.act(origin, vox_core::store::Action::MarkRead { conversation, up_to: message_id });
                }
                self.driver.list_touched();
                Ok(ReplyOutcome::Sent)
            }
            Replied::Waiting => {
                let alert = core_notifications::reply_not_sent(&name, None);
                Ok(ReplyOutcome::NotSent { title: alert.title, body: alert.body })
            }
            Replied::Failed { reason } => {
                let alert = core_notifications::reply_not_sent(&name, Some(&reason));
                Ok(ReplyOutcome::NotSent { title: alert.title, body: alert.body })
            }
        }
    }

    /// What changed of the calls ringing here and their missed calls since the last take, after `AccountEvent::Calls`.
    pub fn take_calls(&self) -> CallsTake {
        CallsTake::of(self.driver.take_calls())
    }

    /// Decline (a person's call) or Dismiss (a group's) on the ring: it stops ringing here, and what shows it goes at
    /// the next take. True when it rang.
    pub fn decline_call(&self, token: String) -> bool {
        self.driver.decline_call(&token)
    }

    /// A missed call's notification was opened, or its Call Back chosen: its call's end says nothing more of it.
    pub fn forget_missed(&self, token: String) {
        self.driver.forget_missed(&token);
    }

    /// The system's Focus came on or went (`INFocusStatusCenter`, where the app may read it): the Ring setting's
    /// "Unless a Focus or Do Not Disturb" counts it.
    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::notifications::{Alert, Posted, Sender};

    fn posted(id: i64, urgent: bool) -> Posted {
        Posted {
            id,
            alert: Alert { title: "Design review".into(), body: Some("Bob: hi".into()) },
            token: Some("abc".into()),
            message_id: Some(7),
            sender: Some(Sender { user_id: Some("bob".into()), name: "Bob".into() }),
            said: Some("hi".into()),
            group: Some("Design review".into()),
            avatar_version: None,
            urgent,
        }
    }

    #[test]
    fn a_posting_sounds_once_and_carries_the_sender() {
        let notifications = PostedNotification::of(Posting { posted: vec![posted(1, false), posted(2, true)], sound: true });
        assert_eq!(notifications.iter().map(|notification| notification.sound).collect::<Vec<_>>(), [true, false], "one sound for however many");
        let first = &notifications[0];
        assert_eq!((first.sender_name.as_deref(), first.sender_user.as_deref(), first.group.as_deref()), (Some("Bob"), Some("bob"), Some("Design review")));
        assert_eq!(first.said.as_deref(), Some("hi"));
        assert_eq!((first.token.as_deref(), first.message_id, first.important, notifications[1].important), (Some("abc"), Some(7), false, true));
        assert!(AccountEvent::notify(Posting::default()).is_none(), "nothing to post, nothing told");
    }

    #[test]
    fn a_missed_call_is_worded_with_the_macs_clock() {
        let alone = MissedCall { token: "t".into(), title: "Missed call from Bob".into(), caller: Some("Bob".into()), group: false, rang_at: 0, goes_on: false };
        assert_eq!(missed_call_body(alone, "14.05".into()), "At 14.05");
        let group = MissedCall { token: "t".into(), title: "Missed call in Design review".into(), caller: Some("Bob".into()), group: true, rang_at: 0, goes_on: true };
        assert_eq!(missed_call_body(group, "2:05 PM".into()), "Bob started it at 2:05 PM");
        assert_eq!(notification_words().call_back, "Call Back");
    }

    #[test]
    fn a_take_keeps_the_missed_calls_order_and_leaves_the_end_of_a_missed_call() {
        let conversation: TalkConversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "abc", "type": 1, "displayName": "Bob", "participantType": 3, "lastActivity": 1, "hasCall": true
        }))
        .unwrap();
        let missed = Missed { announcement: vox_core::calls::announce(&conversation), rang_at: 5 };
        let take = CallsTake::of(CallsChanges {
            stopped: vec!["abc".into()],
            effects: vec![
                CallEffect::Missed { token: "abc".into(), missed: missed.clone(), goes_on: true },
                CallEffect::MissedOver { token: "abc".into(), missed },
                CallEffect::MissedJoined { token: "abc".into() },
            ],
            started: vec![vox_core::store::calls::RingShown { token: "abc".into(), conversation: Box::new(conversation), audible: false, waiting: true }],
        });
        assert_eq!(take.stopped, ["abc"]);
        assert!(matches!(take.missed.as_slice(), [MissedEffect::Post { call }, MissedEffect::Joined { .. }] if call.goes_on && call.rang_at == 5), "{:?}", take.missed);
        assert!(take.started[0].waiting && !take.started[0].audible);
    }

    #[test]
    fn a_ring_names_the_caller_and_its_button() {
        let conversation: TalkConversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "abc", "type": 2, "displayName": "Design review", "participantType": 3, "lastActivity": 1,
            "hasCall": true, "isImportant": true
        }))
        .unwrap();
        let call = RingingCall::of(&conversation, true, false);
        assert_eq!((call.title.as_str(), call.decline.as_str(), call.audible, call.important), ("Call in Design review", "Dismiss", true, true));
    }
}
