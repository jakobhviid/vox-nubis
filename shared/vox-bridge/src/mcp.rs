//! Vox Nubis for AI agents on the Mac (`vox_core::mcp`; ARCHITECTURE.md, "Vox Nubis for AI agents"): the app's server
//! hands each line from an agent's connection to its [`McpConnection`] and writes back the line it gets, or runs the
//! tool it names and writes back its result, made here. What the tools tell of the app (the state, the sidebar's
//! list, the settings, the log) is made by the core from what Swift gives, so both apps answer alike and a sensitive
//! conversation never reaches an agent. Read's and Act's tools are the core's from the account ([`Account::mcp_read`],
//! [`Account::mcp_act`]); a message an agent asks to send comes back as an [`McpConfirmation`] for Swift's sheet, whose
//! answer goes to [`Account::mcp_act_answered`].

use std::sync::Mutex;

use serde_json::Value;
use vox_core::mcp::{self, act, activity, clients, views, Allowed, Connection, Handled, Request};

use crate::account::Account;

/// What to do with a line from the agent: `reply` to write back; or a tool to run (`tool`, its `arguments` as a JSON
/// object), whose result goes to `request`, kept as it is; neither for a notification.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpHandled {
    pub reply: Option<String>,
    pub request: Option<String>,
    pub tool: Option<String>,
    pub arguments: Option<String>,
}

/// One agent's connection: made as it is accepted, dropped as it closes, which the activity shows as the agent gone.
#[derive(uniffi::Object)]
pub struct McpConnection {
    connection: Mutex<Connection>,
}

#[uniffi::export]
impl McpConnection {
    #[uniffi::constructor]
    pub fn new() -> Self {
        McpConnection { connection: Mutex::new(Connection::new()) }
    }

    /// The answer to a line from the agent: `on` is Let AI Agents Use Vox Nubis, `interface` Allow Using the Window,
    /// `act` Allow Acting for You; `version` the app's.
    pub fn handle(&self, line: String, on: bool, interface: bool, act: bool, version: String) -> McpHandled {
        let mut connection = self.connection.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match connection.handle(&line, Allowed { on, interface, act }, &version) {
            Handled::Reply(reply) => McpHandled { reply: Some(reply), request: None, tool: None, arguments: None },
            Handled::Call { request, tool, arguments } => McpHandled { reply: None, request: Some(request.encode()), tool: Some(tool), arguments: Some(arguments) },
            Handled::Nothing => McpHandled { reply: None, request: None, tool: None, arguments: None },
        }
    }
}

impl Default for McpConnection {
    fn default() -> Self {
        Self::new()
    }
}

/// A tool's result in words, for `request`; `failed` where it could not do it.
#[uniffi::export]
pub fn mcp_text_result(request: String, words: String, failed: bool) -> String {
    Request::decode(&request).text(&words, failed)
}

/// A tool's result as data (`json`, made by the core's `mcp_*` calls), for `request`; `untrusted` where it carries
/// conversations' titles.
#[uniffi::export]
pub fn mcp_data_result(request: String, json: String, untrusted: bool) -> String {
    let value: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
    Request::decode(&request).data(&value, untrusted)
}

/// A tool's result as a PNG picture with a line about it, for `request`.
#[uniffi::export]
pub fn mcp_picture_result(request: String, png: Vec<u8>, words: String) -> String {
    Request::decode(&request).picture(&png, &words)
}

/// `get_log`'s answer from the app's own lines, the newest last: the last `count`, with secrets and the sensitive
/// conversations' tokens (`hidden`) left out.
#[uniffi::export]
pub fn mcp_log(lines: Vec<String>, count: u32, hidden: Vec<String>) -> String {
    mcp::log::text(&lines, count as usize, &hidden)
}

/// A queued call's refusal where the switches as they are now (`on`, `interface`, `act`, as for
/// [`McpConnection::handle`]) no longer allow `tool`: checked as the call comes to its turn, so what the person turned
/// off while it waited behind others does not run. None where it may run.
#[uniffi::export]
pub fn mcp_refused_now(request: String, tool: String, on: bool, interface: bool, act: bool) -> Option<String> {
    Request::decode(&request).refused_now(&tool, Allowed { on, interface, act })
}

/// Whether `tool` is one of Read's, which the core answers itself ([`Account::mcp_read`]).
#[uniffi::export]
pub fn mcp_is_read(tool: String) -> bool {
    mcp::is_read(&tool)
}

/// Whether `tool` is one of Act's that the core runs from the account ([`Account::mcp_act`]); `set_setting` is not, and
/// goes to [`Account::mcp_set_setting`].
#[uniffi::export]
pub fn mcp_is_act(tool: String) -> bool {
    mcp::is_act(&tool)
}

/// What the Mac asks before an agent's message (or status message) goes: a sheet on the main window with `heading`,
/// `body` (where it goes, then the whole text), `decline` (Cancel, or Don't Allow) and `confirm`; for an action of the
/// second kind `always` too ("Always Allow for Claude Code", `vox_core::mcp::act`). Answered through
/// [`Account::mcp_act_answered`] with `id`, or as not answered after `wait_seconds`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpConfirmation {
    pub id: u64,
    pub heading: String,
    pub body: String,
    pub decline: String,
    pub confirm: String,
    pub always: Option<String>,
    pub wait_seconds: u32,
}

/// What the person allowed an agent for good (Settings, AI Agents, Allowed Without Asking): the agent's name, the
/// action's key and its words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpAllowance {
    pub agent: String,
    pub action: String,
    pub words: String,
}

/// The allowance the confirmation waiting may be answered with Always for, kept by the bridge until it is answered
/// (one waits at a time, `vox_core::mcp::act`).
static ASKED_ALLOWANCE: Mutex<Option<(u64, vox_core::settings::AgentAllowance)>> = Mutex::new(None);

/// An Act tool's call: its `result` line, or a `confirmation` to ask the person first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpActed {
    pub result: Option<String>,
    pub confirmation: Option<McpConfirmation>,
}

/// The person's answer to an [`McpConfirmation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpAnswer {
    Confirmed,
    /// Always Allow for the agent: the bridge keeps the allowance in the settings.
    Always,
    Declined,
    NoAnswer,
}

/// The app started serving agents: answers in the next seconds wait for the account to load
/// (`vox_core::mcp::first_state`).
#[uniffi::export]
pub fn mcp_serving() {
    mcp::serving();
}

/// An AI agent found on this Mac, as Agents on This Mac lists it (`vox_core::mcp::clients`): its key and name, its
/// file, and `state`: `not-added`, `added`, `old-path` (with the command written there in `detail`) or `unreadable`
/// (with why in `detail`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpClient {
    pub key: String,
    pub name: String,
    pub path: String,
    pub state: String,
    pub detail: String,
}

/// The agents found under `home`, the person's real home folder (the sandbox's `HOME` is the app's container), each
/// with its state for `program`, the app's own binary.
#[uniffi::export]
pub fn mcp_clients(home: String, program: String) -> Vec<McpClient> {
    let ours = clients::Program::new(program, &["--mcp"]);
    clients::found(std::path::Path::new(&home), clients::Platform::Mac, &ours)
        .into_iter()
        .map(|found| {
            let (state, detail) = match found.state {
                Ok(clients::State::NotAdded) => ("not-added", String::new()),
                Ok(clients::State::Added) => ("added", String::new()),
                Ok(clients::State::OldPath { command }) => ("old-path", command),
                Err(error) => ("unreadable", error.to_string()),
            };
            McpClient { key: found.client.key().to_owned(), name: found.client.name().to_owned(), path: found.path.display().to_string(), state: state.to_owned(), detail }
        })
        .collect()
}

/// Adds Vox Nubis (`program`, the app's own binary) to the agent `key`'s file under `home`, or (`add` false) removes
/// it, after a backup beside the file. Why it could not, in English, or none.
#[uniffi::export]
pub fn mcp_client_change(key: String, home: String, program: String, add: bool) -> Option<String> {
    let client = clients::ClientId::from_key(&key)?;
    let path = clients::config_path(client, std::path::Path::new(&home), clients::Platform::Mac);
    let ours = clients::Program::new(program, &["--mcp"]);
    let done = if add { clients::refuse_temporary(&ours).and_then(|()| clients::add(client, &path, &ours, None)) } else { clients::remove(client, &path, None) };
    match done {
        Ok(()) => {
            log::info!("AI agents: Vox Nubis {} {}'s settings", if add { "added to" } else { "removed from" }, client.name());
            None
        }
        Err(error) => {
            log::warn!("AI agents: {}'s settings not changed: {error}", client.name());
            Some(error.to_string())
        }
    }
}

/// How a call ended, as the AI Agents page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum McpOutcome {
    Running,
    Done,
    Failed,
    Refused,
    /// The person said Cancel to what the agent asked to send, or did not answer.
    Declined,
}

/// A tool's call, as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpCall {
    pub tool: String,
    /// Seconds since 1970.
    pub at: i64,
    pub outcome: McpOutcome,
}

/// An agent, as the page lists it: its client's name (empty until it says), when it came, whether it is still
/// connected, and its newest calls, the oldest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpAgent {
    pub id: u64,
    pub name: String,
    pub version: String,
    pub connected_at: i64,
    pub connected: bool,
    pub calls: Vec<McpCall>,
    pub total_calls: u64,
}

impl From<activity::Agent> for McpAgent {
    fn from(agent: activity::Agent) -> Self {
        McpAgent {
            id: agent.id,
            name: agent.name,
            version: agent.version,
            connected_at: agent.connected_at,
            connected: agent.connected,
            calls: agent
                .calls
                .into_iter()
                .map(|call| McpCall {
                    tool: call.tool,
                    at: call.at,
                    outcome: match call.outcome {
                        activity::Outcome::Running => McpOutcome::Running,
                        activity::Outcome::Done => McpOutcome::Done,
                        activity::Outcome::Failed => McpOutcome::Failed,
                        activity::Outcome::Refused => McpOutcome::Refused,
                        activity::Outcome::Declined => McpOutcome::Declined,
                    },
                })
                .collect(),
            total_calls: agent.total_calls,
        }
    }
}

/// The agents of this run, the newest first.
#[uniffi::export]
pub fn mcp_agents() -> Vec<McpAgent> {
    activity::agents().into_iter().map(McpAgent::from).collect()
}

/// Counts up with each change of the agents' list, so the page draws it again only then.
#[uniffi::export]
pub fn mcp_activity_generation() -> u64 {
    activity::generation()
}

/// One of the app's windows, for `get_state`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpWindow {
    pub kind: String,
    pub width: i32,
    pub height: i32,
    pub focused: bool,
    pub conversation: Option<String>,
}

/// What the app shows, as Swift knows it, for `get_state`: the core adds the account and hides what is sensitive.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct McpShown {
    pub platform: String,
    pub connection: String,
    pub open: Option<String>,
    pub panels: Vec<String>,
    pub filter: String,
    pub order: String,
    pub call: Option<String>,
    pub windows: Vec<McpWindow>,
}

#[uniffi::export]
impl Account {
    /// `get_state`'s data, as JSON, `version` the app's.
    pub fn mcp_state(&self, shown: McpShown, version: String) -> String {
        let account = self.driver.session().map(|session| (session.account.server.clone(), session.account.user_id.clone()));
        let shown = views::Shown {
            platform: shown.platform,
            account,
            connection: shown.connection,
            open: shown.open,
            panels: shown.panels,
            filter: shown.filter,
            order: shown.order,
            call: shown.call,
            windows: shown.windows.into_iter().map(|window| views::WindowShown { kind: window.kind, width: window.width, height: window.height, focused: window.focused, conversation: window.conversation }).collect(),
        };
        // Every account's conversations, as Swift names them (the primary's by token, another's by its id).
        let list = views::window_list(&self.app.store, self.app.primary().as_ref());
        views::with_accounts(views::state(&shown, &list, &version), &self.driver.app().accounts()).to_string()
    }

    /// Waits for the account's first state, a few seconds at most (`vox_core::mcp::first_state`): `get_state` right
    /// after the bridge started the app says signed out only once it is. Whether a session is there.
    pub async fn mcp_first_state(&self) -> bool {
        let driver = self.driver.clone();
        crate::cancellable(None, async move { Ok(mcp::first_state(&driver).await.is_some()) }).await.unwrap_or(false)
    }

    /// A Read tool's result for `request` (`vox_core::mcp::read`): `arguments` as the agent gave them (a JSON object),
    /// `open` the conversation the main window shows, read where no token is given. The core reads it from the
    /// account's driver and Talk's API, never moving a read marker.
    pub async fn mcp_read(&self, request: String, tool: String, arguments: String, open: Option<String>) -> String {
        let driver = self.driver.clone();
        let arguments: Value = serde_json::from_str(&arguments).unwrap_or_else(|_| serde_json::json!({}));
        let reading = Request::decode(&request);
        let answered = crate::cancellable(None, async move { Ok(mcp::read::answer(&reading, &tool, &arguments, &driver, open.as_deref()).await) }).await;
        answered.unwrap_or_else(|_| Request::decode(&request).text("Reading failed inside Vox Nubis.", true))
    }

    /// An Act tool's call for `request` (`vox_core::mcp::act`): `arguments` as the agent gave them. Done or refused
    /// (`result`), or a confirmation for the sheet: the agent's message waits in the store until
    /// [`Account::mcp_act_answered`] says the person's answer.
    pub async fn mcp_act(&self, request: String, tool: String, arguments: String) -> McpActed {
        let driver = self.driver.clone();
        let arguments: Value = serde_json::from_str(&arguments).unwrap_or_else(|_| serde_json::json!({}));
        let acting = Request::decode(&request);
        let settings = self.settings.get();
        let prepared = crate::cancellable(None, async move { Ok(act::prepare(&acting, &tool, &arguments, &driver, &settings).await) }).await;
        match prepared {
            Ok(act::Prepared::Answered(line)) => McpActed { result: Some(line), confirmation: None },
            Ok(act::Prepared::Confirm(asked)) => {
                *ASKED_ALLOWANCE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = asked.allowance.clone().map(|allowance| (asked.id, allowance));
                McpActed {
                    result: None,
                    confirmation: Some(McpConfirmation {
                        id: asked.id,
                        heading: asked.heading,
                        body: asked.body,
                        decline: asked.decline,
                        confirm: asked.confirm,
                        always: asked.always,
                        wait_seconds: asked.wait.as_secs() as u32,
                    }),
                }
            }
            Err(_) => McpActed { result: Some(Request::decode(&request).text("Acting failed inside Vox Nubis.", true)), confirmation: None },
        }
    }

    /// The person's answer to the confirmation `id`: the result line of the call it was for, once the message is sent
    /// or dropped; none where it no longer waits.
    pub async fn mcp_act_answered(&self, id: u64, answer: McpAnswer) -> Option<String> {
        let asked = ASKED_ALLOWANCE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take().filter(|(asked, _)| *asked == id);
        if let (McpAnswer::Always, Some((_, allowance))) = (answer, asked) {
            // Kept, and listed in Settings, AI Agents, to take back.
            self.settings.change(|settings| {
                settings.allow_agent(&allowance);
            });
        }
        let answer = match answer {
            McpAnswer::Confirmed => act::Answer::Confirmed,
            McpAnswer::Always => act::Answer::Always,
            McpAnswer::Declined => act::Answer::Declined,
            McpAnswer::NoAnswer => act::Answer::NoAnswer,
        };
        crate::cancellable(None, async move { Ok(act::answered(id, answer).await) }).await.ok().flatten()
    }

    /// What the person allowed agents for good, for Settings, AI Agents.
    pub fn mcp_allowances(&self) -> Vec<McpAllowance> {
        self.settings.get().ai_agents_allowed.iter().map(|allowed| McpAllowance { agent: allowed.agent.clone(), action: allowed.action.clone(), words: act::allowance_words(&allowed.action) }).collect()
    }

    /// Takes an allowance back (Settings, AI Agents, Take Back): the agent asks again.
    pub fn mcp_take_back(&self, agent: String, action: String) -> Vec<McpAllowance> {
        let allowance = vox_core::settings::AgentAllowance { agent, action };
        if self.settings.get().ai_agents_allowed.contains(&allowance) {
            self.settings.change(|settings| {
                settings.revoke_agent(&allowance);
            });
            log::info!("AI agents: the person took back an allowance");
        }
        self.mcp_allowances()
    }

    /// `set_setting` for `request` (`vox_core::mcp::act::set_setting`): the setting changed and kept, or why not.
    /// Swift reads the settings again after, as its rows show them.
    pub fn mcp_set_setting(&self, request: String, arguments: String) -> String {
        let request = Request::decode(&request);
        let arguments: Value = serde_json::from_str(&arguments).unwrap_or_else(|_| serde_json::json!({}));
        match act::set_setting(&arguments, &self.settings.get(), vox_core::settings_rows::Platform::Mac) {
            Ok((changed, words)) => {
                if self.settings.change(|settings| *settings = changed) {
                    request.text(&words, false)
                } else {
                    request.text("The settings could not be kept.", true)
                }
            }
            Err(refusal) => request.text(&refusal, true),
        }
    }

    /// `list_conversations`' data, as JSON: `shown`, the conversations the sidebar lists now in its order, as Swift
    /// names them (the primary's by token, another account's by its id); `open` the one open.
    pub fn mcp_conversations(&self, shown: Vec<String>, open: Option<String>, offset: u32, limit: u32) -> String {
        let list = views::window_list(&self.app.store, self.app.primary().as_ref());
        views::conversations(&list, &shown, open.as_deref(), offset as usize, limit as usize).to_string()
    }

    /// Why `open_conversation` cannot open `token` (a sensitive one answers as one not listed); none where it may.
    pub fn mcp_refuses_opening(&self, token: String) -> Option<String> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.mcp_refuses_opening(token),
        };
        views::openable(&self.driver.list(), &token).err()
    }

    /// Whether `token` is a sensitive conversation: no picture is taken while one is open or in the call, and its row
    /// is covered in one.
    pub fn mcp_is_sensitive(&self, token: String) -> bool {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.mcp_is_sensitive(token),
        };
        views::is_sensitive(&self.driver.list(), Some(&token))
    }

    /// Every account's sensitive conversations' tokens, which the log leaves out.
    pub fn mcp_sensitive_tokens(&self) -> Vec<String> {
        views::every_sensitive_token(&self.app.store)
    }

    /// `get_settings`' data, as JSON.
    pub fn mcp_settings(&self) -> String {
        views::settings(&self.settings.get()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_macs_agents_are_found_under_the_real_home_and_changed_there() {
        let home = std::env::temp_dir().join(format!("vox-bridge-clients-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("Library/Application Support/Claude")).unwrap();
        let (home_text, program) = (home.to_string_lossy().into_owned(), "/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis".to_owned());
        let listed = mcp_clients(home_text.clone(), program.clone());
        assert_eq!(listed.iter().map(|client| (client.key.as_str(), client.state.as_str())).collect::<Vec<_>>(), [("claude-desktop", "not-added")]);
        assert_eq!(mcp_client_change("claude-desktop".into(), home_text.clone(), program.clone(), true), None);
        assert_eq!(mcp_clients(home_text.clone(), program.clone())[0].state, "added");
        let moved = mcp_clients(home_text.clone(), "/Users/ann/Downloads/Vox Nubis.app/Contents/MacOS/Vox Nubis".into());
        assert_eq!((moved[0].state.as_str(), moved[0].detail.as_str()), ("old-path", "'/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis' --mcp"));
        assert!(mcp_client_change("claude-desktop".into(), home_text.clone(), "/private/var/folders/x/AppTranslocation/1/d/Vox Nubis.app/Contents/MacOS/Vox Nubis".into(), true).unwrap().contains("temporary"));
        assert_eq!(mcp_client_change("claude-desktop".into(), home_text.clone(), program.clone(), false), None);
        assert_eq!(mcp_clients(home_text, program)[0].state, "not-added");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_line_comes_back_as_a_reply_or_a_call_and_a_call_as_its_result() {
        let connection = McpConnection::new();
        let listed = connection.handle(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#.into(), true, true, false, "2.1.0".into());
        assert!(listed.reply.unwrap().contains("get_state") && listed.request.is_none());
        let call = connection.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_log","arguments":{"lines":5}}}"#.into(), true, true, false, "2.1.0".into());
        assert_eq!(call.tool.as_deref(), Some("get_log"));
        let result: Value = serde_json::from_str(&mcp_data_result(call.request.unwrap(), r#"{"open":null}"#.into(), true)).unwrap();
        assert_eq!(result["id"], 2);
        assert_eq!(result["result"]["content"][0]["text"], mcp::UNTRUSTED);
        let off = connection.handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_state"}}"#.into(), false, true, false, "2.1.0".into());
        assert!(off.reply.unwrap().contains("Let AI Agents Use Vox Nubis"));
        assert!(mcp_agents().iter().any(|agent| agent.calls.iter().any(|call| call.tool == "get_log" && call.outcome == McpOutcome::Done)));
        assert_eq!(mcp_log(vec!["one".into(), "two".into()], 1, Vec::new()).lines().last(), Some("two"));
    }
}
