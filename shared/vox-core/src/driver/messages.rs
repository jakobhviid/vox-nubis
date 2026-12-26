//! The messages lane, the outbox, run by the account's driver (docs/store.md, 3.6): every message written here (the
//! person's from a composer or a notification, an agent's once confirmed) and the person's edits, deletions and
//! reactions, as intents in one queue per account (`store::intents`), whether their conversation is open or not.
//!
//! - **On disk before it leaves:** a conversation's sends are written whole ([`AccountFiles::save_outbox`], the
//!   intents' table), the one about to go marked as sending, before each request; a send that was on its way when the
//!   app stopped comes back unconfirmed. Edits, deletions and reactions are kept in memory only (D5).
//! - **The open timeline draws the queue:** each change of a conversation's lane is told to its views'
//!   driver ([`OpenConversations::from_store`]) with the server's answers to put into its timeline, so a sent message
//!   replaces its pending entry in one step.
//! - **Offline:** a send refused at the connection waits for the server, never dropped; an edit, a deletion or a
//!   reaction waits too, dropped with its words after `OFFLINE_LIMIT` (D5). While a message waits so or is
//!   unconfirmed, its lane is tried again every [`TRY_AGAIN_EVERY`] (as the outbox was), and with every list answered.
//! - **Failures are said once:** to the conversation's open views where it shows (`ConversationEvent::Problem`,
//!   `EditFailed`), otherwise in the outcomes' feed ([`AccountDriver::take_outcomes`]).

use super::*;
use crate::conversation::{ConversationEvent, StoreAnswer};
use crate::failure::Kind;
use crate::i18n::{fill, tr};
use crate::sending::{self, Posted};
use crate::session::FileReferences;
use crate::store::intents::{IntentOutcome, IntentState, MessageChange, NewMessage};
use crate::timeline::Outgoing;

/// How often a conversation's messages lane is tried again while a message in it waits for the server or for its
/// echo: the outbox's own interval, kept while anything waits so and never otherwise (PRINCIPLES.md, 14).
pub const TRY_AGAIN_EVERY: Duration = Duration::from_secs(10);

/// What a lane's next step is, decided under the lock.
enum Step {
    /// Look for the unconfirmed messages' echoes among the server's recent messages, asked at this reading of the
    /// clock.
    Settle(Session, Vec<(IntentId, NewMessage)>, Clock),
    /// Send this intent, which left at this reading of the clock.
    Send(Box<Intent>, Session),
}

impl AccountDriver {
    /// Where the outbox's files are read from (`session::FileReferences`): the platform's, given once it has them
    /// (Linux's paths, the Mac's bookmarks). A file waits its turn until then.
    pub fn read_files_with(&self, files: Arc<dyn FileReferences>) {
        *lock(&self.inner.file_references) = Some(files);
        self.run_message_lanes();
    }

    fn file_references(&self) -> Option<Arc<dyn FileReferences>> {
        lock(&self.inner.file_references).clone()
    }

    /// The conversation `token`'s outbox and its changes to messages not answered yet, as its timeline shows them.
    pub fn pending_in(&self, token: &str) -> (Vec<Outgoing>, Vec<MessageChange>) {
        let state = self.state();
        (state.intents.outbox(token), state.intents.message_changes(token))
    }

    /// Retry on a failed message: it goes again in its turn. Whether there was one.
    pub fn retry_send(&self, token: &str, reference_id: &str) -> bool {
        let retried = {
            let mut state = self.state();
            let Some(queued) = state.intents.send_by_reference(token, reference_id) else { return false };
            let (id, over) = (queued.intent.id, failure_said(queued));
            state.upload_retries.remove(reference_id);
            state.intents.retry(id).then_some(over)
        };
        let retried = retried.is_some_and(|over| {
            self.failure_over(token, over);
            true
        });
        if retried {
            self.lane_changed(token, Vec::new());
            self.run_messages_of(token);
        }
        retried
    }

    /// Discard on a message waiting or failed: out of the outbox unsent. Not while it is on its way, as its outcome is
    /// not known yet (`Outgoing::can_discard`).
    pub fn discard_send(&self, token: &str, reference_id: &str) -> Option<Outgoing> {
        self.take_send(token, reference_id, Outgoing::can_discard)
    }

    /// Edit on a message waiting or failed: out of the outbox, to change in the composer, only while it has not left
    /// (`Outgoing::can_take_back`), so one on its way or unconfirmed is never taken back and sent too.
    pub fn take_back_send(&self, token: &str, reference_id: &str) -> Option<Outgoing> {
        self.take_send(token, reference_id, Outgoing::can_take_back)
    }

    fn take_send(&self, token: &str, reference_id: &str, may: fn(&Outgoing) -> bool) -> Option<Outgoing> {
        let taken = {
            let mut state = self.state();
            let queued = state.intents.send_by_reference(token, reference_id)?;
            let outgoing = queued.intent.action.new_message()?.outgoing(&queued.state);
            if !may(&outgoing) {
                return None;
            }
            let (id, over) = (queued.intent.id, failure_said(queued));
            let removed = state.intents.finish(id);
            drop(state);
            self.failure_over(token, over);
            let mut state = self.state();
            state.upload_retries.remove(reference_id);
            if let Some(waiter) = removed.and_then(|queued| queued.waiter) {
                let _ = waiter.send(Ok(Acted::default()));
            }
            outgoing
        };
        if let crate::timeline::OutgoingContent::File { source, .. } = &taken.content {
            if let Some(files) = self.file_references() {
                files.release(source);
            }
        }
        self.lane_changed(token, Vec::new());
        self.run_messages_of(token);
        Some(taken)
    }

    /// The outcomes in the feed since the last take, oldest first (docs/store.md, 7.1). [`AccountEvent::Intents`]
    /// is told once until they are taken.
    pub fn take_outcomes(&self) -> Vec<IntentOutcome> {
        let mut state = self.state();
        state.outcomes_told = false;
        std::mem::take(&mut state.outcomes)
    }

    /// Puts an outcome in the feed, waking the platform once until it takes them.
    pub(super) fn feed(&self, outcome: IntentOutcome) {
        let wake = {
            let mut state = self.state();
            state.outcomes.push(outcome);
            !std::mem::replace(&mut state.outcomes_told, true)
        };
        if wake {
            self.tell(vec![AccountEvent::Intents]);
        }
    }

    /// A failure of the messages lane, said once: to the conversation's open views, else in the feed.
    pub(super) fn say_failure(&self, intent: &Intent, event: ConversationEvent, words: String, kind: Option<Kind>) {
        let token = intent.action.conversation().map(|key| key.token.clone());
        if let (Some(views), Some(token)) = (self.inner.views.get(), &token) {
            if views.is_open(token) {
                views.tell_views(token, event);
                return;
            }
        }
        self.feed(IntentOutcome { intent: intent.id, token, what: intent.action.failure_action(), failed: Some(words), kind });
    }

    /// A failed message retried, discarded or taken back: its words leave the open view's problem bar, if they are
    /// what it shows (`ConversationEvent::ProblemOver`).
    fn failure_over(&self, token: &str, over: Option<String>) {
        if let (Some(views), Some(over)) = (self.inner.views.get(), over) {
            if views.is_open(token) {
                views.tell_views(token, ConversationEvent::ProblemOver(over));
            }
        }
    }

    /// The conversation's lane changed with nothing from the server: on disk, and its timeline told.
    pub(super) fn lane_changed_now(&self, token: &str) {
        self.lane_changed(token, Vec::new());
    }

    /// Whether the platform has not given its file references yet.
    pub(super) fn file_references_missing(&self) -> bool {
        lock(&self.inner.file_references).is_none()
    }

    /// An intent asked through `act` with nobody waiting ended: the person's (not what they saw) and an agent's go in
    /// the feed, answered or not, so the app that asked hears; consequences and the protocol's are nobody's to hear.
    pub(super) fn feed_outcome(&self, intent: &Intent, error: Option<&talk_api::Error>) {
        match intent.origin {
            Origin::Person(Gesture::Seen) | Origin::Consequence { .. } | Origin::Protocol(_) => return,
            Origin::Person(_) | Origin::Agent { .. } => {}
        }
        let what = intent.action.failure_action();
        self.feed(IntentOutcome {
            intent: intent.id,
            token: intent.action.conversation().map(|key| key.token.clone()),
            what,
            failed: error.map(|error| crate::failure::say(what, error)),
            kind: error.map(Kind::of),
        });
    }

    /// The conversation's lane changed: its sends on disk as they are now, and its open timeline told, with the
    /// server's `answers` to put in.
    fn lane_changed(&self, token: &str, answers: Vec<StoreAnswer>) {
        self.keep_outbox(token);
        let (outbox, changes) = self.pending_in(token);
        if let Some(views) = self.inner.views.get() {
            views.from_store(token, outbox, changes, answers);
        }
    }

    /// Writes the conversation's sends as the queue has them now. Writes are taken one at a time with their snapshot,
    /// so an older snapshot is never written over a newer one, and a restore never reads between the two. Where the
    /// outboxes kept from before are not in the queue yet (a send in the first moments of a start), they are read in
    /// first: the conversation's outbox is written whole, and would drop them.
    fn keep_outbox(&self, token: &str) {
        let Some(files) = self.files() else { return };
        let _writing = lock(&self.inner.outbox_writes);
        let (key, restored) = {
            let state = self.state();
            let Some(key) = state.session.as_ref().map(|session| session.account.key()).or_else(|| state.kept_account.as_ref().map(|key| key.as_str().to_string())) else {
                return;
            };
            let restored = state.outboxes_restored.as_deref() == Some(key.as_str());
            (key, restored)
        };
        if !restored {
            self.restore_outboxes_holding(&files, &key);
        }
        let outbox = self.state().intents.outbox(token);
        if let Err(error) = files.save_outbox(&key, token, &outbox) {
            log::error!("the outbox was not kept: {error}");
        }
    }

    /// Puts the outboxes kept on disk for `account` into the queue, behind what it holds, each message once (by its
    /// reference id): at a start, and as the account connects. A message that was on its way is unconfirmed.
    pub(super) fn restore_outboxes(&self, account: &str) {
        let Some(files) = self.files() else { return };
        let _writing = lock(&self.inner.outbox_writes);
        self.restore_outboxes_holding(&files, account);
    }

    /// [`Self::restore_outboxes`], the outboxes' writes already held.
    fn restore_outboxes_holding(&self, files: &crate::files::AccountFiles, account: &str) {
        let key = AccountKey::from_kept(account);
        let kept = files.outboxes(account);
        let mut tokens = Vec::new();
        {
            let mut state = self.state();
            for (token, outbox) in kept {
                for outgoing in outbox {
                    if state.intents.send_by_reference(&token, &outgoing.reference_id).is_some() {
                        continue;
                    }
                    let (message, kept_state) = NewMessage::kept(outgoing);
                    let id = state.intents.next_id();
                    let intent = Intent { id, origin: Origin::Person(Gesture::Key), action: Action::Send { conversation: key.conversation(&token), message } };
                    state.intents.restore(intent, kept_state);
                    if !tokens.contains(&token) {
                        tokens.push(token.clone());
                    }
                }
            }
            state.outboxes_restored = Some(account.to_owned());
        }
        if !tokens.is_empty() {
            log::info!("the outbox holds messages of {} conversations from before", tokens.len());
            self.try_again_soon();
        }
    }

    /// Runs every conversation's messages lane that has something to do.
    pub(super) fn run_message_lanes(&self) {
        let keys: Vec<ConversationKey> = {
            let state = self.state();
            let mut keys: Vec<ConversationKey> = Vec::new();
            for queued in state.intents.entries() {
                if let (true, Some(key)) = (queued.intent.action.is_message(), queued.intent.action.conversation()) {
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                }
            }
            keys
        };
        for key in keys {
            self.run_messages(key, true);
        }
    }

    fn run_messages_of(&self, token: &str) {
        if let Some(key) = self.key(token) {
            self.run_messages(key, false);
        }
    }

    /// Sends the messages lane of `key` in order until nothing in it can go now. `probe`: tried again by the timer or
    /// the platform, so a lane waiting for the server tries once (a send is the outbox's own way to find it back).
    pub(super) fn run_messages(&self, key: ConversationKey, probe: bool) {
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move { driver.messages_loop(key, signin, probe).await });
    }

    async fn messages_loop(&self, key: ConversationKey, signin: u64, mut probe: bool) {
        let lane = Lane::Messages(key.clone());
        loop {
            let step = {
                let mut state = self.state();
                if !self.current(signin) {
                    return;
                }
                let Some(session) = state.session.clone() else { return };
                if state.intents.waits_for_server(&lane) && !probe {
                    return;
                }
                let first = state.intents.entries().iter().find(|queued| queued.intent.action.lane() == lane && !queued.is_failed_message());
                if first.is_some_and(|queued| queued.state == IntentState::Unconfirmed) {
                    let unconfirmed = state
                        .intents
                        .entries()
                        .iter()
                        .filter(|queued| queued.intent.action.lane() == lane && queued.state == IntentState::Unconfirmed)
                        .filter_map(|queued| queued.intent.action.new_message().map(|message| (queued.intent.id, message.clone())))
                        .collect();
                    Step::Settle(session, unconfirmed, state.list.tick())
                } else {
                    let Some(intent) = state.intents.next(&lane) else { return };
                    let sent = state.list.tick();
                    state.intents.sent(intent.id, sent);
                    Step::Send(Box::new(intent), session)
                }
            };
            probe = false;
            match step {
                Step::Settle(session, unconfirmed, asked) => match sending::recent(&session.client, &key.token).await {
                    Ok(recent) => {
                        if !self.current(signin) {
                            return;
                        }
                        self.settled(&key, &session, unconfirmed, recent, asked);
                    }
                    Err(error) if error.status() == Some(401) => return self.signed_out_by_server(),
                    // Not answered: it stays unconfirmed, and the timer asks again.
                    Err(_) => {
                        self.tell_waiting(&key);
                        self.try_again_soon();
                        return;
                    }
                },
                Step::Send(intent, session) => {
                    // On disk, marked as sending, before it leaves (PRINCIPLES.md, 1).
                    self.lane_changed(&key.token, Vec::new());
                    match &intent.action {
                        Action::Send { message, .. } if message.is_file() => {
                            let message = message.clone();
                            self.start_upload(&key, *intent, &message, &session).await;
                        }
                        Action::Send { message, .. } => {
                            let posted = sending::send_text(&session.client, &session.talk(), &intent.ticket(), &key.token, message).await;
                            if !self.current(signin) {
                                return;
                            }
                            self.message_answered(&key, &intent, posted);
                        }
                        _ => {
                            let result = change_request(&session, &intent).await;
                            if !self.current(signin) {
                                return;
                            }
                            self.change_answered(&key, &intent, result);
                        }
                    }
                }
            }
        }
    }

    /// Starts a file's upload beside the lane: what is not a message behind it may go meanwhile, no message does.
    async fn start_upload(&self, key: &ConversationKey, intent: Intent, message: &NewMessage, session: &Session) {
        let crate::timeline::OutgoingContent::File { source, .. } = &message.content else { return };
        let Some(files) = self.file_references() else {
            // Nothing to read it with yet: it waits, and goes once the platform gives its references.
            self.state().intents.wait_again(intent.id);
            self.lane_changed(&key.token, Vec::new());
            return;
        };
        let opened = crate::session::open_file(files.as_ref(), source).await;
        let (file, size) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                files.release(source);
                log::warn!("a queued file cannot be read: {error}");
                return self.message_answered(key, &intent, Posted::Refused { words: sending::unreadable(), kind: Kind::Local(error.kind()), error: None });
            }
        };
        let upload = match sending::upload(&session.client, &session.talk(), &session.account.user_id, intent.ticket(), &key.token, message) {
            Ok(upload) => upload,
            Err(posted) => {
                files.release(source);
                return self.message_answered(key, &intent, posted);
            }
        };
        let (driver, signin, key, source) = (self.clone(), self.signin(), key.clone(), source.clone());
        let reference_id = message.reference_id.clone();
        let views = self.inner.views.get().cloned();
        let token = key.token.clone();
        let progress = move |transfer: talk_api::files::Transfer| {
            if let Some(views) = &views {
                views.tell_views(&token, ConversationEvent::Progress { reference_id: reference_id.clone(), done: transfer.done, total: transfer.total.unwrap_or(size) });
            }
        };
        self.spawn(async move {
            let result = upload.run(file, size, progress).await;
            files.release(&source);
            if !driver.current(signin) {
                return;
            }
            let posted = sending::after_upload(result);
            if matches!(posted, Posted::FilePosted) {
                files.sent(&source);
            }
            driver.message_answered(&key, &intent, posted);
            driver.run_messages(key, false);
        });
    }

    /// The messages queued in `key`'s lane behind one that waits: their callers hear that they wait too.
    fn tell_waiting(&self, key: &ConversationKey) {
        let waiters = self.state().intents.take_message_waiters(&Lane::Messages(key.clone()));
        for waiter in waiters {
            let _ = waiter.send(Ok(Acted { waiting: true, ..Acted::default() }));
        }
    }

    /// A message's request came back (the module's rules, `crate::sending`).
    fn message_answered(&self, key: &ConversationKey, intent: &Intent, posted: Posted) {
        let token = key.token.as_str();
        let reference_id = intent.action.new_message().map(|message| message.reference_id.clone()).unwrap_or_default();
        match posted {
            Posted::Answered(message) => {
                let id = message.id;
                let waiter = {
                    let mut state = self.state();
                    state.upload_retries.remove(&reference_id);
                    state.intents.finish(intent.id).and_then(|queued| queued.waiter)
                };
                self.lane_changed(token, vec![StoreAnswer::Message(message)]);
                match waiter {
                    Some(waiter) => {
                        let _ = waiter.send(Ok(Acted { message: Some(id), ..Acted::default() }));
                    }
                    None => self.feed_outcome(intent, None),
                }
                self.after_writing(key, intent, id);
                self.server_answered();
            }
            Posted::FilePosted => {
                {
                    let mut state = self.state();
                    state.upload_retries.remove(&reference_id);
                    state.intents.touch(intent.id, crate::now_seconds());
                    state.intents.unconfirmed(intent.id);
                }
                self.lane_changed(token, Vec::new());
                self.try_again_soon();
                self.server_answered();
            }
            Posted::NotSent(error) => {
                let waiter = {
                    let mut state = self.state();
                    if !state.intents.wait_for_server(intent.id, Instant::now()) {
                        return;
                    }
                    state.offline = true;
                    state.offline_errors.insert(intent.id, error);
                    take_waiter(&mut state, intent.id)
                };
                log::info!("{} waits for the server", intent.action.what());
                if let Some(waiter) = waiter {
                    let _ = waiter.send(Ok(Acted { waiting: true, ..Acted::default() }));
                }
                self.tell_waiting(key);
                self.lane_changed(token, Vec::new());
                // Its row takes the waiting look (`AccountDriver::waiting_for_server`).
                self.list_touched();
                self.try_again_soon();
            }
            Posted::Unknown => {
                let waiter = {
                    let mut state = self.state();
                    state.intents.unconfirmed(intent.id);
                    take_waiter(&mut state, intent.id)
                };
                if let Some(waiter) = waiter {
                    let _ = waiter.send(Ok(Acted { waiting: true, ..Acted::default() }));
                }
                self.tell_waiting(key);
                self.lane_changed(token, Vec::new());
                self.try_again_soon();
            }
            Posted::BrokeOff(error) => {
                let again = {
                    let mut state = self.state();
                    let tries = state.upload_retries.entry(reference_id.clone()).or_default();
                    *tries += 1;
                    let again = *tries <= sending::UPLOAD_RETRIES;
                    if again {
                        state.intents.wait_again(intent.id);
                    } else {
                        state.upload_retries.remove(&reference_id);
                    }
                    again
                };
                if again {
                    self.lane_changed(token, Vec::new());
                } else {
                    let words = crate::failure::why(crate::failure::Action::SendFile, &error);
                    self.message_answered(key, intent, Posted::Refused { words, kind: Kind::of(&error), error: Some(error) });
                }
            }
            Posted::Refused { words, kind, error } => {
                let waiter = self.state().intents.fail_message(intent.id, words.clone(), kind);
                self.lane_changed(token, Vec::new());
                let sentence = refused_sentence(intent, &words);
                self.say_failure(intent, ConversationEvent::Problem(sentence.clone()), sentence, Some(kind));
                if let Some(waiter) = waiter {
                    let _ = waiter.send(match error {
                        Some(error) => Err(error),
                        None => Ok(Acted { not_sent: Some(words), ..Acted::default() }),
                    });
                }
                // The refusal may be the person's permissions changing: the conversation is fetched alone.
                self.stale(token);
                self.server_answered();
            }
        }
    }

    /// What follows a message posted: the person's reads the conversation up to it (`ReadAfterWriting`), on every
    /// device, as writing does; an agent's has its row follow from the server.
    fn after_writing(&self, key: &ConversationKey, intent: &Intent, message: i64) {
        match intent.origin {
            Origin::Person(_) => {
                // Writing ends a Mark Unread from Here's hold, as reading on does.
                self.came_back(&key.token);
                let origin = Origin::Consequence { of: Some(intent.id), rule: ConsequenceRule::ReadAfterWriting };
                self.act(origin, Action::MarkRead { conversation: key.clone(), up_to: message });
            }
            _ => {
                mark_stale(&mut self.state(), key.clone());
                self.plan_refresh();
            }
        }
    }

    /// The unconfirmed messages' echoes were looked for in `recent`: those found are sent (their answers put in the
    /// timeline), the texts not found go again, a file not found within `UNCONFIRMED_FILE_SECONDS` is failed.
    fn settled(&self, key: &ConversationKey, session: &Session, unconfirmed: Vec<(IntentId, NewMessage)>, recent: Vec<Message>, asked: Clock) {
        let now = crate::now_seconds();
        let mut answers = Vec::new();
        let mut done = Vec::new();
        let mut failed = Vec::new();
        {
            let mut state = self.state();
            for (id, message) in unconfirmed {
                if let Some(echo) = recent.iter().find(|echo| echo.reference_id.as_deref() == Some(message.reference_id.as_str())) {
                    let waiter = state.intents.finish(id).and_then(|queued| queued.waiter);
                    answers.push(StoreAnswer::Message(Box::new(echo.clone())));
                    done.push((id, echo.id, waiter));
                } else if !message.is_file() {
                    state.intents.requeue(id, asked);
                } else if now - message.queued_at > sending::UNCONFIRMED_FILE_SECONDS {
                    // The person decides (Retry or Discard), and the lane moves.
                    let waiter = state.intents.fail_message(id, sending::never_confirmed(), Kind::Refused);
                    failed.push((id, waiter));
                }
            }
        }
        if !done.is_empty() {
            // It went into the conversation though its answer was lost: as if it had been answered.
            session.client.wrote(talk_api::Writing::Posted { token: &key.token });
        }
        self.lane_changed(&key.token, answers);
        for (_, message, waiter) in done {
            if let Some(waiter) = waiter {
                let _ = waiter.send(Ok(Acted { message: Some(message), ..Acted::default() }));
            }
        }
        for (id, waiter) in failed {
            if let Some(waiter) = waiter {
                let _ = waiter.send(Ok(Acted { not_sent: Some(sending::never_confirmed()), ..Acted::default() }));
            }
            let intent = Intent { id, origin: Origin::Person(Gesture::Key), action: Action::Send { conversation: key.clone(), message: NewMessage::new(crate::timeline::OutgoingContent::Text(String::new()), None, None, None) } };
            let sentence = refused_sentence(&intent, &sending::never_confirmed());
            self.say_failure(&intent, ConversationEvent::Problem(sentence.clone()), sentence, Some(Kind::Refused));
        }
    }

    /// The open timeline of `token` holds these messages (a snapshot): a send whose echo is among them is done,
    /// whichever way it came (the chat's wait, a page), though its answer was lost or it was a file.
    pub(super) fn echoes_held(&self, token: &str, items: &[crate::rows::Item]) {
        let (done, wrote, client) = {
            let mut state = self.state();
            if state.intents.outbox(token).is_empty() {
                return;
            }
            let mut done = Vec::new();
            let mut wrote = false;
            for message in crate::rows::held_messages(items) {
                let Some(reference) = message.reference_id.as_deref() else { continue };
                let Some(queued) = state.intents.send_by_reference(token, reference) else { continue };
                if !matches!(queued.state, IntentState::Unconfirmed | IntentState::Waiting | IntentState::Failed { .. }) {
                    continue;
                }
                wrote |= queued.state == IntentState::Unconfirmed;
                let id = queued.intent.id;
                if let Some(waiter) = state.intents.finish(id).and_then(|queued| queued.waiter) {
                    done.push((waiter, message.id));
                }
            }
            (done, wrote, state.session.as_ref().map(|session| session.client.clone()))
        };
        if wrote {
            if let Some(client) = client {
                client.wrote(talk_api::Writing::Posted { token });
            }
        }
        for (waiter, message) in done {
            let _ = waiter.send(Ok(Acted { message: Some(message), ..Acted::default() }));
        }
        self.lane_changed(token, Vec::new());
    }

    /// An edit's, a deletion's or a reaction's request came back: answered, the server's message replaces what was
    /// shown; refused, the server's message shows again and the failure is said; out of reach, it waits (D5).
    fn change_answered(&self, key: &ConversationKey, intent: &Intent, result: talk_api::Result<StoreAnswer>) {
        let token = key.token.as_str();
        match result {
            Ok(answer) => {
                let waiter = self.state().intents.finish(intent.id).and_then(|queued| queued.waiter);
                self.lane_changed(token, vec![answer]);
                match waiter {
                    Some(waiter) => {
                        let _ = waiter.send(Ok(Acted::default()));
                    }
                    None => self.feed_outcome(intent, None),
                }
                if matches!(intent.origin, Origin::Agent { .. }) {
                    // An agent's reaction: the row's last message follows from the server.
                    mark_stale(&mut self.state(), key.clone());
                    self.plan_refresh();
                }
                self.server_answered();
            }
            Err(error) if error.status() == Some(401) => {
                self.state().intents.finish(intent.id);
                self.signed_out_by_server();
            }
            Err(error) if matches!(Kind::of(&error), Kind::Unreachable | Kind::Timeout) => {
                self.wait_for_server(intent, error);
                self.try_again_soon();
            }
            Err(error) => {
                let waiter = self.state().intents.finish(intent.id).and_then(|queued| queued.waiter);
                self.lane_changed(token, Vec::new());
                let kind = Kind::of(&error);
                let event = match &intent.action {
                    Action::EditMessage { message, text, .. } => {
                        ConversationEvent::EditFailed { id: *message, text: text.clone(), reason: crate::failure::why(crate::failure::Action::Edit, &error) }
                    }
                    _ => ConversationEvent::Problem(crate::failure::say(intent.action.failure_action(), &error)),
                };
                let words = crate::failure::say(intent.action.failure_action(), &error);
                match waiter {
                    Some(waiter) => {
                        let _ = waiter.send(Err(error));
                    }
                    None => self.say_failure(intent, event, words, Some(kind)),
                }
                if kind.is_refusal() {
                    self.stale(token);
                }
            }
        }
    }

    /// A request of the messages lane was answered: what waited for the server goes now.
    fn server_answered(&self) {
        if self.state().offline {
            self.resume_intents();
        }
    }

    /// Tries the lanes again in [`TRY_AGAIN_EVERY`] while a message waits for the server or its echo; one timer for
    /// the account at most.
    pub(super) fn try_again_soon(&self) {
        {
            let mut state = self.state();
            if !state.intents.messages_waiting() || std::mem::replace(&mut state.trying_again, true) {
                return;
            }
        }
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            tokio::time::sleep(TRY_AGAIN_EVERY).await;
            driver.state().trying_again = false;
            if !driver.current(signin) {
                return;
            }
            driver.run_message_lanes();
            driver.try_again_soon();
        });
    }
}

/// What waits for the intent's outcome, taken: a send says it waits once, and then nothing more.
fn take_waiter(state: &mut State, intent: IntentId) -> Option<Waiter> {
    state.intents.take_waiter(intent)
}

/// Sends an edit's, a deletion's or a reaction's request with its ticket.
async fn change_request(session: &Session, intent: &Intent) -> talk_api::Result<StoreAnswer> {
    let ticket = intent.ticket();
    let client = &session.client;
    match &intent.action {
        Action::EditMessage { conversation, message, text } => client.edit_message(&ticket, &conversation.token, *message, text).await.map(|answer| StoreAnswer::Message(Box::new(answer))),
        Action::DeleteMessage { conversation, message } => client.delete_message(&ticket, &conversation.token, *message).await.map(|answer| StoreAnswer::Message(Box::new(answer))),
        Action::React { conversation, message, emoji, on } => {
            let answer = if *on { client.react(&ticket, &conversation.token, *message, emoji).await? } else { client.unreact(&ticket, &conversation.token, *message, emoji).await? };
            let (reactions, own) = sending::reaction_counts(&answer, &session.account.user_id);
            Ok(StoreAnswer::Reactions { message: *message, reactions, own })
        }
        other => unreachable!("not a change to a message: {}", other.what()),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How a refused message is said: the action that failed and why, as the problem bar and the feed say it.
fn refused_sentence(intent: &Intent, words: &str) -> String {
    let what = intent.action.failure_action();
    fill(tr("{failed}: {why}."), &[("failed", &what.failed()), ("why", &words)])
}

/// What a failed message's refusal said, if it failed.
fn failure_said<W>(queued: &crate::store::intents::Queued<W>) -> Option<String> {
    match &queued.state {
        IntentState::Failed { words, .. } => Some(refused_sentence(&queued.intent, words)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{OutgoingContent, OutgoingState};
    use crate::store::intents::OFFLINE_LIMIT;
    use serde_json::{json, Value};

    /// What the test server answers a request (`METHOD /path`, the query left out) with its body: a status and the
    /// OCS data, or none to close the connection unanswered, as a link that drops after the request left.
    type Answer = Arc<dyn Fn(&str, &Value) -> Option<(u16, Value)> + Send + Sync>;

    /// A port the test owns and nothing listens on yet: a server out of reach, refusing at once, until [`serve_on`]
    /// serves there. The socket is bound and not listening, so a connection is refused (never left hanging) and no
    /// other process can take the port between the offline phase and the server's.
    struct Port {
        socket: tokio::net::TcpSocket,
        address: std::net::SocketAddr,
    }

    fn free_port() -> (Port, std::net::SocketAddr) {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = socket.local_addr().unwrap();
        (Port { socket, address }, address)
    }

    /// Serves `answer` at `port`, noting each request's line and body in `log`.
    async fn serve_on(port: Port, log: Arc<Mutex<Vec<(String, Value)>>>, answer: Answer) {
        let listener = port.socket.listen(1024).unwrap();
        debug_assert_eq!(listener.local_addr().ok(), Some(port.address));
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let (log, answer) = (log.clone(), answer.clone());
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 8192];
                    let (head, body) = loop {
                        let read = socket.read(&mut buffer).await.unwrap_or(0);
                        if read == 0 {
                            return;
                        }
                        request.extend_from_slice(&buffer[..read]);
                        let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&request[..end]).to_string();
                        let length = head
                            .lines()
                            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if request.len() >= end + 4 + length {
                            break (head, request[end + 4..end + 4 + length].to_vec());
                        }
                    };
                    let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                    let line = line.split('?').next().unwrap_or_default().to_string();
                    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    log.lock().unwrap().push((line.clone(), body.clone()));
                    let Some((status, data)) = answer(&line, &body) else { return };
                    let body = json!({ "ocs": { "meta": { "status": "ok", "statuscode": status }, "data": data } }).to_string();
                    let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = socket.write_all(answer.as_bytes()).await;
                });
            }
        });
    }

    struct Quiet;

    impl AccountPlatform for Quiet {
        fn event(&self, _event: AccountEvent) {}
        fn alerting(&self) -> crate::notifications::Alerting {
            crate::notifications::Alerting::default()
        }
    }

    const CHAT: &str = "/ocs/v2.php/apps/spreed/api/v1/chat/t";

    fn account(address: std::net::SocketAddr) -> Account {
        Account { server: format!("http://{address}/"), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() }
    }

    /// The account's files through a database in memory, with `account` kept.
    fn files(account: &Account) -> crate::files::AccountFiles {
        let root = std::env::temp_dir().join(format!("vox-messages-{}", crate::new_reference_id()));
        let files = crate::files::AccountFiles::with_disk(crate::files::Paths::under(&root), Arc::new(crate::store::MemoryDisk::default()));
        files.save_account(account).unwrap();
        files
    }

    /// A driver signed in as Ann at `address`, keeping its files in `files`, with conversation `t` listed.
    fn driver(address: std::net::SocketAddr, files: &crate::files::AccountFiles) -> AccountDriver {
        let driver = AccountDriver::new(Handle::current(), Arc::new(Quiet), Arc::new(crate::account::MemoryCredentials::default()), "test");
        driver.keep_with(files.clone());
        let account = account(address);
        let client = Client::new(&account.server, "test").unwrap().signed_in(Credentials { login_name: "ann".into(), app_password: "none".into() });
        let talk = TalkCapabilities {
            version: "22.0.0".into(),
            features: Default::default(),
            chat: talk_api::capabilities::ChatConfig { max_length: 40, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: json!({}),
        };
        let server = talk_api::capabilities::ServerVersion { major: 32, minor: 0, micro: 0, string: "32.0.0".into() };
        let capabilities = Capabilities { server, talk: Some(talk), reference_api: false, push: None, user_status: None, notifications: false };
        let conversation: Conversation = serde_json::from_value(json!({
            "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 1, "lastReadMessage": 1, "permissions": 254
        }))
        .unwrap();
        driver.signed_in_for_test(Session { account, client, capabilities, network: Default::default() }, vec![conversation]);
        driver
    }

    fn message(id: i64, text: &str, reference: Option<&str>) -> Value {
        json!({ "id": id, "token": "t", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 100 + id,
            "message": text, "messageParameters": [], "systemMessage": "", "messageType": "comment", "referenceId": reference })
    }

    /// A server that posts every message it is sent, numbered from 10, and gives them back as the chat's history.
    fn posting(posted: Arc<Mutex<Vec<Value>>>) -> Answer {
        Arc::new(move |line, body| {
            let mut posted = posted.lock().unwrap();
            match line {
                _ if line == format!("POST {CHAT}") => {
                    let sent = message(10 + posted.len() as i64, body["message"].as_str().unwrap_or_default(), body["referenceId"].as_str());
                    posted.push(sent.clone());
                    Some((201, sent))
                }
                _ if line == format!("GET {CHAT}") => Some((200, Value::Array(posted.iter().rev().cloned().collect()))),
                _ if line == format!("POST {CHAT}/read") => Some((200, Value::Null)),
                _ => Some((404, json!({}))),
            }
        })
    }

    fn send(driver: &AccountDriver, text: &str) -> (Action, String) {
        let message = NewMessage::new(OutgoingContent::Text(text.into()), None, None, None);
        let reference = message.reference_id.clone();
        (Action::Send { conversation: driver.key("t").unwrap(), message }, reference)
    }

    fn posts(log: &Mutex<Vec<(String, Value)>>) -> Vec<String> {
        log.lock().unwrap().iter().filter(|(line, _)| *line == format!("POST {CHAT}")).map(|(_, body)| body["message"].as_str().unwrap_or_default().to_string()).collect()
    }

    fn disk_outbox(files: &crate::files::AccountFiles) -> Vec<(String, OutgoingState)> {
        files
            .outbox("ann@127.0.0.1", "t")
            .into_iter()
            .chain(files.outboxes(&files.account().unwrap().key()).into_iter().flat_map(|(_, outbox)| outbox))
            .map(|outgoing| (outgoing.reference_id, outgoing.state))
            .collect()
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    const PERSON: Origin = Origin::Person(Gesture::Key);

    #[tokio::test]
    async fn the_test_port_refuses_at_once_and_nobody_else_can_take_it() {
        let (port, address) = free_port();
        let refused = tokio::time::timeout(Duration::from_secs(2), tokio::net::TcpStream::connect(address)).await.expect("refused, not left hanging");
        assert_eq!(refused.unwrap_err().kind(), std::io::ErrorKind::ConnectionRefused);
        assert_eq!(std::net::TcpListener::bind(address).unwrap_err().kind(), std::io::ErrorKind::AddrInUse);
        serve_on(port, Arc::new(Mutex::new(Vec::new())), posting(Arc::new(Mutex::new(Vec::new())))).await;
        tokio::net::TcpStream::connect(address).await.expect("served once the server phase starts");
    }

    #[tokio::test]
    async fn a_message_is_on_disk_before_it_is_sent_and_reads_the_conversation_once_answered() {
        let (port, address) = free_port();
        let account = account(address);
        let files = files(&account);
        let log = Arc::new(Mutex::new(Vec::new()));
        let posted = Arc::new(Mutex::new(Vec::new()));
        let (kept, seen) = (files.clone(), Arc::new(Mutex::new(Vec::new())));
        let noted = seen.clone();
        let inner = posting(posted.clone());
        let key = account.key();
        serve_on(
            port,
            log.clone(),
            Arc::new(move |line, body| {
                if line == format!("POST {CHAT}") {
                    // What the disk holds as the request arrives (PRINCIPLES.md, 1).
                    noted.lock().unwrap().extend(kept.outboxes(&key).into_iter().flat_map(|(_, outbox)| outbox).map(|outgoing| (outgoing.reference_id, outgoing.state)));
                }
                inner(line, body)
            }),
        )
        .await;
        let driver = driver(address, &files);
        let (action, reference) = send(&driver, "Hello");
        let acted = driver.act_and_wait(PERSON, action).await.unwrap();
        assert_eq!(acted.message, Some(10), "the answer names the message");
        assert_eq!(*seen.lock().unwrap(), [(reference, OutgoingState::Sending)], "on disk, marked as sending, before it left");
        settle().await;
        assert!(files.outboxes(&account.key()).into_iter().all(|(_, outbox)| outbox.is_empty()), "out of the outbox once answered");
        assert!(driver.pending_in("t").0.is_empty());
        assert!(log.lock().unwrap().iter().any(|(line, body)| *line == format!("POST {CHAT}/read") && body["lastReadMessage"] == 10), "writing reads the conversation");
        driver.sign_out();
    }

    #[tokio::test]
    async fn offline_messages_wait_in_order_and_go_once_the_server_answers() {
        let (port, address) = free_port();
        let files = files(&account(address));
        let driver = driver(address, &files);
        let (first, first_reference) = send(&driver, "first");
        let (second, _) = send(&driver, "second");
        let (third, _) = send(&driver, "third");
        assert!(driver.act_and_wait(PERSON, first).await.unwrap().waiting, "kept, waiting for the server");
        assert!(driver.act_and_wait(PERSON, second).await.unwrap().waiting, "behind it, waiting too");
        driver.act(PERSON, third);
        settle().await;
        let (outbox, _) = driver.pending_in("t");
        assert_eq!(outbox.iter().map(|outgoing| outgoing.content.clone()).collect::<Vec<_>>(), ["first", "second", "third"].map(|text| OutgoingContent::Text(text.into())));
        assert!(outbox.iter().all(|outgoing| outgoing.state == OutgoingState::Queued), "{outbox:?}");
        assert_eq!(disk_outbox(&files).len(), 3, "on disk while they wait");
        assert_eq!(driver.state().intents.conversations_waiting_for_server(), ["t"], "the row's waiting look");
        driver.expire_offline_at(Instant::now() + OFFLINE_LIMIT * 2);
        assert_eq!(driver.pending_in("t").0.len(), 3, "messages never expire offline");

        // The server answers again: in order, each once.
        let log = Arc::new(Mutex::new(Vec::new()));
        serve_on(port, log.clone(), posting(Arc::new(Mutex::new(Vec::new())))).await;
        driver.run_message_lanes();
        settle().await;
        assert_eq!(posts(&log), ["first", "second", "third"]);
        assert!(driver.pending_in("t").0.is_empty());
        assert!(disk_outbox(&files).is_empty(), "{:?}", disk_outbox(&files));
        assert!(driver.state().intents.send_by_reference("t", &first_reference).is_none());
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_send_that_may_have_arrived_is_looked_for_before_it_goes_again() {
        for arrived in [true, false] {
            let (port, address) = free_port();
            let files = files(&account(address));
            let log = Arc::new(Mutex::new(Vec::new()));
            let posted = Arc::new(Mutex::new(Vec::new()));
            let inner = posting(posted.clone());
            let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
            serve_on(
                port,
                log.clone(),
                Arc::new(move |line, body| {
                    // The first post's link drops once it left: posted or not, nothing is answered.
                    if line == format!("POST {CHAT}") && !dropped.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        if arrived {
                            inner(line, body);
                        }
                        return None;
                    }
                    inner(line, body)
                }),
            )
            .await;
            let driver = driver(address, &files);
            let (action, reference) = send(&driver, "Did this arrive?");
            assert!(driver.act_and_wait(PERSON, action).await.unwrap().waiting, "unconfirmed: it waits for its echo");
            assert_eq!(driver.pending_in("t").0[0].state, OutgoingState::Unconfirmed);
            assert_eq!(disk_outbox(&files), [(reference.clone(), OutgoingState::Unconfirmed)]);
            driver.run_message_lanes();
            settle().await;
            assert!(log.lock().unwrap().iter().any(|(line, _)| *line == format!("GET {CHAT}")), "its echo looked for first");
            let expected = if arrived { 1 } else { 2 };
            assert_eq!(posts(&log).len(), expected, "arrived {arrived}: never twice, and lost it goes again");
            assert_eq!(posted.lock().unwrap().len(), 1, "the server has it once");
            assert!(driver.pending_in("t").0.is_empty());
            driver.sign_out();
        }
    }

    #[tokio::test]
    async fn an_older_look_for_its_echo_does_not_send_a_message_again_that_left_since() {
        let (port, address) = free_port();
        let files = files(&account(address));
        let log = Arc::new(Mutex::new(Vec::new()));
        let posted = Arc::new(Mutex::new(Vec::new()));
        let inner = posting(posted.clone());
        let posts_seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let looks_seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        serve_on(
            port,
            log.clone(),
            Arc::new(move |line, body| {
                // The look after the second post is not answered: the message stays unconfirmed for the older answer.
                if line == format!("GET {CHAT}") && looks_seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                    return None;
                }
                // The first two posts' links drop once they left: the first never arrived, the second did.
                if line == format!("POST {CHAT}") {
                    match posts_seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                        0 => return None,
                        1 => {
                            inner(line, body);
                            return None;
                        }
                        _ => {}
                    }
                }
                inner(line, body)
            }),
        )
        .await;
        let driver = driver(address, &files);
        let (action, reference) = send(&driver, "Once");
        // Another of the lane's tasks asks for the recent messages before the message leaves, and its answer comes late.
        let older = driver.state().list.tick();
        assert!(driver.act_and_wait(PERSON, action).await.unwrap().waiting);
        let (id, message) = {
            let state = driver.state();
            let queued = state.intents.send_by_reference("t", &reference).unwrap();
            (queued.intent.id, queued.intent.action.new_message().unwrap().clone())
        };
        // Meanwhile the lane looks, finds nothing, and sends it again: it arrives, its answer is lost, and the look
        // after is not answered.
        settle().await;
        assert_eq!((posts(&log).len(), posted.lock().unwrap().len()), (2, 1));
        assert_eq!(driver.pending_in("t").0[0].state, OutgoingState::Unconfirmed);
        // The older answer, without the echo: it cannot hold a send that left after it was asked for.
        let session = driver.session().unwrap();
        driver.settled(&driver.key("t").unwrap(), &session, vec![(id, message)], Vec::new(), older);
        assert_eq!(driver.state().intents.get(id).map(|queued| queued.state.clone()), Some(IntentState::Unconfirmed), "it stays unconfirmed");
        // A look asked after finds it: done, sent no third time.
        driver.run_message_lanes();
        settle().await;
        assert_eq!(posts(&log).len(), 2, "never a third time");
        assert_eq!(posted.lock().unwrap().len(), 1, "the server has it once");
        assert!(driver.pending_in("t").0.is_empty());
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_refused_message_fails_with_words_blocks_nothing_and_goes_again_on_retry() {
        let (port, address) = free_port();
        let files = files(&account(address));
        let log = Arc::new(Mutex::new(Vec::new()));
        let inner = posting(Arc::new(Mutex::new(Vec::new())));
        let refusing = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let refuses = refusing.clone();
        serve_on(
            port,
            log.clone(),
            Arc::new(move |line, body| {
                if line == format!("POST {CHAT}") && body["message"] == "refused" && refuses.load(std::sync::atomic::Ordering::SeqCst) {
                    return Some((403, json!({})));
                }
                inner(line, body)
            }),
        )
        .await;
        let driver = driver(address, &files);
        let (refused, reference) = send(&driver, "refused");
        let id = driver.act(PERSON, refused);
        settle().await;
        let (outbox, _) = driver.pending_in("t");
        assert_eq!(outbox[0].state, OutgoingState::Failed { reason: "you cannot write in this conversation".into() });
        // No view of it is open: the failure is said in the feed, once.
        let outcomes = driver.take_outcomes();
        assert_eq!(outcomes.len(), 1);
        assert_eq!((outcomes[0].intent, outcomes[0].failed.as_deref()), (id, Some("The message was not sent: you cannot write in this conversation.")));
        assert!(driver.take_outcomes().is_empty());
        // A message behind it goes all the same.
        let (after, _) = send(&driver, "after");
        assert_eq!(driver.act_and_wait(PERSON, after).await.unwrap().message, Some(10));
        assert_eq!(driver.pending_in("t").0.len(), 1, "the failed one stays for Retry, Discard or Take Back");
        assert_eq!(disk_outbox(&files).len(), 1);
        // Retry: it goes again in its turn.
        refusing.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(driver.retry_send("t", &reference));
        settle().await;
        assert_eq!(posts(&log), ["refused", "after", "refused"]);
        assert!(driver.pending_in("t").0.is_empty());
        // Too long for the server: refused before anything is asked, and Take Back gives it to the composer.
        let (long, reference) = send(&driver, &"x".repeat(41));
        let acted = driver.act_and_wait(PERSON, long).await.unwrap();
        assert_eq!(acted.not_sent.as_deref(), Some("longer than the server's limit of 40 characters"));
        assert_eq!(posts(&log).len(), 3);
        let taken = driver.take_back_send("t", &reference).expect("failed text is taken back");
        assert_eq!(taken.content, OutgoingContent::Text("x".repeat(41)));
        assert!(driver.pending_in("t").0.is_empty() && disk_outbox(&files).is_empty());
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_restart_sends_what_the_outbox_kept_and_looks_for_what_was_on_its_way() {
        // The last run: one message waiting, one on its way as the app stopped (as the disk keeps them).
        let (port, address) = free_port();
        let account = account(address);
        let files = files(&account);
        let before = driver(address, &files);
        let (waiting, waiting_reference) = send(&before, "waiting");
        assert!(before.act_and_wait(PERSON, waiting).await.unwrap().waiting);
        let mut kept = files.outboxes(&account.key()).into_iter().flat_map(|(_, outbox)| outbox).collect::<Vec<_>>();
        let on_its_way = NewMessage::new(OutgoingContent::Text("on its way".into()), None, None, None);
        kept.insert(0, on_its_way.outgoing(&IntentState::InFlight { sent: Clock::START }));
        before.sign_out();
        files.save_outbox(&account.key(), "t", &kept).unwrap();

        // A start before the account connects (offline): the conversation's row has the waiting look.
        let starting = AccountDriver::new(Handle::current(), Arc::new(Quiet), Arc::new(crate::account::MemoryCredentials::default()), "test");
        starting.keep_with(files.clone());
        starting.restore_outboxes(&account.key());
        assert!(starting.waiting_for_server().contains("t"));

        // This run, the server answering, has the one on its way already: it is found, the other goes once.
        let log = Arc::new(Mutex::new(Vec::new()));
        let posted = Arc::new(Mutex::new(vec![message(9, "on its way", Some(&on_its_way.reference_id))]));
        serve_on(port, log.clone(), posting(posted.clone())).await;
        let after = driver(address, &files);
        after.restore_outboxes(&account.key());
        let (outbox, _) = after.pending_in("t");
        assert_eq!(outbox.iter().map(|outgoing| (outgoing.reference_id.clone(), outgoing.state.clone())).collect::<Vec<_>>(), [
            (on_its_way.reference_id.clone(), OutgoingState::Unconfirmed),
            (waiting_reference.clone(), OutgoingState::Queued),
        ]);
        after.restore_outboxes(&account.key());
        assert_eq!(after.pending_in("t").0.len(), 2, "each once");
        after.run_message_lanes();
        settle().await;
        assert_eq!(posts(&log), ["waiting"]);
        assert_eq!(posted.lock().unwrap().len(), 2);
        assert!(after.pending_in("t").0.is_empty(), "{:?}", after.pending_in("t").0);
        assert!(files.outboxes(&account.key()).into_iter().all(|(_, outbox)| outbox.is_empty()), "{:?}", files.outboxes(&account.key()));
        assert!(!after.waiting_for_server().contains("t"));
        after.sign_out();
    }

    #[tokio::test]
    async fn a_message_queued_before_the_kept_outbox_is_read_does_not_write_over_it() {
        // The last run kept one message unsent.
        let (_port, address) = free_port();
        let account = account(address);
        let files = files(&account);
        let earlier = NewMessage::new(OutgoingContent::Text("from before".into()), None, None, None);
        files.save_outbox(&account.key(), "t", &[earlier.outgoing(&IntentState::Waiting)]).unwrap();
        // A start: a message is queued (the server out of reach) before the start reads the outbox kept.
        let driver = driver(address, &files);
        let (action, reference) = send(&driver, "new");
        assert!(driver.act_and_wait(PERSON, action).await.unwrap().waiting);
        let references = |outbox: Vec<Outgoing>| outbox.into_iter().map(|outgoing| outgoing.reference_id).collect::<Vec<_>>();
        // Read in behind what the queue holds, as at every restore.
        let expected = [reference, earlier.reference_id.clone()];
        assert_eq!(references(files.outbox(&account.key(), "t")), expected, "the message kept from before is still on disk");
        // The start's own read of the outbox then adds nothing twice.
        driver.restore_outboxes(&account.key());
        assert_eq!(references(driver.pending_in("t").0), expected);
        assert_eq!(references(files.outbox(&account.key(), "t")), expected);
        driver.sign_out();
    }

    #[tokio::test]
    async fn another_devices_message_confirms_nothing_here_and_an_echo_held_confirms_its_own() {
        let (port, address) = free_port();
        let files = files(&account(address));
        let driver = driver(address, &files);
        let (mine, reference) = send(&driver, "mine");
        assert!(driver.act_and_wait(PERSON, mine).await.unwrap().waiting);
        // The open timeline holds Ann's message from her phone (no reference of this outbox): nothing is confirmed.
        let other: Message = serde_json::from_value(message(20, "mine", Some("from the phone"))).unwrap();
        driver.echoes_held("t", &[crate::rows::Item::Message(Box::new(other))]);
        assert_eq!(driver.pending_in("t").0.len(), 1);
        // Its own echo (the wait brought it, the send's answer lost): sent, not again.
        let echo: Message = serde_json::from_value(message(21, "mine", Some(&reference))).unwrap();
        driver.echoes_held("t", &[crate::rows::Item::Message(Box::new(echo))]);
        assert!(driver.pending_in("t").0.is_empty());
        let log = Arc::new(Mutex::new(Vec::new()));
        serve_on(port, log.clone(), posting(Arc::new(Mutex::new(Vec::new())))).await;
        driver.run_message_lanes();
        settle().await;
        assert!(posts(&log).is_empty());
        driver.sign_out();
    }

    #[tokio::test]
    async fn edits_deletions_and_reactions_show_at_once_wait_offline_and_go_in_order() {
        let (port, address) = free_port();
        let files = files(&account(address));
        let driver = driver(address, &files);
        let key = driver.key("t").unwrap();
        driver.act(PERSON, Action::EditMessage { conversation: key.clone(), message: 5, text: "helo".into() });
        driver.act(PERSON, Action::EditMessage { conversation: key.clone(), message: 5, text: "hello".into() });
        driver.act(PERSON, Action::DeleteMessage { conversation: key.clone(), message: 6 });
        driver.act(PERSON, Action::React { conversation: key.clone(), message: 7, emoji: "👍".into(), on: true });
        settle().await;
        // Toggled twice before it left: neither goes.
        driver.act(PERSON, Action::React { conversation: key.clone(), message: 8, emoji: "🎉".into(), on: true });
        driver.act(PERSON, Action::React { conversation: key.clone(), message: 8, emoji: "🎉".into(), on: false });
        let (_, changes) = driver.pending_in("t");
        assert_eq!(changes, [
            MessageChange::Edit { message: 5, text: "hello".into() },
            MessageChange::Delete { message: 6 },
            MessageChange::React { message: 7, emoji: "👍".into(), on: true },
        ], "shown at once, the second edit carrying the first");
        assert!(disk_outbox(&files).is_empty(), "changes are kept in memory only");
        assert_eq!(driver.state().intents.conversations_waiting_for_server(), ["t"]);

        let log = Arc::new(Mutex::new(Vec::new()));
        let edited = json!({ "id": 30, "token": "t", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 130,
            "message": "You edited a message", "messageParameters": [], "systemMessage": "message_edited", "messageType": "system", "parent": message(5, "hello", None) });
        let deleted = json!({ "id": 31, "token": "t", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 131,
            "message": "You deleted a message", "messageParameters": [], "systemMessage": "message_deleted", "messageType": "system", "parent": message(6, "Message deleted by you", None) });
        serve_on(
            port,
            log.clone(),
            Arc::new(move |line, _| match line {
                "PUT /ocs/v2.php/apps/spreed/api/v1/chat/t/5" => Some((200, edited.clone())),
                "DELETE /ocs/v2.php/apps/spreed/api/v1/chat/t/6" => Some((200, deleted.clone())),
                "POST /ocs/v2.php/apps/spreed/api/v1/reaction/t/7" => Some((201, json!({ "👍": [{ "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 140 }] }))),
                _ => Some((404, json!({}))),
            }),
        )
        .await;
        driver.run_message_lanes();
        settle().await;
        let lines: Vec<String> = log.lock().unwrap().iter().map(|(line, _)| line.clone()).filter(|line| line.contains("/chat/t/") || line.contains("/reaction/")).collect();
        assert_eq!(lines, [
            "PUT /ocs/v2.php/apps/spreed/api/v1/chat/t/5",
            "DELETE /ocs/v2.php/apps/spreed/api/v1/chat/t/6",
            "POST /ocs/v2.php/apps/spreed/api/v1/reaction/t/7",
        ]);
        assert_eq!(log.lock().unwrap()[0].1["message"], "hello");
        assert!(driver.pending_in("t").1.is_empty(), "answered: the server's messages show");
        // The person's own, asked with no one waiting: the feed has them answered.
        let outcomes = driver.take_outcomes();
        assert!(outcomes.len() >= 3 && outcomes.iter().all(|outcome| outcome.failed.is_none()), "{outcomes:?}");
        driver.sign_out();
    }

    #[tokio::test]
    async fn an_edit_that_waited_too_long_is_dropped_with_its_words_and_a_send_never_is() {
        let (_port, address) = free_port();
        let files = files(&account(address));
        let driver = driver(address, &files);
        let key = driver.key("t").unwrap();
        let (message, _) = send(&driver, "kept");
        driver.act(PERSON, message);
        settle().await;
        let edit = driver.act(PERSON, Action::EditMessage { conversation: key.clone(), message: 5, text: "hello".into() });
        // Behind the send, the edit has not gone yet: it is put first by itself offline once it has.
        {
            let mut state = driver.state();
            let sent = state.list.tick();
            state.intents.sent(edit, sent);
            state.intents.wait_for_server(edit, Instant::now() - OFFLINE_LIMIT * 2);
            state.offline_errors.insert(edit, talk_api::Error::Status { what: "editing a message", status: 503, message: None });
        }
        driver.expire_offline_at(Instant::now());
        settle().await;
        assert!(driver.pending_in("t").1.is_empty(), "the edit is dropped");
        assert_eq!(driver.pending_in("t").0.len(), 1, "the message stays");
        let outcomes = driver.take_outcomes();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].intent, edit);
        assert!(outcomes[0].failed.as_deref().is_some_and(|words| words.starts_with("The edit was not saved")), "{outcomes:?}");
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_row_action_with_no_one_waiting_is_in_the_feed() {
        let (port, address) = free_port();
        let files = files(&account(address));
        let log = Arc::new(Mutex::new(Vec::new()));
        let room = json!({ "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 1, "isFavorite": true });
        serve_on(
            port,
            log.clone(),
            Arc::new(move |line, _| match line {
                "POST /ocs/v2.php/apps/spreed/api/v4/room/t/favorite" => Some((200, room.clone())),
                "DELETE /ocs/v2.php/apps/spreed/api/v4/room/t/favorite" => Some((403, json!({}))),
                _ => Some((404, json!({}))),
            }),
        )
        .await;
        let driver = driver(address, &files);
        let key = driver.key("t").unwrap();
        let starred = driver.act(Origin::Person(Gesture::Menu), Action::SetFavorite { conversation: key.clone(), favorite: true });
        settle().await;
        let unstarred = driver.act(Origin::Person(Gesture::Menu), Action::SetFavorite { conversation: key, favorite: false });
        settle().await;
        let outcomes = driver.take_outcomes();
        assert_eq!(outcomes.iter().map(|outcome| (outcome.intent, outcome.failed.is_some())).collect::<Vec<_>>(), [(starred, false), (unstarred, true)]);
        assert_eq!(outcomes[1].token.as_deref(), Some("t"));
        driver.sign_out();
    }
}
