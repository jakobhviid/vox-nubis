//! The pending layer in every order (docs/store.md, 3.3 and 4): seeded schedules of the person's changes to two
//! conversations (favourite, archive, important, sensitive, notifications, calls, Mark as Read), a server that takes
//! them, refuses them or cannot be reached (and may have taken one whose answer was lost), another device changing the
//! same conversations, and lists and conversations fetched alone leaving, reaching the server and answering in any
//! order. Each step makes the calls the account's driver makes (`AccountDriver::queue`, `run_lane`, `finish`,
//! `wait_for_server`, `expire_offline_at`, `refresh`, `list_answered`, `plan_refresh`, `take_fetched`), and after
//! each the store is checked against the rule, worked out here from the clock alone:
//!
//! 1. **No stale override.** A pending field goes only with its intent's own answer where that carries the field,
//!    its failure, or a snapshot whose request left after the intent finished; a snapshot that left earlier never
//!    takes it, and one that left later always does. What shows is the pending value while there is one, the
//!    server's snapshot otherwise.
//! 2. **Convergence.** Once every intent is answered and a list that left after the last of them is in, nothing is
//!    pending and every field shows the server's value; and it still does once every answer on its way is in.
//! 3. **A failure is said once.** A refused intent, or one that waited too long for the server, shows the server's
//!    value again at once (rule 1's last sentence), and its failure is told exactly once; an intent that was taken,
//!    or replaced before it left, is told nothing.
//!
//! A failure prints the seed and the schedule. `VOX_INTERLEAVE_SEED=n` replays one seed, `VOX_INTERLEAVE_SEEDS=n`
//! runs that many.

use super::account_list::{AccountList, Request};
use super::clock::Clock;
use super::intents::{Action, AttendeeField, FieldValue, Gesture, Intent, IntentId, IntentState, Origin, Queue, OFFLINE_LIMIT};
use super::keys::{AccountKey, ConversationKey};
use super::refresh::{Refresh, GATHER};
use crate::failure::Kind;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;
use talk_api::conversations::{Conversation, ConversationList as Fetched, NotificationLevel};

/// Seeds run by `cargo test`, and the steps of each before it settles.
const SEEDS: u64 = 1_000;
const STEPS: usize = 160;

const TOKENS: [&str; 2] = ["a", "b"];

const FIELDS: [AttendeeField; 7] = [
    AttendeeField::Favorite,
    AttendeeField::Archived,
    AttendeeField::Important,
    AttendeeField::Sensitive,
    AttendeeField::NotificationLevel,
    AttendeeField::CallNotifications,
    AttendeeField::ReadMarker,
];

/// splitmix64: small, and the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// One conversation as the server keeps it for the account.
#[derive(Clone, Debug, Default)]
struct Kept {
    favorite: bool,
    archived: bool,
    important: bool,
    sensitive: bool,
    level: u8,
    calls: u8,
    read: i64,
    /// Messages from others, oldest first.
    messages: Vec<i64>,
}

struct Server {
    conversations: BTreeMap<String, Kept>,
    last_message: i64,
    reachable: bool,
    /// Whether Mark as Read answers with the conversation (`federation-v1`).
    federation: bool,
}

impl Server {
    fn new(federation: bool) -> Self {
        let mut server = Self { conversations: BTreeMap::new(), last_message: 0, reachable: true, federation };
        for token in TOKENS {
            server.last_message += 1;
            let kept = Kept { level: 1, calls: 1, messages: vec![server.last_message], ..Kept::default() };
            server.conversations.insert(token.to_string(), kept);
        }
        server
    }

    fn snapshot(&self, token: &str) -> Conversation {
        let kept = &self.conversations[token];
        let last = kept.messages.last().copied().unwrap_or(0);
        let mut conversation: Conversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": last,
            "lastMessage": {"id": last, "token": token, "actorType": "users", "actorId": "ben", "actorDisplayName": "Ben",
                "timestamp": last, "message": "Hi", "systemMessage": "", "messageType": "comment"}
        }))
        .expect("a conversation");
        conversation.is_favorite = kept.favorite;
        conversation.is_archived = kept.archived;
        conversation.is_important = kept.important;
        conversation.is_sensitive = kept.sensitive;
        conversation.notification_level = kept.level;
        conversation.notification_calls = kept.calls;
        conversation.last_read_message = kept.read;
        conversation.unread_messages = kept.messages.iter().filter(|id| **id > kept.read).count() as u32;
        conversation
    }

    fn snapshots(&self) -> Vec<Conversation> {
        TOKENS.iter().map(|token| self.snapshot(token)).collect()
    }

    /// The server takes an intent.
    fn take(&mut self, action: &Action) {
        let Some(token) = action.conversation().map(|key| key.token.clone()) else { return };
        let kept = self.conversations.get_mut(&token).expect("a conversation the server has");
        match action {
            Action::SetFavorite { favorite, .. } => kept.favorite = *favorite,
            Action::SetArchived { archived, .. } => kept.archived = *archived,
            Action::SetImportant { important, .. } => kept.important = *important,
            Action::SetSensitive { sensitive, .. } => kept.sensitive = *sensitive,
            Action::SetNotificationLevel { level, .. } => kept.level = level_of(*level),
            Action::SetCallNotifications { on, .. } => kept.calls = u8::from(*on),
            // Talk sets the marker where it is told, back or forth.
            Action::MarkRead { up_to, .. } => kept.read = *up_to,
            other => panic!("not one of the schedule's intents: {other:?}"),
        }
    }

    /// What its intent's request answers with, once taken: favourite answers nothing, Mark as Read the conversation
    /// only with `federation-v1`, the other settings the conversation (`driver::send_for_conversation`).
    fn answer(&self, action: &Action) -> Option<Conversation> {
        let token = &action.conversation()?.token;
        match action {
            Action::SetFavorite { .. } => None,
            Action::MarkRead { .. } if !self.federation => None,
            _ => Some(self.snapshot(token)),
        }
    }

    /// Another device or another person changes a conversation, as described.
    fn elsewhere(&mut self, random: &mut Random) -> String {
        let token = TOKENS[random.below(TOKENS.len())];
        let next_message = self.last_message + 1;
        let kept = self.conversations.get_mut(token).expect("a conversation");
        let what = match random.below(8) {
            0 => {
                kept.favorite = !kept.favorite;
                format!("favourite {}", kept.favorite)
            }
            1 => {
                kept.archived = !kept.archived;
                format!("archived {}", kept.archived)
            }
            2 => {
                kept.important = !kept.important;
                format!("important {}", kept.important)
            }
            3 => {
                kept.sensitive = !kept.sensitive;
                format!("sensitive {}", kept.sensitive)
            }
            4 => {
                kept.level = 1 + random.below(3) as u8;
                format!("notifications {}", kept.level)
            }
            5 => {
                kept.calls = 1 - kept.calls.min(1);
                format!("calls {}", kept.calls)
            }
            6 => {
                kept.read = kept.messages.last().copied().unwrap_or(0);
                format!("read to {}", kept.read)
            }
            _ => {
                kept.messages.push(next_message);
                self.last_message = next_message;
                // Talk unarchives as a message is posted, by the account's Unarchive on New Messages.
                let unarchived = kept.archived && random.chance(50);
                if unarchived {
                    kept.archived = false;
                }
                format!("message {next_message}{}", if unarchived { ", unarchived" } else { "" })
            }
        };
        format!("elsewhere {token}: {what}")
    }
}

fn level_of(level: NotificationLevel) -> u8 {
    match level {
        NotificationLevel::Default => 0,
        NotificationLevel::Always => 1,
        NotificationLevel::Mention => 2,
        NotificationLevel::Never => 3,
    }
}

fn key(token: &str) -> ConversationKey {
    AccountKey::from_kept("ann@cloud.example.com").conversation(token)
}

fn status(status: u16) -> talk_api::Error {
    talk_api::Error::Status { what: "a change", status, message: None }
}

/// A request on its way: `answer` is `None` until the server has handled it, then what it answers.
enum Flight {
    /// `Some(None)` once handled: the server could not be reached.
    List { request: Request, answer: Option<Option<Vec<Conversation>>> },
    Room { key: ConversationKey, sent: Clock, answer: Option<Option<Box<Conversation>>> },
    Intent { intent: Box<Intent>, sent: Clock, answer: Option<talk_api::Result<Option<Box<Conversation>>>> },
}

impl Flight {
    fn handled(&self) -> bool {
        match self {
            Flight::List { answer, .. } => answer.is_some(),
            Flight::Room { answer, .. } => answer.is_some(),
            Flight::Intent { answer, .. } => answer.is_some(),
        }
    }

    fn describe(&self) -> String {
        match self {
            Flight::List { request, .. } => format!("list@{}", request.number),
            Flight::Room { key, sent, .. } => format!("room {}@{}", key.token, sent.ticks()),
            Flight::Intent { intent, sent, .. } => format!("intent #{}@{}", intent.id.0, sent.ticks()),
        }
    }
}

/// Where a pending field's intent stands, by the rule: what the store should hold.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Waiting,
    InFlight,
    Done(Clock),
}

#[derive(Clone, Debug)]
struct Expected {
    intent: IntentId,
    value: FieldValue,
    stage: Stage,
}

struct Run {
    random: Random,
    server: Server,
    list: AccountList,
    queue: Queue<()>,
    refresh: Refresh,
    now: Instant,
    /// Seconds since the epoch, as the list's requests read it.
    seconds: i64,
    /// The driver's `offline`: an intent found the server out of reach, and no list has answered since.
    offline: bool,
    flights: Vec<Flight>,
    expected: BTreeMap<(String, AttendeeField), Expected>,
    /// The intents waiting for the server after it could not be reached.
    out_of_reach: BTreeSet<IntentId>,
    /// The intents whose failure is to be told: refused by the server, or dropped after waiting too long.
    to_tell: BTreeSet<IntentId>,
    /// How many times each intent's failure was told.
    told: BTreeMap<IntentId, u32>,
    settling: bool,
    /// The list that left once every intent was answered, and whether it is in.
    last_list: Option<Clock>,
    last_list_in: bool,
    schedule: Vec<String>,
}

impl Run {
    fn new(seed: u64) -> Self {
        let mut random = Random(seed);
        let server = Server::new(random.chance(50));
        let mut run = Self {
            random,
            server,
            list: AccountList::default(),
            queue: Queue::default(),
            refresh: Refresh::default(),
            now: Instant::now(),
            seconds: 1_000,
            offline: false,
            flights: Vec::new(),
            expected: BTreeMap::new(),
            out_of_reach: BTreeSet::new(),
            to_tell: BTreeSet::new(),
            told: BTreeMap::new(),
            settling: false,
            last_list: None,
            last_list_in: false,
            schedule: Vec::new(),
        };
        // The first list, answered.
        let first = run.list.request(run.seconds).expect("the first list");
        run.list.back();
        run.list.answered(first, Fetched { conversations: run.server.snapshots(), talk_hash: Some("h".into()), modified_before: Some(run.seconds) });
        run.list.take_rises();
        run.note(format!("federation-v1 {}", run.server.federation));
        run
    }

    fn note(&mut self, line: String) {
        self.schedule.push(line);
    }

    fn fail(&self, seed: u64, problem: &str) -> String {
        let mut text = format!("seed {seed}: {problem}\nreplay with VOX_INTERLEAVE_SEED={seed}\nschedule:\n");
        for (index, line) in self.schedule.iter().enumerate() {
            text.push_str(&format!("  {index:3} {line}\n"));
        }
        text
    }

    // The steps.

    /// The person changes something on a conversation (`AccountDriver::queue`).
    fn act(&mut self) {
        let token = TOKENS[self.random.below(TOKENS.len())];
        let Some(shown) = self.list.get(token).cloned() else { return };
        let conversation = key(token);
        let action = match self.random.below(7) {
            0 => Action::SetFavorite { conversation, favorite: !shown.is_favorite },
            1 => Action::SetArchived { conversation, archived: !shown.is_archived },
            2 => Action::SetImportant { conversation, important: !shown.is_important },
            3 => Action::SetSensitive { conversation, sensitive: !shown.is_sensitive },
            4 => {
                let level = [NotificationLevel::Always, NotificationLevel::Mention, NotificationLevel::Never][self.random.below(3)];
                Action::SetNotificationLevel { conversation, level }
            }
            5 => Action::SetCallNotifications { conversation, on: shown.notification_calls == 0 },
            _ => Action::MarkRead { conversation, up_to: shown.last_message.as_ref().map_or(0, |message| message.id) },
        };
        let id = self.queue.next_id();
        let (intent, replaced) = self.queue.push(Intent { id, origin: Origin::Person(Gesture::Menu), action }, None);
        self.list.change(&intent);
        for (field, value) in intent.action.pending() {
            self.expected.insert((token.to_string(), field), Expected { intent: intent.id, value, stage: Stage::Waiting });
        }
        let replaced: Vec<u64> = replaced.iter().map(|queued| queued.intent.id.0).collect();
        self.note(format!("act #{} {:?}{}", intent.id.0, intent.action, if replaced.is_empty() { String::new() } else { format!(", replacing {replaced:?}") }));
    }

    /// A lane's next intent leaves (`AccountDriver::run_lane`).
    fn send(&mut self) {
        let lanes = self.queue.lanes_waiting();
        if lanes.is_empty() {
            return;
        }
        let lane = lanes[self.random.below(lanes.len())].clone();
        if self.offline && self.queue.waits_for_server(&lane) {
            return;
        }
        let Some(intent) = self.queue.next(&lane) else { return };
        let sent = self.list.tick();
        self.queue.sent(intent.id, sent);
        self.list.intent_sent(&intent, sent);
        self.out_of_reach.remove(&intent.id);
        for expected in self.expected.values_mut().filter(|expected| expected.intent == intent.id) {
            expected.stage = Stage::InFlight;
        }
        self.note(format!("send #{} at {}", intent.id.0, sent.ticks()));
        self.flights.push(Flight::Intent { intent: Box::new(intent), sent, answer: None });
    }

    /// The server handles a request on its way: what it answers is fixed now, as the server's state is now.
    fn handle(&mut self) {
        let waiting: Vec<usize> = (0..self.flights.len()).filter(|index| !self.flights[*index].handled()).collect();
        if waiting.is_empty() {
            return;
        }
        let index = waiting[self.random.below(waiting.len())];
        let reachable = self.server.reachable;
        let line = match &mut self.flights[index] {
            Flight::List { request, answer } => {
                *answer = Some(reachable.then(|| self.server.snapshots()));
                format!("server: list@{}{}", request.number, if reachable { "" } else { " not reached" })
            }
            Flight::Room { key, sent, answer } => {
                *answer = Some(reachable.then(|| Box::new(self.server.snapshot(&key.token))));
                format!("server: room {}@{}{}", key.token, sent.ticks(), if reachable { "" } else { " not reached" })
            }
            Flight::Intent { intent, answer, .. } => {
                let id = intent.id.0;
                if !reachable {
                    // The answer is lost; the server may have taken it before the connection went.
                    let taken = self.random.chance(50);
                    if taken {
                        self.server.take(&intent.action);
                    }
                    *answer = Some(Err(status(504)));
                    format!("server: #{id} out of reach{}", if taken { ", taken" } else { "" })
                } else if self.random.chance(20) {
                    self.to_tell.insert(intent.id);
                    *answer = Some(Err(status(403)));
                    format!("server: #{id} refused")
                } else {
                    self.server.take(&intent.action);
                    let answered = self.server.answer(&intent.action);
                    let line = format!("server: #{id} taken{}", if answered.is_some() { ", answers the conversation" } else { "" });
                    *answer = Some(Ok(answered.map(Box::new)));
                    line
                }
            }
        };
        self.note(line);
    }

    /// An answer comes back.
    fn arrive(&mut self) -> Result<(), String> {
        let handled: Vec<usize> = (0..self.flights.len()).filter(|index| self.flights[*index].handled()).collect();
        if handled.is_empty() {
            return Ok(());
        }
        let flight = self.flights.remove(handled[self.random.below(handled.len())]);
        self.note(format!("answer: {}", flight.describe()));
        match flight {
            Flight::List { request, answer } => self.list_back(request, answer.expect("handled"))?,
            Flight::Room { key, sent, answer } => {
                // `AccountDriver::take_fetched`: not answered, the next list brings it.
                if let Some(conversation) = answer.expect("handled") {
                    self.list.fetched_alone(&key.token, sent, Some(*conversation));
                    self.list.take_rises();
                    self.snapshot_in(&key.token, sent);
                }
                if self.refresh.back(&key, self.now) {
                    self.plan();
                }
            }
            Flight::Intent { intent, sent, answer } => {
                let result = answer.expect("handled").map(|answered| answered.map(|conversation| *conversation));
                self.finish(*intent, sent, result);
            }
        }
        Ok(())
    }

    /// `AccountDriver::refresh`'s answer and `list_answered`.
    fn list_back(&mut self, request: Request, answer: Option<Vec<Conversation>>) -> Result<(), String> {
        let again = self.list.back();
        if let Some(conversations) = answer {
            self.list.answered(request, Fetched { conversations, talk_hash: Some("h".into()), modified_before: Some(self.seconds) });
            self.list.take_rises();
            for token in TOKENS {
                self.snapshot_in(token, request.sent());
            }
            // The server answers again: what waited for it goes (`AccountDriver::resume_intents`).
            self.offline = false;
            if self.last_list == Some(request.sent()) {
                self.last_list_in = true;
                self.converged("the list that left after the last intent is in")?;
            }
        }
        if again {
            self.request_list();
        }
        Ok(())
    }

    /// `AccountDriver::finish`, and `wait_for_server` where the server could not be reached.
    fn finish(&mut self, intent: Intent, sent: Clock, result: talk_api::Result<Option<Conversation>>) {
        let token = intent.action.conversation().expect("a conversation's intent").token.clone();
        match result {
            Err(error) if intent.action.waits_offline() && matches!(Kind::of(&error), Kind::Unreachable | Kind::Timeout) => {
                if self.queue.wait_for_server(intent.id, self.now) {
                    self.offline = true;
                    self.out_of_reach.insert(intent.id);
                }
            }
            Ok(answer) => {
                self.queue.finish(intent.id);
                if let Action::MarkRead { up_to, .. } = &intent.action {
                    self.list.read_state(&token, |reads| reads.answered(&token, *up_to));
                }
                let carries = answer.is_some();
                let finished = self.list.intent_answered(&intent, sent, answer);
                self.list.take_rises();
                // Its own fields: the answer is the server's word, or they wait for a fetch that leaves after it. The
                // others pending see the answer as a snapshot whose request left at `sent`.
                self.expected.retain(|(on, _), expected| {
                    if *on != token {
                        return true;
                    }
                    if expected.intent == intent.id {
                        return !carries;
                    }
                    !(carries && matches!(expected.stage, Stage::Done(at) if sent > at))
                });
                for expected in self.expected.values_mut().filter(|expected| expected.intent == intent.id) {
                    expected.stage = Stage::Done(finished);
                }
            }
            Err(_) => {
                self.queue.finish(intent.id);
                self.failed(&intent);
                self.refresh.mark(key(&token), false, self.now);
            }
        }
    }

    /// A failed intent's fields show the server's values again, and its failure is told.
    fn failed(&mut self, intent: &Intent) {
        self.list.intent_failed(intent);
        if let Action::MarkRead { conversation, .. } = &intent.action {
            let token = conversation.token.clone();
            self.list.read_state(&token, |reads| reads.failed(&token));
        }
        *self.told.entry(intent.id).or_default() += 1;
        self.expected.retain(|_, expected| expected.intent != intent.id);
    }

    /// A snapshot of `token` whose request left at `sent` is in: a pending field whose intent finished before it left
    /// yields to it.
    fn snapshot_in(&mut self, token: &str, sent: Clock) {
        self.expected.retain(|(on, _), expected| on != token || !matches!(expected.stage, Stage::Done(at) if sent > at));
    }

    /// The planner's turn (`AccountDriver::plan_refresh`), a quarter second on.
    fn plan(&mut self) {
        self.now += GATHER;
        let plan = self.refresh.plan(self.now);
        if plan.list {
            self.request_list();
        }
        for key in plan.rooms {
            let sent = self.list.tick();
            self.note(format!("fetch room {}@{}", key.token, sent.ticks()));
            self.flights.push(Flight::Room { key, sent, answer: None });
        }
    }

    /// A list asked for (`AccountDriver::refresh`): one at a time, another after it where one is on its way.
    fn request_list(&mut self) {
        let Some(request) = self.list.request(self.seconds) else {
            self.note("list asked for, after the one on its way".into());
            return;
        };
        self.note(format!("list@{} leaves{}", request.number, if request.since.is_none() { ", full" } else { "" }));
        if self.settling && self.last_list.is_none() && self.queue.entries().is_empty() {
            self.last_list = Some(request.sent());
        }
        self.flights.push(Flight::List { request, answer: None });
    }

    /// The list's timer.
    fn poll(&mut self) {
        self.seconds += 30;
        self.request_list();
    }

    fn network(&mut self) {
        self.server.reachable = !self.server.reachable;
        let line = format!("network {}", if self.server.reachable { "back" } else { "gone" });
        self.note(line);
    }

    /// `OFFLINE_LIMIT` passes (`AccountDriver::expire_offline_at`): what waited for the server that long is dropped.
    fn expire(&mut self) {
        self.now += OFFLINE_LIMIT;
        let expired = self.queue.expired(self.now);
        let ids: Vec<u64> = expired.iter().map(|queued| queued.intent.id.0).collect();
        self.note(format!("offline limit passes, dropping {ids:?}"));
        for queued in expired {
            self.out_of_reach.remove(&queued.intent.id);
            self.to_tell.insert(queued.intent.id);
            self.failed(&queued.intent);
        }
    }

    fn elsewhere(&mut self) {
        let line = self.server.elsewhere(&mut self.random);
        self.note(line);
    }

    // The checks.

    /// Rule 1, and what shows, after every step.
    fn check(&self) -> Result<(), String> {
        for token in TOKENS {
            let shown = self.list.get(token).ok_or_else(|| format!("{token} is not in the list"))?;
            let snapshot = self.list.server(token).ok_or_else(|| format!("{token} has no server snapshot"))?;
            let pending = self.list.pending(token);
            for field in FIELDS {
                let held = pending.and_then(|attendee| attendee.pending(field));
                let expected = self.expected.get(&(token.to_string(), field));
                match (held, expected) {
                    (None, None) => {}
                    (None, Some(expected)) => {
                        return Err(format!("stale override (rule 1): {token}'s {field:?} of intent #{} ({:?}, {:?}) was taken back", expected.intent.0, expected.value, expected.stage));
                    }
                    (Some(held), None) => {
                        return Err(format!("{token}'s {field:?} of intent #{} ({:?}, {:?}) is still pending past what ends it", held.intent.0, held.value, held.state));
                    }
                    (Some(held), Some(expected)) => {
                        let stage = match held.state {
                            IntentState::Waiting => Stage::Waiting,
                            IntentState::InFlight { .. } => Stage::InFlight,
                            IntentState::Done { finished } => Stage::Done(finished),
                            ref other => return Err(format!("{token}'s {field:?} pending in state {other:?}")),
                        };
                        if held.intent != expected.intent || held.value != expected.value || stage != expected.stage {
                            return Err(format!("{token}'s {field:?} pending as #{} {:?} {stage:?}, by the rule #{} {:?} {:?}", held.intent.0, held.value, expected.intent.0, expected.value, expected.stage));
                        }
                    }
                }
                if field == AttendeeField::ReadMarker {
                    match expected.map(|expected| &expected.value) {
                        // Read here up to a marker the snapshot's last message is not past: nothing shows unread.
                        Some(FieldValue::Marker(marker)) => {
                            let last = snapshot.last_message.as_ref().map_or(0, |message| message.id);
                            if last <= *marker && shown.unread_messages != 0 {
                                return Err(format!("{token} read to {marker} here shows {} unread", shown.unread_messages));
                            }
                        }
                        _ => {
                            if (shown.last_read_message, shown.unread_messages) != (snapshot.last_read_message, snapshot.unread_messages) {
                                return Err(format!(
                                    "{token} shows read to {} with {} unread, the server's snapshot {} with {}",
                                    shown.last_read_message, shown.unread_messages, snapshot.last_read_message, snapshot.unread_messages
                                ));
                            }
                        }
                    }
                    continue;
                }
                let want = expected.map_or_else(|| field.read(snapshot), |expected| expected.value.clone());
                if field.read(shown) != want {
                    return Err(format!("{token}'s {field:?} shows {:?}, {want:?} by the rule", field.read(shown)));
                }
            }
        }
        Ok(())
    }

    /// Rule 2: nothing pending, every field the server's.
    fn converged(&self, when: &str) -> Result<(), String> {
        if !self.queue.entries().is_empty() {
            return Err(format!("{when}: intents still queued"));
        }
        for token in TOKENS {
            if let Some(pending) = self.list.pending(token) {
                return Err(format!("{when}: {token} still has pending fields: {pending:?}"));
            }
            let shown = self.list.get(token).ok_or_else(|| format!("{when}: {token} is not in the list"))?;
            let truth = self.server.snapshot(token);
            for field in FIELDS {
                if field.read(shown) != field.read(&truth) {
                    return Err(format!("{when}: {token}'s {field:?} shows {:?}, the server has {:?} (rule 2)", field.read(shown), field.read(&truth)));
                }
            }
            if shown.unread_messages != truth.unread_messages {
                return Err(format!("{when}: {token} shows {} unread, the server has {} (rule 2)", shown.unread_messages, truth.unread_messages));
            }
        }
        Ok(())
    }

    /// Rule 3's count: each failure told once, nothing else told.
    fn told_once(&self) -> Result<(), String> {
        for (intent, times) in &self.told {
            if !self.to_tell.contains(intent) {
                return Err(format!("intent #{} was told as failed, and did not fail (rule 3)", intent.0));
            }
            if *times != 1 {
                return Err(format!("intent #{}'s failure was told {times} times (rule 3)", intent.0));
            }
        }
        if let Some(untold) = self.to_tell.iter().find(|intent| !self.told.contains_key(intent)) {
            return Err(format!("intent #{} failed and was not told (rule 3)", untold.0));
        }
        Ok(())
    }

    // Running.

    /// One step of the schedule, of any kind; a kind with nothing to do now does nothing.
    fn step(&mut self) -> Result<(), String> {
        match self.random.below(100) {
            0..=19 => self.act(),
            20..=34 => self.send(),
            35..=49 => self.handle(),
            50..=69 => self.arrive()?,
            70..=77 => self.plan(),
            78..=85 => self.poll(),
            86..=93 => self.elsewhere(),
            94..=97 => self.network(),
            _ => {
                if !self.out_of_reach.is_empty() {
                    self.expire();
                }
            }
        }
        self.check()
    }

    /// The person and the other device stop and the server stays reachable: everything on its way comes back, in any
    /// order, and a list leaves once every intent is answered.
    fn settle(&mut self) -> Result<(), String> {
        self.settling = true;
        if !self.server.reachable {
            self.network();
        }
        for _ in 0..20_000 {
            let quiet = self.flights.is_empty() && self.queue.entries().is_empty() && !self.refresh.is_waiting();
            if quiet && self.last_list_in {
                return self.converged("every answer is in");
            }
            match self.random.below(5) {
                0 => self.send(),
                1 => self.handle(),
                2 => self.arrive()?,
                3 => self.plan(),
                // The list's timer: what waits for the server goes once a list answers, and the last list leaves.
                _ => {
                    if self.offline || (self.last_list.is_none() && self.queue.entries().is_empty()) {
                        self.poll();
                    }
                }
            }
            self.check()?;
        }
        Err("did not settle".into())
    }

    fn run(&mut self) -> Result<(), String> {
        for _ in 0..STEPS {
            self.step()?;
        }
        self.settle()?;
        self.told_once()
    }
}

fn run_seed(seed: u64) -> Result<(), String> {
    let mut run = Run::new(seed);
    run.run().map_err(|problem| run.fail(seed, &problem))
}

#[test]
fn the_pending_layer_converges_in_any_order_of_answers_and_fetches() {
    if let Some(seed) = std::env::var("VOX_INTERLEAVE_SEED").ok().and_then(|seed| seed.parse().ok()) {
        if let Err(failure) = run_seed(seed) {
            panic!("{failure}");
        }
        return;
    }
    let seeds = std::env::var("VOX_INTERLEAVE_SEEDS").ok().and_then(|seeds| seeds.parse().ok()).unwrap_or(SEEDS);
    for seed in 0..seeds {
        if let Err(failure) = run_seed(seed) {
            panic!("{failure}");
        }
    }
}
