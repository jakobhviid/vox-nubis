import AppKit
import SwiftUI
import VoxCore

// MARK: AI Agents

/// AI Agents (docs/mac-design.md, "Settings"; AgentServer): whether AI agents the person runs on this Mac may use Vox
/// Nubis, off by default; once on, what they may do (Allow Using the Window and Allow Acting for You, each off by
/// default), the agents on this Mac with Add and Remove for each, how to connect one by hand, and what each agent did in
/// this run. Reading has no switch of its own: it comes with the main one, and the HIG leaves out a switch that would
/// do nothing.
struct AgentsSettings: View {
    private let settings = SettingsModel.shared
    private let server = AgentServer.shared
    @State private var copied = false
    /// The agents found on this Mac (`mcpClients`), read as the tab shows and after each change.
    @State private var clients: [McpClient] = []
    /// Why the last change to an agent's settings did not happen.
    @State private var clientProblem: String?
    /// What the person chose Always Allow for (`mcpAllowances`), read as the tab shows, after each agent's call and
    /// after Take Back.
    @State private var allowances: [McpAllowance] = []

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
                    SettingToggle(title: settings.title("ai-agents-act"),
                                  line: tr("Send messages, each shown to you first to send or cancel; react, mark conversations read or unread, set your status (Do Not Disturb asked about first) and change some settings. Words in others' messages can steer an agent that reads them, even into sending what it read elsewhere.", comment: "Settings, AI Agents, under Allow Acting for You. It says what an AI agent may then do, and the risk: words in other people's messages can steer an agent that reads them."),
                                  isOn: Binding(get: { settings.app.aiAgentsAct }, set: { on in settings.change { $0.aiAgentsAct = on } }))
                }
                allowedWithoutAsking
                agentsOnThisMac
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

    /// Allowed Without Asking: what the person chose Always Allow for in the sheet that asks first (the core's second
    /// kind), each agent's name over what it may do, with Take Back, after which it asks again.
    @ViewBuilder private var allowedWithoutAsking: some View {
        let account = AppModel.shared.account.account
        Section {
            if allowances.isEmpty {
                Text(tr("Nothing yet", comment: "Settings, AI Agents, under Allowed Without Asking, while nothing is allowed.")).foregroundStyle(.secondary)
            }
            ForEach(Array(allowances.enumerated()), id: \.offset) { _, allowance in
                LabeledContent {
                    Button(tr("Take Back", comment: "The button beside something an AI agent was allowed to do without asking, in Settings, AI Agents: the agent asks again after it.")) {
                        allowances = account.mcpTakeBack(agent: allowance.agent, action: allowance.action)
                    }
                } label: {
                    Text(allowance.agent)
                    Text(allowance.words)
                }
            }
        } header: {
            Text(tr("Allowed Without Asking", comment: "A heading in Settings, AI Agents, over what the person allowed AI agents to do without asking."))
        } footer: {
            Text(tr("What you chose Always Allow for. Take it back, and the agent asks again.", comment: "Settings, AI Agents, under Allowed Without Asking."))
                .font(.caption).foregroundStyle(.secondary)
        }
        .onAppear { allowances = account.mcpAllowances() }
        .onChange(of: server.activity) { allowances = account.mcpAllowances() }
    }

    /// Agents on This Mac: each AI agent found here, whether it has Vox Nubis, with Add, Update or Remove. The core finds
    /// and changes the files (`vox_core::mcp::clients`) under the real home folder, which the sandbox's temporary
    /// exceptions open for those files alone (the entitlements).
    @ViewBuilder private var agentsOnThisMac: some View {
        Section {
            if clients.isEmpty {
                Text(tr("No agent Vox Nubis knows is on this Mac", comment: "Settings, AI Agents, under Agents on This Mac, when none of the AI agents Vox Nubis knows is on this Mac."))
                    .foregroundStyle(.secondary)
            }
            ForEach(clients, id: \.key) { client in
                LabeledContent {
                    HStack {
                        switch client.state {
                        case "not-added":
                            Button(tr("Add", comment: "A button in Settings, AI Agents, that adds Vox Nubis to an AI agent's settings.")) { change(client, add: true) }
                        case "added":
                            Button(tr("Remove", comment: "A button in Settings, AI Agents, that takes Vox Nubis out of an AI agent's settings.")) { change(client, add: false) }
                        case "old-path":
                            Button(tr("Update", comment: "A button in Settings, AI Agents, that puts this Vox Nubis in place of an old path in an AI agent's settings.")) { change(client, add: true) }
                            Button(tr("Remove", comment: "A button in Settings, AI Agents, that takes Vox Nubis out of an AI agent's settings.")) { change(client, add: false) }
                        default:
                            EmptyView()
                        }
                    }
                } label: {
                    Text(client.name)
                    Text(Self.state(client)).help(client.path)
                }
            }
            if let clientProblem {
                Text(clientProblem).foregroundStyle(.red)
            }
        } header: {
            Text(tr("Agents on This Mac", comment: "A heading in Settings, AI Agents, over the AI agents found on this Mac (Claude Code, Codex...), each with Add or Remove."))
        } footer: {
            Text(tr("Vox Nubis adds itself to an agent's own settings, or takes itself out, and changes nothing else there. A copy of the file is kept beside it first. An agent reads its settings when it starts.", comment: "Settings, AI Agents, under Agents on This Mac."))
                .font(.caption).foregroundStyle(.secondary)
        }
        .task { await readClients() }
    }

    private static func state(_ client: McpClient) -> String {
        switch client.state {
        case "not-added": tr("Not added", comment: "Under an AI agent's name in Settings, AI Agents: Vox Nubis is not in its settings.")
        case "added": tr("Added", comment: "Under an AI agent's name in Settings, AI Agents: Vox Nubis is in its settings.")
        case "old-path": tr("Added with an old path: {command}", ["command": client.detail], comment: "Under an AI agent's name in Settings, AI Agents: Vox Nubis is in its settings with a program that is not this one (Vox Nubis moved); {command} is the command written there.")
        default: tr("Its settings cannot be read: {error}", ["error": client.detail], comment: "Under an AI agent's name in Settings, AI Agents, when its settings file cannot be read; {error} says why, in English.")
        }
    }

    /// The person's own home folder: the sandbox's `HOME` is the app's container.
    private static var realHome: String {
        if let entry = getpwuid(getuid()), let folder = entry.pointee.pw_dir { return String(cString: folder) }
        return NSHomeDirectory()
    }

    private static var program: String {
        Bundle.main.executableURL?.path ?? "/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis"
    }

    private func readClients() async {
        let (home, program) = (Self.realHome, Self.program)
        clients = await Task.detached { mcpClients(home: home, program: program) }.value
    }

    private func change(_ client: McpClient, add: Bool) {
        let (home, program, key, name) = (Self.realHome, Self.program, client.key, client.name)
        Task {
            let failure = await Task.detached { mcpClientChange(key: key, home: home, program: program, add: add) }.value
            clientProblem = failure.map { tr("{name}'s settings were not changed: {error}", ["name": name, "error": $0], comment: "Settings, AI Agents, when an AI agent's settings could not be changed; {name} is the agent's, {error} says why, in English.") }
            await readClients()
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
        case .declined: tr("Declined", comment: "Beside a call in Settings, AI Agents: the person said Cancel to the message the agent asked to send, or did not answer, and nothing was sent.")
        }
    }

    private static func time(_ seconds: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .omitted, time: .shortened)
    }

    /// The command that adds Vox Nubis to Claude Code for the person: the app's own binary, with --mcp.
    private var command: String {
        "claude mcp add -s user vox-nubis -- '\(Self.program)' --mcp"
    }
}
