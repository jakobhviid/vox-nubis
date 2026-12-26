//! A field changed here and not yet confirmed by a fetch, over the server's value (docs/store.md, 3.3).
//!
//! **The rule.** A server value of a field replaces that field's pending value only when the fetch that brought it
//! left after the intent finished. A value fetched earlier, or while the intent waited or was on its way, is kept as
//! the server's value underneath, shown once the pending value goes. The intent's own answer, where it carries the
//! field, is the server's word at the moment it finished.
//!
//! This is `AccountList::hold_change` made per field: a whole conversation held keeps an old unread count and last
//! message along with the one field changed; a field keeps only itself, and the server's value moves under it.

use super::clock::Clock;
use super::intents::{AttendeeField, FieldValue, IntentId, IntentState};
use std::collections::BTreeMap;
use talk_api::conversations::Conversation;

/// A value an intent set, with where that intent stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending<T> {
    pub value: T,
    pub intent: IntentId,
    pub state: IntentState,
}

impl<T> Pending<T> {
    /// Whether a value of this field fetched by a request that left at `sent` replaces this pending one.
    pub fn yields_to(&self, sent: Clock) -> bool {
        matches!(self.state, IntentState::Done { finished } if sent > finished)
    }
}

/// One field as the store holds it: the server's value, the clock its fetch left at, and a pending value over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field<T> {
    server: T,
    fetched: Clock,
    pending: Option<Pending<T>>,
}

impl<T: Clone> Field<T> {
    /// The server's value, fetched by a request that left at `fetched`.
    pub fn new(server: T, fetched: Clock) -> Self {
        Self { server, fetched, pending: None }
    }

    /// What shows: the pending value while there is one, the server's otherwise.
    pub fn shown(&self) -> &T {
        self.pending.as_ref().map_or(&self.server, |pending| &pending.value)
    }

    /// The server's value as last fetched, under any pending one.
    pub fn server(&self) -> &T {
        &self.server
    }

    pub fn pending(&self) -> Option<&Pending<T>> {
        self.pending.as_ref()
    }

    /// An intent set the field: shown at once, waiting to be sent. A newer intent replaces an older one's value.
    pub fn change(&mut self, value: T, intent: IntentId) {
        self.pending = Some(Pending { value, intent, state: IntentState::Waiting });
    }

    /// The intent's request left at `sent`.
    pub fn sent(&mut self, intent: IntentId, sent: Clock) {
        if let Some(pending) = self.pending.as_mut().filter(|pending| pending.intent == intent) {
            pending.state = IntentState::InFlight { sent };
        }
    }

    /// The intent was answered, its answer applied at `finished` (a reading, not a tick). Where the answer carries
    /// the field, it is the server's value as of then, and the intent's pending value goes; where it does not, the
    /// pending value stays until a fetch that leaves after `finished`. An older intent's answer, its value replaced
    /// by a newer intent's, still gives the server's value underneath.
    pub fn answered(&mut self, intent: IntentId, finished: Clock, answer: Option<T>) {
        let own = self.pending.as_ref().is_some_and(|pending| pending.intent == intent);
        match answer {
            Some(value) => {
                self.take(value, finished);
                if own {
                    self.pending = None;
                }
            }
            None => {
                if let Some(pending) = self.pending.as_mut().filter(|_| own) {
                    pending.state = IntentState::Done { finished };
                }
            }
        }
    }

    /// The intent was refused or failed: its pending value goes, and the server's shows again.
    pub fn failed(&mut self, intent: IntentId) {
        if self.pending.as_ref().is_some_and(|pending| pending.intent == intent) {
            self.pending = None;
        }
    }

    /// A fetch that left at `sent` brought the server's value. It replaces the server's value unless an answer that
    /// left later is already in, and the pending value where that yields ([`Pending::yields_to`]).
    pub fn fetched(&mut self, value: T, sent: Clock) {
        self.take(value, sent);
        if self.pending.as_ref().is_some_and(|pending| pending.yields_to(sent)) {
            self.pending = None;
        }
    }

    fn take(&mut self, value: T, at: Clock) {
        if at >= self.fetched {
            self.server = value;
            self.fetched = at;
        }
    }
}

/// One conversation's attendee fields with intents over them (`Action::pending`): only those an intent touched,
/// each a [`Field`] over the server's value. Whole conversations are never held: the server's snapshot keeps moving
/// under these fields (docs/store.md, F2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attendee {
    fields: BTreeMap<AttendeeField, Field<FieldValue>>,
}

impl Attendee {
    /// An intent set these fields on `server` (the conversation as the server has it, fetched at `fetched`).
    pub fn change(&mut self, intent: IntentId, values: Vec<(AttendeeField, FieldValue)>, server: Option<&Conversation>, fetched: Clock) {
        for (field, value) in values {
            let entry = self.fields.entry(field).or_insert_with(|| {
                let known = server.map_or_else(|| value.clone(), |server| field.read(server));
                Field::new(known, fetched)
            });
            entry.change(value, intent);
        }
    }

    pub fn sent(&mut self, intent: IntentId, sent: Clock) {
        for field in self.fields.values_mut() {
            field.sent(intent, sent);
        }
    }

    /// The intent was answered at `finished`; `answer`, the conversation where the answer carries it. Its fields take
    /// the answer's values; the others pending see it as a fetch that left at `sent`, the intent's own request.
    pub fn answered(&mut self, intent: IntentId, sent: Clock, finished: Clock, answer: Option<&Conversation>) {
        for (field, value) in &mut self.fields {
            let own = value.pending().is_some_and(|pending| pending.intent == intent);
            match answer {
                Some(answer) if own => value.answered(intent, finished, Some(field.read(answer))),
                Some(answer) => value.fetched(field.read(answer), sent),
                None => value.answered(intent, finished, None),
            }
        }
        self.tidy();
    }

    pub fn failed(&mut self, intent: IntentId) {
        for field in self.fields.values_mut() {
            field.failed(intent);
        }
        self.tidy();
    }

    /// The server's conversation, fetched by a request that left at `sent`: a pending value goes where it yields.
    pub fn fetched(&mut self, server: &Conversation, sent: Clock) {
        for (field, value) in &mut self.fields {
            value.fetched(field.read(server), sent);
        }
        self.tidy();
    }

    /// The fields pending, over `conversation`.
    pub fn show(&self, conversation: &mut Conversation) {
        for (field, value) in &self.fields {
            if let Some(pending) = value.pending() {
                field.show(&pending.value, conversation);
            }
        }
    }

    /// A field no longer pending, whatever its intent: the person moved the read marker by hand since.
    pub fn drop(&mut self, field: AttendeeField) {
        self.fields.remove(&field);
    }

    /// Whether any field is still pending.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// The pending value of one field, with where its intent stands.
    pub fn pending(&self, field: AttendeeField) -> Option<&Pending<FieldValue>> {
        self.fields.get(&field).and_then(Field::pending)
    }

    fn tidy(&mut self) {
        self.fields.retain(|_, field| field.pending().is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A favourite set here on a conversation fetched at the clock's first tick, its request sent: the field, the
    /// clock and the intent.
    fn favourite_on_its_way() -> (Field<bool>, Clock, IntentId) {
        let mut clock = Clock::default();
        let mut field = Field::new(false, clock.tick());
        let intent = IntentId(1);
        field.change(true, intent);
        field.sent(intent, clock.tick());
        (field, clock, intent)
    }

    #[test]
    fn a_pending_field_is_kept_against_a_fetch_sent_before_the_intent_finished() {
        let (mut field, mut clock, intent) = favourite_on_its_way();
        // A list leaves while the favourite is on its way, and answers before the server applied it.
        let early = clock.tick();
        field.fetched(false, early);
        assert!(*field.shown(), "a fetch sent while the intent was on its way does not undo it");
        // The favourite's answer has no conversation in it (Talk's favourite answers nothing).
        field.answered(intent, clock.now(), None);
        // A list that left before the answer came, answered after it.
        field.fetched(false, early);
        assert!(*field.shown(), "the star does not go off (docs/store.md, F1)");
        assert!(!*field.server(), "the server's value is kept underneath");
    }

    #[test]
    fn a_fetch_sent_after_the_intent_finished_is_the_servers_word() {
        let (mut field, mut clock, intent) = favourite_on_its_way();
        field.answered(intent, clock.now(), None);
        assert!(*field.shown());
        // Unfavourited on another device after: the next fetch says so, and it shows.
        let later = clock.tick();
        field.fetched(false, later);
        assert!(!*field.shown());
        assert!(field.pending().is_none());
        // The intent's own answer, where it carries the field, is the server's word at once.
        let intent = IntentId(2);
        field.change(true, intent);
        field.sent(intent, clock.tick());
        field.answered(intent, clock.now(), Some(true));
        assert!(field.pending().is_none() && *field.shown());
        // A fetch that left before that answer does not take it back.
        field.fetched(false, later);
        assert!(*field.shown());
    }

    #[test]
    fn a_waiting_intent_never_yields() {
        let mut clock = Clock::default();
        let mut field = Field::new(false, clock.tick());
        let intent = IntentId(1);
        field.change(true, intent);
        for _ in 0..3 {
            field.fetched(false, clock.tick());
            assert!(*field.shown(), "waiting (offline, or behind another): no fetch ends it");
        }
        field.sent(intent, clock.tick());
        field.fetched(false, clock.tick());
        assert!(*field.shown(), "on its way: no fetch ends it either");
        for state in [IntentState::AwaitingConfirmation, IntentState::Waiting, IntentState::InFlight { sent: Clock::START }] {
            assert!(!Pending { value: true, intent, state }.yields_to(clock.tick()));
        }
        // Refused: the server's value shows again.
        field.failed(intent);
        assert!(!*field.shown());
    }

    #[test]
    fn a_newer_intent_keeps_its_value_while_the_older_ones_answer_comes() {
        let (mut field, mut clock, first) = favourite_on_its_way();
        let second = IntentId(2);
        field.change(false, second);
        field.answered(first, clock.now(), Some(true));
        assert!(!*field.shown(), "the newer one shows");
        assert!(*field.server(), "the older one's answer is the server's value underneath");
        field.failed(first);
        assert!(!*field.shown(), "the older one's failure does not drop the newer one's value");
        field.sent(second, clock.tick());
        field.answered(second, clock.now(), None);
        field.fetched(false, clock.tick());
        assert_eq!((*field.shown(), field.pending()), (false, None));
    }
}
