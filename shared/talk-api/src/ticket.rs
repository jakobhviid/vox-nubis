//! The leave to write: every request that changes something on the server takes an [`IntentTicket`] saying why it
//! is sent, so a write is never made in passing by code that only reads or observes (ARCHITECTURE.md, "The store").
//!
//! The app writes because the person did something, never because it saw something; the few writes that are not
//! the person's are named here, each with its reason in ARCHITECTURE.md: [`ConsequenceRule`] and [`ProtocolWrite`].
//! A ticket is made where the decision to write is made: the person's gesture, the rule that follows from it, the
//! protocol step; later, by the store's intent runner from the intent it sends (`vox_core::store::intents`).

/// Why a request that writes is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// The person did it: a click, a key, a menu, a drag, a notification's action, an Undo, a confirmation.
    Person,
    /// The read marker following what the person has seen on screen while the window is in use (SPEC.md, "The
    /// read marker"): the person's act, by looking.
    Seen,
    /// An AI agent, through MCP's Act (`vox_core::mcp::act`): the agent's number in this run's activity, so the
    /// write names who asked for it. A message is sent only once the person confirmed it in the app.
    Agent(u64),
    /// A consequence of something the person did, by one of the listed rules.
    Consequence(ConsequenceRule),
    /// What the protocol needs, not a change of state the person sees.
    Protocol(ProtocolWrite),
}

/// The writes that follow from the person's own, and only these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsequenceRule {
    /// The conversation unarchived after the person wrote in it, also once a message scheduled here is posted
    /// (SPEC.md, "Archived conversations").
    UnarchiveAfterWriting,
    /// The conversation's notifications dismissed on the server once the person read it (history and waiting
    /// never mark them read).
    DismissReadNotifications,
    /// The read marker moved to the newest message after the person sent one, from the conversation or a
    /// notification's reply: sending a message reads the whole conversation.
    ReadAfterWriting,
    /// While this client is in a call on one account, the other accounts shown in a call too (busy, "In a call"), as
    /// Talk shows the call's own account; and after it, the earlier status put back where nothing changed it meanwhile
    /// (SPEC.md, "More than one account"; the setting In a Call on Every Account).
    InCallForAll,
    /// An account the person added given the app's values of Talk's settings for all, where its own differ (SPEC.md,
    /// "More than one account"), with a notice and Undo.
    AppValuesForAddedAccount,
    /// A federated conversation one reads on one account read on one's other accounts' copies of it too (SPEC.md,
    /// "More than one account"): one conversation, read once.
    ReadPairedCopy,
    /// A federated conversation the person marks sensitive, or not, on one account marked so on one's other accounts'
    /// copies of it too (SPEC.md, "More than one account"): one conversation, sensitive once.
    SensitivePairedCopy,
}

/// The protocol's writes: presence and sessions, not state the person changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProtocolWrite {
    /// Whether the person is looking at the conversation this client's session joined (`session-state`).
    SessionState,
    /// Joining and leaving the open conversation's session for the chat's signaling, and its typing messages.
    ChatSignaling,
    /// A call's own session, which the person's Join started: joining the conversation for it, its signaling
    /// messages, joining again after its connection came back, and letting it go when the call ends.
    CallSession,
    /// The status heartbeat (online or away).
    StatusHeartbeat,
    /// Leaving a call as the app quits.
    LeaveCallOnQuit,
    /// A leave of a call the server has not confirmed, told again.
    LeaveAgain,
    /// Vox Nubis's default for Talk's Unarchive on New Messages, given once when the account connects with
    /// nothing archived (the review's B2, decided with the maintainer).
    UnarchiveDefault,
}

/// Leave for one write. Cheap: pass it by reference to the write, made where the decision to write is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IntentTicket {
    why: Why,
    intent: Option<u64>,
}

impl IntentTicket {
    /// The person did it, in a gesture's handler: an action, a button, a menu item, a key, a notification's action.
    pub const fn person() -> Self {
        Self { why: Why::Person, intent: None }
    }

    /// The read marker following what the person has seen.
    pub const fn seen() -> Self {
        Self { why: Why::Seen, intent: None }
    }

    /// A consequence of something the person did.
    pub const fn consequence(rule: ConsequenceRule) -> Self {
        Self { why: Why::Consequence(rule), intent: None }
    }

    /// A protocol step.
    pub const fn protocol(write: ProtocolWrite) -> Self {
        Self { why: Why::Protocol(write), intent: None }
    }

    /// The ticket of the store's intent numbered `intent`, sent for the reason `why`.
    pub const fn for_intent(intent: u64, why: Why) -> Self {
        Self { why, intent: Some(intent) }
    }

    pub fn why(&self) -> Why {
        self.why
    }

    /// The store's intent this write is sent for, where an intent sends it.
    pub fn intent(&self) -> Option<u64> {
        self.intent
    }

    /// Whether the person asked for this write, by a gesture or by looking, rather than a rule or the protocol.
    pub fn is_the_persons(&self) -> bool {
        matches!(self.why, Why::Person | Why::Seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_says_why_and_for_which_intent() {
        assert!(IntentTicket::person().is_the_persons());
        assert!(IntentTicket::seen().is_the_persons());
        let heartbeat = IntentTicket::protocol(ProtocolWrite::StatusHeartbeat);
        assert_eq!((heartbeat.why(), heartbeat.intent()), (Why::Protocol(ProtocolWrite::StatusHeartbeat), None));
        assert!(!heartbeat.is_the_persons());
        let unarchive = IntentTicket::consequence(ConsequenceRule::UnarchiveAfterWriting);
        assert!(!unarchive.is_the_persons());
        assert_eq!(IntentTicket::for_intent(7, Why::Person).intent(), Some(7));
        let agent = IntentTicket::for_intent(8, Why::Agent(3));
        assert_eq!((agent.why(), agent.intent(), agent.is_the_persons()), (Why::Agent(3), Some(8), false));
    }
}
