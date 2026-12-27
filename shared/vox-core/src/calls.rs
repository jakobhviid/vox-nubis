//! The account's own call, as the controls show it: which conversation's call this client is in, how far joining
//! has come, and the leaves the server has not confirmed yet (SPEC.md, "The window (Linux)", calls).
//!
//! One call at a time: starting another conversation's call hangs up the one this client is in. Every call gets a
//! generation, and whatever arrives for a call (joined, failed, ended, its window closed) names its generation, so
//! a result that comes after the person moved on (hung up, started again) is recognised as stale rather than
//! applied to the call that replaced it.
//!
//! The list is checked against the call, too: a list that left after this client was in the call (on the account's
//! request clock, [`crate::store::Clock`]) and says the conversation has no call means the call is over for this
//! client (a moderator ended it for everyone, which the
//! internal signaling does not tell, or this client's session was dropped).
//!
//! Hanging up is local first: the call is over for the controls at once, whatever the server says. Telling the
//! server is a leave in flight; one that fails or misses its deadline is unconfirmed, and tried again at the next
//! refresh of the conversation list for as long as that conversation still has a call. The person is told once, in
//! plain words ([`LeaveFailure`]), unless the call was over the HPB and the server could not be reached: the HPB
//! takes the session out of the call itself once its connection ends.
//!
//! Pure: the apps feed it what happened and ask it what to show. It lives in the app's call manager
//! ([`crate::store::calls::CallManager`]), which adds call waiting and Hold above it.
//!
//! Beside it, what the apps say about calls others are in: an incoming call's words ([`announce`]), the call bar's
//! count of people and whether the account is in the call on another device ([`call_count`], [`call_bar_text`]), who
//! may end a call for everyone
//! ([`can_end_for_everyone`]) and a missed call's words ([`Announcement::missed_title`]). How the call window lays
//! out its tiles is [`crate::call_layout`]'s.

use crate::store::{AccountKey, ConversationKey};
use talk_api::chat::ActorType;
use talk_api::conversations::{Conversation, ConversationType};
use crate::i18n::{fill, tr, tr_n};
use crate::store::Clock;

/// A call of this client's, told apart from the ones before and after it.
pub type Generation = u64;

/// How far this client's call has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Before joining: the person chooses how to join (the sheet before joining, with the recording's consent where
    /// the server asks it).
    BeforeJoining,
    /// Waiting for the server (the conversation's session, the signaling, the call) and for the media.
    Joining,
    /// In the call.
    InCall,
    /// Joining failed: not in the call, while the call window says why.
    Failed,
}

impl Phase {
    /// Whether the person is in the call or on the way in, so the controls offer leaving rather than starting.
    pub fn is_active(self) -> bool {
        matches!(self, Phase::BeforeJoining | Phase::Joining | Phase::InCall)
    }

    /// Whether the server may count this client in the call, so leaving must tell it. Joining counts: the
    /// server may have taken the join before the answer arrives.
    pub fn tells_server(self) -> bool {
        matches!(self, Phase::Joining | Phase::InCall)
    }
}

/// What starting a call in a conversation does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// This client is in that conversation's call (or joining it) already: its window comes forward.
    Present(Generation),
    /// A new call, with its generation. `replaces` is the call this client had (in this conversation or another)
    /// with the phase it was in: hung up, and its window closed.
    Begin { generation: Generation, replaces: Option<(ConversationKey, Generation, Phase)> },
}

/// What a conversation's call buttons show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buttons {
    /// No call: start one, if the account may.
    Start { enabled: bool },
    /// A call others are in: join it.
    Join,
    /// This client is joining: show the call, or leave (which cancels joining).
    Joining,
    /// This client is in the call: show it, or leave.
    InCall,
    /// This client's call here is on hold (call waiting's Hold & Answer, docs/store.md D56): Resume, which takes it
    /// back and holds the current call in its place, if one is up. The call manager's state
    /// ([`crate::store::calls::CallManager::buttons`]); [`CallControls`] alone never says it.
    OnHold,
}

/// A conversation's call as its row in the list marks it, and a screen reader says it at the end of the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallMark {
    /// No call.
    None,
    /// A call is on: others are in it, or this client is.
    On,
    /// This client's call there is on hold.
    OnHold,
}

impl CallMark {
    /// The mark for a conversation the list says has a call or not (`has_call`), where this client's call is on hold
    /// or not (`held`). A held call marks its row whatever the list last said: the call is this client's.
    pub fn of(has_call: bool, held: bool) -> Self {
        match (held, has_call) {
            (true, _) => CallMark::OnHold,
            (false, true) => CallMark::On,
            (false, false) => CallMark::None,
        }
    }

    /// The mark's tooltip, and what a screen reader says at the end of the row; none without a call.
    pub fn words(self) -> Option<&'static str> {
        match self {
            CallMark::None => None,
            // Translators: what a screen reader says at the end of a conversation's row while it has a call, and the
            // tooltip of the row's call mark.
            CallMark::On => Some(tr("A call is on")),
            // Translators: what a screen reader says at the end of a conversation's row while one's own call there is
            // on hold (call waiting's Hold & Answer), and the tooltip of the row's mark.
            CallMark::OnHold => Some(tr("Your call is on hold")),
        }
    }
}

/// The call bar's words over the conversation whose call this client holds, beside Resume.
pub fn on_hold_bar_text() -> &'static str {
    // Translators: the bar at the top of a conversation whose call one has put on hold (call waiting's Hold &
    // Answer): one is muted there and hears nothing of it, until Resume, the button beside it.
    tr("Your call here is on hold. You are muted and hear nothing of it.")
}

/// What the conversation list says about unconfirmed leaves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reconcile {
    /// Still a call there: tell the server again (each is in flight again).
    pub retry: Vec<Generation>,
    /// No call there any more, or no conversation: nothing is left to leave.
    pub settled: Vec<Generation>,
}

#[derive(Clone, Debug)]
struct Own {
    key: ConversationKey,
    generation: Generation,
    phase: Phase,
    /// The account's request clock when the call came up: lists that left later know of it.
    joined_at: Option<Clock>,
}

#[derive(Clone, Debug)]
struct Leave {
    key: ConversationKey,
    generation: Generation,
    /// Unconfirmed: failed or missed its deadline, and not being tried now.
    unconfirmed: bool,
    attempts: u32,
    /// The call's signaling was the HPB, which takes the session out of the call itself once its connection ends.
    over_hpb: bool,
    /// The person was told the leave did not go through.
    told: bool,
    /// The conversation's session the call was in ([`CallControls::left_behind`]): until the leave is confirmed, Talk
    /// still lists it in the call.
    session: Option<String>,
}

/// Why telling the server of a leave failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaveFailure {
    /// The server could not be reached.
    Unreachable,
    /// No answer within the deadline.
    NoAnswer,
    /// The server answered, with an error.
    Refused,
}

impl LeaveFailure {
    /// What kind of failure a request's error is.
    pub fn of(error: &talk_api::Error) -> Self {
        match error {
            talk_api::Error::Network(error) if error.is_timeout() => LeaveFailure::NoAnswer,
            talk_api::Error::Network(_) | talk_api::Error::UntrustedCertificate(_) => LeaveFailure::Unreachable,
            _ => LeaveFailure::Refused,
        }
    }

    /// What the person is told, in plain words: what happened and that it is tried again, never the request's
    /// error with its address.
    pub fn notice(self) -> &'static str {
        match self {
            // Translators: a notice after one left a call and the server could not be told yet; it is tried again.
            LeaveFailure::Unreachable => tr("Cannot reach the server to leave the call. Trying again."),
            LeaveFailure::NoAnswer => tr("The server did not answer when leaving the call. Trying again."),
            LeaveFailure::Refused => tr("The server did not take you out of the call. Trying again."),
        }
    }
}

/// The account's own call and its leaves.
#[derive(Clone, Debug, Default)]
pub struct CallControls {
    own: Option<Own>,
    last_generation: Generation,
    leaves: Vec<Leave>,
}

/// A call this client is in, put on hold by the call manager ([`CallControls::hold`]): still connected, its
/// generation kept, so what arrives for it is still told apart.
#[derive(Clone, Debug)]
pub struct Held(Own);

impl Held {
    pub fn key(&self) -> &ConversationKey {
        &self.0.key
    }

    pub fn generation(&self) -> Generation {
        self.0.generation
    }
}

impl CallControls {
    /// Starting a call in conversation `key` (the header's buttons, an incoming call's Join, a breakout room's move),
    /// whichever account it is on. `before_joining`: the person chooses how to join first
    /// ([`crate::call_basics::shows_sheet`]).
    pub fn start(&mut self, key: &ConversationKey, before_joining: bool) -> Start {
        if let Some(own) = &self.own {
            if own.key == *key && own.phase.is_active() {
                return Start::Present(own.generation);
            }
        }
        let replaces = self.own.take().map(|own| (own.key, own.generation, own.phase));
        self.last_generation += 1;
        let generation = self.last_generation;
        self.own = Some(Own { key: key.clone(), generation, phase: if before_joining { Phase::BeforeJoining } else { Phase::Joining }, joined_at: None });
        Start::Begin { generation, replaces }
    }

    fn current_mut(&mut self, generation: Generation) -> Option<&mut Own> {
        self.own.as_mut().filter(|own| own.generation == generation)
    }

    /// The person chose to join (and agreed to being recorded, where asked): joining goes on. False when that call is
    /// no longer the current one.
    pub fn ready(&mut self, generation: Generation) -> bool {
        match self.current_mut(generation) {
            Some(own) if own.phase == Phase::BeforeJoining => {
                own.phase = Phase::Joining;
                true
            }
            _ => false,
        }
    }

    /// The server took the join and the call is up, with the account's request clock reading `now`. False when the
    /// call was hung up or replaced meanwhile: the call that arrived must then be left.
    pub fn joined(&mut self, generation: Generation, now: Clock) -> bool {
        match self.current_mut(generation) {
            Some(own) if own.phase == Phase::Joining => {
                own.phase = Phase::InCall;
                own.joined_at = Some(now);
                true
            }
            _ => false,
        }
    }

    /// A list of `account`'s that left at `sent` (on that account's clock) came, saying whether a conversation has a
    /// call (`None`: not in it). When the call is on that account, the list left after this client's call came up
    /// and says that conversation has no call, the call is over here: its generation is returned, and the controls go
    /// back as [`CallControls::ended`] does. Another account's list says nothing of it: its clock is not this call's.
    pub fn list_answered(&mut self, account: &AccountKey, sent: Clock, has_call: impl Fn(&str) -> Option<bool>) -> Option<Generation> {
        let own = self.own.as_ref().filter(|own| own.phase == Phase::InCall && own.key.account == *account)?;
        if sent <= own.joined_at? || has_call(&own.key.token) != Some(false) {
            return None;
        }
        let generation = own.generation;
        self.own = None;
        Some(generation)
    }

    /// Joining failed. False when that call is no longer the current one.
    pub fn failed(&mut self, generation: Generation) -> bool {
        match self.current_mut(generation) {
            Some(own) if matches!(own.phase, Phase::BeforeJoining | Phase::Joining) => {
                own.phase = Phase::Failed;
                true
            }
            _ => false,
        }
    }

    /// The call ended without this client leaving: everyone else left, a moderator ended it for everyone, or the
    /// signaling was lost. False when that call is no longer the current one.
    pub fn ended(&mut self, generation: Generation) -> bool {
        if self.current_mut(generation).is_some() {
            self.own = None;
            return true;
        }
        false
    }

    /// The person hung up the call of this generation (its window's Hang Up or close button, Ctrl+W). It is over
    /// for the controls at once. The phase it was in says whether the server must be told
    /// ([`Phase::tells_server`]); `None` when that call is no longer the current one (already hung up, ended or
    /// replaced), so hanging up twice does nothing the second time.
    pub fn hang_up(&mut self, generation: Generation) -> Option<Phase> {
        self.current_mut(generation)?;
        self.own.take().map(|own| own.phase)
    }

    /// The person hung up the call in `key` (the header's Leave, Quit): as [`CallControls::hang_up`], for
    /// whichever generation is current there.
    pub fn hang_up_in(&mut self, key: &ConversationKey) -> Option<(Generation, Phase)> {
        let generation = self.own.as_ref().filter(|own| own.key == *key)?.generation;
        self.hang_up(generation).map(|phase| (generation, phase))
    }

    /// A leave of the call of `generation` in `key` went to the server; `over_hpb`: the call's signaling was the
    /// HPB.
    pub fn leaving(&mut self, generation: Generation, key: &ConversationKey, over_hpb: bool) {
        match self.leaves.iter_mut().find(|leave| leave.generation == generation) {
            Some(leave) => {
                leave.unconfirmed = false;
                leave.attempts += 1;
            }
            None => self.leaves.push(Leave { key: key.clone(), generation, unconfirmed: false, attempts: 1, over_hpb, told: false, session: None }),
        }
    }

    /// The conversation's session the call of `generation` was in, while its leave is not confirmed
    /// ([`CallControls::leaving`] first).
    pub fn left_behind(&mut self, generation: Generation, session: String) {
        if let Some(leave) = self.leaves.iter_mut().find(|leave| leave.generation == generation) {
            leave.session = Some(session).filter(|session| !session.is_empty());
        }
    }

    /// The sessions this client left in `key`'s call whose leave the server has not confirmed: Talk still counts
    /// them among the call's participants, so the call bar leaves them out ([`call_count`]).
    pub fn sessions_left_behind(&self, key: &ConversationKey) -> Vec<String> {
        self.leaves.iter().filter(|leave| leave.key == *key).filter_map(|leave| leave.session.clone()).collect()
    }

    /// The server confirmed the leave (or no longer knows the session, which is as good).
    pub fn left(&mut self, generation: Generation) {
        self.leaves.retain(|leave| leave.generation != generation);
    }

    /// The leave failed or missed its deadline: unconfirmed, tried again at the next refresh. Returns what to tell
    /// the person, once per leave: nothing when the server could not be reached through the HPB, which takes the
    /// session out of the call itself once its connection ends (its `bye`, or the session's expiry after 30
    /// seconds), so the server does hear it, only not from this client; the retry then finds the session gone.
    pub fn leave_failed(&mut self, generation: Generation, failure: LeaveFailure) -> Option<&'static str> {
        let leave = self.leaves.iter_mut().find(|leave| leave.generation == generation)?;
        leave.unconfirmed = true;
        if leave.told || (leave.over_hpb && failure != LeaveFailure::Refused) {
            return None;
        }
        leave.told = true;
        Some(failure.notice())
    }

    /// The leaves not yet confirmed (in flight or unconfirmed), by generation and conversation.
    pub fn pending_leaves(&self) -> Vec<(Generation, &ConversationKey)> {
        self.leaves.iter().map(|leave| (leave.generation, &leave.key)).collect()
    }

    /// At a refresh of `account`'s conversation list: `has_call` says whether a conversation has a call (`None`:
    /// not in the list). An unconfirmed leave of that account's where a call is still on is tried again (in flight
    /// once more); where there is none, or no conversation, there is nothing left to leave. Other accounts' leaves
    /// wait for their own lists.
    pub fn reconcile(&mut self, account: &AccountKey, has_call: impl Fn(&str) -> Option<bool>) -> Reconcile {
        let mut outcome = Reconcile::default();
        self.leaves.retain_mut(|leave| {
            if !leave.unconfirmed || leave.key.account != *account {
                return true;
            }
            if has_call(&leave.key.token) == Some(true) {
                leave.unconfirmed = false;
                leave.attempts += 1;
                outcome.retry.push(leave.generation);
                true
            } else {
                outcome.settled.push(leave.generation);
                false
            }
        });
        outcome
    }

    /// The call this client is in goes on hold: it is no longer the current call, and a call may start beside it
    /// without hanging it up. Only a call that is up can be held.
    pub(crate) fn hold(&mut self) -> Option<Held> {
        self.own.take_if(|own| own.phase == Phase::InCall).map(Held)
    }

    /// A held call is the current call again; the current call, which must be up or none, is given back to hold in
    /// its place. Refused (the held call given back) while a call is on its way in or failed.
    pub(crate) fn resume(&mut self, held: Held) -> Result<Option<Held>, Held> {
        if self.own.as_ref().is_some_and(|own| own.phase != Phase::InCall) {
            return Err(held);
        }
        Ok(self.own.replace(held.0).map(Held))
    }

    /// This client's call, whichever account it is on: its conversation, generation and phase.
    pub fn current(&self) -> Option<(&ConversationKey, Generation, Phase)> {
        self.own.as_ref().map(|own| (&own.key, own.generation, own.phase))
    }

    /// Whether this client is in `key`'s call or on the way in.
    pub fn in_call(&self, key: &ConversationKey) -> bool {
        self.own.as_ref().is_some_and(|own| own.key == *key && own.phase.is_active())
    }

    /// What `key`'s call buttons show: this client's own call first, then what the conversation list says
    /// (`has_call`, `can_start`).
    pub fn buttons(&self, key: &ConversationKey, has_call: bool, can_start: bool) -> Buttons {
        match self.own.as_ref().filter(|own| own.key == *key).map(|own| own.phase) {
            Some(Phase::BeforeJoining | Phase::Joining) => Buttons::Joining,
            Some(Phase::InCall) => Buttons::InCall,
            Some(Phase::Failed) | None if has_call => Buttons::Join,
            Some(Phase::Failed) | None => Buttons::Start { enabled: can_start },
        }
    }
}

/// This client's calls as one account's views ask them, by that account's tokens: the app's controls
/// ([`CallControls`], keyed by [`ConversationKey`] across accounts) seen from one account
/// (`AccountDriver::calls`). One call at a time still holds across accounts: starting a call here hangs up one on
/// another account ([`Start::Begin`]'s `replaces`), and [`AccountCalls::busy`] says a call is on anywhere.
pub struct AccountCalls<'a> {
    controls: &'a mut CallControls,
    account: AccountKey,
    /// The call on hold, on any account (the call manager's): its conversation's buttons say On Hold.
    held: Option<ConversationKey>,
}

impl<'a> AccountCalls<'a> {
    /// The controls seen from `account`, with the call manager's call on hold (`held`), if any.
    pub fn new(controls: &'a mut CallControls, account: AccountKey, held: Option<ConversationKey>) -> Self {
        Self { controls, account, held }
    }

    fn key(&self, token: &str) -> ConversationKey {
        self.account.conversation(token)
    }

    /// [`CallControls::start`] in this account's conversation `token`.
    pub fn start(&mut self, token: &str, before_joining: bool) -> Start {
        let key = self.key(token);
        self.controls.start(&key, before_joining)
    }

    pub fn ready(&mut self, generation: Generation) -> bool {
        self.controls.ready(generation)
    }

    pub fn joined(&mut self, generation: Generation, now: Clock) -> bool {
        self.controls.joined(generation, now)
    }

    pub fn failed(&mut self, generation: Generation) -> bool {
        self.controls.failed(generation)
    }

    pub fn ended(&mut self, generation: Generation) -> bool {
        self.controls.ended(generation)
    }

    pub fn hang_up(&mut self, generation: Generation) -> Option<Phase> {
        self.controls.hang_up(generation)
    }

    pub fn hang_up_in(&mut self, token: &str) -> Option<(Generation, Phase)> {
        let key = self.key(token);
        self.controls.hang_up_in(&key)
    }

    pub fn leaving(&mut self, generation: Generation, token: &str, over_hpb: bool) {
        let key = self.key(token);
        self.controls.leaving(generation, &key, over_hpb);
    }

    pub fn left_behind(&mut self, generation: Generation, session: String) {
        self.controls.left_behind(generation, session);
    }

    pub fn sessions_left_behind(&self, token: &str) -> Vec<String> {
        self.controls.sessions_left_behind(&self.key(token))
    }

    pub fn left(&mut self, generation: Generation) {
        self.controls.left(generation);
    }

    pub fn leave_failed(&mut self, generation: Generation, failure: LeaveFailure) -> Option<&'static str> {
        self.controls.leave_failed(generation, failure)
    }

    /// This client's call where it is on this account: its token, generation and phase.
    pub fn current(&self) -> Option<(&str, Generation, Phase)> {
        self.controls.current().filter(|(key, _, _)| key.account == self.account).map(|(key, generation, phase)| (key.token.as_str(), generation, phase))
    }

    /// Whether this client has a call, on any account (one call at a time across accounts).
    pub fn busy(&self) -> bool {
        self.controls.current().is_some()
    }

    pub fn in_call(&self, token: &str) -> bool {
        self.controls.in_call(&self.key(token))
    }

    /// [`crate::store::calls::CallManager::buttons`] for this account's conversation `token`: On Hold where the call
    /// on hold is there, else the controls' own.
    pub fn buttons(&self, token: &str, has_call: bool, can_start: bool) -> Buttons {
        let key = self.key(token);
        if self.held.as_ref() == Some(&key) {
            return Buttons::OnHold;
        }
        self.controls.buttons(&key, has_call, can_start)
    }

    /// Whether the call on hold is in this account's conversation `token`.
    pub fn holds(&self, token: &str) -> bool {
        self.held.as_ref() == Some(&self.key(token))
    }
}

/// How an incoming call is announced: in the notification and in the window's own dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announcement {
    /// Who started it, where the conversation's last message says (its `call_started` message): their user id, if
    /// they are a user of the server (for their picture), and their name.
    pub caller: Option<(Option<String>, String)>,
    /// The dialog's heading and the notification's title in a one-to-one: "Bob is calling"; in a group, "Bob
    /// started a call", or "A call has started" when nobody is named.
    pub heading: String,
    /// The group conversation it is in; none in a one-to-one, where the caller is the conversation.
    pub conversation: Option<String>,
    /// The conversation's name: in a one-to-one, the other person's.
    pub partner: String,
}

impl Announcement {
    /// The notification's title: who is calling in a one-to-one, the conversation in a group.
    pub fn notification_title(&self) -> String {
        match &self.conversation {
            // Translators: the title of a notification of a call starting in a group conversation. {name} is the
            // conversation's name.
            Some(name) => fill(tr("Call in {name}"), &[("name", name)]),
            None => self.heading.clone(),
        }
    }

    /// The notification's body: in a group, who started it.
    pub fn notification_body(&self) -> Option<String> {
        self.conversation.as_ref().map(|_| format!("{}.", self.heading))
    }

    /// The missed call's notification title: who called in a one-to-one, the conversation in a group.
    pub fn missed_title(&self) -> String {
        match &self.conversation {
            // Translators: the title of a notification of a call nobody answered. {name} is a group conversation's
            // name, and in the second text a person's.
            Some(name) => fill(tr("Missed call in {name}"), &[("name", name)]),
            None => fill(tr("Missed call from {name}"), &[("name", &self.partner)]),
        }
    }

    /// The missed call's notification body: when it rang (`clock`, the time of day as the desktop shows it), and in
    /// a group who started it.
    pub fn missed_body(&self, clock: &str) -> String {
        match (&self.conversation, &self.caller) {
            // Translators: the body of a missed call's notification. {name} is who started the call, {clock} the time
            // of day it rang (14:05).
            (Some(_), Some((_, name))) => fill(tr("{name} started it at {clock}"), &[("name", name), ("clock", &clock)]),
            _ => fill(tr("At {clock}"), &[("clock", &clock)]),
        }
    }

    /// The words of the buttons, the way the call came: a person calling is answered or declined, as a phone call is;
    /// a group's call goes on without one, so it is joined or dismissed. Each pair is (join, join with video, not now).
    pub fn buttons(&self) -> (&'static str, &'static str, &'static str) {
        match self.conversation {
            // Translators: the buttons of an incoming call from one person, as a phone call is answered.
            None => (tr("Answer"), tr("Answer with Video"), tr("Decline")),
            // Translators: the buttons of a call that started in a group: Dismiss stops the ringing without joining.
            Some(_) => (tr("Join"), tr("Join with Video"), tr("Dismiss")),
        }
    }

    /// The words of a waiting call's button (call waiting, during another call: `store::calls::RingLook::Waiting`),
    /// the way the call came, as [`Announcement::buttons`]: a person's is answered or declined, a group's joined or
    /// dismissed.
    pub fn waiting_button(&self, offer: crate::store::calls::WaitingOffer) -> &'static str {
        use crate::store::calls::WaitingOffer;
        match (offer, self.conversation.is_some()) {
            // Translators: a button of a call that rings during another call: the call one is in is hung up, and this
            // one answered.
            (WaitingOffer::AnswerEnding, false) => tr("End & Answer"),
            // Translators: a button of a call that rings during another call: the call one is in is put on hold (one
            // is muted there, and hears nothing of it), and this one answered.
            (WaitingOffer::AnswerHolding, false) => tr("Hold & Answer"),
            // Translators: as "End & Answer", for a call that started in a group conversation, which one joins.
            (WaitingOffer::AnswerEnding, true) => tr("End & Join"),
            // Translators: as "Hold & Answer", for a call that started in a group conversation, which one joins.
            (WaitingOffer::AnswerHolding, true) => tr("Hold & Join"),
            (WaitingOffer::Decline, _) => self.buttons().2,
        }
    }
}

/// The dialog's and the panel's title for a call that rings during another call (call waiting).
pub fn waiting_title() -> &'static str {
    // Translators: the title of the dialog or panel of a call that rings while one is in another call.
    tr("Call Waiting")
}

/// The call window's line while another call is on hold: "On hold: Design review", beside Resume.
pub fn on_hold_line(name: &str) -> String {
    // Translators: a line in the call window naming the call on hold. {name} is its conversation's name.
    fill(tr("On hold: {name}"), &[("name", &name)])
}

/// The call window's subtitle of the call on hold, shown while no other call is current.
pub fn on_hold_subtitle() -> &'static str {
    // Translators: the subtitle of a call's window while that call is on hold.
    tr("On Hold")
}

/// The button that takes the call on hold back (and holds the current one, if any).
pub fn resume_label() -> &'static str {
    // Translators: the button that takes a call on hold back.
    tr("Resume")
}

/// How a call starting in `conversation` is announced.
pub fn announce(conversation: &Conversation) -> Announcement {
    let caller = conversation
        .last_message
        .as_ref()
        .filter(|message| message.system_message == "call_started" && !message.actor_display_name.is_empty())
        .map(|message| ((message.actor_type == ActorType::Users).then(|| message.actor_id.clone()), message.actor_display_name.clone()));
    if matches!(conversation.kind, ConversationType::OneToOne | ConversationType::FormerOneToOne) {
        // Translators: the heading of an incoming call from one person. {name} is their name.
        return Announcement { caller, heading: fill(tr("{name} is calling"), &[("name", &conversation.display_name)]), conversation: None, partner: conversation.display_name.clone() };
    }
    let heading = match &caller {
        // Translators: the heading of a call that started in a group conversation. {name} is who started it.
        Some((_, name)) => fill(tr("{name} started a call"), &[("name", name)]),
        None => tr("A call has started").to_string(),
    };
    Announcement { caller, heading, conversation: Some(conversation.display_name.clone()), partner: conversation.display_name.clone() }
}

/// How many people are in a call, from its sessions' actors (`actor_type`, `actor_id`): one person on two devices
/// counts once.
pub fn people_in_call<'a>(actors: impl IntoIterator<Item = (&'a str, &'a str)>) -> usize {
    actors.into_iter().collect::<std::collections::HashSet<_>>().len()
}

/// A call this client is not in, as the call bar shows it ([`call_count`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallCount {
    /// How many people are in it, the account not counted.
    pub people: usize,
    /// The account is in it on another device (a session of its own that this client did not leave behind). Which
    /// device is never known: Talk's sessions name none.
    pub elsewhere: bool,
    /// Nobody is in it but sessions this client left behind: the bar hides, as Join would be into a call of nobody
    /// else.
    pub only_left_behind: bool,
}

/// A call's participants as the call bar counts them, for the account `own_user`: the people in it but the account,
/// whether the account is in it on another device, and whether only sessions this client left behind
/// ([`CallControls::sessions_left_behind`]) are. A leave the server did not confirm (offline, a server error) leaves
/// this client's session in Talk's list until it times out or a later leave goes through; it is neither counted nor
/// "another device".
pub fn call_count(peers: &[talk_api::signaling::CallPeer], left_behind: &[String], own: &crate::store::identities::Own) -> CallCount {
    let (left, others): (Vec<_>, Vec<_>) = peers.iter().partition(|peer| left_behind.contains(&peer.session_id));
    let is_account = |peer: &&talk_api::signaling::CallPeer| own.is_account_actor(&peer.actor_type, &peer.actor_id);
    let elsewhere = others.iter().any(is_account);
    let people = people_in_call(others.iter().filter(|peer| !is_account(peer)).map(|peer| (peer.actor_type.as_str(), peer.actor_id.as_str())));
    CallCount { people, elsewhere, only_left_behind: !left.is_empty() && others.is_empty() }
}

/// What the call bar says of a call this client is not in: "Call in progress", with how many are in it once known
/// (`people`); "You're in this call on another device" where the account is (`elsewhere`), with how many others.
pub fn call_bar_text(people: Option<usize>, elsewhere: bool) -> String {
    match (people, elsewhere) {
        // Translators: the bar above a conversation whose call the account is in on another device (a phone, the web).
        (None | Some(0), true) => tr("You're in this call on another device").to_string(),
        // Translators: the bar above a conversation whose call the account is in on another device, with how many
        // others are in it.
        (Some(count), true) => fill(
            tr_n("You're in this call on another device, with {count} other", "You're in this call on another device, with {count} others", count as u64),
            &[("count", &count)],
        ),
        // Translators: the bar above a conversation whose call one is not in.
        (None | Some(0), false) => tr("Call in progress").to_string(),
        // Translators: the bar above a conversation whose call one is not in, with how many people are in it.
        (Some(count), false) => fill(tr_n("Call in progress · {count} person", "Call in progress · {count} people", count as u64), &[("count", &count)]),
    }
}

/// The call bar's button: "Join", or "Join Here" where the account is in the call on another device (a second
/// session; that one stays in the call, as Talk offers no way to move it).
pub fn call_bar_join(elsewhere: bool) -> String {
    if elsewhere {
        // Translators: the call bar's button where the account is in the call on another device: join it on this one
        // too.
        tr("Join Here").to_string()
    } else {
        // Translators: the button on the bar above a conversation whose call runs: join it.
        tr("Join").to_string()
    }
}

/// Whether the account may end the conversation's call for everyone: a moderator, in a group or public
/// conversation (in a one-to-one both are owners, and leaving is what ending would be).
pub fn can_end_for_everyone(conversation: &Conversation) -> bool {
    conversation.participant_type.is_moderator() && matches!(conversation.kind, ConversationType::Group | ConversationType::Public)
}

/// Whether joining the conversation's call asks the person to agree to its recording: the server asks for consent
/// (`config => call => recording-consent`), for every call or for this conversation (ARCHITECTURE.md, "Calls").
pub fn needs_consent(talk: &talk_api::capabilities::TalkCapabilities, conversation: &Conversation) -> bool {
    let setting = talk.config.pointer("/call/recording-consent").and_then(|value| value.as_u64()).unwrap_or(0);
    talk.has("recording-consent") && conversation.needs_recording_consent(setting)
}

/// What a call's window says when the call ended without this client leaving, from `vox_call`'s reason
/// (`CallEvent::Ended`): a moderator ended it for everyone, the connection to it was lost, or it ended.
pub fn ended_words(reason: &str) -> &'static str {
    if reason == "ended for everyone" {
        // Translators: in a call's window after the call ended without one leaving it.
        tr("A moderator ended the call for everyone")
    } else if reason.starts_with("signaling") {
        tr("The connection to the call was lost")
    } else {
        tr("The call ended")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_call_ended_without_leaving_says_why() {
        assert_eq!(ended_words("ended for everyone"), "A moderator ended the call for everyone");
        assert_eq!(ended_words("signaling: the connection closed"), "The connection to the call was lost");
        assert_eq!(ended_words("the session was lost"), "The call ended");
    }

    use super::*;

    fn account() -> AccountKey {
        AccountKey::from_kept("ann@cloud.example.com")
    }

    fn key(token: &str) -> ConversationKey {
        account().conversation(token)
    }

    fn conversation(kind: u8, participant_type: u8, last_message: serde_json::Value) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": "t", "type": kind, "displayName": "Design review", "participantType": participant_type,
            "lastActivity": 1, "lastMessage": last_message
        }))
        .unwrap()
    }

    fn message(system: &str) -> serde_json::Value {
        serde_json::json!({
            "id": 5, "token": "t", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "timestamp": 1,
            "message": "{actor} started a call", "messageParameters": {}, "systemMessage": system, "messageType": "system"
        })
    }

    #[test]
    fn an_incoming_call_names_its_caller() {
        let group = announce(&conversation(2, 3, message("call_started")));
        assert_eq!(group.caller, Some((Some("bob".to_string()), "Bob".to_string())));
        assert_eq!(group.heading, "Bob started a call");
        assert_eq!(group.notification_title(), "Call in Design review");
        assert_eq!(group.notification_body().as_deref(), Some("Bob started a call."));
        // The last message is something else: nobody is named.
        let unnamed = announce(&conversation(3, 3, message("user_added")));
        assert_eq!(unnamed.caller, None);
        assert_eq!(unnamed.heading, "A call has started");
        assert_eq!(unnamed.conversation.as_deref(), Some("Design review"));
        // A one-to-one is the caller.
        let direct = announce(&conversation(1, 1, message("call_started")));
        assert_eq!(direct.notification_title(), "Design review is calling");
        assert_eq!(direct.notification_body(), None);
        assert_eq!(direct.conversation, None);
        assert_eq!(direct.buttons(), ("Answer", "Answer with Video", "Decline"), "a person calling");
        assert_eq!(group.buttons(), ("Join", "Join with Video", "Dismiss"), "a group's call goes on without one");
    }

    #[test]
    fn the_call_bar_counts_people_not_sessions() {
        let actors = [("users", "bob"), ("users", "bob"), ("users", "carol"), ("guests", "bob")];
        assert_eq!(people_in_call(actors), 3);
        assert_eq!(call_bar_text(None, false), "Call in progress");
        assert_eq!(call_bar_text(Some(1), false), "Call in progress · 1 person");
        assert_eq!(call_bar_text(Some(3), false), "Call in progress · 3 people");
    }

    #[test]
    fn only_moderators_of_groups_end_a_call_for_everyone() {
        let none = serde_json::Value::Null;
        assert!(can_end_for_everyone(&conversation(2, 1, none.clone())));
        assert!(can_end_for_everyone(&conversation(3, 2, none.clone())));
        assert!(!can_end_for_everyone(&conversation(2, 3, none.clone())));
        assert!(!can_end_for_everyone(&conversation(1, 1, none)));
    }

    fn begin(controls: &mut CallControls, token: &str) -> Generation {
        match controls.start(&key(token), false) {
            Start::Begin { generation, .. } => generation,
            other => panic!("expected a new call, got {other:?}"),
        }
    }

    #[test]
    fn a_call_starts_joins_and_is_hung_up() {
        let mut controls = CallControls::default();
        assert_eq!(controls.buttons(&key("a"), false, true), Buttons::Start { enabled: true });
        let generation = begin(&mut controls, "a");
        assert_eq!(controls.buttons(&key("a"), false, true), Buttons::Joining);
        assert!(controls.in_call(&key("a")));
        assert!(controls.joined(generation, Clock::START));
        // The list says there is a call now (this client's): still in it, not Join.
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::InCall);
        assert_eq!(controls.hang_up(generation), Some(Phase::InCall));
        assert!(!controls.in_call(&key("a")));
        // Others are still in it: Join, at once, before the server confirms the leave.
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::Join);
        assert_eq!(controls.buttons(&key("a"), false, true), Buttons::Start { enabled: true });
    }

    #[test]
    fn starting_again_brings_the_call_forward() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        // Pressed twice quickly, or Join on the notification while joining from the header.
        assert_eq!(controls.start(&key("a"), false), Start::Present(generation));
        assert!(controls.joined(generation, Clock::START));
        assert_eq!(controls.start(&key("a"), false), Start::Present(generation));
    }

    #[test]
    fn another_conversations_call_hangs_up_this_one() {
        let mut controls = CallControls::default();
        let first = begin(&mut controls, "a");
        assert!(controls.joined(first, Clock::START));
        match controls.start(&key("b"), false) {
            Start::Begin { generation, replaces } => {
                assert_ne!(generation, first);
                assert_eq!(replaces, Some((key("a"), first, Phase::InCall)));
            }
            other => panic!("expected a new call, got {other:?}"),
        }
        assert!(!controls.in_call(&key("a")));
        assert!(controls.in_call(&key("b")));
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::Join);
        // The first call's window closing afterwards changes nothing.
        assert_eq!(controls.hang_up(first), None);
        assert!(controls.in_call(&key("b")));
    }

    #[test]
    fn a_join_that_answers_after_hanging_up_is_stale() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        // Closed while waiting for the server: the server may have the join, so it is told.
        assert_eq!(controls.hang_up(generation), Some(Phase::Joining));
        assert!(Phase::Joining.tells_server());
        assert!(!controls.joined(generation, Clock::START));
        assert!(!controls.failed(generation));
        assert_eq!(controls.buttons(&key("a"), false, true), Buttons::Start { enabled: true });
    }

    #[test]
    fn a_join_that_answers_after_starting_again_is_stale() {
        let mut controls = CallControls::default();
        let old = begin(&mut controls, "a");
        assert_eq!(controls.hang_up(old), Some(Phase::Joining));
        let new = begin(&mut controls, "a");
        // The first join's answer comes last: it does not make the new one in the call.
        assert!(!controls.joined(old, Clock::START));
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::Joining);
        assert!(controls.joined(new, Clock::START));
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::InCall);
    }

    #[test]
    fn a_failed_join_is_not_a_call() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        assert!(controls.failed(generation));
        assert!(!controls.in_call(&key("a")));
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::Join);
        // Starting again replaces the failed one, whose window closes; nothing to tell the server.
        match controls.start(&key("a"), false) {
            Start::Begin { replaces: Some((_, replaced, Phase::Failed)), .. } => assert_eq!(replaced, generation),
            other => panic!("expected the failed call replaced, got {other:?}"),
        }
        assert!(!Phase::Failed.tells_server());
    }

    #[test]
    fn the_choices_come_before_joining() {
        let mut controls = CallControls::default();
        let generation = match controls.start(&key("a"), true) {
            Start::Begin { generation, .. } => generation,
            other => panic!("{other:?}"),
        };
        assert_eq!(controls.current(), Some((&key("a"), generation, Phase::BeforeJoining)));
        assert_eq!(controls.buttons(&key("a"), false, true), Buttons::Joining);
        // Not joined before choosing to join.
        assert!(!controls.joined(generation, Clock::START));
        assert!(controls.ready(generation));
        assert!(controls.joined(generation, Clock::START));
        // Cancelling instead tells the server nothing.
        let mut controls = CallControls::default();
        let generation = match controls.start(&key("a"), true) {
            Start::Begin { generation, .. } => generation,
            other => panic!("{other:?}"),
        };
        assert_eq!(controls.hang_up(generation).map(Phase::tells_server), Some(false));
    }

    #[test]
    fn ended_by_others_frees_the_buttons_and_closing_after_is_nothing() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        assert!(controls.joined(generation, Clock::START));
        assert!(controls.ended(generation));
        assert_eq!(controls.buttons(&key("a"), false, true), Buttons::Start { enabled: true });
        // The window closes a moment later: no second hang-up, no leave.
        assert_eq!(controls.hang_up(generation), None);
        assert!(!controls.ended(generation));
    }

    #[test]
    fn the_header_hangs_up_whatever_call_is_current() {
        let mut controls = CallControls::default();
        assert_eq!(controls.hang_up_in(&key("a")), None);
        let generation = begin(&mut controls, "a");
        assert_eq!(controls.hang_up_in(&key("b")), None);
        assert_eq!(controls.hang_up_in(&key("a")), Some((generation, Phase::Joining)));
        assert_eq!(controls.hang_up_in(&key("a")), None);
    }

    #[test]
    fn a_leave_the_server_never_confirmed_is_tried_again_while_the_call_is_on() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        assert!(controls.joined(generation, Clock::START));
        assert_eq!(controls.hang_up(generation), Some(Phase::InCall));
        controls.leaving(generation, &key("a"), false);
        // In flight: a refresh leaves it alone.
        assert_eq!(controls.reconcile(&account(), |_| Some(true)), Reconcile::default());
        assert!(controls.leave_failed(generation, LeaveFailure::Unreachable).is_some());
        assert_eq!(controls.pending_leaves(), vec![(generation, &key("a"))]);
        let outcome = controls.reconcile(&account(), |_| Some(true));
        assert_eq!(outcome.retry, vec![generation]);
        // Tried again, it is in flight, not retried twice.
        assert_eq!(controls.reconcile(&account(), |_| Some(true)), Reconcile::default());
        assert_eq!(controls.leave_failed(generation, LeaveFailure::Unreachable), None);
        controls.leaving(generation, &key("a"), false);
        controls.left(generation);
        assert!(controls.pending_leaves().is_empty());
    }

    #[test]
    fn the_session_of_an_unconfirmed_leave_is_left_out_of_the_count() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        assert!(controls.joined(generation, Clock::START));
        assert_eq!(controls.hang_up(generation), Some(Phase::InCall));
        controls.leaving(generation, &key("a"), false);
        controls.left_behind(generation, "own".into());
        controls.leave_failed(generation, LeaveFailure::Unreachable);
        assert_eq!(controls.sessions_left_behind(&key("a")), vec!["own".to_string()]);
        assert!(controls.sessions_left_behind(&key("b")).is_empty());
        let peer = |session: &str, user: &str| -> talk_api::signaling::CallPeer {
            serde_json::from_value(serde_json::json!({ "actorType": "users", "actorId": user, "sessionId": session })).unwrap()
        };
        let left = controls.sessions_left_behind(&key("a"));
        let only_left_behind = CallCount { people: 0, elsewhere: false, only_left_behind: true };
        assert_eq!(call_count(&[peer("own", "alice")], &left, &crate::store::identities::Own::user("alice")), only_left_behind, "only oneself, left behind");
        assert_eq!(call_count(&[peer("own", "alice"), peer("b", "bob")], &left, &crate::store::identities::Own::user("alice")), CallCount { people: 1, ..Default::default() }, "the session left behind is not another device");
        assert_eq!(call_count(&[peer("b", "bob")], &left, &crate::store::identities::Own::user("alice")), CallCount { people: 1, ..Default::default() });
        controls.left(generation);
        assert!(controls.sessions_left_behind(&key("a")).is_empty(), "confirmed: nothing left behind");
    }

    #[test]
    fn the_call_bar_says_the_account_is_in_it_elsewhere() {
        let peer = |session: &str, user: &str| -> talk_api::signaling::CallPeer {
            serde_json::from_value(serde_json::json!({ "actorType": "users", "actorId": user, "sessionId": session })).unwrap()
        };
        let phone_and_bob = call_count(&[peer("phone", "alice"), peer("web", "alice"), peer("b", "bob")], &[], &crate::store::identities::Own::user("alice"));
        assert_eq!(phone_and_bob, CallCount { people: 1, elsewhere: true, only_left_behind: false }, "the account is not counted, however many devices");
        assert_eq!(call_bar_text(Some(phone_and_bob.people), phone_and_bob.elsewhere), "You're in this call on another device, with 1 other");
        assert_eq!(call_bar_text(Some(2), true), "You're in this call on another device, with 2 others");
        let alone = call_count(&[peer("phone", "alice")], &[], &crate::store::identities::Own::user("alice"));
        assert_eq!(alone, CallCount { people: 0, elsewhere: true, only_left_behind: false }, "a call of the account's alone still shows");
        assert_eq!(call_bar_text(Some(alone.people), alone.elsewhere), "You're in this call on another device");
        assert_eq!(call_bar_text(None, true), "You're in this call on another device");
        assert_eq!((call_bar_join(true), call_bar_join(false)), ("Join Here".to_string(), "Join".to_string()));
        // Another user of the same id on another server, or a guest, is not the account.
        let guest: talk_api::signaling::CallPeer = serde_json::from_value(serde_json::json!({ "actorType": "guests", "actorId": "alice", "sessionId": "g" })).unwrap();
        assert!(!call_count(&[guest], &[], &crate::store::identities::Own::user("alice")).elsewhere);
    }

    #[test]
    fn an_unconfirmed_leave_settles_once_the_call_is_over() {
        let mut controls = CallControls::default();
        for token in ["a", "b"] {
            let generation = begin(&mut controls, token);
            assert!(controls.joined(generation, Clock::START));
            assert_eq!(controls.hang_up(generation), Some(Phase::InCall));
            controls.leaving(generation, &key(token), false);
            controls.leave_failed(generation, LeaveFailure::NoAnswer);
        }
        // "a" has no call any more, "b" is gone from the list.
        let outcome = controls.reconcile(&account(), |token| (token == "a").then_some(false));
        assert_eq!(outcome.settled.len(), 2);
        assert!(outcome.retry.is_empty());
        assert!(controls.pending_leaves().is_empty());
    }

    #[test]
    fn a_new_call_while_the_last_leave_is_pending() {
        let mut controls = CallControls::default();
        let old = begin(&mut controls, "a");
        assert!(controls.joined(old, Clock::START));
        assert_eq!(controls.hang_up(old), Some(Phase::InCall));
        controls.leaving(old, &key("a"), false);
        let new = begin(&mut controls, "a");
        assert!(controls.joined(new, Clock::START));
        // The old leave's outcome touches only the old call.
        controls.leave_failed(old, LeaveFailure::Refused);
        assert_eq!(controls.buttons(&key("a"), true, true), Buttons::InCall);
        controls.left(old);
        assert_eq!(controls.current(), Some((&key("a"), new, Phase::InCall)));
    }

    #[test]
    fn a_list_asked_for_after_joining_that_has_no_call_ends_it() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        let mut clock = Clock::START;
        let before = clock.tick();
        assert!(controls.joined(generation, clock.now()));
        // Asked for before the join came through: it cannot know of the call.
        assert_eq!(controls.list_answered(&account(), before, |_| Some(false)), None);
        assert!(controls.in_call(&key("a")));
        let after = clock.tick();
        // A call on, or the conversation not in the list: nothing changes.
        assert_eq!(controls.list_answered(&account(), after, |_| Some(true)), None);
        assert_eq!(controls.list_answered(&account(), after, |_| None), None);
        // No call any more (ended for everyone, without the signaling saying so).
        assert_eq!(controls.list_answered(&account(), after, |_| Some(false)), Some(generation));
        assert!(!controls.in_call(&key("a")));
        assert_eq!(controls.hang_up(generation), None);
    }

    #[test]
    fn a_list_does_not_end_a_call_still_joining() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        let list = Clock::START;
        assert_eq!(controls.list_answered(&account(), list, |_| Some(false)), None);
        assert!(controls.joined(generation, list));
        assert_eq!(controls.list_answered(&account(), list, |_| Some(false)), None);
    }

    #[test]
    fn a_failed_leave_is_told_in_plain_words_once() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        assert!(controls.joined(generation, Clock::START));
        assert_eq!(controls.hang_up(generation), Some(Phase::InCall));
        controls.leaving(generation, &key("a"), false);
        let notice = controls.leave_failed(generation, LeaveFailure::Unreachable).expect("told");
        assert!(!notice.contains("http") && notice.ends_with("Trying again."));
        // Tried again and failed again: told once only.
        controls.leaving(generation, &key("a"), false);
        assert_eq!(controls.leave_failed(generation, LeaveFailure::NoAnswer), None);
    }

    #[test]
    fn through_the_hpb_an_unreachable_server_is_not_a_ghost() {
        let mut controls = CallControls::default();
        let generation = begin(&mut controls, "a");
        assert!(controls.joined(generation, Clock::START));
        assert_eq!(controls.hang_up(generation), Some(Phase::InCall));
        controls.leaving(generation, &key("a"), true);
        // The HPB takes the session out itself: nothing to tell, and the leave is still tried again.
        assert_eq!(controls.leave_failed(generation, LeaveFailure::Unreachable), None);
        assert_eq!(controls.reconcile(&account(), |_| Some(true)).retry, vec![generation]);
        assert_eq!(controls.leave_failed(generation, LeaveFailure::NoAnswer), None);
        // The server answering with a refusal is told.
        assert!(controls.reconcile(&account(), |_| Some(true)).retry.contains(&generation));
        assert!(controls.leave_failed(generation, LeaveFailure::Refused).is_some());
    }

    #[test]
    fn a_missed_call_says_when() {
        let direct = announce(&conversation(1, 1, message("call_started")));
        assert_eq!(direct.missed_title(), "Missed call from Design review");
        assert_eq!(direct.missed_body("14:05"), "At 14:05");
        let group = announce(&conversation(2, 3, message("call_started")));
        assert_eq!(group.missed_title(), "Missed call in Design review");
        assert_eq!(group.missed_body("2:05 PM"), "Bob started it at 2:05 PM");
        let unnamed = announce(&conversation(2, 3, message("user_added")));
        assert_eq!(unnamed.missed_body("14:05"), "At 14:05");
    }

    #[test]
    fn starting_needs_the_permission_but_joining_does_not() {
        let controls = CallControls::default();
        assert_eq!(controls.buttons(&key("a"), false, false), Buttons::Start { enabled: false });
        assert_eq!(controls.buttons(&key("a"), true, false), Buttons::Join);
    }
}
