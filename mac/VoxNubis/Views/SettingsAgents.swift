import AppKit
import SwiftUI
import VoxCore

// MARK: AI Agents

/// AI Agents (docs/mac-design.md, "Settings"; AgentServer): whether AI agents the person runs on this Mac may use Vox
/// Nubis, off by default; once on, what they may do (Allow Using the Window, off by default), how to connect one, and
/// what each agent did in this run. Read and Act, the groups still to come, are not shown until they are built: the
/// HIG leaves out what cannot be used.
struct AgentsSettings: View {
    private let settings = SettingsModel.shared
    private let server = AgentServer.shared
    @State private var copied = false

    /// How many agents, and how many of an agent's calls, the tab lists: the newest. The tab does not scroll.
    private static let agentsShown = 6
    private static let callsShown = 12

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            Section {
                SettingToggle(title: settings.title("ai-agents"),
                              line: tr("An AI agent you run on this Mac, Claude Code for one, can read your conversations through MCP: their messages, threads, participants and shared files, without marking anything read. Sensitive conversations stay hidden from it.", comment: "Settings, AI Agents, under Let AI Agents Use Vox Nubis. Claude Code is an AI agent's name; MCP is the Model Context Protocol: keep both."),
                              isOn: Binding(get: { settings.app.aiAgents }, set: { on in settings.change { $0.aiAgents = on } }))
            }
            if settings.app.aiAgents {
                Section(tr("Allow", comment: "A heading in Settings, AI Agents, over the switches for what an AI agent may do. A verb.")) {
                    SettingToggle(title: settings.title("ai-agents-interface"),
                                  line: tr("Open conversations and Settings, see the list as the sidebar shows it, take pictures of Vox Nubis's windows and read its log.", comment: "Settings, AI Agents, under Allow Using the Window."),
                                  isOn: Binding(get: { settings.app.aiAgentsInterface }, set: { on in settings.change { $0.aiAgentsInterface = on } }))
                }
                Section {
                    LabeledContent {
                        Button(copied ? tr("Copied", comment: "The Copy button in Settings, AI Agents, once it has copied the command.") : tr("Copy", comment: "A button that copies the command beside it, in Settings, AI Agents.")) {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(command, forType: .string)
                            copied = true
                        }
                    } label: {
                        Text(tr("Claude Code", comment: "A row in Settings, AI Agents, over the command that adds Vox Nubis to the AI agent Claude Code: its name, kept as it is."))
                        Text(command).font(.caption.monospaced()).textSelection(.enabled)
                    }
                    if let failure = server.failure {
                        Text(failure).foregroundStyle(.red)
                    }
                } header: {
                    Text(tr("Connect an Agent", comment: "A heading in Settings, AI Agents, over the command that connects an AI agent to Vox Nubis."))
                } footer: {
                    Text(tr("Any agent that takes MCP servers starts Vox Nubis the same way: the program, with --mcp.", comment: "Settings, AI Agents, under the command that connects an agent. MCP is the Model Context Protocol; keep --mcp as it is."))
                        .font(.caption).foregroundStyle(.secondary)
                }
                activity
            }
        }
    }

    /// What each agent did in this run, the newest first, with how many are connected now.
    @ViewBuilder private var activity: some View {
        // Read so the tab follows each change of the agents' list.
        let _ = server.activity
        let agents = mcpAgents()
        Section {
            LabeledContent(tr("Connected Now", comment: "A row in Settings, AI Agents: how many AI agents are connected to Vox Nubis now.")) {
                let count = agents.filter(\.connected).count
                Text(count == 0 ? tr("None", comment: "Under Connected Now in Settings, AI Agents: no AI agent is connected.")
                     : tr(one: "{count} agent", other: "{count} agents", count: count, comment: "Under Connected Now in Settings, AI Agents: how many AI agents are connected."))
            }
            if agents.isEmpty {
                Text(tr("No agent has used Vox Nubis yet", comment: "Settings, AI Agents, under Activity, while no AI agent has connected since Vox Nubis started."))
                    .foregroundStyle(.secondary)
            }
            ForEach(agents.prefix(Self.agentsShown), id: \.id) { agent in
                DisclosureGroup {
                    ForEach(Array(agent.calls.reversed().prefix(Self.callsShown).enumerated()), id: \.offset) { _, call in
                        LabeledContent {
                            if let outcome = Self.words(call.outcome) { Text(outcome).foregroundStyle(.secondary) }
                        } label: {
                            Text(call.tool).font(.body.monospaced())
                            Text(Self.time(call.at))
                        }
                    }
                } label: {
                    VStack(alignment: .leading) {
                        Text(agent.name.isEmpty ? tr("Unnamed Agent", comment: "Settings, AI Agents: an AI agent that has not said its name.") : agent.name)
                        Text(Self.subtitle(agent)).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
        } header: {
            Text(tr("Activity", comment: "A heading in Settings, AI Agents, over the list of what each AI agent did."))
        } footer: {
            Text(tr("What each agent did since Vox Nubis started, the newest first. Kept only until it quits.", comment: "Settings, AI Agents, under the list of what each AI agent did."))
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private static func subtitle(_ agent: McpAgent) -> String {
        let calls = tr(one: "{count} call", other: "{count} calls", count: Int(agent.totalCalls), comment: "Settings, AI Agents: how many tools an AI agent called.")
        let since = time(agent.connectedAt)
        return agent.connected
            ? tr("Connected since {time} · {calls}", ["time": since, "calls": calls], comment: "Under an AI agent's name in Settings, AI Agents: connected since a time ({time}), and how many calls it made ({calls}, as \"3 calls\").")
            : tr("Came at {time}, left · {calls}", ["time": since, "calls": calls], comment: "Under an AI agent's name in Settings, AI Agents: it came at {time} and has left; {calls} as \"3 calls\".")
    }

    private static func words(_ outcome: McpOutcome) -> String? {
        switch outcome {
        case .done: nil
        case .running: tr("Running", comment: "Beside a call in Settings, AI Agents: the app is still running it.")
        case .failed: tr("Failed", comment: "Beside a call in Settings, AI Agents: the tool could not do what it was asked.")
        case .refused: tr("Refused", comment: "Beside a call in Settings, AI Agents: a switch on the tab kept the tool from the agent.")
        }
    }

    private static func time(_ seconds: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .omitted, time: .shortened)
    }

    /// The command that adds Vox Nubis to Claude Code: the app's own binary, with --mcp.
    private var command: String {
        let program = Bundle.main.executableURL?.path ?? "/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis"
        return "claude mcp add vox-nubis -- '\(program)' --mcp"
    }
}
