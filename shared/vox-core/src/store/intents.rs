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
//! message, a status message or Do Not Disturb from an agent waits in [`IntentState::AwaitingConfirmation`] until the
//! person confirms it in the app ([`Queue::confirm`]), and blocks its lane meanwhile; nothing else releases it.
//!
//! **The messages lane is the outbox** (docs/store.md, 3.6): every message written here, the person's from the
//! composer or a notification and an agent's once confirmed ([`Action::Send`], a text, a reply, a file or a voice
//! message), and the person's edits, deletions and reactions ([`Action::EditMessage`], [`Action::DeleteMessage`],
//! [`Action::React`]), first in, first out per conversation. Its rules are the outbox's (PRINCIPLES.md, 1 and 2): a
//! send whose outcome is unknown is [`IntentState::Unconfirmed`] and blocks the lane until its echo is looked for; a
//! refused send stays in the lane, failed, for Retry, Discard or Take Back, and blocks nothing; a file's upload runs
//! beside the edits, deletions and reactions behind it, but no message overtakes it. Sends are kept on disk (the
//! account's driver writes the lane's sends as [`Queue::outbox`] gives them, before each one leaves) and never expire
//! offline; edits, deletions and reactions wait offline in memory like the state intents (D5).

use super::clock::Clock;
use super::keys::{AccountKey, ConversationKey};
use crate::failure::Kind;
use crate::timeline::{Outgoing, OutgoingContent, OutgoingState};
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
    /// A message whose request may or may not have reached the server (the connection lost after it left, or the app
    /// stopped while it was on its way): its echo is looked for before it goes again, and nothing in its lane overtakes
    /// it (PRINCIPLES.md, 2).
    Unconfirmed,
    /// Refused or failed: its pending fields go, and the core's words say why. A message stays in its lane so, for
    /// Retry, Discard or Take Back.
    Failed { words: String, kind: Kind },
}

/// Why an intent exists: who or what asked for it. Only the person's gestures and the few writes ARCHITECTURE.md
/// lists ("The store", the writes that are not the person's) may write to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The person did it, with this kind of gesture.
    Person(Gesture),
    /// An AI agent, through MCP's Act: its number in this run's activity (`mcp::activity`) and its client's name,
    /// and whether it is released, which a message, a status message and Do Not Disturb need before they go
    /// ([`Action::needs_confirmation`]): the person confirmed it, or `mcp::act`'s kinds need no answer (a message to
    /// Note to self; Do Not Disturb the person allowed the agent for good).
    Agent { agent: u64, client: String, confirmed_by_person: bool },
    /// A consequence of something the person did, by one of the listed rules: `of` the intent it follows, none
    /// where what it follows is not an intent (Unarchive on New Messages given at connect, a message scheduled here).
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
    /// `store::read`). `up_to` is [`NEWEST`] where the list names no id to read to ([`Action::mark_read_from_list`]).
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
    /// A message written here: a text, a reply, a file or a voice message, the person's or an agent's (MCP's
    /// `send_message`), shown at once in the timeline as the outbox's entry ([`Queue::outbox`]).
    Send { conversation: ConversationKey, message: NewMessage },
    /// A message of one's own changed to `text`, shown so at once.
    EditMessage { conversation: ConversationKey, message: i64, text: String },
    /// A message of one's own (or, for a moderator, anyone's) deleted for everyone, shown so at once.
    DeleteMessage { conversation: ConversationKey, message: i64 },
    /// A reaction added to a message (`on`) or taken back, shown so at once. The person's, or an agent's (MCP's
    /// `react`).
    React { conversation: ConversationKey, message: i64, emoji: String, on: bool },
    /// The account's status: an agent's (MCP's `set_status`) on its account, the person's for all accounts
    /// (`AppStore::set_status`).
    SetStatus { account: AccountKey, status: talk_api::user_status::StatusType },
    /// The account's status message, words everyone on the server sees beside the person's name; none clears it.
    SetStatusMessage { account: AccountKey, message: Option<String> },
    /// A whole status at once, its kind and its message: another account shown in a call while this client is in one,
    /// and its earlier status put back after (`store::in_call`, a consequence of the person's call).
    SetWholeStatus { account: AccountKey, status: talk_api::user_status::StatusType, message: super::in_call::KeptMessage },
    /// One of the account's Talk settings (sharing one's read status or typing, Unarchive on New Messages): shown
    /// after the answer, as the capabilities carry it. The person's, from Preferences, for every account at once
    /// (`store::app::AppStore::set_talk_setting`).
    SetTalkSetting { account: AccountKey, setting: talk_api::settings::TalkSetting },
    /// A thread renamed (its first message's author, or a moderator): the title shows at once (`store::threads`).
    RenameThread { conversation: ConversationKey, thread: i64, title: String },
    /// How a thread notifies the account (following it): shows at once, and waits for the server offline (D5).
    SetThreadLevel { conversation: ConversationKey, thread: i64, level: NotificationLevel },
}

/// A message written here, as it waits to go: what the outbox keeps of it (docs/store.md, 3.6), its state the intent's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMessage {
    /// Talk's `referenceId`: the message's echo, from the send's answer or any page, carries it.
    pub reference_id: String,
    pub content: OutgoingContent,
    /// The message it quotes; one in a thread goes into that thread.
    pub reply_to: Option<i64>,
    /// With `reply_to`, a private reply's group conversation, where the message replied to is.
    pub reply_from: Option<String>,
    /// Into a thread without quoting (an agent's `thread`); said only without `reply_to`.
    pub thread: Option<i64>,
    pub silent: bool,
    /// When it was queued, or a file last posted, seconds since the epoch.
    pub queued_at: i64,
}

impl NewMessage {
    /// A message to queue now, with a new reference id.
    pub fn new(content: OutgoingContent, reply_to: Option<i64>, reply_from: Option<String>, thread: Option<i64>) -> Self {
        Self { reference_id: crate::new_reference_id(), content, reply_to, reply_from: reply_from.filter(|_| reply_to.is_some()), thread, silent: false, queued_at: crate::now_seconds() }
    }

    /// The outbox's entry for it in `state`, as the timeline shows it and the disk keeps it.
    pub fn outgoing(&self, state: &IntentState) -> Outgoing {
        let state = match state {
            IntentState::InFlight { .. } => OutgoingState::Sending,
            IntentState::Unconfirmed => OutgoingState::Unconfirmed,
            IntentState::Failed { words, .. } => OutgoingState::Failed { reason: words.clone() },
            IntentState::AwaitingConfirmation | IntentState::Waiting | IntentState::Done { .. } => OutgoingState::Queued,
        };
        Outgoing {
            reference_id: self.reference_id.clone(),
            content: self.content.clone(),
            reply_to: self.reply_to,
            reply_from: self.reply_from.clone(),
            thread: self.thread,
            silent: self.silent,
            queued_at: self.queued_at,
            state,
        }
    }

    /// An entry kept on disk, as the message and the state to queue it in: one that was on its way when the app
    /// stopped has an outcome nobody knows, so it is unconfirmed.
    pub fn kept(outgoing: Outgoing) -> (Self, IntentState) {
        let state = match outgoing.state {
            OutgoingState::Queued => IntentState::Waiting,
            OutgoingState::Sending | OutgoingState::Unconfirmed => IntentState::Unconfirmed,
            OutgoingState::Failed { reason } => IntentState::Failed { words: reason, kind: Kind::Refused },
        };
        let message = Self {
            reference_id: outgoing.reference_id,
            content: outgoing.content,
            reply_to: outgoing.reply_to,
            reply_from: outgoing.reply_from,
            thread: outgoing.thread,
            silent: outgoing.silent,
            queued_at: outgoing.queued_at,
        };
        (message, state)
    }

    /// Whether it is a file (a voice message too), whose upload runs beside what is not a message.
    pub fn is_file(&self) -> bool {
        matches!(self.content, OutgoingContent::File { .. })
    }
}

/// A change to a message the person made here and the server has not answered, shown over the server's message
/// until it does ([`apply_changes`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageChange {
    Edit { message: i64, text: String },
    Delete { message: i64 },
    React { message: i64, emoji: String, on: bool },
}

impl MessageChange {
    pub fn message(&self) -> i64 {
        match self {
            Self::Edit { message, .. } | Self::Delete { message } | Self::React { message, .. } => *message,
        }
    }
}

/// `message` as the changes waiting for the server show it (docs/store.md, 3.3: pending until the server answers,
/// when its answer replaces the message): the new words, deleted, a reaction added or taken back. Whether it changed.
pub fn apply_changes(message: &mut talk_api::chat::Message, changes: &[MessageChange]) -> bool {
    let mut changed = false;
    for change in changes.iter().filter(|change| change.message() == message.id) {
        match change {
            MessageChange::Edit { text, .. } => {
                if message.message != *text {
                    message.message = text.clone();
                    message.message_parameters.clear();
                    message.last_edit_timestamp = Some(message.last_edit_timestamp.unwrap_or(message.timestamp).max(message.timestamp));
                    changed = true;
                }
            }
            MessageChange::Delete { .. } => {
                if !message.is_deleted() {
                    message.message_type = talk_api::chat::MessageType::CommentDeleted;
                    message.message.clear();
                    message.message_parameters.clear();
                    message.reactions.clear();
                    message.reactions_self.clear();
                    changed = true;
                }
            }
            MessageChange::React { emoji, on, .. } => {
                let mine = message.reactions_self.iter().any(|own| own == emoji);
                if *on && !mine {
                    message.reactions_self.push(emoji.clone());
                    *message.reactions.entry(emoji.clone()).or_default() += 1;
                    changed = true;
                } else if !*on && mine {
                    message.reactions_self.retain(|own| own != emoji);
                    if let Some(count) = message.reactions.get_mut(emoji) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            message.reactions.remove(emoji);
                        }
                    }
                    changed = true;
                }
            }
        }
    }
    changed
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

/// A read to the newest message, whose id the list does not name: a proxy's copy of a federated conversation has a
/// `lastMessage` without one. Sent without `lastReadMessage` (Talk's `chat-read-last`, which every server with
/// federation has), and the marker the server took is the answer's.
pub const NEWEST: i64 = i64::MAX;

impl Action {
    /// Mark as Read from a row, a notification or an agent: up to the list's last message, or [`NEWEST`] on a
    /// proxy's copy, which names no id for it. None where there is nothing to read.
    pub fn mark_read_from_list(conversation: ConversationKey, listed: &Conversation) -> Option<Action> {
        let last = listed.last_message.as_ref().map(|message| message.id).filter(|id| *id > 0);
        let up_to = match last {
            Some(id) => id,
            None if listed.remote_server.is_some() && listed.last_message.is_some() => NEWEST,
            None => return None,
        };
        Some(Action::MarkRead { conversation, up_to })
    }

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
            | Action::EditMessage { conversation, .. }
            | Action::DeleteMessage { conversation, .. }
            | Action::React { conversation, .. }
            | Action::RenameThread { conversation, .. }
            | Action::SetThreadLevel { conversation, .. } => Some(conversation),
            Action::StartOneToOne { .. } | Action::SetStatus { .. } | Action::SetStatusMessage { .. } | Action::SetWholeStatus { .. } | Action::SetTalkSetting { .. } => None,
        }
    }

    /// The account it is on.
    pub fn account(&self) -> &AccountKey {
        match self {
            Action::StartOneToOne { account, .. }
            | Action::SetStatus { account, .. }
            | Action::SetStatusMessage { account, .. }
            | Action::SetWholeStatus { account, .. }
            | Action::SetTalkSetting { account, .. } => account,
            other => &other.conversation().expect("on a conversation").account,
        }
    }

    pub fn lane(&self) -> Lane {
        match (self, self.conversation()) {
            (_, Some(conversation)) if self.is_message() => Lane::Messages(conversation.clone()),
            (_, Some(conversation)) => Lane::State(conversation.clone()),
            (_, None) => Lane::Account(self.account().clone()),
        }
    }

    /// Whether it goes in the conversation's messages lane, the outbox: a send, an edit, a deletion, a reaction.
    pub fn is_message(&self) -> bool {
        matches!(self, Action::Send { .. } | Action::EditMessage { .. } | Action::DeleteMessage { .. } | Action::React { .. })
    }

    /// The message it sends, for a send.
    pub fn new_message(&self) -> Option<&NewMessage> {
        match self {
            Action::Send { message, .. } => Some(message),
            _ => None,
        }
    }

    /// The change to a message it shows until the server answers, for an edit, a deletion or a reaction.
    pub fn message_change(&self) -> Option<MessageChange> {
        match self {
            Action::EditMessage { message, text, .. } => Some(MessageChange::Edit { message: *message, text: text.clone() }),
            Action::DeleteMessage { message, .. } => Some(MessageChange::Delete { message: *message }),
            Action::React { message, emoji, on, .. } => Some(MessageChange::React { message: *message, emoji: emoji.clone(), on: *on }),
            _ => None,
        }
    }

    /// Whether an agent's intent of this kind waits for the person's confirmation in the app before it goes: words
    /// others read as the person's, a message or a status message, and Do Not Disturb, which silences the ring and
    /// the message sounds (ARCHITECTURE.md, "Vox Nubis for AI agents", Act). Clearing the status message writes no
    /// words, and the other statuses silence nothing: they need none.
    pub fn needs_confirmation(&self) -> bool {
        matches!(self, Action::Send { .. } | Action::SetStatusMessage { message: Some(_), .. } | Action::SetStatus { status: talk_api::user_status::StatusType::Dnd, .. })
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
            Action::Send { message, .. } if message.is_file() => "sending a file",
            Action::Send { .. } => "sending a message",
            Action::EditMessage { .. } => "editing a message",
            Action::DeleteMessage { .. } => "deleting a message",
            Action::React { on: true, .. } => "reacting",
            Action::React { on: false, .. } => "taking a reaction back",
            Action::SetStatus { .. } | Action::SetWholeStatus { .. } => "the status",
            Action::SetStatusMessage { .. } => "the status message",
            Action::SetTalkSetting { .. } => "a setting",
            Action::RenameThread { .. } => "renaming a thread",
            Action::SetThreadLevel { .. } => "a thread's notifications",
        }
    }

    /// Whether it waits for an unreachable server rather than failing at once (D5): what shows before the answer
    /// ([`Action::pending`], the person's own fields, D6), and the messages lane (a message, an edit, a deletion, a
    /// reaction), which shows at once in the timeline. What waits for the answer fails at once.
    pub fn waits_offline(&self) -> bool {
        self.is_message() || !self.pending().is_empty() || matches!(self, Action::SetThreadLevel { .. })
    }

    /// Whether, waiting for the server, it is dropped after [`OFFLINE_LIMIT`] (D5): everything but a message, which
    /// waits on disk until it goes (PRINCIPLES.md, 1).
    pub fn expires_offline(&self) -> bool {
        !matches!(self, Action::Send { .. })
    }

    /// Whether it changes a thread (`store::threads`), whose answer is the thread.
    pub fn is_thread(&self) -> bool {
        matches!(self, Action::RenameThread { .. } | Action::SetThreadLevel { .. })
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
            | Action::EditMessage { .. }
            | Action::DeleteMessage { .. }
            | Action::React { .. }
            | Action::SetStatus { .. }
            | Action::SetStatusMessage { .. }
            | Action::SetWholeStatus { .. }
            | Action::SetTalkSetting { .. }
            | Action::RenameThread { .. }
            | Action::SetThreadLevel { .. } => Vec::new(),
        }
    }

    /// This newer action and an `older` one not yet sent, as the one to send in their place, where they coalesce:
    /// a newer setting of one field replaces the older; two reads go to the further; a newer edit of a message the
    /// older one. Messages never coalesce: their order is kept (PRINCIPLES.md, 1). A reaction toggled twice before it
    /// left cancels out ([`Action::cancels`]).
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
            (Action::EditMessage { message, .. }, Action::EditMessage { message: before, .. }) if message == before => Some(self.clone()),
            (Action::RenameThread { thread, .. }, Action::RenameThread { thread: before, .. }) | (Action::SetThreadLevel { thread, .. }, Action::SetThreadLevel { thread: before, .. })
                if thread == before =>
            {
                Some(self.clone())
            }
            (Action::MarkRead { conversation, up_to }, Action::MarkRead { up_to: before, .. }) => {
                Some(Action::MarkRead { conversation: conversation.clone(), up_to: (*up_to).max(*before) })
            }
            _ => None,
        }
    }

    /// Whether this newer action and an `older` one not yet sent undo each other, so neither goes: a reaction added and
    /// taken back (or the reverse) before it left.
    pub fn cancels(&self, older: &Action) -> bool {
        match (self, older) {
            (Action::React { conversation, message, emoji, on }, Action::React { conversation: before_conversation, message: before, emoji: before_emoji, on: before_on }) => {
                conversation == before_conversation && message == before && emoji == before_emoji && on != before_on
            }
            _ => false,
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
            | Action::EditMessage { .. }
            | Action::DeleteMessage { .. }
            | Action::React { .. }
            | Action::SetStatus { .. }
            | Action::SetStatusMessage { .. }
            | Action::SetWholeStatus { .. }
            | Action::SetTalkSetting { .. }
            | Action::RenameThread { .. }
            | Action::SetThreadLevel { .. } => None,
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
    /// When it last left, in this run ([`Queue::sent`]): a look for an unconfirmed message's echo asked before then
    /// cannot say it is missing ([`Queue::requeue`]).
    pub last_sent: Option<Clock>,
}

impl<W> Queued<W> {
    /// A message refused, waiting for the person's Retry, Discard or Take Back: in its lane, blocking nothing.
    pub fn is_failed_message(&self) -> bool {
        matches!(self.state, IntentState::Failed { .. }) && self.intent.action.new_message().is_some()
    }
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
            if intent.action.cancels(&older.intent.action) {
                // Neither goes: what waits for the new one hears it as answered, with the older.
                replaced.push(self.entries.remove(index));
                replaced.push(Queued { intent: intent.clone(), state: IntentState::Done { finished: Clock::START }, waiter, offline_since: None, last_sent: None });
                return (intent, replaced);
            }
            if let Some(merged) = intent.action.coalesce(&older.intent.action) {
                intent.action = merged;
                replaced.push(self.entries.remove(index));
            }
        }
        let state = if intent.awaits_confirmation() { IntentState::AwaitingConfirmation } else { IntentState::Waiting };
        self.entries.push(Queued { intent: intent.clone(), state, waiter, offline_since: None, last_sent: None });
        (intent, replaced)
    }

    /// The queue as a new sign-in takes it over: the messages written before (the outbox), each as it stood, one
    /// that was on its way unconfirmed, as its outcome is not known; everything else goes with the sign-in it was
    /// asked in, and an agent's message the person had not confirmed too.
    pub fn carried_over(self) -> Self {
        let entries = self
            .entries
            .into_iter()
            .filter(|queued| queued.intent.action.new_message().is_some() && queued.state != IntentState::AwaitingConfirmation)
            .map(|mut queued| {
                if matches!(queued.state, IntentState::InFlight { .. }) {
                    queued.state = IntentState::Unconfirmed;
                }
                queued.offline_since = None;
                queued
            })
            .collect();
        Self { last: self.last, entries }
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

    /// The intent found the server out of reach first at `since` (a test's clock, earlier than its own).
    #[cfg(test)]
    pub fn offline_since(&mut self, intent: IntentId, since: Instant) {
        if let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent) {
            queued.offline_since = Some(since);
        }
    }

    /// The next intent to send in `lane`: the oldest waiting, unless one there is on its way. In a messages lane a
    /// failed message waits for the person and blocks nothing, and an edit, a deletion or a reaction goes beside a
    /// file on its way; no message overtakes another.
    pub fn next(&self, lane: &Lane) -> Option<Intent> {
        let mut in_lane = self.entries.iter().filter(|queued| queued.intent.action.lane() == *lane && !queued.is_failed_message());
        if !matches!(lane, Lane::Messages(_)) {
            let first = in_lane.next()?;
            return (first.state == IntentState::Waiting).then(|| first.intent.clone());
        }
        let mut beside_upload = false;
        for queued in in_lane {
            match &queued.state {
                IntentState::Waiting if !beside_upload || queued.intent.action.new_message().is_none() => return Some(queued.intent.clone()),
                IntentState::InFlight { .. } if queued.intent.action.new_message().is_some_and(NewMessage::is_file) => beside_upload = true,
                _ => return None,
            }
        }
        None
    }

    /// The messages lane's sends of conversation `token`, in order, as the outbox's entries: what its timeline shows
    /// and the disk keeps. An agent's message the person has not confirmed is not among them.
    pub fn outbox(&self, token: &str) -> Vec<Outgoing> {
        self.entries
            .iter()
            .filter(|queued| queued.state != IntentState::AwaitingConfirmation && queued.intent.action.conversation().is_some_and(|key| key.token == token))
            .filter_map(|queued| queued.intent.action.new_message().map(|message| message.outgoing(&queued.state)))
            .collect()
    }

    /// The changes to messages of conversation `token` the server has not answered, in order: what its timeline
    /// shows over the server's messages ([`apply_changes`]).
    pub fn message_changes(&self, token: &str) -> Vec<MessageChange> {
        self.entries
            .iter()
            .filter(|queued| !matches!(queued.state, IntentState::AwaitingConfirmation | IntentState::Failed { .. }))
            .filter(|queued| queued.intent.action.conversation().is_some_and(|key| key.token == token))
            .filter_map(|queued| queued.intent.action.message_change())
            .collect()
    }

    /// The send of conversation `token` with this reference id.
    pub fn send_by_reference(&self, token: &str, reference_id: &str) -> Option<&Queued<W>> {
        self.entries.iter().find(|queued| {
            queued.intent.action.conversation().is_some_and(|key| key.token == token) && queued.intent.action.new_message().is_some_and(|message| message.reference_id == reference_id)
        })
    }

    /// Puts an intent kept on disk back, in `state`, behind what is queued: a message from the last run.
    pub fn restore(&mut self, intent: Intent, state: IntentState) {
        self.last = self.last.max(intent.id.0);
        self.entries.push(Queued { intent, state, waiter: None, offline_since: None, last_sent: None });
    }

    /// The message's request may have reached the server, or not: it waits for its echo to be looked for, blocking
    /// its lane (PRINCIPLES.md, 2).
    pub fn unconfirmed(&mut self, intent: IntentId) {
        if let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent) {
            queued.state = IntentState::Unconfirmed;
        }
    }

    /// The message's echo was not among the server's recent messages: it goes again in its turn.
    pub fn requeue(&mut self, intent: IntentId, asked: Clock) {
        if let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent && queued.state == IntentState::Unconfirmed) {
            // Its echo was looked for among messages asked for before it last left (another of the lane's tasks sent it
            // again meanwhile): they cannot hold it, and it stays unconfirmed until a look asked after.
            if queued.last_sent.is_some_and(|sent| sent >= asked) {
                return;
            }
            queued.state = IntentState::Waiting;
        }
    }

    /// The message was refused: it stays in its lane, failed, with the words, for Retry, Discard or Take Back, and
    /// blocks nothing; with what waited for it.
    pub fn fail_message(&mut self, intent: IntentId, words: String, kind: Kind) -> Option<W> {
        let queued = self.entries.iter_mut().find(|queued| queued.intent.id == intent)?;
        queued.state = IntentState::Failed { words, kind };
        queued.offline_since = None;
        queued.waiter.take()
    }

    /// A failed message the person asked to try again: it waits its turn, where it stands. Whether it was failed.
    pub fn retry(&mut self, intent: IntentId) -> bool {
        let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent && matches!(queued.state, IntentState::Failed { .. })) else {
            return false;
        };
        queued.state = IntentState::Waiting;
        true
    }

    /// When a file was last posted, so its wait for the echo counts from there.
    pub fn touch(&mut self, intent: IntentId, now: i64) {
        if let Some(Queued { intent: Intent { action: Action::Send { message, .. }, .. }, .. }) = self.entries.iter_mut().find(|queued| queued.intent.id == intent) {
            message.queued_at = now;
        }
    }

    /// The lanes whose first message waits for its echo to be looked for, each once.
    pub fn lanes_unconfirmed(&self) -> Vec<Lane> {
        let mut lanes = Vec::new();
        for queued in &self.entries {
            let lane = queued.intent.action.lane();
            if queued.state == IntentState::Unconfirmed && !lanes.contains(&lane) {
                lanes.push(lane);
            }
        }
        lanes
    }

    /// Whether a message waits to go again: unconfirmed, or found the server out of reach. The outbox is tried again
    /// every few seconds meanwhile, as before it was the store's.
    pub fn messages_waiting(&self) -> bool {
        self.entries.iter().any(|queued| {
            queued.intent.action.new_message().is_some() && (queued.state == IntentState::Unconfirmed || (queued.state == IntentState::Waiting && queued.offline_since.is_some()))
        })
    }

    /// The intent's request left at `sent`.
    pub fn sent(&mut self, intent: IntentId, sent: Clock) {
        if let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent) {
            queued.state = IntentState::InFlight { sent };
            queued.last_sent = Some(sent);
        }
    }

    /// The intent on its way goes back to wait its turn, first in its lane, not for the server: a file whose upload
    /// broke off on the way, or one with no way to read it yet.
    pub fn wait_again(&mut self, intent: IntentId) {
        if let Some(queued) = self.entries.iter_mut().find(|queued| queued.intent.id == intent && matches!(queued.state, IntentState::InFlight { .. })) {
            queued.state = IntentState::Waiting;
        }
    }

    /// What waits for the intent's outcome, taken from it: a message tells its caller once that it waits, and goes on
    /// waiting with nobody to tell.
    pub fn take_waiter(&mut self, intent: IntentId) -> Option<W> {
        self.entries.iter_mut().find(|queued| queued.intent.id == intent).and_then(|queued| queued.waiter.take())
    }

    /// What waits for the messages of `lane` not on their way: their callers hear that they wait, kept in the outbox,
    /// as the one ahead of them waits for the server or for its echo.
    pub fn take_message_waiters(&mut self, lane: &Lane) -> Vec<W> {
        self.entries
            .iter_mut()
            .filter(|queued| queued.intent.action.lane() == *lane && queued.intent.action.new_message().is_some() && !matches!(queued.state, IntentState::InFlight { .. }))
            .filter_map(|queued| queued.waiter.take())
            .collect()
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
        self.entries
            .iter()
            .find(|queued| queued.intent.action.lane() == *lane && !queued.is_failed_message())
            .is_some_and(|queued| queued.state == IntentState::Waiting && queued.offline_since.is_some())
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
            queued.state == IntentState::Waiting
                && queued.intent.action.expires_offline()
                && queued.offline_since.is_some_and(|since| now.saturating_duration_since(since) >= OFFLINE_LIMIT)
        });
        self.entries = kept;
        expired
    }

    /// When the next intent waiting for the server reaches [`OFFLINE_LIMIT`]; none while none waits so.
    pub fn next_expiry(&self) -> Option<Instant> {
        self.entries
            .iter()
            .filter(|queued| queued.state == IntentState::Waiting && queued.intent.action.expires_offline())
            .filter_map(|queued| queued.offline_since)
            .min()
            .map(|since| since + OFFLINE_LIMIT)
    }
}

/// How an intent ended, for the feed (docs/store.md, 7.1): the outcomes of what was asked through `act` with no one
/// waiting on it, the person's and agents', and the failures of the messages lane where no view of its conversation
/// is open to say them. The apps take them (`AccountDriver::take_outcomes`) and say a failure as their own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentOutcome {
    pub intent: IntentId,
    /// The conversation it was on, by token; none for the account's own.
    pub token: Option<String>,
    /// What it did, for the words.
    pub what: crate::failure::Action,
    /// Why it failed, as the sentence to show (`failure::say`); none when the server took it.
    pub failed: Option<String>,
    pub kind: Option<Kind>,
}

impl Action {
    /// What it does, as the failures' words name it (`failure::say`).
    pub fn failure_action(&self) -> crate::failure::Action {
        use crate::failure::Action as Words;
        match self {
            Action::SetFavorite { .. } => Words::Favorite,
            Action::SetArchived { archived: true, .. } => Words::Archive,
            Action::SetArchived { archived: false, .. } => Words::Unarchive,
            Action::SetImportant { .. } | Action::SetSensitive { .. } | Action::SetCallNotifications { .. } | Action::SetTags { .. } => Words::ChangeSetting,
            Action::SetNotificationLevel { .. } => Words::Notifications,
            Action::MarkRead { .. } => Words::MarkRead,
            Action::MarkUnread { .. } | Action::MarkUnreadFrom { .. } | Action::MoveReadMarker { .. } => Words::MarkUnread,
            Action::HidePin { .. } => Words::HidePin,
            Action::Leave { .. } => Words::Leave,
            Action::DeleteConversation { .. } => Words::DeleteConversation,
            Action::StartOneToOne { .. } => Words::StartConversation,
            Action::Send { message, .. } if message.is_file() => Words::SendFile,
            Action::Send { .. } => Words::Send,
            Action::EditMessage { .. } => Words::Edit,
            Action::DeleteMessage { .. } => Words::Delete,
            Action::React { .. } => Words::React,
            Action::SetStatus { .. } | Action::SetWholeStatus { .. } | Action::SetStatusMessage { message: Some(_), .. } => Words::SetStatus,
            Action::SetStatusMessage { message: None, .. } => Words::ClearStatus,
            Action::SetTalkSetting { .. } => Words::ChangePreference,
            Action::RenameThread { .. } => Words::RenameThread,
            Action::SetThreadLevel { .. } => Words::ThreadNotifications,
        }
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

    fn text(text: &str) -> NewMessage {
        NewMessage::new(OutgoingContent::Text(text.into()), None, None, None)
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
        let send = Action::Send { conversation: key("a"), message: text("Hi") };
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
        let (other, _) = queue.push(Intent { id, origin: agent(false), action: Action::Send { conversation: key("b"), message: NewMessage::new(OutgoingContent::Text("Hi".into()), None, None, Some(7)) } }, None);
        assert!(queue.decline(other.id).is_some());
        assert_eq!(queue.next(&Lane::Messages(key("b"))), None);
        // What needs no confirmation goes at once; the person's own never waits.
        let reaction = Action::React { conversation: key("c"), message: 3, emoji: "👍".into(), on: false };
        assert!(!reaction.needs_confirmation());
        let status = Action::SetStatusMessage { account: key("c").account, message: Some("Out".into()) };
        assert!(status.needs_confirmation() && !Action::SetStatusMessage { account: key("c").account, message: None }.needs_confirmation());
        // Do Not Disturb silences the ring and the sounds: confirmed. The other statuses silence nothing.
        use talk_api::user_status::StatusType;
        assert!(Action::SetStatus { account: key("c").account, status: StatusType::Dnd }.needs_confirmation());
        for other in [StatusType::Online, StatusType::Away, StatusType::Busy, StatusType::Invisible] {
            assert!(!Action::SetStatus { account: key("c").account, status: other }.needs_confirmation(), "{other:?}");
        }
        assert_eq!(status.lane(), Lane::Account(key("c").account));
        let id = queue.next_id();
        queue.push(Intent { id, origin: agent(false), action: reaction }, None);
        assert_eq!(queue.next(&Lane::Messages(key("c"))).map(|intent| intent.id), Some(id));
        assert!(!Intent { id, origin: Origin::Person(Gesture::Key), action: send }.awaits_confirmation());
    }

    #[test]
    fn a_look_for_an_echo_asked_before_the_message_last_left_does_not_send_it_again() {
        let mut queue: Queue<()> = Queue::default();
        let lane = Lane::Messages(key("a"));
        let id = queue.next_id();
        queue.push(Intent { id, origin: Origin::Person(Gesture::Key), action: Action::Send { conversation: key("a"), message: text("Hi") } }, None);
        let mut clock = Clock::START;
        queue.next(&lane).unwrap();
        queue.sent(id, clock.tick());
        queue.unconfirmed(id);
        // Two looks for its echo, A and B, both asked now; A answers first, without it: it goes again.
        let asked = clock.tick();
        queue.requeue(id, asked);
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(id));
        queue.sent(id, clock.tick());
        queue.unconfirmed(id);
        // B answers, without it, asked before it left again: it stays unconfirmed, not sent a third time.
        queue.requeue(id, asked);
        assert_eq!(queue.get(id).map(|queued| queued.state.clone()), Some(IntentState::Unconfirmed));
        assert_eq!(queue.next(&lane), None);
        // A look asked after it left may send it again.
        queue.requeue(id, clock.tick());
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(id));
    }

    #[test]
    fn the_messages_lane_keeps_order_lets_changes_pass_an_upload_and_a_failed_message_blocks_nothing() {
        let mut queue: Queue<u8> = Queue::default();
        let lane = Lane::Messages(key("a"));
        let person = Origin::Person(Gesture::Key);
        let push = |queue: &mut Queue<u8>, action: Action, waiter: Option<u8>| {
            let id = queue.next_id();
            queue.push(Intent { id, origin: person.clone(), action }, waiter).0.id
        };
        let file = NewMessage::new(OutgoingContent::File { name: "a.png".into(), source: "/a.png".into(), size: None, caption: None, voice: false }, None, None, None);
        let upload = push(&mut queue, Action::Send { conversation: key("a"), message: file }, None);
        let edit = push(&mut queue, Action::EditMessage { conversation: key("a"), message: 5, text: "helo".into() }, None);
        let text_after = push(&mut queue, Action::Send { conversation: key("a"), message: text("after") }, Some(1));
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(upload));
        queue.sent(upload, Clock::START);
        // The file uploads beside the lane: a change behind it may go, no message overtakes it.
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(edit));
        // A second edit of the same message carries the first, in the newer one's place.
        let (edited, replaced) = {
            let id = queue.next_id();
            queue.push(Intent { id, origin: person.clone(), action: Action::EditMessage { conversation: key("a"), message: 5, text: "hello".into() } }, None)
        };
        assert_eq!(replaced.iter().map(|queued| queued.intent.id).collect::<Vec<_>>(), [edit]);
        assert_eq!(queue.message_changes("a"), [MessageChange::Edit { message: 5, text: "hello".into() }]);
        // The upload posted, unconfirmed: everything behind it waits for its echo to be looked for.
        queue.unconfirmed(upload);
        assert_eq!(queue.next(&lane), None);
        assert_eq!(queue.lanes_unconfirmed(), std::slice::from_ref(&lane));
        // Callers of the messages behind hear that they wait.
        assert_eq!(queue.take_message_waiters(&lane), [1]);
        queue.finish(upload);
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(text_after));
        // Refused, a message stays failed, shown, and blocks nothing; Retry puts it back in its turn.
        queue.sent(text_after, Clock::START);
        queue.fail_message(text_after, "too long".into(), Kind::Refused);
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(edited.id));
        assert!(!queue.waits_for_server(&lane));
        assert_eq!(queue.outbox("a")[0].state, OutgoingState::Failed { reason: "too long".into() });
        assert!(queue.retry(text_after) && !queue.retry(text_after));
        assert_eq!(queue.next(&lane).map(|intent| intent.id), Some(text_after));
        // A reaction toggled twice before it went: neither goes.
        let on = push(&mut queue, Action::React { conversation: key("b"), message: 3, emoji: "👍".into(), on: true }, None);
        let id = queue.next_id();
        let (_, cancelled) = queue.push(Intent { id, origin: person.clone(), action: Action::React { conversation: key("b"), message: 3, emoji: "👍".into(), on: false } }, None);
        assert_eq!(cancelled.iter().map(|queued| queued.intent.id).collect::<Vec<_>>(), [on, id]);
        assert_eq!(queue.next(&Lane::Messages(key("b"))), None);
    }

    #[test]
    fn a_new_sign_in_carries_the_outbox_over_and_nothing_else() {
        let mut queue: Queue<()> = Queue::default();
        let person = Origin::Person(Gesture::Key);
        let agent = Origin::Agent { agent: 1, client: "Claude Code".into(), confirmed_by_person: false };
        let push = |queue: &mut Queue<()>, origin: Origin, action: Action| {
            let id = queue.next_id();
            queue.push(Intent { id, origin, action }, None).0.id
        };
        let on_its_way = push(&mut queue, person.clone(), Action::Send { conversation: key("a"), message: text("on its way") });
        let waiting = push(&mut queue, person.clone(), Action::Send { conversation: key("a"), message: text("waiting") });
        push(&mut queue, agent, Action::Send { conversation: key("a"), message: text("not confirmed") });
        push(&mut queue, person.clone(), Action::EditMessage { conversation: key("a"), message: 3, text: "x".into() });
        push(&mut queue, person, Action::SetFavorite { conversation: key("b"), favorite: true });
        queue.sent(on_its_way, Clock::START);
        let carried = queue.carried_over();
        assert_eq!(carried.entries().iter().map(|queued| (queued.intent.id, queued.state.clone())).collect::<Vec<_>>(), [
            (on_its_way, IntentState::Unconfirmed),
            (waiting, IntentState::Waiting),
        ]);
        // As the disk keeps them: one on its way comes back unconfirmed, a failed one failed.
        let (_, state) = NewMessage::kept(text("x").outgoing(&IntentState::InFlight { sent: Clock::START }));
        assert_eq!(state, IntentState::Unconfirmed);
        let (_, state) = NewMessage::kept(text("x").outgoing(&IntentState::Failed { words: "read-only".into(), kind: Kind::Forbidden }));
        assert!(matches!(state, IntentState::Failed { words, .. } if words == "read-only"));
        assert!(!Action::Send { conversation: key("a"), message: text("x") }.expires_offline());
        assert!(Action::EditMessage { conversation: key("a"), message: 3, text: "x".into() }.expires_offline());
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
