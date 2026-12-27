//! Act (ARCHITECTURE.md, "Vox Nubis for AI agents", Act): what an agent does as the person, behind Allow Acting for
//! You: a message (`send_message`), a reaction (`react`), the read marker (`mark_read`), the account's status
//! (`set_status`), and the app's own settings (`set_setting`).
//!
//! - **Every write is an intent of the agent's:** `Origin::Agent` with the agent's number in the activity and its
//!   client's name, so the request's ticket names it (`Why::Agent`), and the store's lanes, failures and log are the
//!   person's own. Nothing here writes to the server itself.
//! - **Three kinds of action, by how often the person is asked** (ARCHITECTURE.md, "Vox Nubis for AI agents", Act):
//!   - *Every time:* what other people receive from the person, a message and a status message (words everyone on the
//!     server reads beside the person's name). It waits in the store as `AwaitingConfirmation` while the app asks
//!     ("Claude Code wants to send to Design review", the whole text, Send or Cancel); only the person's Send releases
//!     it ([`answered`]). Declined, or not answered in [`CONFIRM_WAIT`], it goes unsent. One waits at a time. The
//!     client's own confirmation (MCP's elicitation) is not used: clients differ in whether and how they show it. A
//!     message to Note to self reaches nobody else, and goes without asking.
//!   - *Once per agent, remembered and revocable* ([`ALLOWABLE`]): Do Not Disturb silences the ring and the message
//!     sounds (`sounds`, `notifications::Alerting`), which an agent may not do unasked ([`FORBIDDEN`] keeps the same
//!     switches from `set_setting`). The first time, the app asks with Don't Allow, Allow Once and Always Allow for the
//!     agent ([`Answer::Always`]); the app keeps an Always in `Settings::ai_agents_allowed`, by the client's name, and
//!     the AI Agents page lists each to take back. Asked together with a status message, it is asked every time, as the
//!     message is. An agent without a name is asked every time.
//!   - *Never,* beyond Allow Acting for You: a reaction, the read marker, the other statuses (which silence nothing;
//!     invisible shows the person as offline to others and changes nothing here) and the settings [`SETTABLE`] lists.
//! - **Sensitive conversations cannot be written to:** a token of one is answered as a token not listed, as Read does.
//! - **Limits, for all agents together:** messages asked for, [`SENDS_PER_MINUTE`] a minute and [`SENDS_PER_HOUR`] an
//!   hour (a declined one counts: each is a dialog put in front of the person); the other acts [`ACTS_PER_MINUTE`] a
//!   minute.
//! - **The settings an agent may change are listed here,** [`SETTABLE`]; any other key is refused. Never the AI
//!   Agents page's own, the account's or its sign-in, nor what decides when Vox Nubis runs, what it looks up from this
//!   computer or which devices it uses ([`FORBIDDEN`] says why for those).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use talk_api::conversations::Conversation;
use talk_api::user_status::StatusType;

use super::{activity, Request};
use crate::driver::{AccountDriver, Acted, Session};
use crate::i18n::{fill, tr};
use crate::settings::{AgentAllowance, Settings};
use crate::settings_rows::Platform;
use crate::store::intents::{Action, IntentId, Origin};

/// Act's tools, by name: each in [`super::TOOLS`] with [`super::Group::Act`].
pub const TOOL_NAMES: [&str; 5] = ["send_message", "react", "mark_read", "set_status", "set_setting"];

/// How long the app waits for the person's answer to a message an agent asked to send. Under the 60 seconds Codex
/// gives a tool by default, so the agent hears "not answered" rather than its own timeout.
pub const CONFIRM_WAIT: Duration = Duration::from_secs(50);
/// A confirmation the app never answered (it ended its wait and did not say) is dropped after this.
const FORGOTTEN_AFTER: Duration = Duration::from_secs(60);

/// The actions of the second kind, which the person may allow an agent for good: each one's key in
/// `Settings::ai_agents_allowed` and its name on the AI Agents page (marked for translation; `tr` where it shows).
pub const ALLOWABLE: &[(&str, &str)] = &[
    // Translators: on the AI Agents page, what an agent was allowed to do without asking, under the agent's name.
    (DO_NOT_DISTURB, crate::i18n::to_translate("Turn On Do Not Disturb")),
];
/// Do Not Disturb's key in [`ALLOWABLE`].
pub const DO_NOT_DISTURB: &str = "dnd";

/// The name of an allowance's action on the AI Agents page, in the app's language; the key itself for one not known.
pub fn allowance_words(action: &str) -> String {
    ALLOWABLE.iter().find(|(key, _)| *key == action).map_or_else(|| action.to_owned(), |(_, words)| tr(words).to_owned())
}

/// Confirmations asked for (messages, status messages, Do Not Disturb), all agents together.
pub const SENDS_PER_MINUTE: usize = 3;
pub const SENDS_PER_HOUR: usize = 20;
/// Reactions, read markers, statuses and settings, all agents together.
pub const ACTS_PER_MINUTE: usize = 20;

/// The longest status message Nextcloud keeps, in characters.
pub const STATUS_MESSAGE_LONGEST: usize = 80;
/// The longest reaction, in characters: an emoji, with its joiners and modifiers.
const EMOJI_LONGEST: usize = 16;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// When calls were made lately, against limits of so many in a window.
#[derive(Debug, Default)]
pub struct Rate {
    asked: VecDeque<Instant>,
}

impl Rate {
    /// A call, counted, where each limit (`count` in `window`) has room; or why not, with when to try again.
    pub fn admit(&mut self, now: Instant, limits: &[(usize, Duration)], what: &str) -> Result<(), String> {
        let longest = limits.iter().map(|(_, window)| *window).max().unwrap_or(MINUTE);
        while self.asked.front().is_some_and(|at| now.duration_since(*at) >= longest) {
            self.asked.pop_front();
        }
        for (count, window) in limits {
            let within: Vec<&Instant> = self.asked.iter().filter(|at| now.duration_since(**at) < *window).collect();
            if within.len() >= *count {
                let oldest = within.first().map_or(Duration::ZERO, |at| now.duration_since(**at));
                let wait = window.saturating_sub(oldest).as_secs().max(1);
                let per = if *window >= HOUR { "an hour" } else { "a minute" };
                return Err(format!("{what} is limited to {count} {per} for all agents together: try again in {wait} seconds."));
            }
        }
        self.asked.push_back(now);
        Ok(())
    }
}

static SENDS: Mutex<Rate> = Mutex::new(Rate { asked: VecDeque::new() });
static ACTS: Mutex<Rate> = Mutex::new(Rate { asked: VecDeque::new() });

fn admit_send() -> Result<(), String> {
    SENDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).admit(Instant::now(), &[(SENDS_PER_MINUTE, MINUTE), (SENDS_PER_HOUR, HOUR)], "Sending")
}

fn admit_act() -> Result<(), String> {
    ACTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).admit(Instant::now(), &[(ACTS_PER_MINUTE, MINUTE)], "Acting")
}

/// What the app asks the person before an agent's message goes: a window-modal dialog (a sheet on the Mac), with
/// `heading`, `body` (what it is in, where it goes, then the whole text), `decline` (Cancel, or Don't Allow) and
/// `confirm`, which answers [`answered`] with this `id`, or [`Answer::NoAnswer`] after `wait`. An action of the second
/// kind has `always` too ("Always Allow for Claude Code", [`Answer::Always`]), after which the app keeps `allowance`
/// (`Settings::allow_agent`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    pub id: u64,
    pub heading: String,
    pub body: String,
    pub decline: String,
    pub confirm: String,
    pub always: Option<String>,
    pub allowance: Option<AgentAllowance>,
    pub wait: Duration,
}

/// An act's call, prepared: answered already (done, or refused), or waiting for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    Answered(String),
    Confirm(Confirmation),
}

/// The person's answer to a [`Confirmation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Send (or Set Status Message, Allow Once): the person's gesture, which releases the intent.
    Confirmed,
    /// Always Allow for the agent: released as [`Answer::Confirmed`] is, and the app keeps the confirmation's
    /// `allowance`, so this agent is not asked again for it.
    Always,
    Declined,
    /// The wait ran out with the dialog still up: the app closed it.
    NoAnswer,
}

/// What an agent's held intents are, for the words of its answer.
#[derive(Debug)]
enum Held {
    Message { conversation: Value },
    StatusMessage,
    /// Do Not Disturb, and the status message asked for with it (`message`).
    DoNotDisturb { message: bool },
}

/// One intent of a confirmation: in its account's store, what it does (for a failure's words), and the outcome it
/// ends with.
struct HeldIntent {
    driver: AccountDriver,
    intent: IntentId,
    doing: &'static str,
    outcome: tokio::sync::oneshot::Receiver<talk_api::Result<Acted>>,
}

/// The one confirmation waiting: its intents (a message; a status message; Do Not Disturb in each account the status
/// for all goes to, with its status message), the call it answers, and what the call did already (a status message
/// cleared first).
struct Waiting {
    id: u64,
    request: Request,
    intents: Vec<HeldIntent>,
    asked: Instant,
    held: Held,
    done: Option<String>,
    client: String,
}

static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn waiting() -> std::sync::MutexGuard<'static, Option<Waiting>> {
    WAITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes the confirmation waiting slot for a new one, or says why not: one is up already. One the app forgot is
/// dropped unsent.
fn slot_free(slot: &mut Option<Waiting>) -> Result<(), String> {
    if let Some(waiting) = slot.as_ref() {
        if waiting.asked.elapsed() < FORGOTTEN_AFTER {
            return Err("Another message waits for the person's answer in Vox Nubis: ask again once it is answered.".to_owned());
        }
        if let Some(forgotten) = slot.take() {
            for held in &forgotten.intents {
                held.driver.decline(held.intent);
            }
            log::warn!("AI agents: a confirmation was not answered by the app, and nothing was sent");
        }
    }
    Ok(())
}

/// The agent's name as the person reads it in the dialog: its client's own, or "An AI agent".
fn agent_name(request: &Request) -> String {
    match request.agent().and_then(activity::name).filter(|name| !name.is_empty()) {
        Some(name) => name,
        // Translators: in the dialog that asks before an AI agent's message is sent, where the agent gave no name:
        // "An AI agent wants to send to Design review".
        None => tr("An AI agent").to_owned(),
    }
}

fn origin(request: &Request) -> Origin {
    let client = request.agent().and_then(activity::name).unwrap_or_default();
    Origin::Agent { agent: request.agent().unwrap_or(0), client, confirmed_by_person: false }
}

fn failed(what: &str, error: &talk_api::Error) -> String {
    format!("{what} failed: {}", crate::failure::redact(&error.to_string()))
}

/// A conversation as an answer names it, with its account (its key).
fn named(conversation: &Conversation, driver: &AccountDriver) -> Value {
    json!({ "token": conversation.token, "title": conversation.display_name, "account": driver.account_key().map(|key| key.to_string()).unwrap_or_default() })
}

fn whole(arguments: &Value, name: &str) -> Result<Option<i64>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_i64().filter(|id| *id > 0).map(Some).ok_or_else(|| format!("{name} is a message's id, a whole number.")),
    }
}

/// The conversation `token` an agent may write to: never a sensitive one, answered as a token not listed.
fn writable(driver: &AccountDriver, arguments: &Value) -> Result<Conversation, String> {
    let token = arguments.get("token").and_then(Value::as_str).filter(|token| !token.is_empty()).ok_or("token is the conversation's, from list_all_conversations.")?;
    let list = super::agents_list(driver);
    super::views::openable(&list, token).cloned()
}

/// Runs Act's tool `tool` (one [`super::is_act`] names) with its `arguments` for `request`, on the driver's runtime:
/// done or refused, or a [`Confirmation`] for the app to ask, whose answer goes to [`answered`]. `settings` are the
/// app's, for what the person allowed agents for good.
pub async fn prepare(request: &Request, tool: &str, arguments: &Value, driver: &AccountDriver, settings: &Settings) -> Prepared {
    let refuse = |words: &str| Prepared::Answered(request.text(words, true));
    if super::first_state(driver).await.is_none() {
        return refuse("No account is signed in, or it cannot reach its server now.");
    }
    // A conversation's act goes to its account: the one `account` names, else the first whose list holds the token.
    let chosen = match tool {
        "send_message" | "react" | "mark_read" => match super::account_for(driver, arguments) {
            Ok(chosen) => chosen,
            Err(refusal) => return refuse(&refusal),
        },
        _ => driver.clone(),
    };
    let (driver, Some(session)) = (&chosen, chosen.session()) else {
        return refuse("That account cannot reach its server now.");
    };
    let outcome = match tool {
        "send_message" => send_message(request, arguments, driver, &session, settings).await,
        "react" => react(request, arguments, driver).await,
        "mark_read" => mark_read(request, arguments, driver).await,
        "set_status" => set_status(request, arguments, driver, &session, settings).await,
        other => Err(format!("Vox Nubis has no acting tool {other}.")),
    };
    outcome.unwrap_or_else(|words| refuse(&words))
}

/// The label of account `driver` as the rows show it (`accounts::labels` over the accounts signed in, by the person's
/// `settings`): empty with one account signed in.
fn account_label(driver: &AccountDriver, settings: &Settings) -> String {
    let Some(key) = driver.account_key() else { return String::new() };
    let accounts: Vec<crate::account::Account> = driver.app().drivers().into_iter().filter_map(|(_, account)| account.session().map(|session| session.account)).collect();
    crate::accounts::labels(&accounts, &settings.accounts).text(&key)
}

async fn send_message(request: &Request, arguments: &Value, driver: &AccountDriver, session: &Session, settings: &Settings) -> Result<Prepared, String> {
    let conversation = writable(driver, arguments)?;
    let text = arguments.get("text").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    if text.is_empty() {
        return Err("text is the message, and cannot be empty.".to_owned());
    }
    let longest = session.talk().chat.max_length;
    if text.chars().count() > longest {
        return Err(format!("text is longer than this server takes: {longest} characters at most."));
    }
    let reply_to = whole(arguments, "replyTo")?;
    let thread = whole(arguments, "thread")?;
    let key = driver.key(&conversation.token).ok_or("No account is signed in.")?;
    if conversation.kind == talk_api::conversations::ConversationType::NoteToSelf {
        return note_to_self(request, driver, &conversation, key, text, reply_to, thread).await;
    }
    // Where it goes, for the person: the thread's title, or the message replied to, its author and its words.
    let mut context = None;
    if let Some(thread) = thread.filter(|_| reply_to.is_none()) {
        if !session.talk().has("threads") {
            return Err("This server has no threads.".to_owned());
        }
        let info = session.client.thread(&conversation.token, thread).await.map_err(|error| failed(&format!("Finding the thread {thread}"), &error))?;
        let title = if info.thread.title.trim().is_empty() { thread.to_string() } else { info.thread.title.clone() };
        // Translators: in the dialog that asks before an AI agent's message is sent, above its text, where it goes into
        // a thread. {thread} is the thread's title.
        context = Some(fill(tr("In the thread {thread}"), &[("thread", &title)]));
    }
    if let Some(reply_to) = reply_to {
        let page = session.client.message_context(&conversation.token, reply_to, 1).await.map_err(|error| failed("Finding the message replied to", &error))?;
        let Some(quoted) = page.messages.iter().find(|message| message.id == reply_to && message.is_visible()) else {
            return Err(format!("No message {reply_to} is in this conversation."));
        };
        let words = talk_api::rich::plain_text(&quoted.message, &quoted.message_parameters);
        let words: String = words.chars().take(120).collect();
        // Translators: in the dialog that asks before an AI agent's message is sent, above its text, where it replies
        // to a message. {author} is who wrote that message, {words} its first words.
        context = Some(fill(tr("A reply to {author}: {words}"), &[("author", &quoted.actor_display_name), ("words", &words)]));
    }
    let name = agent_name(request);
    // Translators: the heading of the dialog that asks before an AI agent's message is sent. {agent} is the agent's
    // name (Claude Code), {conversation} the conversation's.
    let heading = fill(tr("{agent} wants to send to {conversation}"), &[("agent", &name), ("conversation", &conversation.display_name)]);
    // With more than one account signed in, the account it goes as: a federated pair's copies share a title.
    let label = account_label(driver, settings);
    let heading = if label.is_empty() {
        heading
    } else {
        // Translators: the heading of the dialog that asks before an AI agent's message is sent, with more than one
        // account signed in. {agent} is the agent's name (Claude Code), {conversation} the conversation's, {account}
        // the label of the account it is sent as ("Work").
        fill(tr("{agent} wants to send to {conversation} as {account}"), &[("agent", &name), ("conversation", &conversation.display_name), ("account", &label)])
    };
    let body = match context {
        Some(context) => format!("{context}\n\n{text}"),
        None => text.clone(),
    };
    let message = crate::store::NewMessage::new(crate::timeline::OutgoingContent::Text(text), reply_to, None, thread);
    let action = Action::Send { conversation: key, message };
    // Translators: the button that sends an AI agent's message, in the dialog that asks first.
    let confirmation = hold(request, vec![(driver.clone(), action)], Held::Message { conversation: named(&conversation, driver) }, None, heading, body, tr("Send").to_owned(), None)?;
    Ok(Prepared::Confirm(confirmation))
}

/// A message to Note to self: it reaches nobody else, so it goes without asking (the third kind), within the other
/// acts' limit. The store releases it as the person's answer would (`confirmed_by_person`).
async fn note_to_self(request: &Request, driver: &AccountDriver, conversation: &Conversation, key: crate::store::ConversationKey, text: String, reply_to: Option<i64>, thread: Option<i64>) -> Result<Prepared, String> {
    admit_act()?;
    let message = crate::store::NewMessage::new(crate::timeline::OutgoingContent::Text(text), reply_to, None, thread);
    let origin = match origin(request) {
        Origin::Agent { agent, client, .. } => Origin::Agent { agent, client, confirmed_by_person: true },
        other => other,
    };
    log::info!("AI agents: an agent wrote to Note to self, which asks nobody");
    let acted = driver.act_and_wait(origin, Action::Send { conversation: key, message }).await.map_err(|error| failed("Sending the message", &error))?;
    let conversation = named(conversation, driver);
    Ok(Prepared::Answered(match (acted.message, acted.not_sent) {
        (Some(message), _) => request.data(&json!({ "sent": true, "message": message, "conversation": conversation, "confirmedByPerson": false, "note": "Note to self reaches nobody else, so the person is not asked." }), true),
        (None, Some(why)) => request.text(&format!("It was not sent: {why}. It stays in the conversation's outbox, failed."), true),
        (None, None) => request.data(
            &json!({ "sent": false, "waiting": true, "conversation": conversation,
                "note": "The server could not be reached: the message waits in the outbox and goes by itself once it can. Its id is not known yet." }),
            true,
        ),
    }))
}

/// Puts `actions` in the store awaiting the person's confirmation, in order, as the one waiting; or why not. One
/// answer releases them all, or drops them all. `allowance`: an action of the second kind, which the person may allow
/// the agent for good.
#[allow(clippy::too_many_arguments)]
fn hold(request: &Request, actions: Vec<(AccountDriver, Action)>, held: Held, done: Option<String>, heading: String, body: String, confirm: String, allowance: Option<AgentAllowance>) -> Result<Confirmation, String> {
    let mut slot = waiting();
    slot_free(&mut slot)?;
    admit_send()?;
    let origin = origin(request);
    let client = match &origin {
        Origin::Agent { client, .. } => client.clone(),
        _ => String::new(),
    };
    let mut what: Vec<&str> = actions.iter().map(|(_, action)| action.what()).collect();
    what.dedup();
    let intents: Vec<HeldIntent> = actions
        .into_iter()
        .map(|(driver, action)| {
            let doing = doing(&action);
            let (intent, outcome) = driver.act_held(origin.clone(), action);
            HeldIntent { driver, intent, doing, outcome }
        })
        .collect();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let numbers: Vec<String> = intents.iter().map(|held| held.intent.0.to_string()).collect();
    log::info!("AI agents: {} asked for {}, waiting for the person (intent {})", if client.is_empty() { "an agent" } else { client.as_str() }, what.join(" and "), numbers.join(", "));
    *slot = Some(Waiting { id, request: request.clone(), intents, asked: Instant::now(), held, done, client });
    let (decline, always) = match &allowance {
        Some(allowance) => {
            // Translators: the button that refuses what an AI agent asked to do, in the dialog that asks first (beside
            // Allow Once and Always Allow).
            let refuse = tr("Don't Allow").to_owned();
            // Translators: the button that lets an AI agent do what it asked from now on without asking again, in the
            // dialog that asks first. {agent} is the agent's name (Claude Code).
            let always = fill(tr("Always Allow for {agent}"), &[("agent", &allowance.agent)]);
            (refuse, Some(always))
        }
        // Translators: the button that keeps an AI agent's message from being sent, in the dialog that asks first.
        None => (tr("Cancel").to_owned(), None),
    };
    Ok(Confirmation { id, heading, body, decline, confirm, always, allowance, wait: CONFIRM_WAIT })
}

/// The person's answer to the confirmation `id`: the result line of the call it was for, once its intent is sent or
/// dropped. None where no confirmation `id` waits (answered already, or dropped).
pub async fn answered(id: u64, answer: Answer) -> Option<String> {
    let waiting = {
        let mut slot = waiting();
        if slot.as_ref().is_none_or(|waiting| waiting.id != id) {
            return None;
        }
        slot.take()?
    };
    let who = if waiting.client.is_empty() { "an agent" } else { waiting.client.as_str() };
    // A Send that comes after the wait ran out is no answer: the agent was told nothing would go.
    let late = waiting.asked.elapsed() > CONFIRM_WAIT + Duration::from_secs(2);
    let answer = if matches!(answer, Answer::Confirmed | Answer::Always) && late { Answer::NoAnswer } else { answer };
    let request = &waiting.request;
    let nothing = match &waiting.held {
        Held::Message { .. } => "nothing was sent",
        Held::StatusMessage => "the status message was not set",
        Held::DoNotDisturb { message: false } => "the status was not set",
        Held::DoNotDisturb { message: true } => "neither the status nor the status message was set",
    };
    let before = waiting.done.as_deref().map(|done| format!("{done} ")).unwrap_or_default();
    let numbers = waiting.intents.iter().map(|held| held.intent.0.to_string()).collect::<Vec<_>>().join(", ");
    match answer {
        Answer::Declined | Answer::NoAnswer => {
            for held in &waiting.intents {
                held.driver.decline(held.intent);
            }
            let words = if answer == Answer::Declined {
                log::info!("AI agents: the person declined what {who} asked (intent {numbers})");
                format!("{before}The person declined in Vox Nubis: {nothing}.")
            } else {
                log::info!("AI agents: the person did not answer {who} (intent {numbers})");
                format!("{before}The person did not answer in Vox Nubis within {} seconds: {nothing}.", CONFIRM_WAIT.as_secs())
            };
            Some(request.declined(&words))
        }
        Answer::Confirmed | Answer::Always => {
            // All of them or none: a later one is declined where an earlier one no longer waited.
            if !waiting.intents.iter().all(|held| held.driver.confirm(held.intent)) {
                for held in &waiting.intents {
                    held.driver.decline(held.intent);
                }
                return Some(request.text(&format!("{before}It was no longer waiting (signed out meanwhile): {nothing}."), true));
            }
            if answer == Answer::Always {
                log::info!("AI agents: the person allowed {who} for good what it asked (intent {numbers})");
            } else {
                log::info!("AI agents: the person confirmed what {who} asked (intent {numbers})");
            }
            let Waiting { intents, held, .. } = waiting;
            let mut outcomes = Vec::new();
            for held in intents {
                outcomes.push((held.doing, held.outcome.await));
            }
            let first_failure = outcomes.iter().find_map(|(what, outcome)| match outcome {
                Ok(Ok(_)) => None,
                Ok(Err(error)) => Some(failed(what, error)),
                Err(_) => Some(format!("Signed out meanwhile: {nothing}")),
            });
            if let Some(failure) = first_failure {
                return Some(request.text(&format!("{before}{failure}"), true));
            }
            let Some((_, Ok(Ok(acted)))) = outcomes.into_iter().next() else {
                return Some(request.text(&format!("{before}Signed out meanwhile: {nothing}."), true));
            };
            Some(match &held {
                Held::Message { conversation } => match (acted.message, acted.not_sent) {
                    (Some(message), _) => request.data(&json!({ "sent": true, "message": message, "conversation": conversation, "confirmedByPerson": true }), true),
                    (None, Some(why)) => request.text(&format!("{before}The person confirmed it, and it was not sent: {why}. It stays in the conversation's outbox, failed."), true),
                    // Kept in the outbox while the server cannot be reached, or until its echo is looked for.
                    (None, None) => request.data(
                        &json!({ "sent": false, "waiting": true, "conversation": conversation, "confirmedByPerson": true,
                            "note": "The server could not be reached: the message waits in the outbox and goes by itself once it can. Its id is not known yet." }),
                        true,
                    ),
                },
                Held::StatusMessage => request.text(&format!("{before}The person confirmed it: the status message is set."), false),
                Held::DoNotDisturb { message: false } if answer == Answer::Always => {
                    request.text(&format!("{before}The person allowed it for good: the status is dnd, and Vox Nubis will not ask again when this agent turns on Do Not Disturb."), false)
                }
                Held::DoNotDisturb { message: false } => request.text(&format!("{before}The person confirmed it: the status is dnd."), false),
                Held::DoNotDisturb { message: true } => request.text(&format!("{before}The person confirmed it: the status is dnd, and the status message is set."), false),
            })
        }
    }
}

/// What a held action does, for the words of a failure ("Setting the status failed: ...").
fn doing(action: &Action) -> &'static str {
    match action {
        Action::Send { .. } => "Sending the message",
        Action::SetStatus { .. } => "Setting the status",
        _ => "Setting the status message",
    }
}

async fn react(request: &Request, arguments: &Value, driver: &AccountDriver) -> Result<Prepared, String> {
    let conversation = writable(driver, arguments)?;
    let message = whole(arguments, "message")?.ok_or("message is the id of the message reacted to.")?;
    let emoji = arguments.get("emoji").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    if emoji.is_empty() || emoji.chars().count() > EMOJI_LONGEST || emoji.chars().any(|letter| letter.is_ascii_alphanumeric() || letter.is_whitespace()) {
        return Err("emoji is one emoji.".to_owned());
    }
    let remove = arguments.get("remove").and_then(Value::as_bool).unwrap_or(false);
    admit_act()?;
    let key = driver.key(&conversation.token).ok_or("No account is signed in.")?;
    let action = Action::React { conversation: key, message, emoji: emoji.clone(), on: !remove };
    match driver.act_and_wait(origin(request), action).await {
        Ok(_) => Ok(Prepared::Answered(request.data(&json!({ "conversation": named(&conversation, driver), "message": message, "emoji": emoji, "reacted": !remove }), true))),
        Err(error) => Err(failed(if remove { "Taking the reaction back" } else { "Reacting" }, &error)),
    }
}

async fn mark_read(request: &Request, arguments: &Value, driver: &AccountDriver) -> Result<Prepared, String> {
    let conversation = writable(driver, arguments)?;
    let read = arguments.get("read").and_then(Value::as_bool).unwrap_or(true);
    let key = driver.key(&conversation.token).ok_or("No account is signed in.")?;
    let action = if read {
        // Up to the last message, or to the newest on a proxy's copy, which names no id for it.
        let listed = Action::mark_read_from_list(key.clone(), &conversation);
        let marker = (conversation.last_read_message > 0).then_some(Action::MarkRead { conversation: key, up_to: conversation.last_read_message });
        listed.or(marker).ok_or_else(|| "The conversation has no messages to mark read.".to_owned())?
    } else {
        Action::MarkUnread { conversation: key }
    };
    admit_act()?;
    match driver.act_and_wait(origin(request), action).await {
        Ok(_) => Ok(Prepared::Answered(request.data(&json!({ "conversation": named(&conversation, driver), "read": read }), true))),
        Err(error) => Err(failed(if read { "Marking read" } else { "Marking unread" }, &error)),
    }
}

async fn set_status(request: &Request, arguments: &Value, driver: &AccountDriver, session: &Session, settings: &Settings) -> Result<Prepared, String> {
    if session.capabilities.user_status.is_none() {
        return Err("This server has no statuses.".to_owned());
    }
    let status = match arguments.get("status").and_then(Value::as_str) {
        None => None,
        Some("online") => Some(StatusType::Online),
        Some("away") => Some(StatusType::Away),
        Some("busy") => Some(StatusType::Busy),
        Some("dnd") => Some(StatusType::Dnd),
        Some("invisible") => Some(StatusType::Invisible),
        Some(other) => return Err(format!("status {other} is not one: online, away, busy, dnd or invisible.")),
    };
    let message = arguments.get("message").and_then(Value::as_str).map(str::trim).filter(|message| !message.is_empty()).map(str::to_owned);
    let clear = arguments.get("clearMessage").and_then(Value::as_bool).unwrap_or(false);
    if message.is_some() && clear {
        return Err("Give message or clearMessage, not both.".to_owned());
    }
    if status.is_none() && message.is_none() && !clear {
        return Err("Give status, message or clearMessage.".to_owned());
    }
    if message.as_ref().is_some_and(|message| message.chars().count() > STATUS_MESSAGE_LONGEST) {
        return Err(format!("message is {STATUS_MESSAGE_LONGEST} characters at most."));
    }
    let account = driver.account_key().ok_or("No account is signed in.")?;
    // The status is the status for all, as the person's (`AppStore::set_status`): every account without its own.
    // Do Not Disturb silences the ring and the sounds: the person confirms it, below, unless they allowed this agent
    // for good. Any other status goes at once.
    let client = request.agent().and_then(activity::name).unwrap_or_default();
    let allowed = settings.agent_allowed(&client, DO_NOT_DISTURB);
    let dnd = status == Some(StatusType::Dnd) && !allowed;
    let mut done = Vec::new();
    if let Some(status) = status.filter(|_| !dnd) {
        admit_act()?;
        let mut origin = origin(request);
        if let (StatusType::Dnd, Origin::Agent { confirmed_by_person, .. }) = (status, &mut origin) {
            // The person's Always Allow stands for their answer.
            *confirmed_by_person = true;
            log::info!("AI agents: {client} turned on Do Not Disturb, which the person allowed it for good");
        }
        let outcome = driver.app().set_status(origin, status).await;
        if let Some((_, error)) = outcome.failed.first() {
            // With more than one account, the ones it failed on, where it went to others.
            if outcome.sent.len() > 1 && outcome.failed.len() < outcome.sent.len() {
                let accounts = outcome.failed.iter().map(|(key, _)| key.to_string()).collect::<Vec<_>>().join(", ");
                return Err(failed(&format!("Setting the status on {accounts}"), error));
            }
            return Err(failed("Setting the status", error));
        }
        let allowed_words = if status == StatusType::Dnd { " The person allowed this agent Do Not Disturb for good, on the AI Agents page." } else { "" };
        // With more than one account, which it went to: every account without a status of its own.
        let accounts = if outcome.sent.len() > 1 { format!(" Set on {}.", outcome.sent.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")) } else { String::new() };
        done.push(format!("The status is {}.{accounts}{allowed_words}", arguments["status"].as_str().unwrap_or_default()));
    }
    if clear {
        admit_act()?;
        driver.act_and_wait(origin(request), Action::SetStatusMessage { account: account.clone(), message: None }).await.map_err(|error| failed("Clearing the status message", &error))?;
        done.push("The status message is cleared.".to_owned());
    }
    let done = (!done.is_empty()).then(|| done.join(" "));
    if !dnd && message.is_none() {
        return Ok(Prepared::Answered(request.text(done.as_deref().unwrap_or_default(), false)));
    }
    let name = agent_name(request);
    let mut actions: Vec<(AccountDriver, Action)> = Vec::new();
    if dnd {
        actions.extend(driver.app().status_targets().into_iter().map(|(key, target)| (target, Action::SetStatus { account: key, status: StatusType::Dnd })));
        if actions.is_empty() {
            return Err("No account takes the status for all now (each has a status of its own, or none connected).".to_owned());
        }
    }
    if let Some(message) = &message {
        actions.push((driver.clone(), Action::SetStatusMessage { account, message: Some(message.clone()) }));
    }
    let (heading, body, confirm, held) = if dnd {
        let heading = match &message {
            // Translators: the heading of the dialog that asks before an AI agent turns on Do Not Disturb, which
            // silences calls and message sounds. {agent} is the agent's name (Claude Code).
            None => fill(tr("{agent} wants to turn on Do Not Disturb"), &[("agent", &name)]),
            // Translators: the heading of the dialog that asks before an AI agent turns on Do Not Disturb and sets the
            // person's status message, the words everyone sees beside their name. {agent} is the agent's name.
            Some(_) => fill(tr("{agent} wants to turn on Do Not Disturb and set your status message"), &[("agent", &name)]),
        };
        // Translators: in the dialog that asks before an AI agent turns on Do Not Disturb: what it does. Above the
        // status message, where one is asked for too.
        let what = tr("Calls will not ring and new messages will make no sound, except in important conversations. Your other devices may stay quiet too.");
        let body = match &message {
            Some(message) => format!("{what}\n\n{message}"),
            None => what.to_owned(),
        };
        // Translators: the button that turns on Do Not Disturb as an AI agent asked, in the dialog that asks first.
        (heading, body, tr("Turn On Do Not Disturb").to_owned(), Held::DoNotDisturb { message: message.is_some() })
    } else {
        // Translators: the heading of the dialog that asks before an AI agent sets the person's status message, the
        // words everyone sees beside their name. {agent} is the agent's name (Claude Code).
        let heading = fill(tr("{agent} wants to set your status message"), &[("agent", &name)]);
        // Translators: the button that sets the status message an AI agent asked for, in the dialog that asks first.
        (heading, message.clone().unwrap_or_default(), tr("Set Status Message").to_owned(), Held::StatusMessage)
    };
    // Do Not Disturb alone may be allowed for good; asked with a status message, which others read, it is asked each
    // time as the message is. An agent without a name cannot be told apart from the next.
    let allowance = (dnd && message.is_none() && !client.is_empty()).then(|| AgentAllowance { agent: client.clone(), action: DO_NOT_DISTURB.to_owned() });
    // Translators: the button that lets an AI agent turn on Do Not Disturb this once, in the dialog that asks first
    // (beside Don't Allow and Always Allow).
    let confirm = if allowance.is_some() { tr("Allow Once").to_owned() } else { confirm };
    match hold(request, actions, held, done.clone(), heading, body, confirm, allowance) {
        Ok(confirmation) => Ok(Prepared::Confirm(confirmation)),
        Err(why) => Err(match done {
            Some(done) => format!("{done} The rest was not asked for: {why}"),
            None => why,
        }),
    }
}

/// A setting an agent may change: its key in `settings.json` (as `get_settings` shows it), its values, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settable {
    pub key: &'static str,
    pub kind: Kind,
    pub platforms: &'static [Platform],
}

/// A settable setting's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Choice(&'static [&'static str]),
}

const BOTH: &[Platform] = &[Platform::Linux, Platform::Mac];
const LINUX: &[Platform] = &[Platform::Linux];
const MAC: &[Platform] = &[Platform::Mac];

/// The settings an agent may change, and only these (default deny): how pictures go out, the Archived badge, a call's
/// layout and its microphone's processing. Each is read where it is used, so the app follows it as from its own row.
pub const SETTABLE: &[Settable] = &[
    Settable { key: "sendSmallerPictures", kind: Kind::Switch, platforms: BOTH },
    Settable { key: "archivedBadgeAll", kind: Kind::Switch, platforms: BOTH },
    Settable { key: "callStrip", kind: Kind::Choice(&["auto", "side", "below"]), platforms: BOTH },
    Settable { key: "pushToTalk", kind: Kind::Switch, platforms: LINUX },
    Settable { key: "echoCancellation", kind: Kind::Switch, platforms: LINUX },
    Settable { key: "ringInPanel", kind: Kind::Switch, platforms: MAC },
    Settable { key: "miniWindowWhenHidden", kind: Kind::Switch, platforms: MAC },
];

/// Settings an agent asks for that are refused with a reason of their own: the person's alone, or what a prompt
/// injected into a message would want changed.
pub const FORBIDDEN: &[(&[&str], &str)] = &[
    (&["aiAgents", "aiAgentsInterface", "aiAgentsAct", "aiAgentsAllowed"], "The AI Agents page's own settings are the person's to change, in Vox Nubis's settings."),
    (&["startAtLogin", "keepRunning", "stayInDock"], "When Vox Nubis runs decides when agents reach it: the person's to change."),
    (&["localLinkPreviews"], "Looking up links from this computer tells their servers it is here: the person's to change."),
    (&["sendTyping"], "What others see of the person is theirs to change."),
    (&["microphone", "speakers", "camera", "noiseSuppression"], "Which devices a call uses is the person's to change."),
    (&["notifications", "messageSound"], "Whether new messages are shown or heard is the person's to change: a message written to steer an agent could silence them, so the person misses what follows."),
    (&["callSound"], "Whether calls ring aloud is the person's to change: a message written to steer an agent could silence the ring, so the person misses calls."),
];

/// The setting `key` an agent may change on `platform`.
pub fn settable(key: &str, platform: Platform) -> Option<&'static Settable> {
    SETTABLE.iter().find(|setting| setting.key == key && setting.platforms.contains(&platform))
}

/// `set_setting`: `settings` with `key` changed to `value` (`arguments`), and the words to answer with; or why not.
/// The app keeps the settings and applies them as its own row does, and answers through [`Request::text`].
pub fn set_setting(arguments: &Value, settings: &Settings, platform: Platform) -> Result<(Settings, String), String> {
    let key = arguments.get("key").and_then(Value::as_str).unwrap_or_default();
    if let Some((_, why)) = FORBIDDEN.iter().find(|(keys, _)| keys.contains(&key)) {
        return Err(format!("{key}: {why}"));
    }
    let Some(setting) = settable(key, platform) else {
        let keys: Vec<&str> = SETTABLE.iter().filter(|setting| setting.platforms.contains(&platform)).map(|setting| setting.key).collect();
        return Err(format!("{key} is not a setting an agent may change. These are: {}.", keys.join(", ")));
    };
    let value = match (setting.kind, arguments.get("value")) {
        (Kind::Switch, Some(Value::Bool(on))) => json!(on),
        (Kind::Switch, Some(Value::String(word))) => match word.to_ascii_lowercase().as_str() {
            "true" | "on" | "1" => json!(true),
            "false" | "off" | "0" => json!(false),
            _ => return Err(format!("{key} is true or false.")),
        },
        (Kind::Choice(choices), Some(Value::String(word))) if choices.contains(&word.as_str()) => json!(word),
        (Kind::Choice(choices), _) => return Err(format!("{key} is one of {}.", choices.join(", "))),
        (Kind::Switch, _) => return Err(format!("{key} is true or false.")),
    };
    admit_act()?;
    let Ok(Value::Object(mut all)) = serde_json::to_value(settings) else { return Err("The settings could not be read.".to_owned()) };
    if !all.contains_key(key) {
        return Err(format!("{key} is not among the settings."));
    }
    all.insert(key.to_owned(), value.clone());
    let changed: Settings = serde_json::from_value(Value::Object(all)).map_err(|error| format!("{key} could not be set: {error}"))?;
    log::info!("AI agents: an agent set {key}");
    Ok((changed, format!("{key} is {value}.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};
    use talk_api::capabilities::{Capabilities, TalkCapabilities};
    use talk_api::{Client, Credentials, IntentTicket, Why};

    #[test]
    fn the_rates_hold_a_minute_and_an_hour() {
        let start = Instant::now();
        let mut rate = Rate::default();
        let limits = [(SENDS_PER_MINUTE, MINUTE), (SENDS_PER_HOUR, HOUR)];
        for _ in 0..SENDS_PER_MINUTE {
            assert_eq!(rate.admit(start, &limits, "Sending"), Ok(()));
        }
        let refused = rate.admit(start, &limits, "Sending").unwrap_err();
        assert!(refused.contains("3 a minute") && refused.contains("60 seconds"), "{refused}");
        // Minutes on, the hour's limit holds.
        let mut at = start;
        for _ in 0..(SENDS_PER_HOUR - SENDS_PER_MINUTE) {
            at += Duration::from_secs(61);
            rate.admit(at, &limits, "Sending").unwrap();
        }
        at += Duration::from_secs(61);
        assert!(rate.admit(at, &limits, "Sending").unwrap_err().contains("20 an hour"));
        assert_eq!(rate.admit(start + HOUR + Duration::from_secs(1300), &limits, "Sending"), Ok(()));
    }

    #[test]
    fn only_the_listed_settings_change_and_never_the_pages_own() {
        let settings = Settings::default();
        let (changed, words) = set_setting(&json!({ "key": "callStrip", "value": "below" }), &settings, Platform::Linux).unwrap();
        assert_eq!((changed.call_strip.as_str(), words.as_str()), ("below", "callStrip is \"below\"."));
        let (changed, _) = set_setting(&json!({ "key": "sendSmallerPictures", "value": "off" }), &settings, Platform::Mac).unwrap();
        assert!(!changed.send_smaller_pictures);
        let (changed, _) = set_setting(&json!({ "key": "archivedBadgeAll", "value": true }), &settings, Platform::Mac).unwrap();
        assert!(changed.archived_badge_all && changed == Settings { archived_badge_all: true, ..settings.clone() }, "nothing else changes");
        // The page's own, the running of the app, links, devices: refused, each with why.
        for key in ["aiAgents", "aiAgentsInterface", "aiAgentsAct", "aiAgentsAllowed", "startAtLogin", "keepRunning", "localLinkPreviews", "camera", "sendTyping"] {
            let refused = set_setting(&json!({ "key": key, "value": true }), &settings, Platform::Linux).unwrap_err();
            assert!(refused.contains("person"), "{key}: {refused}");
        }
        // Default deny: a key not listed, or one of the other platform's, or a value that is not one.
        assert!(set_setting(&json!({ "key": "windowWidth", "value": "1" }), &settings, Platform::Linux).unwrap_err().contains("These are: sendSmallerPictures"));
        assert!(set_setting(&json!({ "key": "ringInPanel", "value": true }), &settings, Platform::Linux).is_err());
        assert!(set_setting(&json!({ "key": "pushToTalk", "value": true }), &settings, Platform::Mac).is_err());
        // Notifications, the message sound and the call's: a message steering an agent could silence what follows.
        for (key, value) in [("notifications", json!(false)), ("messageSound", json!("never")), ("callSound", json!("never"))] {
            for platform in [Platform::Linux, Platform::Mac] {
                let refused = set_setting(&json!({ "key": key, "value": value }), &settings, platform).unwrap_err();
                assert!(refused.starts_with(&format!("{key}: ")) && refused.contains("silence") && refused.contains("person"), "{key}: {refused}");
            }
        }
        assert!(set_setting(&json!({ "key": "callStrip", "value": "top" }), &settings, Platform::Linux).unwrap_err().contains("auto, side, below"));
        assert!(set_setting(&json!({ "key": "pushToTalk", "value": "maybe" }), &settings, Platform::Linux).is_err());
        // Every listed key is a setting, its values the ones the app reads, and the tool's description names it.
        let description = super::super::TOOLS.iter().find(|tool| tool.name == "set_setting").unwrap().description;
        let Value::Object(all) = serde_json::to_value(&settings).unwrap() else { panic!() };
        for setting in SETTABLE {
            assert!(all.contains_key(setting.key), "{}", setting.key);
            assert!(description.contains(setting.key), "{}", setting.key);
            assert!(FORBIDDEN.iter().all(|(keys, _)| !keys.contains(&setting.key)), "{}", setting.key);
        }
        assert!(["auto", "side", "below"].iter().all(|key| crate::call_layout::StripPlacement::parse(key).key() == *key));
    }

    fn conversation_json(token: &str, name: &str, sensitive: bool) -> Value {
        json!({ "id": 1, "token": token, "type": 2, "displayName": name, "participantType": 3, "lastActivity": 10, "isSensitive": sensitive,
            "lastReadMessage": 11, "unreadMessages": 2, "lastMessage": { "id": 29, "token": token, "actorType": "users", "actorId": "ben", "actorDisplayName": "Ben", "timestamp": 29, "message": "x", "messageParameters": [], "systemMessage": "", "messageType": "comment" } })
    }

    /// A server that notes each request (method and path) and answers a message, a reaction, a read marker and a
    /// status; a thread and a message's context for the confirmation's words.
    async fn serve(noted: Arc<StdMutex<Vec<String>>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let noted = noted.clone();
                tokio::spawn(async move {
                    let mut request = [0u8; 8192];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&request[..read]);
                    let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                    let line = line.split('?').next().unwrap_or_default().to_owned();
                    noted.lock().unwrap().push(line.clone());
                    let chat = "/ocs/v2.php/apps/spreed/api/v1/chat/design";
                    let notes = json!({ "id": 31, "token": "notes", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 31, "message": "Buy milk", "messageParameters": [], "systemMessage": "", "messageType": "comment" });
                    let message = json!({ "id": 30, "token": "design", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 30, "message": "Hi", "messageParameters": [], "systemMessage": "", "messageType": "comment" });
                    let status = json!({ "userId": "ann", "status": "away", "message": null, "icon": null, "clearAt": null, "messageId": null, "messageIsPredefined": false, "statusIsUserDefined": true });
                    let (code, data) = match line.as_str() {
                        _ if line == format!("POST {chat}") => (201, message),
                        "POST /ocs/v2.php/apps/spreed/api/v1/chat/notes" => (201, notes),
                        "GET /ocs/v2.php/apps/spreed/api/v4/room/design" => (200, conversation_json("design", "Design review", false)),
                        _ if line == format!("GET {chat}/threads/7") => (200, json!({ "thread": { "id": 7, "roomToken": "design", "title": "Budget", "lastMessageId": 9, "lastActivity": 9, "numReplies": 1 }, "attendee": { "notificationLevel": 0 }, "first": null, "last": null })),
                        _ if line == format!("GET {chat}/12/context") => (200, json!([{ "id": 12, "token": "design", "actorType": "users", "actorId": "ben", "actorDisplayName": "Ben", "timestamp": 12, "message": "Lunch at noon?", "messageParameters": [], "systemMessage": "", "messageType": "comment" }])),
                        "POST /ocs/v2.php/apps/spreed/api/v1/reaction/design/12" | "DELETE /ocs/v2.php/apps/spreed/api/v1/reaction/design/12" => (200, json!({ "👍": [] })),
                        _ if line == format!("POST {chat}/read") || line == format!("DELETE {chat}/read") => (200, json!(null)),
                        "PUT /ocs/v2.php/apps/user_status/api/v1/user_status/status" | "PUT /ocs/v2.php/apps/user_status/api/v1/user_status/message/custom" => (200, status),
                        _ => (404, json!({})),
                    };
                    let body = json!({ "ocs": { "meta": { "status": "ok", "statuscode": code }, "data": data } }).to_string();
                    let answer = format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = socket.write_all(answer.as_bytes()).await;
                });
            }
        });
        address
    }

    struct Quiet;

    impl crate::driver::AccountPlatform for Quiet {
        fn event(&self, _event: crate::driver::AccountEvent) {}
        fn alerting(&self) -> crate::notifications::Alerting {
            crate::notifications::Alerting::default()
        }
    }

    /// A driver signed in as ann, with Design review and a sensitive Salaries 2027, each write's ticket noted.
    fn driver(server: &str, tickets: Arc<StdMutex<Vec<IntentTicket>>>) -> AccountDriver {
        driver_in(crate::store::app::AppStore::new(), server, tickets)
    }

    /// [`driver`], one account of `app`.
    fn driver_in(app: Arc<crate::store::app::AppStore>, server: &str, tickets: Arc<StdMutex<Vec<IntentTicket>>>) -> AccountDriver {
        let driver = AccountDriver::in_app(app, tokio::runtime::Handle::current(), Arc::new(Quiet), Arc::new(crate::account::MemoryCredentials::default()), "test");
        let client = Client::new(server, "test").unwrap().signed_in(Credentials { login_name: "ann".into(), app_password: "none".into() });
        let client = client.on_tickets(move |ticket| tickets.lock().unwrap().push(*ticket));
        let talk = TalkCapabilities {
            version: "22.0.0".into(),
            features: ["threads".to_string()].into(),
            chat: talk_api::capabilities::ChatConfig { max_length: 40, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: json!({}),
        };
        let server_version = talk_api::capabilities::ServerVersion { major: 32, minor: 0, micro: 0, string: "32.0.0".into() };
        let user_status = Some(talk_api::capabilities::UserStatusSupport { emoji: true, busy: true });
        let capabilities = Capabilities { server: server_version, talk: Some(talk), reference_api: false, push: None, user_status, notifications: false };
        let account = crate::account::Account { server: server.into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        let conversation = |token: &str, name: &str, sensitive: bool| -> Conversation { serde_json::from_value(conversation_json(token, name, sensitive)).unwrap() };
        driver.signed_in_for_test(
            Session { account, client, capabilities, network: Default::default() },
            vec![conversation("design", "Design review", false), conversation("hr", "Salaries 2027", true), {
                let mut notes = conversation("notes", "Note to self", false);
                notes.kind = talk_api::conversations::ConversationType::NoteToSelf;
                notes
            }],
        );
        driver
    }

    /// A call of `tool` by an agent named Claude Code, as the protocol hands it on.
    fn call(tool: &str, arguments: Value) -> (Request, Value) {
        let mut connection = super::super::Connection::new();
        let on = super::super::Allowed { on: true, interface: false, act: true };
        connection.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"claude-code","title":"Claude Code"}}}"#, on, "0");
        let line = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": tool, "arguments": arguments } }).to_string();
        let super::super::Handled::Call { request, arguments, .. } = connection.handle(&line, on, "0") else { panic!("not a call") };
        // The connection stays open for the activity: an agent gone is still listed by name.
        std::mem::forget(connection);
        (request, serde_json::from_str(&arguments).unwrap())
    }

    fn result(line: &str) -> Value {
        serde_json::from_str::<Value>(line).unwrap()["result"].clone()
    }

    fn words(line: &str) -> String {
        result(line)["content"].as_array().unwrap().iter().filter_map(|item| item["text"].as_str()).collect::<Vec<_>>().join(" ")
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    /// Every test that holds a confirmation, one at a time: there is one slot. Each starts with the limits' counts
    /// empty, as they are for all agents together in a run.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn fresh_limits() {
        *SENDS.lock().unwrap() = Rate::default();
        *ACTS.lock().unwrap() = Rate::default();
    }

    #[tokio::test]
    async fn an_agents_message_goes_only_once_the_person_says_send() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let (noted, tickets) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
        let server = serve(noted.clone()).await;
        let driver = driver(&server, tickets.clone());
        let posts = || noted.lock().unwrap().iter().filter(|line| line.starts_with("POST") && line.contains("/chat/")).count();

        // Asked: the dialog's words name the agent and the conversation, and hold the whole text; nothing is posted.
        let (request, arguments) = call("send_message", json!({ "token": "design", "text": "The plan is ready" }));
        let Prepared::Confirm(asked) = prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await else { panic!("not asked") };
        assert_eq!((asked.heading.as_str(), asked.body.as_str(), asked.wait), ("Claude Code wants to send to Design review", "The plan is ready", CONFIRM_WAIT));
        settle().await;
        assert_eq!(posts(), 0, "nothing goes before the person answers");
        // A second message while one waits: refused, not asked.
        let (second, arguments_second) = call("send_message", json!({ "token": "design", "text": "Again" }));
        let Prepared::Answered(busy) = prepare(&second, "send_message", &arguments_second, &driver, &Settings::default()).await else { panic!() };
        assert!(words(&busy).contains("waits for the person"), "{busy}");
        // Send: posted once, with the agent's ticket, which says the person confirmed it in the activity's terms.
        let sent = answered(asked.id, Answer::Confirmed).await.unwrap();
        assert_eq!(result(&sent)["isError"], false, "{sent}");
        assert!(sent.contains("confirmedByPerson"));
        assert!(words(&sent).contains("\"message\": 30"), "the answer names the message's id: {sent}");
        assert_eq!(posts(), 1);
        assert!(answered(asked.id, Answer::Confirmed).await.is_none(), "answered once");
        let agent = request.agent().unwrap();
        assert!(tickets.lock().unwrap().iter().all(|ticket| ticket.why() == Why::Agent(agent) && ticket.intent().is_some()), "{:?}", tickets.lock().unwrap());

        // Cancel: nothing posted, the activity says declined.
        let (request, arguments) = call("send_message", json!({ "token": "design", "text": "Not this", "thread": 7 }));
        let Prepared::Confirm(asked) = prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await else { panic!() };
        assert_eq!(asked.body, "In the thread Budget\n\nNot this");
        let declined = answered(asked.id, Answer::Declined).await.unwrap();
        assert!(words(&declined).contains("declined") && result(&declined)["isError"] == true);
        let agent_calls = |agent: u64| activity::agents().into_iter().find(|listed| listed.id == agent).unwrap().calls;
        assert_eq!(agent_calls(request.agent().unwrap())[0].outcome, activity::Outcome::Declined);
        // No answer in time: nothing posted either.
        let (request, arguments) = call("send_message", json!({ "token": "design", "text": "Nor this", "replyTo": 12 }));
        let Prepared::Confirm(asked) = prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await else { panic!() };
        assert_eq!(asked.body, "A reply to Ben: Lunch at noon?\n\nNor this");
        assert!(words(&answered(asked.id, Answer::NoAnswer).await.unwrap()).contains("did not answer"));
        settle().await;
        assert_eq!(posts(), 1, "declined and unanswered messages are never posted");

        // Without the dialog there is no other way: the store holds an agent's message until confirmed.
        let key = driver.key("design").unwrap();
        let held = Origin::Agent { agent, client: "Claude Code".into(), confirmed_by_person: false };
        let (intent, _outcome) = driver.act_held(held, Action::Send { conversation: key, message: crate::store::NewMessage::new(crate::timeline::OutgoingContent::Text("Sneaky".into()), None, None, None) });
        settle().await;
        assert_eq!(posts(), 1);
        assert!(driver.decline(intent));

        // A sensitive conversation, an empty or too long text: refused before anything is asked.
        for arguments in [json!({ "token": "hr", "text": "Hi" }), json!({ "token": "design", "text": " " }), json!({ "token": "design", "text": "x".repeat(41) })] {
            let (request, arguments) = call("send_message", arguments);
            assert!(matches!(prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await, Prepared::Answered(_)));
        }
        let (request, arguments) = call("send_message", json!({ "token": "hr", "text": "Hi" }));
        let Prepared::Answered(hidden) = prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await else { panic!() };
        assert!(words(&hidden).contains("No conversation hr is listed"), "as a token not listed");
        driver.sign_out();
    }

    #[tokio::test]
    async fn reactions_read_markers_and_the_status_are_the_agents_intents() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let (noted, tickets) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
        let server = serve(noted.clone()).await;
        let driver = driver(&server, tickets.clone());
        let run = |tool: &'static str, arguments: Value| {
            let driver = driver.clone();
            async move {
                let (request, arguments) = call(tool, arguments);
                (request.clone(), prepare(&request, tool, &arguments, &driver, &Settings::default()).await)
            }
        };
        let (request, reacted) = run("react", json!({ "token": "design", "message": 12, "emoji": "👍" })).await;
        let Prepared::Answered(reacted) = reacted else { panic!("a reaction is not confirmed") };
        assert_eq!(result(&reacted)["isError"], false, "{reacted}");
        let (_, unreacted) = run("react", json!({ "token": "design", "message": 12, "emoji": "👍", "remove": true })).await;
        assert!(matches!(unreacted, Prepared::Answered(ref line) if result(line)["isError"] == false));
        let (_, refused) = run("react", json!({ "token": "design", "message": 12, "emoji": "thumbs up" })).await;
        assert!(matches!(refused, Prepared::Answered(ref line) if result(line)["isError"] == true));
        let (_, read) = run("mark_read", json!({ "token": "design" })).await;
        assert!(matches!(read, Prepared::Answered(ref line) if result(line)["isError"] == false), "{read:?}");
        let (_, unread) = run("mark_read", json!({ "token": "design", "read": false })).await;
        assert!(matches!(unread, Prepared::Answered(ref line) if result(line)["isError"] == false));
        let (_, status) = run("set_status", json!({ "status": "away" })).await;
        assert!(matches!(status, Prepared::Answered(ref line) if words(line) == "The status is away."), "{status:?}");
        // A status message is words others read: confirmed first, after the status itself is set.
        let (_, asked) = run("set_status", json!({ "status": "busy", "message": "In a meeting" })).await;
        let Prepared::Confirm(asked) = asked else { panic!("a status message is confirmed") };
        assert_eq!((asked.heading.as_str(), asked.body.as_str()), ("Claude Code wants to set your status message", "In a meeting"));
        let set = answered(asked.id, Answer::Confirmed).await.unwrap();
        assert!(words(&set).starts_with("The status is busy.") && words(&set).contains("status message is set"), "{set}");
        let (_, sensitive) = run("mark_read", json!({ "token": "hr" })).await;
        assert!(matches!(sensitive, Prepared::Answered(ref line) if words(line).contains("No conversation hr")));
        settle().await;
        let writes: Vec<String> = noted.lock().unwrap().iter().filter(|line| !line.starts_with("GET")).cloned().collect();
        assert_eq!(
            writes,
            [
                "POST /ocs/v2.php/apps/spreed/api/v1/reaction/design/12",
                "DELETE /ocs/v2.php/apps/spreed/api/v1/reaction/design/12",
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/design/read",
                "DELETE /ocs/v2.php/apps/spreed/api/v1/chat/design/read",
                "PUT /ocs/v2.php/apps/user_status/api/v1/user_status/status",
                "PUT /ocs/v2.php/apps/user_status/api/v1/user_status/status",
                "PUT /ocs/v2.php/apps/user_status/api/v1/user_status/message/custom",
            ]
        );
        // Each write carries an agent's ticket with its intent's number: the store sent it, for an agent.
        let tickets = tickets.lock().unwrap();
        assert_eq!(tickets.len(), writes.len(), "{tickets:?}");
        assert!(tickets.iter().all(|ticket| matches!(ticket.why(), Why::Agent(_)) && ticket.intent().is_some()), "{tickets:?}");
        assert!(tickets.iter().any(|ticket| ticket.why() == Why::Agent(request.agent().unwrap())));
        drop(tickets);
        driver.sign_out();
    }
    #[tokio::test]
    async fn do_not_disturb_waits_for_the_person_as_a_message_does_and_the_other_statuses_do_not() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let (noted, tickets) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
        let server = serve(noted.clone()).await;
        let driver = driver(&server, tickets.clone());
        let statuses = || noted.lock().unwrap().iter().filter(|line| line.starts_with("PUT")).cloned().collect::<Vec<_>>();
        let run = |tool: &'static str, arguments: Value| {
            let driver = driver.clone();
            async move {
                let (request, arguments) = call(tool, arguments);
                prepare(&request, tool, &arguments, &driver, &Settings::default()).await
            }
        };
        // Do Not Disturb silences the ring and the sounds: asked first, with what it does, and nothing set meanwhile.
        let Prepared::Confirm(asked) = run("set_status", json!({ "status": "dnd" })).await else { panic!("Do Not Disturb is confirmed") };
        assert_eq!(asked.heading, "Claude Code wants to turn on Do Not Disturb");
        assert!(asked.body.starts_with("Calls will not ring"), "{asked:?}");
        // The second kind: Don't Allow, Allow Once, Always Allow for the agent.
        assert_eq!((asked.decline.as_str(), asked.confirm.as_str(), asked.always.as_deref()), ("Don't Allow", "Allow Once", Some("Always Allow for Claude Code")));
        assert_eq!(asked.allowance, Some(AgentAllowance { agent: "Claude Code".into(), action: DO_NOT_DISTURB.into() }));
        settle().await;
        assert!(statuses().is_empty(), "nothing is set before the person answers");
        // Declined, or not answered: not set.
        let declined = answered(asked.id, Answer::Declined).await.unwrap();
        assert!(words(&declined).contains("declined") && words(&declined).contains("the status was not set"), "{declined}");
        let Prepared::Confirm(asked) = run("set_status", json!({ "status": "dnd" })).await else { panic!() };
        assert!(words(&answered(asked.id, Answer::NoAnswer).await.unwrap()).contains("did not answer"));
        settle().await;
        assert!(statuses().is_empty());
        // Confirmed: set, once.
        let Prepared::Confirm(asked) = run("set_status", json!({ "status": "dnd" })).await else { panic!() };
        let set = answered(asked.id, Answer::Confirmed).await.unwrap();
        assert_eq!((words(&set).as_str(), result(&set)["isError"].as_bool()), ("The person confirmed it: the status is dnd.", Some(false)), "{set}");
        assert_eq!(statuses(), ["PUT /ocs/v2.php/apps/user_status/api/v1/user_status/status"]);
        // With a status message: one question for both, declined together.
        fresh_limits();
        let Prepared::Confirm(asked) = run("set_status", json!({ "status": "dnd", "message": "Focus time" })).await else { panic!() };
        assert_eq!(asked.heading, "Claude Code wants to turn on Do Not Disturb and set your status message");
        assert!(asked.body.ends_with("\n\nFocus time"), "{}", asked.body);
        // The status message is the first kind: asked each time, with no Always.
        assert_eq!((asked.decline.as_str(), asked.confirm.as_str(), asked.always.clone(), asked.allowance.clone()), ("Cancel", "Turn On Do Not Disturb", None, None));
        assert!(words(&answered(asked.id, Answer::Declined).await.unwrap()).contains("neither the status nor the status message"));
        settle().await;
        assert_eq!(statuses().len(), 1, "neither went");
        // Without the dialog there is no other way: the store holds an agent's Do Not Disturb until confirmed.
        let held = Origin::Agent { agent: 1, client: "Claude Code".into(), confirmed_by_person: false };
        let (intent, _outcome) = driver.act_held(held, Action::SetStatus { account: driver.account_key().unwrap(), status: StatusType::Dnd });
        settle().await;
        assert_eq!(statuses().len(), 1);
        assert!(driver.decline(intent));
        // Invisible, away, online and busy silence nothing: they go at once.
        for status in ["invisible", "away", "online", "busy"] {
            let Prepared::Answered(line) = run("set_status", json!({ "status": status })).await else { panic!("{status} is not confirmed") };
            assert_eq!(words(&line), format!("The status is {status}."));
        }
        assert_eq!(statuses().len(), 5);
        driver.sign_out();
    }
    #[tokio::test]
    async fn an_agents_status_is_the_status_for_all_and_do_not_disturb_waits_in_every_accounts_lane() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let (at_work, at_home) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
        let work = driver(&serve(at_work.clone()).await, Arc::new(StdMutex::new(Vec::new())));
        let home = driver_in(work.app(), &serve(at_home.clone()).await, Arc::new(StdMutex::new(Vec::new())));
        let statuses = |noted: &Arc<StdMutex<Vec<String>>>| noted.lock().unwrap().iter().filter(|line| line.ends_with("/user_status/status")).count();
        let run = |arguments: Value| {
            let work = work.clone();
            async move {
                let (request, arguments) = call("set_status", arguments);
                prepare(&request, "set_status", &arguments, &work, &Settings::default()).await
            }
        };
        // Away, asked of one account's agent: every account, as the person's status for all.
        assert!(matches!(run(json!({ "status": "away" })).await, Prepared::Answered(_)));
        assert_eq!((statuses(&at_work), statuses(&at_home)), (1, 1));
        // Do Not Disturb waits in both lanes for one answer; confirmed, it reaches both.
        let Prepared::Confirm(asked) = run(json!({ "status": "dnd" })).await else { panic!("confirmed first") };
        settle().await;
        assert_eq!((statuses(&at_work), statuses(&at_home)), (1, 1), "neither before the person answers");
        let set = answered(asked.id, Answer::Confirmed).await.unwrap();
        assert_eq!(result(&set)["isError"], false, "{set}");
        assert_eq!((statuses(&at_work), statuses(&at_home)), (2, 2));
        // An account with a status of its own is left out, as by the person's.
        work.app().set_status_override(&home.account_key().unwrap(), Some(StatusType::Away));
        let Prepared::Confirm(asked) = run(json!({ "status": "dnd" })).await else { panic!() };
        answered(asked.id, Answer::Confirmed).await.unwrap();
        assert_eq!((statuses(&at_work), statuses(&at_home)), (3, 2));
        work.sign_out();
        home.sign_out();
    }

    #[tokio::test]
    async fn do_not_disturb_allowed_for_good_goes_without_asking_until_it_is_taken_back() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let noted = Arc::new(StdMutex::new(Vec::new()));
        let driver = driver(&serve(noted.clone()).await, Arc::new(StdMutex::new(Vec::new())));
        let statuses = || noted.lock().unwrap().iter().filter(|line| line.ends_with("/user_status/status")).count();
        let mut settings = Settings::default();
        // Always Allow: set as Allow Once is, and the app keeps the allowance the confirmation names.
        let (request, arguments) = call("set_status", json!({ "status": "dnd" }));
        let Prepared::Confirm(asked) = prepare(&request, "set_status", &arguments, &driver, &settings).await else { panic!("asked the first time") };
        let set = answered(asked.id, Answer::Always).await.unwrap();
        assert!(words(&set).contains("will not ask again"), "{set}");
        assert_eq!(statuses(), 1);
        assert!(settings.allow_agent(asked.allowance.as_ref().unwrap()));
        assert!(!settings.allow_agent(asked.allowance.as_ref().unwrap()), "kept once");
        // Allowed: the next goes at once, its answer saying where it was allowed.
        let (request, arguments) = call("set_status", json!({ "status": "dnd" }));
        let Prepared::Answered(line) = prepare(&request, "set_status", &arguments, &driver, &settings).await else { panic!("not asked again") };
        assert!(words(&line).starts_with("The status is dnd.") && words(&line).contains("AI Agents page"), "{line}");
        assert_eq!(statuses(), 2);
        // With a status message, which others read: the message alone is asked, the status already set.
        let (request, arguments) = call("set_status", json!({ "status": "dnd", "message": "Deep work" }));
        let Prepared::Confirm(asked) = prepare(&request, "set_status", &arguments, &driver, &settings).await else { panic!("the message is asked") };
        assert_eq!((asked.heading.as_str(), asked.always.clone()), ("Claude Code wants to set your status message", None));
        assert!(words(&answered(asked.id, Answer::Declined).await.unwrap()).starts_with("The status is dnd."));
        assert_eq!(statuses(), 3);
        // Another agent is asked; and once taken back, this one is asked again.
        assert!(!settings.agent_allowed("Codex", DO_NOT_DISTURB) && !settings.agent_allowed("", DO_NOT_DISTURB));
        assert!(settings.revoke_agent(&AgentAllowance { agent: "Claude Code".into(), action: DO_NOT_DISTURB.into() }));
        let (request, arguments) = call("set_status", json!({ "status": "dnd" }));
        let Prepared::Confirm(asked) = prepare(&request, "set_status", &arguments, &driver, &settings).await else { panic!("asked again") };
        answered(asked.id, Answer::Declined).await.unwrap();
        assert_eq!(statuses(), 3);
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_message_to_note_to_self_goes_without_asking_and_others_still_ask() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let (noted, tickets) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
        let driver = driver(&serve(noted.clone()).await, tickets.clone());
        let (request, arguments) = call("send_message", json!({ "token": "notes", "text": "Buy milk" }));
        let Prepared::Answered(line) = prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await else { panic!("Note to self is not asked") };
        let sent: Value = serde_json::from_str(result(&line)["content"][1]["text"].as_str().unwrap()).unwrap();
        assert_eq!((result(&line)["isError"].as_bool(), sent["sent"].as_bool(), sent["confirmedByPerson"].as_bool()), (Some(false), Some(true), Some(false)), "{line}");
        assert!(noted.lock().unwrap().iter().any(|noted| noted == "POST /ocs/v2.php/apps/spreed/api/v1/chat/notes"));
        assert!(tickets.lock().unwrap().iter().all(|ticket| matches!(ticket.why(), Why::Agent(_))), "an agent's write all the same");
        // Any other conversation still asks every time.
        let (request, arguments) = call("send_message", json!({ "token": "design", "text": "Hello" }));
        let Prepared::Confirm(asked) = prepare(&request, "send_message", &arguments, &driver, &Settings::default()).await else { panic!("asked") };
        assert_eq!((asked.decline.as_str(), asked.always.clone()), ("Cancel", None));
        answered(asked.id, Answer::Declined).await.unwrap();
        driver.sign_out();
    }

    #[tokio::test]
    async fn with_two_accounts_each_answer_says_its_account_and_an_act_goes_to_the_conversations_account() {
        let _one = ONE_AT_A_TIME.lock().await;
        fresh_limits();
        let (at_work, at_home) = (Arc::new(StdMutex::new(Vec::new())), Arc::new(StdMutex::new(Vec::new())));
        let work = driver(&serve(at_work.clone()).await, Arc::new(StdMutex::new(Vec::new())));
        let home = driver_in(work.app(), &serve(at_home.clone()).await, Arc::new(StdMutex::new(Vec::new())));
        let (work_key, home_key) = (work.account_key().unwrap().to_string(), home.account_key().unwrap().to_string());
        let reactions = |noted: &Arc<StdMutex<Vec<String>>>| noted.lock().unwrap().iter().filter(|line| line.contains("/reaction/")).count();
        // Every conversation of both accounts, each saying whose; a sensitive one of each counted, never named.
        let (request, arguments) = call("list_all_conversations", json!({}));
        let listed = super::super::read::answer(&request, "list_all_conversations", &arguments, &work, None).await;
        let data: Value = serde_json::from_str(result(&listed)["content"][1]["text"].as_str().unwrap()).unwrap();
        let accounts: Vec<&str> = data["conversations"].as_array().unwrap().iter().map(|conversation| conversation["account"].as_str().unwrap()).collect();
        assert!(accounts.contains(&work_key.as_str()) && accounts.contains(&home_key.as_str()), "{data}");
        assert_eq!(data["hidden"], 2);
        // One account named: its alone.
        let (request, arguments) = call("list_all_conversations", json!({ "account": home_key }));
        let listed = super::super::read::answer(&request, "list_all_conversations", &arguments, &work, None).await;
        let data: Value = serde_json::from_str(result(&listed)["content"][1]["text"].as_str().unwrap()).unwrap();
        assert!(data["conversations"].as_array().unwrap().iter().all(|conversation| conversation["account"] == home_key.as_str()) && data["account"] == home_key.as_str(), "{data}");
        // An act names the account: it goes to that server alone, and its answer says whose.
        let (request, arguments) = call("react", json!({ "token": "design", "message": 12, "emoji": "👍", "account": home_key }));
        let Prepared::Answered(reacted) = prepare(&request, "react", &arguments, &work, &Settings::default()).await else { panic!() };
        assert!(reacted.contains(&home_key), "{reacted}");
        assert_eq!((reactions(&at_work), reactions(&at_home)), (0, 1));
        // Without one, the first account whose list holds the token; an account not signed in is refused.
        let (request, arguments) = call("react", json!({ "token": "design", "message": 12, "emoji": "👍" }));
        assert!(matches!(prepare(&request, "react", &arguments, &work, &Settings::default()).await, Prepared::Answered(_)));
        assert_eq!((reactions(&at_work), reactions(&at_home)), (1, 1));
        let (request, arguments) = call("react", json!({ "token": "design", "message": 12, "emoji": "👍", "account": "nobody@nowhere" }));
        let Prepared::Answered(refused) = prepare(&request, "react", &arguments, &work, &Settings::default()).await else { panic!() };
        assert!(words(&refused).contains("No account nobody@nowhere"), "{refused}");
        // The window's tools see both accounts: the first's by token, the other's by its id, each sensitive one hidden.
        let first = work.account_key();
        let window = super::super::views::window_list(&work.app(), first.as_ref());
        let home_design = format!("design {home_key}");
        let rows = super::super::views::conversations(&window, &["design".into(), home_design.clone(), "hr".into(), format!("hr {home_key}")], Some(&home_design), 0, 10);
        assert_eq!((rows["total"].as_u64(), rows["hidden"].as_u64()), (Some(2), Some(2)), "{rows}");
        assert_eq!(rows["conversations"][1]["token"], home_design.as_str());
        assert_eq!(rows["conversations"][1]["open"], true);
        assert!(super::super::views::is_sensitive(&window, Some(&format!("hr {home_key}"))));
        assert_eq!(super::super::views::every_sensitive_token(&work.app()), ["hr"]);
        // A message's confirmation names the account it goes as, by its label, with more than one signed in.
        let mut settings = Settings::default();
        settings.accounts.insert(home_key.clone(), crate::accounts::AccountSettings { label: Some("Home".into()), ..Default::default() });
        let (request, arguments) = call("send_message", json!({ "token": "design", "text": "Hi", "account": home_key }));
        let Prepared::Confirm(asked) = prepare(&request, "send_message", &arguments, &work, &settings).await else { panic!("asked") };
        assert_eq!(asked.heading, "Claude Code wants to send to Design review as Home");
        answered(asked.id, Answer::Declined).await;
        home.sign_out();
        let (request, arguments) = call("send_message", json!({ "token": "design", "text": "Hi" }));
        let Prepared::Confirm(asked) = prepare(&request, "send_message", &arguments, &work, &settings).await else { panic!("asked") };
        assert_eq!(asked.heading, "Claude Code wants to send to Design review", "one account signed in: no label");
        answered(asked.id, Answer::Declined).await;
        work.sign_out();
    }
}
