//! Every change to the server's state as a typed intent: what is asked ([`Action`]), who asked ([`Origin`]), and
//! where it stands ([`IntentState`]) (docs/store.md, 3 and 5).
//!
//! Stage 0 has the conversation list's own actions, the row's: favourite, archive, the notifications, Mark Read,
//! Mark Unread, moving the read marker, Leave. The rest of the design's table comes with the stages that move each
//! write into the store. Nothing runs intents yet: the apps still write through the driver and the client, each
//! write with an [`talk_api::IntentTicket`] saying why.

use super::clock::Clock;
use super::keys::ConversationKey;
use crate::failure::Kind;
use talk_api::conversations::{Conversation, NotificationLevel};
use talk_api::{ConsequenceRule, IntentTicket, ProtocolWrite, Why};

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
    /// An agent, through MCP's Act, confirmed by the person where the action needs it. Reserved: MCP's Act comes
    /// after the store.
    Agent { client: String, confirmed_by_person: bool },
    /// A consequence of an intent the person made, by one of the listed rules.
    Consequence { of: IntentId, rule: ConsequenceRule },
    /// What the protocol needs, not a change of state the person sees.
    Protocol(ProtocolWrite),
}

impl Origin {
    /// The kind of leave this origin gives a write.
    pub fn why(&self) -> Why {
        match self {
            Origin::Person(Gesture::Seen) => Why::Seen,
            Origin::Person(_) => Why::Person,
            Origin::Agent { .. } => Why::Agent,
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
    SetNotificationLevel { conversation: ConversationKey, level: NotificationLevel },
    /// The read marker up to a message: from a row, a notification, or what the timeline shows.
    MarkRead { conversation: ConversationKey, up_to: i64 },
    /// The read marker to a message, back or forth: Mark Unread from Here, and undoing a read.
    MoveReadMarker { conversation: ConversationKey, to: i64 },
    /// The whole conversation unread (the row's Mark as Unread).
    MarkUnread { conversation: ConversationKey },
    /// Leave the conversation for good.
    Leave { conversation: ConversationKey },
}

/// Where an intent waits its turn: intents in one lane go in order; lanes go side by side.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    /// A conversation's messages: first in, first out.
    Messages(ConversationKey),
    /// Everything else on a conversation: per field, the newest wins.
    State(ConversationKey),
}

impl Action {
    pub fn conversation(&self) -> &ConversationKey {
        match self {
            Action::SetFavorite { conversation, .. }
            | Action::SetArchived { conversation, .. }
            | Action::SetNotificationLevel { conversation, .. }
            | Action::MarkRead { conversation, .. }
            | Action::MoveReadMarker { conversation, .. }
            | Action::MarkUnread { conversation }
            | Action::Leave { conversation } => conversation,
        }
    }

    pub fn lane(&self) -> Lane {
        Lane::State(self.conversation().clone())
    }

    /// Nothing queued after this one merges with what was queued before it: moving the marker by hand.
    pub fn is_barrier(&self) -> bool {
        matches!(self, Action::MoveReadMarker { .. })
    }

    /// This newer action and an `older` one not yet sent, as the one to send in their place, where they coalesce:
    /// a newer setting of one field replaces the older; two reads go to the further.
    pub fn coalesce(&self, older: &Action) -> Option<Action> {
        if self.conversation() != older.conversation() {
            return None;
        }
        match (self, older) {
            (Action::SetFavorite { .. }, Action::SetFavorite { .. })
            | (Action::SetArchived { .. }, Action::SetArchived { .. })
            | (Action::SetNotificationLevel { .. }, Action::SetNotificationLevel { .. }) => Some(self.clone()),
            (Action::MarkRead { conversation, up_to }, Action::MarkRead { up_to: before, .. }) => {
                Some(Action::MarkRead { conversation: conversation.clone(), up_to: (*up_to).max(*before) })
            }
            _ => None,
        }
    }

    /// The action that undoes this one, from the conversation as it was before: a new intent of the person's,
    /// never a rollback of this one's request. None where nothing undoes it.
    pub fn undo(&self, before: &Conversation) -> Option<Action> {
        let conversation = self.conversation().clone();
        match self {
            Action::SetFavorite { .. } => Some(Action::SetFavorite { conversation, favorite: before.is_favorite }),
            Action::SetArchived { .. } => Some(Action::SetArchived { conversation, archived: before.is_archived }),
            Action::SetNotificationLevel { .. } => {
                Some(Action::SetNotificationLevel { conversation, level: NotificationLevel::from(before.notification_level) })
            }
            Action::MarkRead { .. } | Action::MoveReadMarker { .. } | Action::MarkUnread { .. } => {
                Some(Action::MoveReadMarker { conversation, to: before.last_read_message })
            }
            Action::Leave { .. } => None,
        }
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
    fn each_origin_gives_its_kind_of_leave() {
        let intent = |origin| Intent { id: IntentId(4), origin, action: Action::MarkUnread { conversation: key("a") } };
        assert_eq!(intent(Origin::Person(Gesture::Menu)).ticket(), IntentTicket::for_intent(4, Why::Person));
        assert_eq!(intent(Origin::Person(Gesture::Seen)).ticket().why(), Why::Seen);
        let agent = Origin::Agent { client: "an agent".into(), confirmed_by_person: false };
        assert_eq!(intent(agent).ticket().why(), Why::Agent);
        let consequence = Origin::Consequence { of: IntentId(3), rule: ConsequenceRule::UnarchiveAfterWriting };
        assert_eq!(intent(consequence).ticket().why(), Why::Consequence(ConsequenceRule::UnarchiveAfterWriting));
        assert_eq!(intent(Origin::Protocol(ProtocolWrite::StatusHeartbeat)).ticket().intent(), Some(4));
    }
}
