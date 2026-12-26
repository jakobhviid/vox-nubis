//! Every change to the server's state as a typed intent: what is asked ([`Action`]), who asked ([`Origin`]), and
//! where it stands ([`IntentState`]) (docs/store.md, 3 and 5).
//!
//! Stage 1 has every attendee-level change on a conversation (favourite, archive, important, sensitive, the
//! notifications, call notifications, tags, Mark Read, Mark Unread, moving the read marker), leaving or deleting a
//! conversation, and starting a one-to-one. Stage 3 adds the read marker following what the person has seen (Mark
//! Read of `Gesture::Seen`) and Mark Unread from Here. Stage 4a adds hiding the pinned message. The account's driver runs them (`AccountDriver::act`): the fields each
//! one changes show at once as pending ([`Action::pending`]), and its request carries the ticket the intent gives
//! ([`Intent::ticket`]). The rest of the design's table comes with the stages that move each write into the store.
//!
//! **Offline** (D5): an intent whose fields show at once ([`Action::waits_offline`]) and whose request found the
//! server out of reach goes back to wait ([`Queue::wait_for_server`]), its fields still shown, and goes again once
//! the server answers; one that waited [`OFFLINE_LIMIT`] is dropped ([`Queue::expired`]) and says why. Kept in
//! memory for the run, never on disk: an archive replayed hours later would fight what was done elsewhere meanwhile.
//! What waits for the answer (leaving, Mark as Unread, a new one-to-one) fails at once, as before.
//!
//! MCP's Act (`mcp::act`) adds an agent's writes: a message, a reaction, the account's status and status message. A
//! message or a status message from an agent waits in [`IntentState::AwaitingConfirmation`] until the person confirms
//! it in the app ([`Queue::confirm`]), and blocks its lane meanwhile; nothing else releases it.

use super::clock::Clock;
use super::keys::{AccountKey, ConversationKey};
use crate::failure::Kind;
use std::time::{Duration, Instant};
use talk_api::conversations::{Conversation, NotificationLevel};
use talk_api::{ConsequenceRule, IntentTicket, ProtocolWrite, Why};

/// How long an intent waits for an unreachable server before it is dropped with its words (D5).
pub const OFFLINE_LIMIT: Duration = Duration::from_secs(10 * 60);

/// An intent's number, unique among the account's intents in an app run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IntentId(pub u64);

/// One change asked of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    pub id: IntentId,
    pub origin: Origin,
    pub action: Action,
}

impl Intent {
    /// The leave to write that this intent gives the request it sends.
    pub fn ticket(&self) -> IntentTicket {
        IntentTicket::for_intent(self.id.0, self.origin.why())
    }

    /// Whether it waits for the person's confirmation before it may go: an agent's message or status message not yet
    /// confirmed.
    pub fn awaits_confirmation(&self) -> bool {
        matches!(self.origin, Origin::Agent { confirmed_by_person: false, .. }) && self.action.needs_confirmation()
    }
}

/// Where an intent stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntentState {
    /// An agent's send, until the person confirms it in the app (docs/store.md, 10).
    AwaitingConfirmation,
    /// Queued: offline, or behind another in its lane.
    Waiting,
    /// On its way, sent at this reading of the clock.
    InFlight { sent: Clock },
    /// Answered, at this reading of the clock; its pending fields stay until a fetch that left after it.
    Done { finished: Clock },
    /// Refused or failed: its pending fields go, and the core's words say why.
    Failed { words: String, kind: Kind },
}

/// Why an intent exists: who or what asked for it. Only the person's gestures and the few writes ARCHITECTURE.md
/// lists ("The store", the writes that are not the person's) may write to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The person did it, with this kind of gesture.
    Person(Gesture),
    /// An AI agent, through MCP's Act: its number in this run's activity (`mcp::activity`) and its client's name,
    /// and whether the person confirmed it, which a message and a status message need before they go
    /// ([`Action::needs_confirmation`]).
    Agent { agent: u64, client: String, confirmed_by_person: bool },
    /// A consequence of something the person did, by one of the listed rules: `of` the intent it follows, none
    /// while what it follows is not an intent yet (a message sent, until stage 4a moves sends into the store).
    Consequence { of: Option<IntentId>, rule: ConsequenceRule },
    /// What the protocol needs, not a change of state the person sees.
    Protocol(ProtocolWrite),
}

impl Origin {
    /// The kind of leave this origin gives a write.
    pub fn why(&self) -> Why {
        match self {
            Origin::Person(Gesture::Seen) => Why::Seen,
            Origin::Person(_) => Why::Person,
            Origin::Agent { agent, .. } => Why::Agent(*agent),
            Origin::Consequence { rule, .. } => Why::Consequence(*rule),
            Origin::Protocol(write) => Why::Protocol(*write),
        }
    }
}

/// How the person asked, for the log and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Click,
    Key,
    Menu,
    Drag,
    NotificationAction,
    Undo,
    Confirm,
    /// Messages seen on screen while the window is in use: the read marker follows them (SPEC.md, "The read
    /// marker").
    Seen,
}

/// What an intent asks of the server, on which conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    SetFavorite { conversation: ConversationKey, favorite: bool },
    SetArchived { conversation: ConversationKey, archived: bool },
    /// Important conversations notify even on Do Not Disturb.
    SetImportant { conversation: ConversationKey, important: bool },
    /// Sensitive conversations show no message preview in the list or in notifications.
    SetSensitive { conversation: ConversationKey, sensitive: bool },
    SetNotificationLevel { conversation: ConversationKey, level: NotificationLevel },
    /// Whether calls ring for the account here.
    SetCallNotifications { conversation: ConversationKey, on: bool },
    /// The account's own tags on the conversation: exactly these.
    SetTags { conversation: ConversationKey, tag_ids: Vec<String> },
    /// The read marker up to a message: from a row, a notification, or what the timeline shows (`Gesture::Seen`,
    /// `store::read`).
    MarkRead { conversation: ConversationKey, up_to: i64 },
    /// Mark Unread from Here on `message`: the read marker back to `to`, the message held before it.
    MarkUnreadFrom { conversation: ConversationKey, message: i64, to: i64 },
    /// The read marker to a message, back or forth: Mark Unread from Here, and undoing a read.
    MoveReadMarker { conversation: ConversationKey, to: i64 },
    /// The whole conversation unread (the row's Mark as Unread).
    MarkUnread { conversation: ConversationKey },
    /// The pinned message's bar hidden for the account (`hiddenPinnedId`), until a newer pin comes.
    HidePin { conversation: ConversationKey, message: i64 },
    /// Leave the conversation for good.
    Leave { conversation: ConversationKey },
    /// Delete the conversation for everyone (a moderator's).
    DeleteConversation { conversation: ConversationKey },
    /// The one-to-one with a user on the account's server: the one there is, or a new one (Talk answers the one
    /// there is).
    StartOneToOne { account: AccountKey, user_id: String },
    /// A message: `reply_to` quotes a message (one in a thread goes into that thread), `thread` posts into a thread
    /// without quoting. An agent's (MCP's `send_message`); the person's own still go through the conversation's outbox
    /// until stage 4a moves them here.
    Send { conversation: ConversationKey, text: String, reply_to: Option<i64>, thread: Option<i64> },
    /// A reaction added to a message (`on`) or taken back. An agent's (MCP's `react`).
    React { conversation: ConversationKey, message: i64, emoji: String, on: bool },
    /// The account's status. An agent's (MCP's `set_status`); the person's goes through `AccountDriver::set_status`.
    SetStatus { account: AccountKey, status: talk_api::user_status::StatusType },
    /// The account's status message, words everyone on the server sees beside the person's name; none clears it.
    SetStatusMessage { account: AccountKey, message: Option<String> },
}

/// Where an intent waits its turn: intents in one lane go in order; lanes go side by side.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// A conversation's messages: first in, first out.
    Messages(ConversationKey),
    /// Everything else on a conversation: per field, the newest wins.
    State(ConversationKey),
    /// The account's own: its status, Talk's settings, a conversation not made yet.
    Account(AccountKey),
}

/// An attendee's field of a conversation that an intent changes before the server answers (D6): the person's own
/// view of the conversation, shown at once. Room settings and participants wait for the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AttendeeField {
    Favorite,
    Archived,
    Important,
    Sensitive,
    NotificationLevel,
    CallNotifications,
    Tags,
    /// The read marker a Mark Read set: the conversation read up to it, while the server has not taken it. Shown by
    /// the read rules (`AccountList`), which count what the timeline has left after it.
    ReadMarker,
    /// The pinned message the account hid.
    HiddenPin,
}

/// A pending field's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldValue {
    Flag(bool),
    Level(u8),
    Tags(Vec<String>),
    Marker(i64),
}

impl AttendeeField {
    /// The field's value in a conversation as the server has it.
    pub fn read(self, conversation: &Conversation) -> FieldValue {
        match self {
            Self::Favorite => FieldValue::Flag(conversation.is_favorite),
            Self::Archived => FieldValue::Flag(conversation.is_archived),
            Self::Important => FieldValue::Flag(conversation.is_important),
            Self::Sensitive => FieldValue::Flag(conversation.is_sensitive),
            Self::NotificationLevel => FieldValue::Level(conversation.notification_level),
            Self::CallNotifications => FieldValue::Level(conversation.notification_calls),
            Self::Tags => FieldValue::Tags(conversation.tag_ids.clone()),
            Self::ReadMarker => FieldValue::Marker(conversation.last_read_message),
            Self::HiddenPin => FieldValue::Marker(conversation.hidden_pinned_id),
        }
    }

    /// Shows `value` in `conversation`. A read marker is the read rules' to show (`AccountList`), with what the
    /// timeline has left after it.
    pub fn show(self, value: &FieldValue, conversation: &mut Conversation) {
        match (self, value) {
            (Self::Favorite, FieldValue::Flag(on)) => conversation.is_favorite = *on,
            (Self::Archived, FieldValue::Flag(on)) => conversation.is_archived = *on,
            (Self::Important, FieldValue::Flag(on)) => conversation.is_important = *on,
            (Self::Sensitive, FieldValue::Flag(on)) => conversation.is_sensitive = *on,
            (Self::NotificationLevel, FieldValue::Level(level)) => conversation.notification_level = *level,
            (Self::CallNotifications, FieldValue::Level(on)) => conversation.notification_calls = *on,
            (Self::Tags, FieldValue::Tags(tags)) => conversation.tag_ids = tags.clone(),
            (Self::HiddenPin, FieldValue::Marker(message)) => conversation.hidden_pinned_id = *message,
            _ => {}
        }
    }
}

impl Action {
    /// The conversation it is on; none for a conversation not made yet.
    pub fn conversation(&self) -> Option<&ConversationKey> {
        match self {
            Action::SetFavorite { conversation, .. }
            | Action::SetArchived { conversation, .. }
            | Action::SetImportant { conversation, .. }
            | Action::SetSensitive { conversation, .. }
            | Action::SetNotificationLevel { conversation, .. }
            | Action::SetCallNotifications { conversation, .. }
            | Action::SetTags { conversation, .. }
            | Action::MarkRead { conversation, .. }
            | Action::MarkUnreadFrom { conversation, .. }
            | Action::MoveReadMarker { conversation, .. }
            | Action::MarkUnread { conversation }
            | Action::HidePin { conversation, .. }
            | Action::Leave { conversation }
            | Action::DeleteConversation { conversation }
            | Action::Send { conversation, .. }
            | Action::React { conversation, .. } => Some(conversation),
            Action::StartOneToOne { .. } | Action::SetStatus { .. } | Action::SetStatusMessage { .. } => None,
        }
    }

    /// The account it is on.
    pub fn account(&self) -> &AccountKey {
        match self {
            Action::StartOneToOne { account, .. } | Action::SetStatus { account, .. } | Action::SetStatusMessage { account, .. } => account,
            other => &other.conversation().expect("on a conversation").account,
        }
    }

    pub fn lane(&self) -> Lane {
        match (self, self.conversation()) {
            (Action::Send { .. } | Action::React { .. }, Some(conversation)) => Lane::Messages(conversation.clone()),
            (_, Some(conversation)) => Lane::State(conversation.clone()),
            (_, None) => Lane::Account(self.account().clone()),
        }
    }

    /// Whether an agent's intent of this kind waits for the person's confirmation in the app before it goes: words
    /// others read as the person's, a message or a status message (ARCHITECTURE.md, "Vox Nubis for AI agents", Act).
    /// Clearing the status message writes no words, and needs none.
    pub fn needs_confirmation(&self) -> bool {
        matches!(self, Action::Send { .. } | Action::SetStatusMessage { message: Some(_), .. })
    }

    /// What it does, in a few words, for the log and a signed-out error ("archiving").
    pub fn what(&self) -> &'static str {
        match self {
            Action::SetFavorite { .. } => "a favourite",
            Action::SetArchived { .. } => "archiving",
            Action::SetImportant { .. } => "marking important",
            Action::SetSensitive { .. } => "marking sensitive",
            Action::SetNotificationLevel { .. } => "the notifications",
            Action::SetCallNotifications { .. } => "the call notifications",
            Action::SetTags { .. } => "tagging",
            Action::MarkRead { .. } => "marking read",
            Action::MarkUnreadFrom { .. } => "marking unread from a message",
            Action::MoveReadMarker { .. } => "moving the read marker",
            Action::MarkUnread { .. } => "marking unread",
            Action::HidePin { .. } => "hiding the pinned message",
            Action::Leave { .. } => "leaving",
            Action::DeleteConversation { .. } => "deleting the conversation",
            Action::StartOneToOne { .. } => "starting a conversation",
            Action::Send { .. } => "sending a message",
            Action::React { on: true, .. } => "reacting",
            Action::React { on: false, .. } => "taking a reaction back",
            Action::SetStatus { .. } => "the status",
            Action::SetStatusMessage { .. } => "the status message",
        }
    }

    /// Whether it waits for an unreachable server rather than failing at once (D5): what shows before the answer
    /// ([`Action::pending`], the person's own fields, D6). What waits for the answer fails at once.
    pub fn waits_offline(&self) -> bool {
        !self.pending().is_empty()
    }

    /// Nothing queued after this one merges with what was queued before it: moving the marker by hand.
    pub fn is_barrier(&self) -> bool {
        matches!(self, Action::MoveReadMarker { .. } | Action::MarkUnreadFrom { .. })
    }

    /// The fields it shows at once, before the server answers (D6): an attendee's own. Mark as Unread, leaving,
    /// deleting and a new one-to-one show nothing until the answer.
    pub fn pending(&self) -> Vec<(AttendeeField, FieldValue)> {
        use AttendeeField as F;
        use FieldValue as V;
        match self {
            Action::SetFavorite { favorite, .. } => vec![(F::Favorite, V::Flag(*favorite))],
            Action::SetArchived { archived, .. } => vec![(F::Archived, V::Flag(*archived))],
            Action::SetImportant { important, .. } => vec![(F::Important, V::Flag(*important))],
            Action::SetSensitive { sensitive, .. } => vec![(F::Sensitive, V::Flag(*sensitive))],
            Action::SetNotificationLevel { level, .. } => vec![(F::NotificationLevel, V::Level(level_value(*level)))],
            Action::SetCallNotifications { on, .. } => vec![(F::CallNotifications, V::Level(u8::from(*on)))],
            Action::SetTags { tag_ids, .. } => vec![(F::Tags, V::Tags(tag_ids.clone()))],
            Action::MarkRead { up_to, .. } => vec![(F::ReadMarker, V::Marker(*up_to))],
            Action::HidePin { message, .. } => vec![(F::HiddenPin, V::Marker(*message))],
            Action::MoveReadMarker { .. }
            | Action::MarkUnreadFrom { .. }
            | Action::MarkUnread { .. }
            | Action::Leave { .. }
            | Action::DeleteConversation { .. }
            | Action::StartOneToOne { .. }
            | Action::Send { .. }
            | Action::React { .. }
            | Action::SetStatus { .. }
            | Action::SetStatusMessage { .. } => Vec::new(),
        }
    }

    /// This newer action and an `older` one not yet sent, as the one to send in their place, where they coalesce:
    /// a newer setting of one field replaces the older; two reads go to the further.
    pub fn coalesce(&self, older: &Action) -> Option<Action> {
        if self.conversation().is_none() || self.conversation() != older.conversation() {
            return None;
        }
        match (self, older) {
            (Action::SetFavorite { .. }, Action::SetFavorite { .. })
            | (Action::SetArchived { .. }, Action::SetArchived { .. })
            | (Action::SetImportant { .. }, Action::SetImportant { .. })
            | (Action::SetSensitive { .. }, Action::SetSensitive { .. })
            | (Action::SetNotificationLevel { .. }, Action::SetNotificationLevel { .. })
            | (Action::SetCallNotifications { .. }, Action::SetCallNotifications { .. })
            | (Action::SetTags { .. }, Action::SetTags { .. })
            | (Action::HidePin { .. }, Action::HidePin { .. }) => Some(self.clone()),
            (Action::MarkRead { conversation, up_to }, Action::MarkRead { up_to: before, .. }) => {
                Some(Action::MarkRead { conversation: conversation.clone(), up_to: (*up_to).max(*before) })
            }
            _ => None,
        }
    }

    /// The action that undoes this one, from the conversation as it was before: a new intent of the person's,
    /// never a rollback of this one's request. None where nothing undoes it.
    pub fn undo(&self, before: &Conversation) -> Option<Action> {
        let conversation = self.conversation()?.clone();
        match self {
            Action::SetFavorite { .. } => Some(Action::SetFavorite { conversation, favorite: before.is_favorite }),
            Action::SetArchived { .. } => Some(Action::SetArchived { conversation, archived: before.is_archived }),
            Action::SetImportant { .. } => Some(Action::SetImportant { conversation, important: before.is_important }),
            Action::SetSensitive { .. } => Some(Action::SetSensitive { conversation, sensitive: before.is_sensitive }),
            Action::SetNotificationLevel { .. } => {
                Some(Action::SetNotificationLevel { conversation, level: NotificationLevel::from(before.notification_level) })
            }
            Action::SetCallNotifications { .. } => Some(Action::SetCallNotifications { conversation, on: before.notification_calls != 0 }),
            Action::SetTags { .. } => Some(Action::SetTags { conversation, tag_ids: before.tag_ids.clone() }),
            Action::MarkRead { .. } | Action::MoveReadMarker { .. } | Action::MarkUnread { .. } | Action::MarkUnreadFrom { .. } => {
                Some(Action::MoveReadMarker { conversation, to: before.last_read_message })
            }
            // Talk has no way to show a hidden pin again but a newer pin.
            Action::HidePin { .. }
            | Action::Leave { .. }
            | Action::DeleteConversation { .. }
            | Action::StartOneToOne { .. }
            | Action::Send { .. }
            | Action::React { .. }
            | Action::SetStatus { .. }
            | Action::SetStatusMessage { .. } => None,
        }
    }
}

/// The intents' queue (docs/store.md, 3.5): intents in one lane go one at a time, in order; a newer one replaces an
/// older one still waiting where they coalesce ([`Action::coalesce`]), but never across a barrier
/// ([`Action::is_barrier`]). `W` is what waits for each one's outcome (the driver's answer channel).
#[derive(Debug)]
pub struct Queue<W> {
    last: u64,
    entries: Vec<Queued<W>>,
}

/// An intent in the queue.
#[derive(Debug)]
pub struct Queued<W> {
    pub intent: Intent,
    pub state: IntentState,
    pub waiter: Option<W>,
    /// Since when it waits for the server to be reached again (D5): sent once and not answered, the server out of
    /// reach. None while it never failed so.
    pub offline_since: Option<Instant>,
}

impl<W> Default for Queue<W> {
    fn default() -> Self {
        Self { last: 0, entries: Vec::new() }
    }
}

impl<W> Queue<W> {
    /// A number for a new intent.
    pub fn next_id(&mut self) -> IntentId {
        self.last += 1;
        IntentId(self.last)
    }

    /// Queues `intent`, waiting. Where it coalesces with an older one still waiting in its lane, that one goes unsent
    /// and the new one carries both (two reads, the further). The intent as queued, and those it replaced.
    pub fn push(&mut self, mut intent: Intent, waiter: Option<W>) -> (Intent, Vec<Queued<W>>) {
        let lane = intent.action.lane();
        let mut replaced = Vec::new();
        let mut index = self.entries.len();
        while index > 0 {
            index -= 1;
            let older = &self.entries[index];
            if older.intent.action.lane() != lane {
                continue;
            }
            if older.state != IntentState::Waiting || older.intent.action.is_barrier() || intent.action.is_barrier() {
                break;
            }
            if let Some(merged) = intent.action.coalesce(&older.intent.action) {
                intent.action = merged;
                replaced.push(self.entries.remove(index));
            }
        }
        let state = if intent.awaits_confirmation() { IntentState::AwaitingConfirmation } else { IntentState::Waiting };
        self.entries.push(Queued { intent: intent.clone(), state, waiter, offline_since: None });
        (intent, replaced)
    }

    /// The person confirmed the agent's intent awaiting it, in the app: it waits its turn from now, and says it was
    /// confirmed. Whether there was one.
    pub fn confirm(&mut self, intent: IntentId) -> bool {
        let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent && queued.state == IntentState::AwaitingConfirmation) else {
            return false;
        };
        if let Origin::Agent { confirmed_by_person, .. } = &mut queued.intent.origin {
            *confirmed_by_person = true;
        }
        queued.state = IntentState::Waiting;
        true
    }

    /// The intent awaiting confirmation, declined or not answered: out of the queue unsent, with what waits for it.
    pub fn decline(&mut self, intent: IntentId) -> Option<Queued<W>> {
        let index = self.entries.iter().position(|queued| queued.intent.id == intent && queued.state == IntentState::AwaitingConfirmation)?;
        Some(self.entries.remove(index))
    }

    /// The intent as it stands in the queue now (its origin says whether the person confirmed it).
    pub fn get(&self, intent: IntentId) -> Option<&Queued<W>> {
        self.entries.iter().find(|queued| queued.intent.id == intent)
    }

    /// The next intent to send in `lane`: the oldest waiting, unless one there is on its way.
    pub fn next(&self, lane: &Lane) -> Option<Intent> {
        let mut in_lane = self.entries.iter().filter(|queued| queued.intent.action.lane() == *lane);
        let first = in_lane.next()?;
        (first.state == IntentState::Waiting).then(|| first.intent.clone())
    }

    /// The intent's request left at `sent`.
    pub fn sent(&mut self, intent: IntentId, sent: Clock) {
        if let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent) {
            queued.state = IntentState::InFlight { sent };
        }
    }

    /// The intent ended, answered or not: out of the queue, with what waits for it.
    pub fn finish(&mut self, intent: IntentId) -> Option<Queued<W>> {
        let index = self.entries.iter().position(|queued| queued.intent.id == intent)?;
        Some(self.entries.remove(index))
    }

    /// Every intent queued, oldest first.
    pub fn entries(&self) -> &[Queued<W>] {
        &self.entries
    }

    /// The intent on its way found the server out of reach at `now`: it waits again, first in its lane, to go once
    /// the server answers (D5). Since when it waits stays from its first such failure. Whether it was on its way.
    pub fn wait_for_server(&mut self, intent: IntentId, now: Instant) -> bool {
        let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent && matches!(queued.state, IntentState::InFlight { .. })) else {
            return false;
        };
        queued.state = IntentState::Waiting;
        queued.offline_since.get_or_insert(now);
        true
    }

    /// Whether the next intent of `lane` waits for the server to be reached again: it went once and found it out of
    /// reach.
    pub fn waits_for_server(&self, lane: &Lane) -> bool {
        self.entries.iter().find(|queued| queued.intent.action.lane() == *lane).is_some_and(|queued| queued.state == IntentState::Waiting && queued.offline_since.is_some())
    }

    /// The conversations with a change waiting for the server to be reached again, each once: their lane's first intent
    /// went and found it out of reach, and it and those behind it wait (the row's waiting look).
    pub fn conversations_waiting_for_server(&self) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        for queued in &self.entries {
            let lane = queued.intent.action.lane();
            if let Some(conversation) = queued.intent.action.conversation() {
                if !tokens.contains(&conversation.token) && self.waits_for_server(&lane) {
                    tokens.push(conversation.token.clone());
                }
            }
        }
        tokens
    }

    /// The lanes with an intent waiting, each once, in the order of their oldest.
    pub fn lanes_waiting(&self) -> Vec<Lane> {
        let mut lanes = Vec::new();
        for queued in &self.entries {
            let lane = queued.intent.action.lane();
            if queued.state == IntentState::Waiting && !lanes.contains(&lane) {
                lanes.push(lane);
            }
        }
        lanes
    }

    /// The intents that waited for the server [`OFFLINE_LIMIT`] or longer at `now`: out of the queue, unsent, with
    /// what waits for each.
    pub fn expired(&mut self, now: Instant) -> Vec<Queued<W>> {
        let (expired, kept) = std::mem::take(&mut self.entries).into_iter().partition(|queued| {
            queued.state == IntentState::Waiting && queued.offline_since.is_some_and(|since| now.saturating_duration_since(since) >= OFFLINE_LIMIT)
        });
        self.entries = kept;
        expired
    }

    /// When the next intent waiting for the server reaches [`OFFLINE_LIMIT`]; none while none waits so.
    pub fn next_expiry(&self) -> Option<Instant> {
        self.entries.iter().filter(|queued| queued.state == IntentState::Waiting).filter_map(|queued| queued.offline_since).min().map(|since| since + OFFLINE_LIMIT)
    }
}

/// A notification level as Talk keeps it in `notificationLevel`.
fn level_value(level: NotificationLevel) -> u8 {
    match level {
        NotificationLevel::Default => 0,
        NotificationLevel::Always => 1,
        NotificationLevel::Mention => 2,
        NotificationLevel::Never => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::keys::AccountKey;

    fn key(token: &str) -> ConversationKey {
        AccountKey::from_kept("ann@cloud.example.com").conversation(token)
    }

    fn conversation(favorite: bool, archived: bool, read: i64) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": "a", "type": 2, "displayName": "a", "participantType": 3, "lastActivity": 1,
            "isFavorite": favorite, "isArchived": archived, "notificationLevel": 2, "lastReadMessage": read
        }))
        .unwrap()
    }

    #[test]
    fn a_newer_setting_replaces_an_older_one_and_reads_go_to_the_further() {
        let favourite = |favorite| Action::SetFavorite { conversation: key("a"), favorite };
        assert_eq!(favourite(false).coalesce(&favourite(true)), Some(favourite(false)));
        let archive = Action::SetArchived { conversation: key("a"), archived: true };
        assert_eq!(favourite(true).coalesce(&archive), None, "two fields");
        let elsewhere = Action::SetFavorite { conversation: key("b"), favorite: true };
        assert_eq!(favourite(true).coalesce(&elsewhere), None, "two conversations");
        let read = |up_to| Action::MarkRead { conversation: key("a"), up_to };
        assert_eq!(read(5).coalesce(&read(9)), Some(read(9)), "never back");
        let moved = Action::MoveReadMarker { conversation: key("a"), to: 3 };
        assert!(moved.is_barrier());
        assert_eq!(read(9).coalesce(&moved), None);
        assert_eq!(moved.lane(), Lane::State(key("a")));
        let tags = |ids: &[&str]| Action::SetTags { conversation: key("a"), tag_ids: ids.iter().map(|id| id.to_string()).collect() };
        assert_eq!(tags(&["1"]).coalesce(&tags(&["2"])), Some(tags(&["1"])));
        let start = Action::StartOneToOne { account: key("a").account, user_id: "bob".into() };
        assert_eq!(start.coalesce(&start.clone()), None, "each new one-to-one goes");
        assert_eq!(start.lane(), Lane::Account(key("a").account));
    }

    #[test]
    fn two_archives_before_the_first_left_send_only_the_last() {
        let mut queue: Queue<()> = Queue::default();
        let archive = |queue: &mut Queue<()>, archived| {
            let id = queue.next_id();
            queue.push(Intent { id, origin: Origin::Person(Gesture::Menu), action: Action::SetArchived { conversation: key("a"), archived } }, None)
        };
        let (first, _) = archive(&mut queue, true);
        let (second, replaced) = archive(&mut queue, false);
        assert_eq!(replaced.iter().map(|queued| queued.intent.id).collect::<Vec<_>>(), [first.id], "the first goes unsent");
        let lane = Lane::State(key("a"));
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(second.id));
        queue.sent(second.id, Clock::START);
        // On its way, the next one waits behind it and does not replace it.
        let (third, replaced) = archive(&mut queue, true);
        assert!(replaced.is_empty());
        assert_eq!(queue.next(&lane), None, "one at a time in a lane");
        queue.finish(second.id);
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(third.id));
        // Another conversation's lane goes beside it.
        let id = queue.next_id();
        queue.push(Intent { id, origin: Origin::Person(Gesture::Menu), action: Action::SetFavorite { conversation: key("b"), favorite: true } }, None);
        assert_eq!(queue.next(&Lane::State(key("b"))).map(|intent| intent.id), Some(id));
    }

    #[test]
    fn reads_merge_but_not_across_moving_the_marker() {
        let mut queue: Queue<()> = Queue::default();
        let mut push = |action| {
            let id = queue.next_id();
            queue.push(Intent { id, origin: Origin::Person(Gesture::Seen), action }, None)
        };
        push(Action::MarkRead { conversation: key("a"), up_to: 5 });
        let (merged, replaced) = push(Action::MarkRead { conversation: key("a"), up_to: 3 });
        assert_eq!((replaced.len(), merged.action), (1, Action::MarkRead { conversation: key("a"), up_to: 5 }));
        push(Action::MoveReadMarker { conversation: key("a"), to: 2 });
        let (_, replaced) = push(Action::MarkRead { conversation: key("a"), up_to: 9 });
        assert!(replaced.is_empty(), "a barrier");
    }

    #[test]
    fn undo_of_archive_is_an_intent_of_the_persons() {
        let before = conversation(false, false, 7);
        let archive = Action::SetArchived { conversation: key("a"), archived: true };
        let undo = Intent { id: IntentId(2), origin: Origin::Person(Gesture::Undo), action: archive.undo(&before).unwrap() };
        assert_eq!(undo.action, Action::SetArchived { conversation: key("a"), archived: false }, "a new action, not a rollback");
        assert_eq!(undo.ticket().why(), Why::Person, "the toast's Undo is the person's gesture");
    }

    #[test]
    fn undo_is_a_new_action_from_the_value_before() {
        let before = conversation(true, false, 7);
        let unfavourite = Action::SetFavorite { conversation: key("a"), favorite: false };
        assert_eq!(unfavourite.undo(&before), Some(Action::SetFavorite { conversation: key("a"), favorite: true }));
        let archive = Action::SetArchived { conversation: key("a"), archived: true };
        assert_eq!(archive.undo(&before), Some(Action::SetArchived { conversation: key("a"), archived: false }));
        let level = Action::SetNotificationLevel { conversation: key("a"), level: NotificationLevel::Never };
        assert_eq!(level.undo(&before), Some(Action::SetNotificationLevel { conversation: key("a"), level: NotificationLevel::Mention }));
        let read = Action::MarkRead { conversation: key("a"), up_to: 20 };
        assert_eq!(read.undo(&before), Some(Action::MoveReadMarker { conversation: key("a"), to: 7 }));
        assert_eq!(Action::Leave { conversation: key("a") }.undo(&before), None);
    }

    #[test]
    fn an_agents_message_waits_for_the_persons_confirmation_and_blocks_its_lane() {
        let mut queue: Queue<()> = Queue::default();
        let agent = |confirmed| Origin::Agent { agent: 2, client: "Claude Code".into(), confirmed_by_person: confirmed };
        let send = Action::Send { conversation: key("a"), text: "Hi".into(), reply_to: None, thread: None };
        let lane = Lane::Messages(key("a"));
        assert_eq!(send.lane(), lane);
        let id = queue.next_id();
        let (held, _) = queue.push(Intent { id, origin: agent(false), action: send.clone() }, None);
        assert_eq!(queue.get(held.id).map(|queued| queued.state.clone()), Some(IntentState::AwaitingConfirmation));
        assert_eq!(queue.next(&lane), None, "nothing goes before the person says Send");
        // A reaction behind it in the messages' lane waits too: their order is kept.
        let id = queue.next_id();
        queue.push(Intent { id, origin: agent(false), action: Action::React { conversation: key("a"), message: 3, emoji: "👍".into(), on: true } }, None);
        assert_eq!(queue.next(&lane), None);
        assert!(queue.confirm(held.id));
        let released = queue.next(&lane).unwrap();
        assert_eq!(released.id, held.id);
        assert_eq!(released.origin, agent(true), "it says the person confirmed it");
        assert!(!queue.confirm(held.id), "confirmed once");
        assert!(queue.decline(held.id).is_none(), "a confirmed message is not declined");
        // Declined: out unsent.
        let id = queue.next_id();
        let (other, _) = queue.push(Intent { id, origin: agent(false), action: Action::Send { conversation: key("b"), text: "Hi".into(), reply_to: None, thread: Some(7) } }, None);
        assert!(queue.decline(other.id).is_some());
        assert_eq!(queue.next(&Lane::Messages(key("b"))), None);
        // What needs no confirmation goes at once; the person's own never waits.
        let reaction = Action::React { conversation: key("c"), message: 3, emoji: "👍".into(), on: false };
        assert!(!reaction.needs_confirmation());
        let status = Action::SetStatusMessage { account: key("c").account, message: Some("Out".into()) };
        assert!(status.needs_confirmation() && !Action::SetStatusMessage { account: key("c").account, message: None }.needs_confirmation());
        assert_eq!(status.lane(), Lane::Account(key("c").account));
        let id = queue.next_id();
        queue.push(Intent { id, origin: agent(false), action: reaction }, None);
        assert_eq!(queue.next(&Lane::Messages(key("c"))).map(|intent| intent.id), Some(id));
        assert!(!Intent { id, origin: Origin::Person(Gesture::Key), action: send }.awaits_confirmation());
    }

    #[test]
    fn an_intent_out_of_reach_waits_first_in_its_lane_until_the_limit() {
        let mut queue: Queue<()> = Queue::default();
        let start = Instant::now();
        let push = |queue: &mut Queue<()>, action| {
            let id = queue.next_id();
            queue.push(Intent { id, origin: Origin::Person(Gesture::Menu), action }, None).0
        };
        let archive = push(&mut queue, Action::SetArchived { conversation: key("a"), archived: true });
        let lane = Lane::State(key("a"));
        assert!(archive.action.waits_offline(), "it shows at once, so it can wait");
        assert!(!Action::Leave { conversation: key("a") }.waits_offline() && !Action::MarkUnread { conversation: key("a") }.waits_offline(), "what waits for the answer fails at once");
        assert!(!queue.wait_for_server(archive.id, start), "only one on its way waits again");
        queue.sent(archive.id, Clock::START);
        assert!(queue.wait_for_server(archive.id, start));
        assert!(queue.waits_for_server(&lane));
        assert_eq!(queue.conversations_waiting_for_server(), ["a"], "its row has the waiting look");
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(archive.id), "first in its lane, to go again");
        // A favourite behind it on the same conversation waits its turn; another conversation's goes.
        push(&mut queue, Action::SetFavorite { conversation: key("a"), favorite: true });
        let other = push(&mut queue, Action::SetFavorite { conversation: key("b"), favorite: true });
        assert_eq!(queue.lanes_waiting(), [lane.clone(), Lane::State(key("b"))]);
        assert!(!queue.waits_for_server(&Lane::State(key("b"))), "not tried yet");
        assert_eq!(queue.conversations_waiting_for_server(), ["a"], "one not tried yet does not wait for the server");
        // Tried again and out of reach again, it keeps the time of its first failure.
        queue.sent(archive.id, Clock::from_ticks(2));
        queue.wait_for_server(archive.id, start + Duration::from_secs(60));
        assert_eq!(queue.next_expiry(), Some(start + OFFLINE_LIMIT));
        assert!(queue.expired(start + OFFLINE_LIMIT - Duration::from_secs(1)).is_empty());
        let expired = queue.expired(start + OFFLINE_LIMIT);
        assert_eq!(expired.iter().map(|queued| queued.intent.id).collect::<Vec<_>>(), [archive.id], "only what waited for the server");
        assert_eq!(queue.next(&Lane::State(key("b"))).map(|intent| intent.id), Some(other.id));
        assert_eq!(queue.next_expiry(), None);
    }

    #[test]
    fn each_origin_gives_its_kind_of_leave() {
        let intent = |origin| Intent { id: IntentId(4), origin, action: Action::MarkUnread { conversation: key("a") } };
        assert_eq!(intent(Origin::Person(Gesture::Menu)).ticket(), IntentTicket::for_intent(4, Why::Person));
        assert_eq!(intent(Origin::Person(Gesture::Seen)).ticket().why(), Why::Seen);
        let agent = Origin::Agent { agent: 5, client: "an agent".into(), confirmed_by_person: false };
        assert_eq!(intent(agent).ticket(), IntentTicket::for_intent(4, Why::Agent(5)), "the write names the agent");
        let consequence = Origin::Consequence { of: Some(IntentId(3)), rule: ConsequenceRule::UnarchiveAfterWriting };
        assert_eq!(intent(consequence).ticket().why(), Why::Consequence(ConsequenceRule::UnarchiveAfterWriting));
        assert_eq!(intent(Origin::Protocol(ProtocolWrite::StatusHeartbeat)).ticket().intent(), Some(4));
    }
}
