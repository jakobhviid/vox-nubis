//! What each agent did, for the AI Agents page (SPEC.md, "Vox Nubis for AI agents": a list of what each connected agent
//! did, not only how many are connected): each connection as an agent, named by its client (the handshake's
//! `clientInfo`, or a stateless request's), when it came and left, and each tool it called, when, and how it ended.
//! Kept in memory for this run, the newest agents and their newest calls: the store's agent log (docs/store.md, 10) is
//! where it will be kept across runs.
//!
//! One list for the process, as one app serves one socket; each change counts up [`generation`], so a page that shows
//! it knows when to draw again without polling.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde_json::Value;

/// How many agents the list keeps: those gone go first.
const AGENTS_KEPT: usize = 20;
/// How many calls each agent keeps, the newest.
const CALLS_KEPT: usize = 100;
/// The longest client name kept, in characters: the name is the client's own, unchecked.
const NAME_LONGEST: usize = 60;

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The app is running it.
    Running,
    Done,
    /// The tool could not do it (no such conversation, no window).
    Failed,
    /// A switch on the page keeps the tool from agents.
    Refused,
    /// The person said Cancel to what the agent asked to send, or did not answer in time (`mcp::act`).
    Declined,
}

/// A tool's call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub tool: String,
    /// When it came, in seconds since 1970.
    pub at: i64,
    pub outcome: Outcome,
}

/// A call's place in the list, for its result to end it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallId {
    pub agent: u64,
    /// The call's number in the agent's calls, from 0, counting those no longer kept.
    pub index: u64,
}

/// An agent: a connection to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub id: u64,
    /// The client's name, its title where it gives one ("Claude Code"); empty until it says.
    pub name: String,
    pub version: String,
    pub connected_at: i64,
    /// Whether the connection is still open.
    pub connected: bool,
    /// Its newest calls, the oldest first.
    pub calls: Vec<Call>,
    /// How many calls it made, those no longer kept too.
    pub total_calls: u64,
}

/// The list, and the count of its changes.
#[derive(Debug, Default)]
pub struct Activity {
    agents: VecDeque<Agent>,
    next: u64,
    generation: u64,
}

impl Activity {
    pub fn connected(&mut self, now: i64) -> u64 {
        self.next += 1;
        let id = self.next;
        if self.agents.len() >= AGENTS_KEPT {
            // The oldest gone, else the oldest.
            let oldest = self.agents.iter().position(|agent| !agent.connected).unwrap_or(0);
            self.agents.remove(oldest);
        }
        self.agents.push_back(Agent { id, name: String::new(), version: String::new(), connected_at: now, connected: true, calls: Vec::new(), total_calls: 0 });
        self.generation += 1;
        id
    }

    /// The client says who it is: `title` where it gives one, else `name`.
    pub fn named(&mut self, id: u64, client: &Value) {
        let Some(agent) = self.agents.iter_mut().find(|agent| agent.id == id) else { return };
        let name = client.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty()).or_else(|| client.get("name").and_then(Value::as_str)).unwrap_or_default();
        let name: String = name.trim().chars().filter(|letter| !letter.is_control()).take(NAME_LONGEST).collect();
        let version: String = client.get("version").and_then(Value::as_str).unwrap_or_default().chars().filter(|letter| !letter.is_control()).take(NAME_LONGEST).collect();
        if name.is_empty() || (agent.name == name && agent.version == version) {
            return;
        }
        agent.name = name;
        agent.version = version;
        self.generation += 1;
    }

    pub fn called(&mut self, id: u64, tool: &str, outcome: Outcome, now: i64) -> Option<CallId> {
        let agent = self.agents.iter_mut().find(|agent| agent.id == id)?;
        if agent.calls.len() >= CALLS_KEPT {
            agent.calls.remove(0);
        }
        agent.calls.push(Call { tool: tool.to_owned(), at: now, outcome });
        let index = agent.total_calls;
        agent.total_calls += 1;
        self.generation += 1;
        Some(CallId { agent: id, index })
    }

    pub fn finished(&mut self, call: CallId, outcome: Outcome) {
        let Some(agent) = self.agents.iter_mut().find(|agent| agent.id == call.agent) else { return };
        // The kept calls are the last `calls.len()` of `total_calls`.
        let first_kept = agent.total_calls - agent.calls.len() as u64;
        let Some(place) = call.index.checked_sub(first_kept) else { return };
        if let Some(kept) = agent.calls.get_mut(place as usize) {
            kept.outcome = outcome;
            self.generation += 1;
        }
    }

    pub fn disconnected(&mut self, id: u64) {
        if let Some(agent) = self.agents.iter_mut().find(|agent| agent.id == id) {
            agent.connected = false;
            self.generation += 1;
        }
    }

    /// The agents, the newest first.
    pub fn agents(&self) -> Vec<Agent> {
        self.agents.iter().rev().cloned().collect()
    }

    /// The client's name of the agent `id`, empty while it has not said.
    pub fn name(&self, id: u64) -> Option<String> {
        self.agents.iter().find(|agent| agent.id == id).map(|agent| agent.name.clone())
    }

    /// How many are connected now.
    pub fn connected_count(&self) -> usize {
        self.agents.iter().filter(|agent| agent.connected).count()
    }
}

static ACTIVITY: Mutex<Activity> = Mutex::new(Activity { agents: VecDeque::new(), next: 0, generation: 0 });

fn with<T>(change: impl FnOnce(&mut Activity) -> T) -> T {
    let mut activity = ACTIVITY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    change(&mut activity)
}

/// Seconds since 1970, now.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

pub(crate) fn connected() -> u64 {
    with(|activity| activity.connected(now()))
}

pub(crate) fn named(id: u64, client: &Value) {
    with(|activity| activity.named(id, client));
}

pub(crate) fn called(id: u64, tool: &str, outcome: Outcome) -> Option<CallId> {
    with(|activity| activity.called(id, tool, outcome, now()))
}

pub(crate) fn finished(call: CallId, outcome: Outcome) {
    with(|activity| activity.finished(call, outcome));
}

pub(crate) fn disconnected(id: u64) {
    with(|activity| activity.disconnected(id));
}

/// The agents of this run, the newest first.
pub fn agents() -> Vec<Agent> {
    with(|activity| activity.agents())
}

/// The client's name of the agent `id` (empty while it has not said), none for an agent not kept.
pub fn name(id: u64) -> Option<String> {
    with(|activity| activity.name(id))
}

/// How many agents are connected now.
pub fn connected_count() -> usize {
    with(|activity| activity.connected_count())
}

/// Counts up with each change of the list.
pub fn generation() -> u64 {
    with(|activity| activity.generation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_agent_is_listed_by_its_client_with_its_calls_and_their_ends() {
        let mut activity = Activity::default();
        let claude = activity.connected(100);
        let other = activity.connected(101);
        activity.named(claude, &json!({ "name": "claude-code", "title": "Claude Code", "version": "2.1" }));
        activity.named(other, &json!({ "name": "codex\u{7}", "version": "1" }));
        let state = activity.called(claude, "get_state", Outcome::Running, 102).unwrap();
        activity.called(claude, "screenshot", Outcome::Refused, 103);
        activity.finished(state, Outcome::Done);
        let before = activity.generation;
        activity.disconnected(other);
        assert!(activity.generation > before, "a change counts");
        let agents = activity.agents();
        assert_eq!(agents.iter().map(|agent| (agent.name.as_str(), agent.connected)).collect::<Vec<_>>(), [("codex", false), ("Claude Code", true)]);
        assert_eq!(agents[1].version, "2.1");
        assert_eq!(agents[1].calls, [Call { tool: "get_state".into(), at: 102, outcome: Outcome::Done }, Call { tool: "screenshot".into(), at: 103, outcome: Outcome::Refused }]);
        assert_eq!(activity.connected_count(), 1);
        assert_eq!((activity.name(claude).as_deref(), activity.name(999)), (Some("Claude Code"), None));
    }

    #[test]
    fn the_list_keeps_the_newest_agents_and_calls() {
        let mut activity = Activity::default();
        let first = activity.connected(0);
        for call in 0..(CALLS_KEPT as i64 + 5) {
            activity.called(first, "get_log", Outcome::Running, call);
        }
        let agent = &activity.agents()[0];
        assert_eq!((agent.calls.len(), agent.total_calls), (CALLS_KEPT, CALLS_KEPT as u64 + 5));
        assert_eq!(agent.calls[0].at, 5);
        // The last call's end reaches it; one no longer kept changes nothing.
        activity.finished(CallId { agent: first, index: CALLS_KEPT as u64 + 4 }, Outcome::Failed);
        activity.finished(CallId { agent: first, index: 0 }, Outcome::Done);
        let agent = &activity.agents()[0];
        assert_eq!(agent.calls.last().unwrap().outcome, Outcome::Failed);
        assert_eq!(agent.calls[0].outcome, Outcome::Running);
        // Agents beyond the kept number: those gone go first.
        activity.disconnected(first);
        for _ in 0..AGENTS_KEPT {
            activity.connected(1);
        }
        let agents = activity.agents();
        assert_eq!(agents.len(), AGENTS_KEPT);
        assert!(agents.iter().all(|agent| agent.id != first));
    }
}
