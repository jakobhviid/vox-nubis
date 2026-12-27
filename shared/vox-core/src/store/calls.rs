//! Rings and missed calls as the store keeps them (docs/store.md, 8.2 and 8.3): each conversation's ring for its
//! current call, in one state from noticed to over, which the account's driver feeds and the apps draw. Pure: the
//! driver gives it each list and the server's answers; whether a call may ring at all is [`crate::ringing`]'s gate.
//!
//! **Rules.**
//! - A call may ring when a conversation's call starts, after the first list (what was on before the app ran does not
//!   ring), also when one call ended and the next began between two lists (its start time differs). Archived
//!   conversations ring too. A new call is checked before it rings ([`RingChange::Check`], then [`Rings::checked`]).
//! - A ring stops when the call is answered or declined here, when the server says to stop (the account joined on
//!   another device) or that the call was missed, after [`RING_SECONDS`], or when the call ends. Declining is this
//!   device's: Talk has no state for it, so the account's other devices ring on.
//! - A call that ends while it rings, or that the server calls missed, is a missed call. So is a ring that rings out,
//!   but its call goes on and can still be joined: when that call ends, it is a missed call like the others.
//! - A ring leaves [`RingState::Ringing`] once, by whichever path comes first, and what shows it goes then: nothing
//!   else stops it.
//!
//! Above the accounts, in the app's store ([`crate::store::app::AppStore`]), the [`CallManager`]: this client's call
//! (one at a time, [`CallControls`]) and its leaves, how a ring shows during a call (call waiting) and Hold.

use crate::calls::{announce, AccountCalls, Announcement, CallControls, Generation, Held, Phase, Start};
use crate::ringing::{listed_start, ring_decision, Quiet};
use crate::sounds::RING_SECONDS;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use talk_api::conversations::Conversation;
use talk_api::ringing::Ringing;
use talk_api::Client;
use super::keys::{AccountKey, ConversationKey};

/// What changed for the calls that ring.
#[derive(Clone, Debug)]
pub enum RingChange {
    /// A call started in this conversation and passed what the list can tell ([`ring_decision`]): check it with the
    /// chat and the server, then give the answers to [`Rings::checked`].
    Check { conversation: Box<Conversation> },
    /// A call started in this conversation and passed the check: announce it, and ring.
    Ring { conversation: Box<Conversation> },
    /// The conversation's call is over: its announcement goes. `missed`: it rang out here and went on; told as a
    /// missed call one could join, it is now a missed call like the others.
    Over { token: String, missed: Option<Missed> },
    /// The ring stopped, and why.
    Stopped { token: String, why: RingEnd },
}

/// Why a ring stopped by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingEnd {
    /// It rang for [`RING_SECONDS`] and nobody answered: a missed call, which can still be joined while the call goes
    /// on ([`RingChange::Over`] tells when it ends).
    RangOut(Missed),
    /// The server said to stop: the account answered on another device. What shows it goes.
    Elsewhere,
    /// The call ended while it rang, or the server calls it missed: it is shown as missed.
    Missed(Missed),
}

/// A missed call, as it was announced: who called, and when it rang (seconds since the epoch), for
/// [`Announcement::missed_body`] in the platform's clock format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missed {
    pub announcement: Announcement,
    pub rang_at: i64,
}

/// Where a conversation's ring for its current call is (docs/store.md, 8.2). One per conversation: a new call there
/// starts it again.
#[derive(Clone, Debug)]
pub enum RingState {
    /// Being checked before it rings, from when it would ring (seconds since the epoch).
    Checking { rang_at: i64 },
    /// Held back (the gate, or this client's own call): it never rings, nor is it a missed call.
    Withheld(Quiet),
    /// Ringing since `started`, as it would be missed, for the conversation as the check had it; `number` tells this
    /// ring from one before it in the conversation (rung again), for what the apps were given ([`CallsFeed`]).
    Ringing { started: Instant, missed: Missed, conversation: Box<Conversation>, number: u64 },
    /// Answered, declined or dismissed here.
    StoppedHere,
    /// Answered on another device: the server said stop.
    Elsewhere,
    /// Rang out here, unanswered, while its call goes on: a missed call one can join.
    RangOut(Missed),
    /// Missed (the call ended while it rang, or the server said so), or a rang-out missed call done with (joined here,
    /// or opened from its notification): its call's end says nothing more.
    Done,
}

/// Where rings come from (docs/store.md, 8.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// The conversation list's calls (`hasCall`), each new one through the gate: where the server has no
    /// notifications app, or its list cannot be read.
    #[default]
    List,
    /// The server's call notifications ([`crate::store::notifications::InboxChanges::rings`]), as Talk's own clients
    /// ring: Talk's rules (`silentFor`, the lobby, the call's starter, a moderator's ring again) come with them. The
    /// list still ends rings.
    Notifications,
}

/// A conversation's ring: the call it is for, by its start (seconds since the epoch, as the server's clock says), and
/// where it is.
#[derive(Clone, Debug)]
struct Ring {
    call: i64,
    state: RingState,
}

/// How far apart two starts may be and still be the one call: Talk stamps a call's start and its notification in the
/// same second or the next.
const SAME_CALL: i64 = 2;

/// The rings of an account's conversations.
#[derive(Clone, Debug, Default)]
pub struct Rings {
    source: Source,
    /// Conversations known, with the start time of their call where they have one, so a call is announced once.
    known: HashMap<String, Option<i64>>,
    /// Each conversation's ring for its current call, where it has had one.
    rings: HashMap<String, Ring>,
    /// The last ring's number ([`RingState::Ringing`]).
    numbered: u64,
}

impl Rings {
    fn state(&self, token: &str) -> Option<&RingState> {
        self.rings.get(token).map(|ring| &ring.state)
    }

    /// Moves the ring in `token` on to `state`, for the call it is for.
    fn set(&mut self, token: &str, state: RingState) {
        if let Some(ring) = self.rings.get_mut(token) {
            ring.state = state;
        }
    }

    /// Where rings come from now: the driver says so before each list, by the server's capabilities and whether its
    /// notifications list answers.
    pub fn set_source(&mut self, source: Source) {
        self.source = source;
    }

    pub fn source(&self) -> Source {
        self.source
    }

    /// A list came: what is checked before it rings, and what stops ringing. `own_user`: the account's user id;
    /// `calling`: the conversation whose call this client is in. `rang_at` (seconds since the epoch) is when. Where
    /// rings come from the call notifications ([`Source::Notifications`]), a new call in the list is only known: its
    /// notification rings it.
    pub fn list<'a>(&mut self, conversations: impl IntoIterator<Item = &'a Conversation>, own: &crate::store::identities::Own, calling: Option<&str>, rang_at: i64) -> Vec<RingChange> {
        let first = self.known.is_empty();
        let mut changes = Vec::new();
        for conversation in conversations {
            let token = &conversation.token;
            let call = conversation.has_call.then_some(conversation.call_start_time);
            let before = self.known.insert(token.clone(), call).flatten();
            let next_call = !first && call.is_some() && before.is_some() && call != before;
            if next_call {
                // One call ended and the next began between two lists: the first is over.
                changes.extend(self.over(token, before));
            }
            let was = before.is_some() && !next_call;
            if !conversation.has_call {
                if was {
                    changes.extend(self.over(token, before));
                }
                continue;
            }
            if first || was || self.source == Source::Notifications {
                continue;
            }
            // Held back (the gate, or this client's own call): known, so it never rings nor is missed later.
            let quiet = if calling == Some(token.as_str()) { Err(Quiet::InCallHere) } else { ring_decision(conversation, own, listed_start(conversation), None, false) };
            let state = match quiet {
                Err(quiet) => RingState::Withheld(quiet),
                Ok(()) => {
                    changes.push(RingChange::Check { conversation: Box::new(conversation.clone()) });
                    RingState::Checking { rang_at }
                }
            };
            self.rings.insert(token.clone(), Ring { call: conversation.call_start_time, state });
        }
        changes
    }

    /// A conversation fetched alone (the planner's, `store::refresh`): the list's rules for it alone, so a call's start
    /// is checked before it rings and its end stops the ring and tells a missed call at once, not at the next list.
    /// Nothing before the first list, which rings nothing and says which calls are known.
    pub fn fetched_alone(&mut self, conversation: &Conversation, own: &crate::store::identities::Own, calling: Option<&str>, rang_at: i64) -> Vec<RingChange> {
        if self.known.is_empty() {
            return Vec::new();
        }
        self.list(std::iter::once(conversation), own, calling, rang_at)
    }

    /// A new call notification came for `conversation` (as the list has it), for the call that started at `call`
    /// (seconds since the epoch): it rings once checked ([`RingChange::Check`]), also for a call already known and
    /// rung, which is Talk's ring again. Nothing while it rings or is checked already, or where this client is in it
    /// (`calling`).
    pub fn notified(&mut self, conversation: &Conversation, call: i64, own: &crate::store::identities::Own, calling: Option<&str>, rang_at: i64) -> Option<RingChange> {
        let token = conversation.token.as_str();
        if matches!(self.state(token), Some(RingState::Ringing { .. } | RingState::Checking { .. })) {
            return None;
        }
        let mut conversation = conversation.clone();
        // The server rang: the call is on, and its calls ring, whatever an older list said; its start is the list's
        // where the list has the call.
        if !conversation.has_call || conversation.call_start_time == 0 {
            conversation.call_start_time = call;
        }
        conversation.has_call = true;
        conversation.notification_calls = 1;
        let call = conversation.call_start_time;
        let quiet = if calling == Some(token) { Err(Quiet::InCallHere) } else { ring_decision(&conversation, own, listed_start(&conversation), None, false) };
        if let Err(quiet) = quiet {
            self.rings.insert(token.to_string(), Ring { call, state: RingState::Withheld(quiet) });
            return None;
        }
        self.rings.insert(token.to_string(), Ring { call, state: RingState::Checking { rang_at } });
        Some(RingChange::Check { conversation: Box::new(conversation) })
    }

    /// The call notification of `token` went from the server, and no other of it is listed: Talk processed it as the
    /// account joined the call on another device. Its ring stops at once, answered elsewhere; one being checked never
    /// rings.
    pub fn call_gone(&mut self, token: &str) -> Option<RingChange> {
        match self.state(token) {
            Some(RingState::Ringing { .. }) => {
                self.set(token, RingState::Elsewhere);
                Some(RingChange::Stopped { token: token.to_string(), why: RingEnd::Elsewhere })
            }
            Some(RingState::Checking { .. }) => {
                self.set(token, RingState::Elsewhere);
                None
            }
            _ => None,
        }
    }

    /// The conversation's call that started at `ended` is over: its ring with it, a missed call where it was ringing,
    /// and the missed call of one that rang out told as over. A ring for a later call (its notification came before
    /// the list saw that call) is that call's, and stays.
    fn over(&mut self, token: &str, ended: Option<i64>) -> Vec<RingChange> {
        let later = self.rings.get(token).is_some_and(|ring| ended.is_some_and(|ended| ring.call > ended + SAME_CALL));
        if later {
            return Vec::new();
        }
        let mut changes = Vec::new();
        match self.rings.remove(token).map(|ring| ring.state) {
            Some(RingState::RangOut(missed)) => changes.push(RingChange::Over { token: token.to_string(), missed: Some(missed) }),
            Some(RingState::Ringing { missed, .. }) => {
                changes.push(RingChange::Over { token: token.to_string(), missed: None });
                // It ended while it rang: missed.
                changes.push(RingChange::Stopped { token: token.to_string(), why: RingEnd::Missed(missed) });
            }
            _ => changes.push(RingChange::Over { token: token.to_string(), missed: None }),
        }
        changes
    }

    /// The check of a new call ([`RingChange::Check`]) is done: `conversation` with its last message the call's start
    /// where the chat had it, the server's `state` and whether the account acted in this call where asked
    /// ([`ring_decision`]). The ring to tell, from `now`; none where the gate holds it back, or the call ended or this
    /// client joined it (`calling`) meanwhile.
    pub fn checked(&mut self, conversation: &Conversation, own: &crate::store::identities::Own, state: Option<Ringing>, account_acted: bool, calling: Option<&str>, now: Instant) -> Option<RingChange> {
        let token = conversation.token.as_str();
        let Some(RingState::Checking { rang_at }) = self.state(token).cloned() else { return None };
        let quiet = if calling == Some(token) { Err(Quiet::InCallHere) } else { ring_decision(conversation, own, listed_start(conversation), state, account_acted) };
        if let Err(quiet) = quiet {
            self.set(token, RingState::Withheld(quiet));
            return None;
        }
        let missed = Missed { announcement: announce(conversation), rang_at };
        self.numbered += 1;
        self.set(token, RingState::Ringing { started: now, missed, conversation: Box::new(conversation.clone()), number: self.numbered });
        Some(RingChange::Ring { conversation: Box::new(conversation.clone()) })
    }

    /// Whether the call in `token` is being checked before it rings.
    pub fn is_checking(&self, token: &str) -> bool {
        matches!(self.state(token), Some(RingState::Checking { .. }))
    }

    /// The ring in `token` rang out by `now`: it stops, missed, while its call goes on.
    pub fn rang_out(&mut self, token: &str, now: Instant) -> Option<RingChange> {
        let Some(RingState::Ringing { started, missed, .. }) = self.state(token) else { return None };
        if now.duration_since(*started) < Duration::from_secs(RING_SECONDS) {
            return None;
        }
        let missed = missed.clone();
        self.set(token, RingState::RangOut(missed.clone()));
        Some(RingChange::Stopped { token: token.to_string(), why: RingEnd::RangOut(missed) })
    }

    /// The server said whether the call in `token` should still ring.
    pub fn server_said(&mut self, token: &str, ringing: Ringing) -> Option<RingChange> {
        let Some(RingState::Ringing { missed, .. }) = self.state(token).cloned() else { return None };
        match ringing {
            Ringing::Ring => None,
            Ringing::Missed => {
                self.set(token, RingState::Done);
                Some(RingChange::Stopped { token: token.to_string(), why: RingEnd::Missed(missed) })
            }
            Ringing::Stop => {
                self.set(token, RingState::Elsewhere);
                Some(RingChange::Stopped { token: token.to_string(), why: RingEnd::Elsewhere })
            }
        }
    }

    /// Stopped here (answered, declined, dismissed): whether it rang. A call that rang out stays missed: the incoming
    /// call dialog, closing as it rings out, dismisses it too.
    pub fn stop(&mut self, token: &str) -> bool {
        match self.state(token) {
            Some(RingState::Ringing { .. }) => {
                self.set(token, RingState::StoppedHere);
                true
            }
            Some(RingState::Checking { .. }) => {
                self.set(token, RingState::StoppedHere);
                false
            }
            _ => false,
        }
    }

    /// The missed call of a call that rang out is done with: joined here, or opened from its notification, which the
    /// desktop then takes away. Its call's end says nothing of it, rather than bring it back.
    pub fn forget_missed(&mut self, token: &str) {
        if matches!(self.state(token), Some(RingState::RangOut(_))) {
            self.set(token, RingState::Done);
        }
    }

    /// Whether the call in `token` rang out here and goes on: its missed call can still be joined.
    pub fn missed_goes_on(&self, token: &str) -> bool {
        matches!(self.state(token), Some(RingState::RangOut(_)))
    }

    pub fn is_ringing(&self, token: &str) -> bool {
        matches!(self.state(token), Some(RingState::Ringing { .. }))
    }

    /// The conversations whose calls ring.
    pub fn ringing(&self) -> Vec<String> {
        self.rings.iter().filter(|(_, ring)| matches!(ring.state, RingState::Ringing { .. })).map(|(token, _)| token.clone()).collect()
    }

    /// The calls ringing, by conversation: each ring's number and the conversation as it was checked.
    fn ringing_now(&self) -> impl Iterator<Item = (&str, u64, &Conversation)> {
        self.rings.iter().filter_map(|(token, ring)| match &ring.state {
            RingState::Ringing { number, conversation, .. } => Some((token.as_str(), *number, conversation.as_ref())),
            _ => None,
        })
    }
}

/// What the apps are told once of the missed calls (docs/store.md, 8.3): the store keeps a missed call one can join
/// while its call goes on ([`RingState::RangOut`]); posting it, replacing it and taking it away are the platform's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallEffect {
    /// A missed call to post: the call ended while it rang, or the server says so; or it rang out and `goes_on`, so
    /// its Join joins it.
    Missed { token: String, missed: Missed, goes_on: bool },
    /// The call of a missed call that rang out ended: the same missed call without Join, quietly, where the platform
    /// can replace a notification so.
    MissedOver { token: String, missed: Missed },
    /// The call of a missed call that rang out was joined here: its notification goes.
    MissedJoined { token: String },
}

impl CallEffect {
    /// The effect a ring's change brings, where it brings one.
    pub fn of(change: &RingChange) -> Option<Self> {
        match change {
            RingChange::Stopped { token, why: RingEnd::Missed(missed) } => Some(CallEffect::Missed { token: token.clone(), missed: missed.clone(), goes_on: false }),
            RingChange::Stopped { token, why: RingEnd::RangOut(missed) } => Some(CallEffect::Missed { token: token.clone(), missed: missed.clone(), goes_on: true }),
            RingChange::Over { token, missed: Some(missed) } => Some(CallEffect::MissedOver { token: token.clone(), missed: missed.clone() }),
            _ => None,
        }
    }
}

/// A call ringing, as the apps show it: its panel, dialog or notification, and its sound.
#[derive(Clone, Debug)]
pub struct RingShown {
    pub token: String,
    /// The conversation as the ring's check had it, its last message the call's start where found: who calls, and
    /// the picture.
    pub conversation: Box<Conversation>,
    /// Its sound plays: the person's choice and the account's status allow it.
    pub audible: bool,
    /// This client is in another call: it rings as call waiting.
    pub waiting: bool,
    /// Waiting, it offers Hold & Answer ([`WaitingOffer::AnswerHolding`]): the call this client is in is up, and
    /// none is held.
    pub holdable: bool,
}

impl RingLook {
    /// Whether it rings as call waiting, and whether it offers Hold & Answer.
    pub fn waiting(&self) -> (bool, bool) {
        match self {
            RingLook::Ring => (false, false),
            RingLook::Waiting { offers } => (true, offers.contains(&WaitingOffer::AnswerHolding)),
        }
    }
}

/// What changed for the apps since their last take ([`CallsFeed::take`]): rings that stopped (what shows them goes),
/// the effects in the order they came, and rings that started. Drawn in that order.
#[derive(Clone, Debug, Default)]
pub struct CallsChanges {
    pub stopped: Vec<String>,
    pub effects: Vec<CallEffect>,
    pub started: Vec<RingShown>,
}

/// The calls' state delivered as a wake, then a take (docs/store.md, D7): what each app was given of the rings, so a
/// take is the difference from it, and the effects not taken yet. One wake is outstanding at most; a ring that
/// stopped and rang again between two takes is both stopped and started.
#[derive(Clone, Debug, Default)]
pub struct CallsFeed {
    delivered: HashMap<String, u64>,
    effects: Vec<CallEffect>,
    woken: bool,
}

impl CallsFeed {
    /// Something changed: whether to wake the app (none is outstanding).
    pub fn changed(&mut self, effects: impl IntoIterator<Item = CallEffect>) -> bool {
        self.effects.extend(effects);
        !std::mem::replace(&mut self.woken, true)
    }

    /// What changed since the last take, from `rings` as they are now; `look` says how a ringing call shows (whether
    /// it is audible, and how it rings: [`CallManager::ring_look`]). The conversations of `quiet` (a federated pair's quiet copies,
    /// `store::pairs`) neither ring nor tell a missed call: the pair's shown copy does.
    pub fn take(&mut self, rings: &Rings, quiet: &std::collections::HashSet<String>, look: impl Fn(&Conversation) -> (bool, RingLook)) -> CallsChanges {
        self.woken = false;
        let now: HashMap<&str, (u64, &Conversation)> = rings.ringing_now().filter(|(token, _, _)| !quiet.contains(*token)).map(|(token, number, conversation)| (token, (number, conversation))).collect();
        let mut effects = std::mem::take(&mut self.effects);
        effects.retain(|effect| match effect {
            CallEffect::Missed { token, .. } | CallEffect::MissedOver { token, .. } | CallEffect::MissedJoined { token } => !quiet.contains(token),
        });
        let mut changes = CallsChanges { effects, ..CallsChanges::default() };
        self.delivered.retain(|token, number| {
            let still = now.get(token.as_str()).is_some_and(|(now, _)| now == number);
            if !still {
                changes.stopped.push(token.clone());
            }
            still
        });
        for (token, (number, conversation)) in now {
            if self.delivered.contains_key(token) {
                continue;
            }
            self.delivered.insert(token.to_string(), number);
            let (audible, ring_look) = look(conversation);
            let (waiting, holdable) = ring_look.waiting();
            changes.started.push(RingShown { token: token.to_string(), conversation: Box::new(conversation.clone()), audible, waiting, holdable });
        }
        changes.stopped.sort();
        changes.started.sort_by(|one, other| one.token.cmp(&other.token));
        changes
    }
}

/// How a call that rings shows ([`CallManager::ring_look`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingLook {
    /// As a ring: no call of this client's is in the way.
    Ring,
    /// Softly, as call waiting: this client is in another conversation's call, on its way in, or holds one. What it
    /// offers, in order.
    Waiting { offers: Vec<WaitingOffer> },
}

/// What a waiting call offers (docs/store.md, 8.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitingOffer {
    /// End & Answer: the call this client is in is hung up, and this one answered ([`CallManager::answer_ending`]).
    AnswerEnding,
    /// Hold & Answer: the call this client is in is held, and this one answered ([`CallManager::answer_holding`]).
    /// Only for a call that is up, and while no other is held.
    AnswerHolding,
    /// Decline: it stops ringing here, and the call goes on.
    Decline,
}

/// Hold & Answer: the call started (as [`CallControls::start`] starts one) and the call it put on hold, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoldStart {
    pub start: Start,
    /// The call put on hold: its conversation and generation. It stays connected; its window mutes it.
    pub held: Option<(ConversationKey, Generation)>,
}

/// Resume: the held call is this client's call again, and the call that was current is held in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub resumed: (ConversationKey, Generation),
    pub held: Option<(ConversationKey, Generation)>,
}

/// This client's calls, above the accounts (docs/store.md, 8.4): the current call and its leaves
/// ([`CallControls`]), the call on hold, and the call sessions of leaves the server has not confirmed, to tell it
/// again. Pure but for those sessions; the apps' call windows do the media (a held call keeps its connection, its
/// microphone and camera off). Keyed by [`ConversationKey`], so one call at a time holds across accounts and two
/// accounts' conversations of one token stay apart.
#[derive(Debug, Default)]
pub struct CallManager {
    controls: CallControls,
    held: Option<Held>,
    leave_sessions: HashMap<Generation, Client>,
}

fn named(held: &Held) -> (ConversationKey, Generation) {
    (held.key().clone(), held.generation())
}

impl CallManager {
    /// The current call's controls: starting, joining, hanging up, leaving.
    pub fn controls(&mut self) -> &mut CallControls {
        &mut self.controls
    }

    /// The conversation whose call this client is in or on its way into, on any account, if any.
    pub fn current_call(&self) -> Option<ConversationKey> {
        self.controls.current().filter(|(_, _, phase)| phase.is_active()).map(|(key, _, _)| key.clone())
    }

    /// Whether this client has a call at all: one current, in any phase (before joining too), on any account, or one
    /// on hold. What a restart for an update waits for (SPEC.md, "A new version installed": a call is never cut by an
    /// update).
    pub fn any_call(&self) -> bool {
        self.controls.current().is_some() || self.held.is_some()
    }

    /// The call on hold: its conversation and generation.
    pub fn held(&self) -> Option<(ConversationKey, Generation)> {
        self.held.as_ref().map(named)
    }

    /// What `key`'s call buttons and call bar show: On Hold where this client's call on hold is, else what the
    /// controls say ([`CallControls::buttons`]: this client's current call, then the list's `has_call` and
    /// `can_start`). Joining a held call's conversation by any path is Resume (docs/store.md, D58); this is what the
    /// buttons say of it.
    pub fn buttons(&self, key: &ConversationKey, has_call: bool, can_start: bool) -> crate::calls::Buttons {
        if self.held.as_ref().is_some_and(|held| held.key() == key) {
            return crate::calls::Buttons::OnHold;
        }
        self.controls.buttons(key, has_call, can_start)
    }

    /// How `key`'s row marks its call, from the list's `has_call` and this client's call on hold.
    pub fn call_mark(&self, key: &ConversationKey, has_call: bool) -> crate::calls::CallMark {
        crate::calls::CallMark::of(has_call, self.held.as_ref().is_some_and(|held| held.key() == key))
    }

    /// The controls as `account`'s views ask them ([`AccountCalls`]), with the call on hold.
    pub fn account_calls(&mut self, account: AccountKey) -> AccountCalls<'_> {
        let held = self.held.as_ref().map(|held| held.key().clone());
        AccountCalls::new(&mut self.controls, account, held)
    }

    /// How a call ringing in `key` shows: as call waiting while this client is in another conversation's call (on
    /// any account, or on its way in) or holds one, with what it offers; as a ring otherwise.
    pub fn ring_look(&self, key: &ConversationKey) -> RingLook {
        let current = self.controls.current().filter(|(other, _, phase)| *other != key && phase.is_active());
        if current.is_none() && self.held.is_none() {
            return RingLook::Ring;
        }
        let holdable = current.is_some_and(|(_, _, phase)| phase == Phase::InCall) && self.held.is_none();
        let mut offers = vec![WaitingOffer::AnswerEnding];
        if holdable {
            offers.push(WaitingOffer::AnswerHolding);
        }
        offers.push(WaitingOffer::Decline);
        RingLook::Waiting { offers }
    }

    /// End & Answer: the call in `key` is started as any call is, which hangs up the current one
    /// ([`Start::Begin`]'s `replaces`); a held call stays held.
    pub fn answer_ending(&mut self, key: &ConversationKey, before_joining: bool) -> Start {
        self.controls.start(key, before_joining)
    }

    /// Hold & Answer: the current call, where it is up and none is held, goes on hold, and the call in `key` starts
    /// beside it, replacing nothing. Otherwise as [`CallManager::answer_ending`].
    pub fn answer_holding(&mut self, key: &ConversationKey, before_joining: bool) -> HoldStart {
        if self.held.is_none() && self.controls.current().is_some_and(|(other, _, _)| other != key) {
            if let Some(held) = self.controls.hold() {
                let named = named(&held);
                self.held = Some(held);
                return HoldStart { start: self.controls.start(key, before_joining), held: Some(named) };
            }
        }
        HoldStart { start: self.answer_ending(key, before_joining), held: None }
    }

    /// Resume: the held call is the current one again, and the current call, where one is up, is held in its place.
    /// None when nothing is held, or the current call is on its way in (hang it up first).
    pub fn resume(&mut self) -> Option<Swap> {
        let held = self.held.take()?;
        let resumed = named(&held);
        match self.controls.resume(held) {
            Ok(previous) => {
                self.held = previous;
                Some(Swap { resumed, held: self.held() })
            }
            Err(held) => {
                self.held = Some(held);
                None
            }
        }
    }

    /// The held call of `generation` is over (hung up from its window, or ended by others). Whether it was held.
    pub fn held_over(&mut self, generation: Generation) -> bool {
        self.held.take_if(|held| held.generation() == generation).is_some()
    }

    /// A leave of the call of `generation` in `key` went to the server over the call's own session, kept until the
    /// server confirms ([`CallControls::leaving`]).
    pub fn leaving(&mut self, generation: Generation, key: &ConversationKey, client: Client, over_hpb: bool) {
        self.controls.leaving(generation, key, over_hpb);
        self.leave_sessions.insert(generation, client);
    }

    /// The server confirmed the leave, or there is nothing left to leave.
    pub fn left(&mut self, generation: Generation) {
        self.controls.left(generation);
        self.leave_sessions.remove(&generation);
    }

    /// At `account`'s list: its unconfirmed leaves told again where the call is still on, with the session to tell it
    /// over; forgotten where it is over ([`CallControls::reconcile`]). By token, as the list is the account's.
    pub fn reconcile(&mut self, account: &AccountKey, has_call: impl Fn(&str) -> Option<bool>) -> Vec<(Generation, String, Client)> {
        let outcome = self.controls.reconcile(account, has_call);
        for generation in &outcome.settled {
            self.leave_sessions.remove(generation);
        }
        let pending: HashMap<Generation, String> = self.controls.pending_leaves().into_iter().map(|(generation, key)| (generation, key.token.clone())).collect();
        outcome.retry.into_iter().filter_map(|generation| Some((generation, pending.get(&generation)?.clone(), self.leave_sessions.get(&generation)?.clone()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ringing::{call_start, start_known, stopped_by_the_account};
    use talk_api::chat::Message;

    fn conversation(token: &str, call: bool) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 1,
            "hasCall": call, "notificationLevel": 0, "notificationCalls": 1
        }))
        .unwrap()
    }

    fn rings(changes: &[RingChange]) -> Vec<&str> {
        changes.iter().filter_map(|change| if let RingChange::Ring { conversation } = change { Some(conversation.token.as_str()) } else { None }).collect()
    }

    fn message(id: i64, system: &str, name: &str, timestamp: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "a", "actorType": "users", "actorId": name.to_lowercase(), "actorDisplayName": name,
            "timestamp": timestamp, "message": "", "messageParameters": {}, "systemMessage": system, "messageType": "system"
        }))
        .unwrap()
    }

    /// A list, each call it checks passing the check with nothing more known (the server not asked).
    fn listed(ringer: &mut Rings, conversations: &[Conversation], calling: Option<&str>, now: Instant, rang_at: i64) -> Vec<RingChange> {
        let mut changes = Vec::new();
        for change in ringer.list(conversations, &crate::store::identities::Own::user("me"), calling, rang_at) {
            match change {
                RingChange::Check { conversation } => changes.extend(ringer.checked(&conversation, &crate::store::identities::Own::user("me"), None, false, calling, now)),
                other => changes.push(other),
            }
        }
        changes
    }

    fn checks(changes: &[RingChange]) -> Vec<&str> {
        changes.iter().filter_map(|change| if let RingChange::Check { conversation } = change { Some(conversation.token.as_str()) } else { None }).collect()
    }

    #[test]
    fn a_ring_the_list_did_not_name_finds_who_started_the_call() {
        let mut joined = conversation("a", true);
        joined.call_start_time = 100;
        joined.last_message = Some(message(12, "call_joined", "Cy", 101));
        assert!(!start_known(&joined), "a list that says someone joined");
        // Newest first, as Talk sends the history: an older call's start is not this call's.
        let chat = [message(12, "call_joined", "Cy", 101), message(11, "call_started", "Ben", 100), message(8, "call_started", "Ann", 40)];
        assert_eq!(call_start(&chat, 100).map(|message| message.actor_display_name.as_str()), Some("Ben"));
        assert!(call_start(&chat[2..], 100).is_none(), "only an older call's start");
        // Checked with the chat's start: it rings, and its missed call names them.
        let mut ringer = Rings::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        assert_eq!(checks(&ringer.list(&[joined.clone()], &crate::store::identities::Own::user("me"), None, 1000)), ["a"]);
        assert!(ringer.is_checking("a") && !ringer.is_ringing("a"), "not told before the check");
        joined.last_message = Some(chat[1].clone());
        assert!(start_known(&joined));
        assert_eq!(rings(ringer.checked(&joined, &crate::store::identities::Own::user("me"), Some(Ringing::Ring), false, None, now).as_slice()), ["a"]);
        let Some(RingChange::Stopped { why: RingEnd::RangOut(missed), .. }) = ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS)) else { panic!("rang out") };
        assert_eq!((missed.announcement.heading.as_str(), missed.rang_at), ("Ben started a call", 1000));
        assert!(ringer.checked(&joined, &crate::store::identities::Own::user("me"), None, false, None, now).is_none(), "checked once");
    }

    /// A conversation whose call started at 100, its last message `last`.
    fn calling(token: &str, last: Option<Message>) -> Conversation {
        let mut conversation = conversation(token, true);
        conversation.call_start_time = 100;
        conversation.last_message = last;
        conversation
    }

    #[test]
    fn a_call_the_account_started_does_not_ring() {
        let mut ringer = Rings::default();
        ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        // The list says so at once: nothing to check, nothing told.
        let mine = calling("a", Some(message(11, "call_started", "Me", 100)));
        assert!(ringer.list(std::slice::from_ref(&mine), &crate::store::identities::Own::user("me"), None, 1000).is_empty());
        assert_eq!(ring_decision(&mine, &crate::store::identities::Own::user("me"), listed_start(&mine), None, false), Err(Quiet::StartedByAccount));
        assert!(!ringer.is_checking("a") && !ringer.is_ringing("a"));
    }

    #[test]
    fn a_call_the_account_started_elsewhere_and_left_does_not_ring() {
        // The list came after someone joined; the chat shows the account started it. The server says ring (200): the
        // starter left their own call.
        let mut ringer = Rings::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        let listed = calling("a", Some(message(12, "call_left", "Me", 103)));
        assert_eq!(checks(&ringer.list(std::slice::from_ref(&listed), &crate::store::identities::Own::user("me"), None, 1000)), ["a"]);
        let chat = [message(12, "call_left", "Me", 103), message(11, "call_started", "Me", 100)];
        let found = Conversation { last_message: call_start(&chat, 100).cloned(), ..listed };
        assert!(ringer.checked(&found, &crate::store::identities::Own::user("me"), Some(Ringing::Ring), false, None, now).is_none());
        assert!(!ringer.is_ringing("a"));
    }

    #[test]
    fn a_call_the_account_is_in_elsewhere_does_not_ring() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        assert_eq!(checks(&ringer.list(std::slice::from_ref(&ben), &crate::store::identities::Own::user("me"), None, 1000)), ["a"]);
        // Answered on the phone before the check: the server says stop, and the chat shows the account joined.
        let chat = [message(12, "call_joined", "Me", 101), message(11, "call_started", "Ben", 100)];
        let acted = stopped_by_the_account(&chat, &crate::store::identities::Own::user("me"), 100);
        assert!(acted);
        assert!(ringer.checked(&ben, &crate::store::identities::Own::user("me"), Some(Ringing::Stop), acted, None, now).is_none());
        assert_eq!(ring_decision(&ben, &crate::store::identities::Own::user("me"), listed_start(&ben), Some(Ringing::Stop), acted), Err(Quiet::InCallElsewhere));
    }

    #[test]
    fn a_stale_session_does_not_silence_a_new_call() {
        // A run killed in an earlier call left its session there: the server says stop, but the account did nothing
        // in this call. It rings.
        let mut ringer = Rings::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        ringer.list(std::slice::from_ref(&ben), &crate::store::identities::Own::user("me"), None, 1000);
        let acted = stopped_by_the_account(&[message(11, "call_started", "Ben", 100), message(9, "call_ended", "Ben", 60)], &crate::store::identities::Own::user("me"), 100);
        assert!(!acted);
        assert_eq!(rings(ringer.checked(&ben, &crate::store::identities::Own::user("me"), Some(Ringing::Stop), acted, None, now).as_slice()), ["a"]);
    }

    #[test]
    fn a_silent_call_does_not_ring() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false), conversation("b", false)], &crate::store::identities::Own::user("me"), None, 0);
        let mut start = message(11, "call_started", "Ben", 100);
        start.silent = true;
        // Known from the list, or found in the chat by the check.
        assert!(ringer.list(&[calling("a", Some(start.clone())), conversation("b", false)], &crate::store::identities::Own::user("me"), None, 1000).is_empty());
        let joined = calling("b", Some(message(12, "call_joined", "Cy", 101)));
        assert_eq!(checks(&ringer.list(&[calling("a", Some(start.clone())), joined.clone()], &crate::store::identities::Own::user("me"), None, 1000)), ["b"]);
        let found = Conversation { last_message: Some(start), ..joined };
        assert!(ringer.checked(&found, &crate::store::identities::Own::user("me"), Some(Ringing::Ring), false, None, now).is_none(), "Talk says ring (200) for a silent call");
    }

    #[test]
    fn a_file_conversations_call_does_not_ring() {
        let mut ringer = Rings::default();
        let mut file = conversation("a", false);
        file.object_type = "file".into();
        ringer.list(std::slice::from_ref(&file), &crate::store::identities::Own::user("me"), None, 0);
        file.has_call = true;
        assert!(ringer.list(std::slice::from_ref(&file), &crate::store::identities::Own::user("me"), None, 1000).is_empty());
        assert_eq!(ring_decision(&file, &crate::store::identities::Own::user("me"), None, None, false), Err(Quiet::FileConversation));
    }

    #[test]
    fn an_own_unanswered_call_ending_is_not_a_missed_call() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        ringer.list(&[conversation("a", false), conversation("b", false)], &crate::store::identities::Own::user("me"), None, 0);
        // Started here: held back from the list, and its end is a plain end.
        let mine = calling("a", Some(message(11, "call_started", "Me", 100)));
        // Started elsewhere and hung up before the check: Talk wrote `call_tried` and says missed (201).
        let tried = calling("b", Some(message(13, "call_tried", "Me", 102)));
        assert_eq!(checks(&ringer.list(&[mine, tried.clone()], &crate::store::identities::Own::user("me"), None, 1000)), ["b"]);
        assert!(ringer.checked(&tried, &crate::store::identities::Own::user("me"), Some(Ringing::Missed), false, None, now).is_none(), "the start not found: missed still holds it back");
        let changes = ringer.list(&[conversation("a", false), conversation("b", false)], &crate::store::identities::Own::user("me"), None, 0);
        assert!(changes.iter().all(|change| matches!(change, RingChange::Over { missed: None, .. })), "{changes:?}");
        // One that ends while it is checked is over, and its check says nothing.
        ringer.list(&[conversation("a", false), calling("b", Some(message(20, "call_started", "Ben", 100)))], &crate::store::identities::Own::user("me"), None, 0);
        assert!(ringer.is_checking("b"));
        let changes = ringer.list(&[conversation("a", false), conversation("b", false)], &crate::store::identities::Own::user("me"), None, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { missed: None, .. }]), "{changes:?}");
        assert!(ringer.checked(&calling("b", Some(message(20, "call_started", "Ben", 100))), &crate::store::identities::Own::user("me"), None, false, None, now).is_none());
    }

    #[test]
    fn a_call_rings_once_and_not_from_the_first_list() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        assert!(listed(&mut ringer, &[conversation("a", true), conversation("b", false)], None, now, 0).is_empty(), "the first list rings nothing");
        let changes = listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 0);
        assert_eq!(rings(&changes), ["b"]);
        assert!(listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 0).is_empty(), "announced once");
        assert_eq!(ringer.ringing(), ["b"]);
    }

    #[test]
    fn a_conversation_fetched_alone_runs_the_lists_rules() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        assert!(ringer.fetched_alone(&conversation("a", true), &crate::store::identities::Own::user("me"), None, 0).is_empty(), "nothing before the first list");
        assert!(ringer.ringing().is_empty());
        listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        // A call started, seen in a fetch of the conversation alone: checked, then it rings.
        let changes = ringer.fetched_alone(&conversation("a", true), &crate::store::identities::Own::user("me"), None, 10);
        assert_eq!(checks(&changes), ["a"]);
        let RingChange::Check { conversation: checked } = &changes[0] else { unreachable!() };
        assert_eq!(rings(&ringer.checked(checked, &crate::store::identities::Own::user("me"), None, false, None, now).into_iter().collect::<Vec<_>>()), ["a"]);
        // Its end, fetched alone: the ring stops at once, and the others are left as they are.
        let changes = ringer.fetched_alone(&conversation("a", false), &crate::store::identities::Own::user("me"), None, 20);
        assert!(matches!(&changes[..], [RingChange::Over { token, .. }, RingChange::Stopped { .. }] if token == "a"), "{changes:?}");
        assert!(ringer.ringing().is_empty());
        assert!(listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 30).is_empty(), "the next list agrees");
    }

    #[test]
    fn the_next_call_between_two_lists_rings_again() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        let call = |start: i64| {
            let mut conversation = conversation("a", true);
            conversation.call_start_time = start;
            conversation
        };
        listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        assert_eq!(rings(&listed(&mut ringer, &[call(100)], None, now, 1000)), ["a"]);
        assert!(ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS + 1)).is_some());
        let changes = listed(&mut ringer, &[call(200)], None, now, 2000);
        assert!(matches!(&changes[0], RingChange::Over { missed: Some(_), .. }), "the first call is over: {changes:?}");
        assert_eq!(rings(&changes), ["a"], "and the next rings");
        assert!(listed(&mut ringer, &[call(200)], None, now, 2000).is_empty(), "announced once");
    }

    #[test]
    fn calls_that_do_not_ring() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("quiet", false)], None, now, 0);
        let mut no_calls = conversation("no-calls", true);
        no_calls.notification_calls = 0;
        let mut here = conversation("here", true);
        here.participant_flags = talk_api::signaling::flags::IN_CALL;
        let changes = listed(&mut ringer, &[no_calls, here, conversation("mine", true)], Some("mine"), now, 0);
        assert!(rings(&changes).is_empty(), "{changes:?}");
    }

    #[test]
    fn calls_ring_with_chat_notifications_off() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        let mut off = conversation("off", false);
        off.notification_level = 3;
        listed(&mut ringer, std::slice::from_ref(&off), None, now, 0);
        off.has_call = true;
        assert_eq!(rings(&listed(&mut ringer, std::slice::from_ref(&off), None, now, 0)), ["off"], "Talk rings by the Calls switch alone");
    }

    #[test]
    fn a_call_in_another_conversation_rings_during_a_call_and_answering_it_ends_the_first() {
        use crate::calls::CallControls;
        let mut ringer = Rings::default();
        let mut controls = CallControls::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        let Start::Begin { generation: first, .. } = controls.start(&work("a"), false) else { panic!("a new call") };
        assert!(controls.joined(first, crate::store::Clock::START));
        // The call this client is in does not ring; another conversation's does.
        let changes = listed(&mut ringer, &[conversation("a", true), conversation("b", true)], Some("a"), now, 0);
        assert_eq!(rings(&changes), vec!["b"]);
        // Answering it (End & Answer): the ring stops and the call in "a" is the one replaced, hung up on the server.
        assert!(ringer.stop("b"));
        match controls.start(&work("b"), false) {
            Start::Begin { replaces: Some((key, generation, phase)), .. } => {
                assert_eq!((key, generation, phase), (work("a"), first, Phase::InCall));
                assert!(phase.tells_server());
            }
            other => panic!("expected the call in a to be replaced, got {other:?}"),
        }
        assert!(controls.in_call(&work("b")) && !controls.in_call(&work("a")));
    }

    #[test]
    fn a_call_that_ends_while_it_rings_is_missed() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true)], None, now, 1000);
        let changes = listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        assert!(matches!(&changes[0], RingChange::Over { token, missed: None } if token == "a"));
        let RingChange::Stopped { why: RingEnd::Missed(missed), .. } = &changes[1] else { panic!("{changes:?}") };
        assert_eq!(missed.rang_at, 1000);
        assert!(!ringer.is_ringing("a"));
    }

    #[test]
    fn a_ring_stops_by_the_server_by_hand_or_by_ringing_out() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("a", false), conversation("b", false), conversation("c", false), conversation("d", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true), conversation("b", true), conversation("c", true), conversation("d", true)], None, now, 0);
        assert!(ringer.server_said("a", Ringing::Ring).is_none());
        assert!(matches!(ringer.server_said("a", Ringing::Missed), Some(RingChange::Stopped { why: RingEnd::Missed(_), .. })));
        assert!(matches!(ringer.server_said("b", Ringing::Stop), Some(RingChange::Stopped { why: RingEnd::Elsewhere, .. })));
        assert!(ringer.stop("c"));
        assert!(!ringer.stop("c"));
        assert!(ringer.rang_out("d", now + Duration::from_secs(RING_SECONDS - 1)).is_none());
        assert!(matches!(ringer.rang_out("d", now + Duration::from_secs(RING_SECONDS)), Some(RingChange::Stopped { token, why: RingEnd::RangOut(_) }) if token == "d"));
        assert!(ringer.ringing().is_empty());
    }

    #[test]
    fn a_call_that_rings_out_is_missed_and_can_be_joined_until_it_ends() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        let later = now + Duration::from_secs(RING_SECONDS);
        listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 1000);
        let Some(RingChange::Stopped { why: RingEnd::RangOut(missed), .. }) = ringer.rang_out("a", later) else { panic!("rang out") };
        assert_eq!(missed.rang_at, 1000, "told as a missed call, from when it rang");
        assert!(!ringer.is_ringing("a"));
        assert!(ringer.missed_goes_on("a"), "its call goes on, and can be joined");
        // The server says nothing more of a ring that is over: no second missed call.
        assert!(ringer.server_said("a", Ringing::Missed).is_none());
        assert!(listed(&mut ringer, &[conversation("a", true), conversation("b", true)], None, now, 0).is_empty(), "nothing while it goes on");
        // It ends: over, with the missed call it was, and nothing else.
        let changes = listed(&mut ringer, &[conversation("a", false), conversation("b", true)], None, now, 0);
        let [RingChange::Over { token, missed: Some(over) }] = changes.as_slice() else { panic!("{changes:?}") };
        assert_eq!((token.as_str(), over), ("a", &missed));
        assert!(!ringer.missed_goes_on("a"));
        // The dialog closing as it rings out dismisses it: still missed. Joined here after: its end is a plain end.
        ringer.rang_out("b", later);
        assert!(!ringer.stop("b"), "it no longer rang");
        assert!(ringer.missed_goes_on("b"), "still missed, and can be joined");
        ringer.forget_missed("b");
        assert!(!ringer.missed_goes_on("b"));
        let changes = listed(&mut ringer, &[conversation("a", false), conversation("b", false)], None, now, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { token, missed: None }] if token == "b"), "{changes:?}");
        // Opened from its notification: its end says nothing either.
        listed(&mut ringer, &[conversation("c", true)], None, now, 0);
        ringer.rang_out("c", later);
        ringer.forget_missed("c");
        assert!(!ringer.missed_goes_on("c"));
        let changes = listed(&mut ringer, &[conversation("c", false)], None, now, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { token, missed: None }] if token == "c"), "{changes:?}");
    }

    #[test]
    fn answered_elsewhere_is_told_apart_from_ringing_out() {
        let mut ringer = Rings::default();
        let now = Instant::now();
        listed(&mut ringer, &[conversation("phone", false), conversation("nobody", false)], None, now, 0);
        listed(&mut ringer, &[conversation("phone", true), conversation("nobody", true)], None, now, 0);
        let elsewhere = ringer.server_said("phone", Ringing::Stop);
        let rang_out = ringer.rang_out("nobody", now + Duration::from_secs(RING_SECONDS));
        assert!(matches!(elsewhere, Some(RingChange::Stopped { why: RingEnd::Elsewhere, .. })), "{elsewhere:?}");
        assert!(matches!(rang_out, Some(RingChange::Stopped { why: RingEnd::RangOut(_), .. })), "{rang_out:?}");
        // Told once: a second Stop, or ringing out after it, says nothing.
        assert!(ringer.server_said("phone", Ringing::Stop).is_none());
        assert!(ringer.rang_out("phone", now + Duration::from_secs(RING_SECONDS)).is_none());
    }

    /// Rings from the call notifications, after a first list.
    fn from_notifications(conversations: &[Conversation]) -> Rings {
        let mut ringer = Rings::default();
        ringer.set_source(Source::Notifications);
        ringer.list(conversations, &crate::store::identities::Own::user("me"), None, 0);
        ringer
    }

    #[test]
    fn a_call_notification_rings_and_its_removal_stops_it() {
        let now = Instant::now();
        let mut ringer = from_notifications(&[conversation("a", false)]);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        // The list sees the call first: only known, its notification rings.
        assert!(ringer.list(std::slice::from_ref(&ben), &crate::store::identities::Own::user("me"), None, 1000).is_empty(), "the list rings nothing here");
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&ben, 100, &crate::store::identities::Own::user("me"), None, 1000) else { panic!("checked first") };
        assert_eq!(rings(ringer.checked(&checking, &crate::store::identities::Own::user("me"), Some(Ringing::Ring), false, None, now).as_slice()), ["a"]);
        assert!(ringer.notified(&ben, 100, &crate::store::identities::Own::user("me"), None, 1000).is_none(), "rung once while it rings");
        // Joined on another device: Talk processes the call notification, and the ring stops at once.
        assert!(matches!(ringer.call_gone("a"), Some(RingChange::Stopped { why: RingEnd::Elsewhere, .. })));
        assert!(!ringer.is_ringing("a") && ringer.call_gone("a").is_none());
        // The call ends: over, no missed call.
        let changes = ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        assert!(matches!(changes.as_slice(), [RingChange::Over { missed: None, .. }]), "{changes:?}");
    }

    #[test]
    fn ring_again_rings_a_known_call() {
        let now = Instant::now();
        let mut ringer = from_notifications(&[conversation("a", false)]);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        ringer.list(std::slice::from_ref(&ben), &crate::store::identities::Own::user("me"), None, 1000);
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&ben, 100, &crate::store::identities::Own::user("me"), None, 1000) else { panic!("checked") };
        ringer.checked(&checking, &crate::store::identities::Own::user("me"), None, false, None, now);
        // Declined here, then a moderator rings again: a new call notification for the call the list knows.
        assert!(ringer.stop("a"));
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&ben, 130, &crate::store::identities::Own::user("me"), None, 1030) else { panic!("rung again") };
        assert_eq!(checking.call_start_time, 100, "the call the list knows, not the notification's time");
        assert_eq!(rings(ringer.checked(&checking, &crate::store::identities::Own::user("me"), None, false, None, now).as_slice()), ["a"]);
        // Rung out, and rung again: rings again, its missed call one can join until then.
        assert!(ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS)).is_some());
        assert!(ringer.missed_goes_on("a"));
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&ben, 200, &crate::store::identities::Own::user("me"), None, 1100) else { panic!("rung again") };
        assert_eq!(rings(ringer.checked(&checking, &crate::store::identities::Own::user("me"), None, false, None, now).as_slice()), ["a"]);
        // Never while this client is in it.
        ringer.stop("a");
        assert!(ringer.notified(&ben, 300, &crate::store::identities::Own::user("me"), Some("a"), 1200).is_none());
    }

    #[test]
    fn a_missed_call_notification_does_not_ring() {
        let now = Instant::now();
        let mut ringer = from_notifications(&[conversation("a", false)]);
        // The call ended before its notification was read: the check at once answers 201.
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&conversation("a", false), 100, &crate::store::identities::Own::user("me"), None, 1000) else { panic!("checked") };
        assert!(checking.has_call && checking.call_start_time == 100, "the notification's call");
        assert!(ringer.checked(&checking, &crate::store::identities::Own::user("me"), Some(Ringing::Missed), false, None, now).is_none());
        assert!(!ringer.is_ringing("a"));
        // Nor is it a missed call when the list shows it over.
        let changes = ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        assert!(changes.iter().all(|change| !matches!(change, RingChange::Stopped { .. })), "{changes:?}");
    }

    #[test]
    fn without_the_notifications_app_the_list_rings() {
        let now = Instant::now();
        let mut ringer = Rings::default();
        assert_eq!(ringer.source(), Source::List);
        ringer.list(&[conversation("a", false)], &crate::store::identities::Own::user("me"), None, 0);
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        let changes = listed(&mut ringer, std::slice::from_ref(&ben), None, now, 1000);
        assert_eq!(rings(&changes), ["a"], "the list's call, through the gate");
    }

    #[test]
    fn a_ring_for_the_next_call_stays_when_the_list_sees_it_late() {
        let now = Instant::now();
        let mut ringer = from_notifications(&[conversation("a", false)]);
        ringer.list(&[calling("a", None)], &crate::store::identities::Own::user("me"), None, 0);
        // The first call (at 100) ends and the next starts at 200; its notification comes before the list shows it.
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&conversation("a", false), 200, &crate::store::identities::Own::user("me"), None, 2000) else { panic!("checked") };
        ringer.checked(&checking, &crate::store::identities::Own::user("me"), None, false, None, now);
        let mut next = calling("a", None);
        next.call_start_time = 200;
        let changes = ringer.list(std::slice::from_ref(&next), &crate::store::identities::Own::user("me"), None, 0);
        assert!(changes.is_empty(), "the first call's end is not this ring's: {changes:?}");
        assert!(ringer.is_ringing("a"));
    }

    fn taken(feed: &mut CallsFeed, ringer: &Rings) -> (Vec<String>, Vec<CallEffect>, Vec<String>) {
        let changes = feed.take(ringer, &Default::default(), |_| (true, RingLook::Ring));
        (changes.stopped, changes.effects, changes.started.into_iter().map(|ring| ring.token).collect())
    }

    #[test]
    fn a_ring_stopped_by_starting_the_call_leaves_the_screen() {
        let now = Instant::now();
        let mut ringer = Rings::default();
        let mut feed = CallsFeed::default();
        listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true)], None, now, 1000);
        assert!(feed.changed([]), "the first change wakes");
        assert!(!feed.changed([]), "one wake outstanding");
        assert_eq!(taken(&mut feed, &ringer), (vec![], vec![], vec!["a".to_string()]));
        // Answered here: the ring stops, and the take says so, so the panel, the dialog and the sound go.
        assert!(ringer.stop("a"));
        assert!(feed.changed([]), "woken again after the take");
        assert_eq!(taken(&mut feed, &ringer), (vec!["a".to_string()], vec![], vec![]));
        assert_eq!(taken(&mut feed, &ringer), (vec![], vec![], vec![]), "told once");
    }

    #[test]
    fn a_ring_again_between_two_takes_is_stopped_and_started() {
        let now = Instant::now();
        let mut ringer = from_notifications(&[conversation("a", false)]);
        let mut feed = CallsFeed::default();
        let ben = calling("a", Some(message(11, "call_started", "Ben", 100)));
        ringer.list(std::slice::from_ref(&ben), &crate::store::identities::Own::user("me"), None, 1000);
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&ben, 100, &crate::store::identities::Own::user("me"), None, 1000) else { panic!("checked") };
        ringer.checked(&checking, &crate::store::identities::Own::user("me"), None, false, None, now);
        taken(&mut feed, &ringer);
        // It rings out and rings again before the app takes: the missed call, then the ring anew.
        let Some(change) = ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS)) else { panic!("rang out") };
        feed.changed(CallEffect::of(&change));
        let Some(RingChange::Check { conversation: checking }) = ringer.notified(&ben, 200, &crate::store::identities::Own::user("me"), None, 1100) else { panic!("rung again") };
        ringer.checked(&checking, &crate::store::identities::Own::user("me"), None, false, None, now);
        let (stopped, effects, started) = taken(&mut feed, &ringer);
        assert_eq!(stopped, ["a"]);
        assert!(matches!(effects.as_slice(), [CallEffect::Missed { goes_on: true, .. }]), "{effects:?}");
        assert_eq!(started, ["a"]);
    }

    #[test]
    fn a_missed_call_is_told_once_in_the_order_it_came() {
        let now = Instant::now();
        let mut ringer = Rings::default();
        let mut feed = CallsFeed::default();
        listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        listed(&mut ringer, &[conversation("a", true)], None, now, 1000);
        taken(&mut feed, &ringer);
        let Some(change) = ringer.rang_out("a", now + Duration::from_secs(RING_SECONDS)) else { panic!("rang out") };
        feed.changed(CallEffect::of(&change));
        let ended = listed(&mut ringer, &[conversation("a", false)], None, now, 0);
        feed.changed(ended.iter().filter_map(CallEffect::of));
        let (stopped, effects, started) = taken(&mut feed, &ringer);
        assert_eq!((stopped, started), (vec!["a".to_string()], vec![]));
        assert!(matches!(effects.as_slice(), [CallEffect::Missed { goes_on: true, .. }, CallEffect::MissedOver { .. }]), "{effects:?}");
        assert!(taken(&mut feed, &ringer).1.is_empty());
    }

    fn work(token: &str) -> ConversationKey {
        AccountKey::from_kept("ann@work.example.com").conversation(token)
    }

    fn home(token: &str) -> ConversationKey {
        AccountKey::from_kept("ann@home.example.org").conversation(token)
    }

    fn in_call(manager: &mut CallManager, key: &ConversationKey) -> Generation {
        let Start::Begin { generation, .. } = manager.controls().start(key, false) else { panic!("a new call") };
        assert!(manager.controls().joined(generation, crate::store::Clock::START));
        generation
    }

    #[test]
    fn a_call_ringing_during_a_call_rings_as_waiting() {
        let mut manager = CallManager::default();
        assert_eq!(manager.ring_look(&work("b")), RingLook::Ring, "no call: a ring");
        // On the way into a's call: b waits, and cannot hold a call that is not up.
        let Start::Begin { generation, .. } = manager.controls().start(&work("a"), false) else { panic!("a new call") };
        assert_eq!(manager.ring_look(&work("b")), RingLook::Waiting { offers: vec![WaitingOffer::AnswerEnding, WaitingOffer::Decline] });
        // In it: Hold & Answer too.
        assert!(manager.controls().joined(generation, crate::store::Clock::START));
        assert_eq!(manager.ring_look(&work("b")), RingLook::Waiting { offers: vec![WaitingOffer::AnswerEnding, WaitingOffer::AnswerHolding, WaitingOffer::Decline] });
        // End & Answer: a is hung up, b is the call.
        let Start::Begin { replaces: Some((key, ended, Phase::InCall)), .. } = manager.answer_ending(&work("b"), false) else { panic!("a replaced") };
        assert_eq!((key, ended), (work("a"), generation));
        assert_eq!(manager.current_call(), Some(work("b")));
        // A failed join is no call: a ring rings.
        let mut failed = CallManager::default();
        let Start::Begin { generation, .. } = failed.controls().start(&work("a"), false) else { panic!("a new call") };
        assert!(failed.controls().failed(generation));
        assert_eq!(failed.ring_look(&work("b")), RingLook::Ring);
    }

    #[test]
    fn hold_and_answer_holds_the_first_call() {
        let mut manager = CallManager::default();
        let first = in_call(&mut manager, &work("a"));
        let answered = manager.answer_holding(&work("b"), false);
        let Start::Begin { generation: second, replaces: None } = answered.start else { panic!("b starts, replacing nothing: {answered:?}") };
        assert_eq!(answered.held, Some((work("a"), first)), "a is held, not hung up");
        assert_eq!(manager.current_call(), Some(work("b")));
        assert!(!manager.controls().in_call(&work("a")) && manager.controls().hang_up(first).is_none(), "a held is not the current call");
        // While one is held, a third call waits without Hold & Answer.
        assert!(manager.controls().joined(second, crate::store::Clock::START));
        assert_eq!(manager.ring_look(&work("c")), RingLook::Waiting { offers: vec![WaitingOffer::AnswerEnding, WaitingOffer::Decline] });
        // Resume swaps them, each keeping its generation.
        let swap = manager.resume().expect("resumed");
        assert_eq!((swap.resumed, swap.held), ((work("a"), first), Some((work("b"), second))));
        assert_eq!(manager.controls().current().map(|(key, generation, phase)| (key.clone(), generation, phase)), Some((work("a"), first, Phase::InCall)));
        // The current call hung up with one held: still a call, which an update's restart waits for.
        manager.controls().hang_up(first);
        assert!(manager.current_call().is_none() && manager.held().is_some() && manager.any_call());
        // The held call ends: nothing is held, and a ring with no other call in the way rings.
        assert!(manager.held_over(second) && !manager.held_over(second));
        assert!(manager.resume().is_none());
        assert_eq!(manager.ring_look(&work("a")), RingLook::Ring, "its own conversation's ring is not waiting");
        // Nothing to hold on the way in: Hold & Answer ends it as End & Answer does.
        let mut joining = CallManager::default();
        joining.controls().start(&work("a"), false);
        let answered = joining.answer_holding(&work("b"), false);
        assert!(answered.held.is_none() && matches!(answered.start, Start::Begin { replaces: Some(_), .. }));
    }

    #[test]
    fn a_held_calls_conversation_says_on_hold_with_resume() {
        use crate::calls::{Buttons, CallMark};
        let mut manager = CallManager::default();
        let first = in_call(&mut manager, &work("a"));
        assert_eq!(manager.buttons(&work("a"), true, true), Buttons::InCall);
        assert_eq!(manager.call_mark(&work("a"), true), CallMark::On);
        // Hold & Answer: a is held, b is the call. a's buttons say On Hold, not Join, though others are in its call.
        let answered = manager.answer_holding(&home("b"), false);
        let Start::Begin { generation: second, .. } = answered.start else { panic!("a new call") };
        assert_eq!(answered.held, Some((work("a"), first)));
        assert_eq!(manager.buttons(&work("a"), true, true), Buttons::OnHold);
        assert_eq!(manager.buttons(&work("a"), false, false), Buttons::OnHold, "whatever the list last said");
        assert_eq!(manager.call_mark(&work("a"), false), CallMark::OnHold);
        assert_eq!(manager.buttons(&home("b"), true, true), Buttons::Joining);
        // The same token on the other account is another conversation: not on hold.
        assert_eq!(manager.buttons(&home("a"), true, true), Buttons::Join);
        assert_eq!(manager.call_mark(&home("a"), true), CallMark::On);
        // Each account's views see it the same way (`AccountDriver::calls`).
        assert_eq!(manager.account_calls(work("a").account).buttons("a", true, true), Buttons::OnHold);
        assert!(manager.account_calls(work("a").account).holds("a"));
        assert_eq!(manager.account_calls(home("a").account).buttons("a", true, true), Buttons::Join);
        assert!(!manager.account_calls(home("a").account).holds("a"));
        // b comes up, then Resume swaps: a is the call again, b on hold.
        assert!(manager.controls().joined(second, crate::store::Clock::START));
        assert!(manager.resume().is_some());
        assert_eq!(manager.buttons(&work("a"), true, true), Buttons::InCall);
        assert_eq!(manager.buttons(&home("b"), true, true), Buttons::OnHold);
        // a hung up: b stays held (D56), On Hold with no call current.
        manager.controls().hang_up(first);
        assert!(manager.current_call().is_none());
        assert_eq!(manager.buttons(&home("b"), true, true), Buttons::OnHold);
        assert_eq!(manager.buttons(&work("a"), true, true), Buttons::Join, "others are still in a's call");
        // The held call over: its conversation's buttons follow the list again.
        assert!(manager.held_over(second));
        assert_eq!(manager.buttons(&home("b"), true, true), Buttons::Join);
        assert_eq!(manager.call_mark(&home("b"), false), CallMark::None);
    }

    #[test]
    fn the_call_manager_keys_by_conversation_across_accounts() {
        let mut manager = CallManager::default();
        // One token on two servers is two conversations: the same token on the other account rings as waiting.
        let first = in_call(&mut manager, &work("t"));
        assert!(manager.controls().in_call(&work("t")) && !manager.controls().in_call(&home("t")));
        assert_eq!(manager.ring_look(&work("t")), RingLook::Ring, "its own call");
        assert!(matches!(manager.ring_look(&home("t")), RingLook::Waiting { .. }), "another account's conversation of that token");
        assert_eq!(manager.controls().buttons(&home("t"), true, true), crate::calls::Buttons::Join);
        // Each account sees the call from its side: work's views have it, home's see a call on elsewhere.
        let mut controls = manager.controls().clone();
        let at_work = crate::calls::AccountCalls::new(&mut controls, work("t").account, None);
        assert_eq!(at_work.current().map(|(token, generation, _)| (token.to_string(), generation)), Some(("t".to_string(), first)));
        let mut controls = manager.controls().clone();
        let at_home = crate::calls::AccountCalls::new(&mut controls, home("t").account, None);
        assert!(at_home.current().is_none() && at_home.busy() && !at_home.in_call("t"));
        // One call at a time across accounts: answering at home ends work's (End & Answer).
        let Start::Begin { replaces: Some((replaced, ended, Phase::InCall)), generation: second } = manager.answer_ending(&home("t"), false) else { panic!("work's call replaced") };
        assert_eq!((replaced, ended), (work("t"), first));
        assert_eq!(manager.current_call(), Some(home("t")));
        // A list of work's that says t has no call ends nothing of home's call, whatever its clock reads.
        assert!(manager.controls().joined(second, crate::store::Clock::START));
        let mut clock = crate::store::Clock::START;
        clock.tick();
        let later = clock.tick();
        assert_eq!(manager.controls().list_answered(&work("t").account, later, |_| Some(false)), None);
        assert_eq!(manager.controls().list_answered(&home("t").account, later, |_| Some(false)), Some(second));
        // Leaves are each account's: work's list settles only work's.
        let third = in_call(&mut manager, &work("u"));
        manager.controls().hang_up(third);
        manager.controls().leaving(third, &work("u"), false);
        manager.controls().leave_failed(third, crate::calls::LeaveFailure::Unreachable);
        assert!(manager.controls().reconcile(&home("u").account, |_| None).settled.is_empty(), "home's list knows nothing of work's u");
        assert_eq!(manager.controls().reconcile(&work("u").account, |_| None).settled, vec![third]);
    }
}
