// Vox Nubis for AI agents (ARCHITECTURE.md, "Vox Nubis for AI agents"): while Settings, AI Agents, has it on, the app
// serves the Model Context Protocol on a Unix socket in its App Group container, which only this user's processes
// signed with the group reach; `Vox Nubis --mcp`, the app's own binary, is the stdio server an agent starts, passing
// each line between the agent and the socket (AgentBridge). The protocol, the tools' names and what they may tell are
// the shared core's (`vox_core::mcp`, through the bridge's `McpConnection`), the same as Linux's; the tools themselves
// are AgentTools. Verso's design (its AgentServer), with Vox Nubis's own code.

import AppKit
import Darwin
import Observation
import os
import VoxCore

/// AI Agents' switches, and the server that serves while they say so.
@MainActor @Observable
final class AgentServer {
    static let shared = AgentServer()

    /// The switches as last read on the main actor, for the agents' queue: Let AI Agents Use Vox Nubis, Allow Using
    /// the Window and Allow Acting for You.
    nonisolated private static let switches = OSAllocatedUnfairLock(initialState: (on: false, interface: false, act: false))

    /// Counts each change of the agents' list (the core's), so the page draws it again.
    private(set) var activity: UInt64 = 0
    /// Why the server could not start, if it could not.
    private(set) var failure: String?

    @ObservationIgnored private var listener: Int32 = -1
    @ObservationIgnored private var accepting: DispatchSourceRead?
    @ObservationIgnored private var clients: [ObjectIdentifier: AgentConnection] = [:]
    @ObservationIgnored let queue = DispatchQueue(label: "dev.hviid.VoxNubis.agents")

    /// Where the app serves: in the App Group container, which the app's own binary reaches from a shell too.
    nonisolated static var socketPath: String {
        let group = Bundle.main.object(forInfoDictionaryKey: "VoxAppGroup") as? String ?? ""
        let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
            ?? FileManager.default.temporaryDirectory
        return container.appendingPathComponent("mcp.sock").path
    }

    /// Vox Nubis's version and build, as the agent is told.
    nonisolated static var version: String {
        let info = Bundle.main.infoDictionary ?? [:]
        let version = info["CFBundleShortVersionString"] as? String ?? "0.0.0"
        guard let build = info["CFBundleVersion"] as? String, build != version else { return version }
        return "\(version) (\(build))"
    }

    /// Reads the switches from the app's settings, and serves or stops as they say: at launch, and after each change
    /// of the settings (`SettingsModel.change`).
    func update() {
        let settings = SettingsModel.shared.app
        Self.switches.withLock { $0 = (settings.aiAgents, settings.aiAgentsInterface, settings.aiAgentsAct) }
        if settings.aiAgents != (listener >= 0) {
            Log.agents.info("AI agents \(settings.aiAgents ? "on" : "off", privacy: .public)")
        }
        if settings.aiAgents, listener < 0 { start() } else if !settings.aiAgents, listener >= 0 { stop() }
        changed()
    }

    /// The agents' list changed: the page draws it again.
    nonisolated static func activityChanged() {
        Task { @MainActor in AgentServer.shared.changed() }
    }

    private func changed() {
        activity = mcpActivityGeneration()
    }

    private func start() {
        failure = nil
        let path = Self.socketPath
        unlink(path)
        guard var address = AgentSocket.address(path) else {
            failure = tr("The socket's path is too long.", comment: "In Settings, AI Agents, when Vox Nubis cannot start its server for AI agents because the path of its socket file is too long.")
            return
        }
        let socket = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard socket >= 0 else { failure = String(cString: strerror(errno)); return }
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(socket, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        guard bound == 0, chmod(path, 0o600) == 0, listen(socket, 4) == 0 else {
            failure = String(cString: strerror(errno))
            Log.agents.error("AI agents cannot be served at \(path, privacy: .public): \(self.failure ?? "", privacy: .public)")
            Darwin.close(socket)
            return
        }
        Log.agents.info("AI agents served at \(path, privacy: .public)")
        mcpServing()
        _ = fcntl(socket, F_SETFL, fcntl(socket, F_GETFL) | O_NONBLOCK)
        listener = socket
        accepting = Self.accepting(on: socket, queue: queue)
    }

    /// The listener's source: each agent accepted on the agents' queue, then connected on the main actor.
    private nonisolated static func accepting(on socket: Int32, queue: DispatchQueue) -> DispatchSourceRead {
        let source = DispatchSource.makeReadSource(fileDescriptor: socket, queue: queue)
        source.setEventHandler { @Sendable in
            let client = accept(socket, nil, nil)
            guard client >= 0 else { return }
            // This user's own processes alone.
            var user: uid_t = 0
            var group: gid_t = 0
            guard getpeereid(client, &user, &group) == 0, user == getuid() else {
                Log.agents.error("An AI agent of another user was refused")
                Darwin.close(client)
                return
            }
            // Blocking, unlike the listener: its reads come when it is readable, and a long write (a picture) waits
            // for the other end rather than failing.
            _ = fcntl(client, F_SETFL, fcntl(client, F_GETFL) & ~O_NONBLOCK)
            // An agent gone in the middle of an answer fails the write; it never signals the app.
            var on: Int32 = 1
            setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
            Task { @MainActor in AgentServer.shared.connect(client) }
        }
        source.setCancelHandler { @Sendable in Darwin.close(socket) }
        source.resume()
        return source
    }

    private func stop() {
        accepting?.cancel()
        accepting = nil
        listener = -1
        unlink(Self.socketPath)
        for client in clients.values { client.abandon() }
        clients = [:]
    }

    private func connect(_ descriptor: Int32) {
        guard listener >= 0 else { Darwin.close(descriptor); return }
        let connection = AgentConnection(descriptor: descriptor, queue: queue)
        let key = ObjectIdentifier(connection)
        clients[key] = connection
        Log.agents.info("An AI agent connected")
        changed()
        connection.start(line: { line in AgentServer.answer(line, on: connection) },
                         ended: { Task { @MainActor in
                             Log.agents.info("An AI agent left")
                             AgentServer.shared.clients[key] = nil
                             AgentServer.shared.changed()
                         } })
    }

    /// A line from an agent: answered by the core, or a tool run on the main actor and its result written back.
    private nonisolated static func answer(_ line: String, on connection: AgentConnection) {
        let (on, interface, act) = switches.withLock { ($0.on, $0.interface, $0.act) }
        let handled = connection.core.handle(line: line, on: on, interface: interface, act: act, version: version)
        if let reply = handled.reply { connection.write(reply) }
        activityChanged()
        guard let request = handled.request, let tool = handled.tool else { return }
        let arguments = handled.arguments ?? "{}"
        // The switches are read again as the call comes to its turn, behind the agent's calls before it: what the
        // person turned off meanwhile does not run.
        connection.call(tool: tool, request: request, switches: { switches.withLock { ($0.on, $0.interface, $0.act) } }) {
            let result = await AgentTools.run(tool, arguments: arguments, request: request)
            AgentServer.activityChanged()
            return result
        }
    }
}

extension Log {
    /// AI agents' server: `category == "agents"`.
    static let agents = Logger(subsystem: "dev.hviid.VoxNubis", category: "agents")
}

/// `Vox Nubis --mcp`: the stdio server an agent starts. It passes the agent's lines to the app's socket and the app's
/// to the agent, starting Vox Nubis first where it is not running and AI Agents is on; where it is off it says how to
/// turn it on.
enum AgentBridge {
    static func run() -> Never {
        signal(SIGPIPE, SIG_IGN)
        let path = AgentServer.socketPath
        var socket = AgentSocket.connect(path)
        if socket == nil {
            guard settingIsOn else {
                fail("Vox Nubis's AI agents are off. Turn on Let AI Agents Use Vox Nubis in Vox Nubis's Settings, AI Agents.")
            }
            // Vox Nubis serves once it runs: start it, and wait for it.
            let bundle = Bundle.main.bundleURL
            DispatchQueue.global().async {
                NSWorkspace.shared.openApplication(at: bundle, configuration: NSWorkspace.OpenConfiguration()) { _, _ in }
            }
            let deadline = Date().addingTimeInterval(20)
            while socket == nil, Date() < deadline {
                Thread.sleep(forTimeInterval: 0.25)
                socket = AgentSocket.connect(path)
            }
        }
        guard let socket else { fail("Vox Nubis did not start serving AI agents. Is Let AI Agents Use Vox Nubis on?") }
        // The app's lines to the agent, until the app closes the connection.
        Thread.detachNewThread {
            var buffer = [UInt8](repeating: 0, count: 65_536)
            while true {
                let count = read(socket, &buffer, buffer.count)
                if count < 0, errno == EINTR { continue }
                guard count > 0, AgentSocket.writeAll(STDOUT_FILENO, Data(buffer[0..<count])) else { exit(0) }
            }
        }
        // The agent's lines to the app, until the agent closes its end; then the app's last answers, until it closes.
        var buffer = [UInt8](repeating: 0, count: 65_536)
        while true {
            let count = read(STDIN_FILENO, &buffer, buffer.count)
            if count < 0, errno == EINTR { continue }
            guard count > 0, AgentSocket.writeAll(socket, Data(buffer[0..<count])) else { break }
        }
        // The app answers the calls in flight, then closes, which ends the thread above.
        shutdown(socket, SHUT_WR)
        Thread.sleep(forTimeInterval: 60)
        exit(0)
    }

    /// Let AI Agents Use Vox Nubis, as the app's settings file says (`vox_core::settings`, in the app's container,
    /// which this binary run from a shell shares).
    private static var settingIsOn: Bool {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let file = support.appending(path: "config").appending(path: "settings.json")
        guard let data = try? Data(contentsOf: file),
              let settings = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return false }
        return settings["aiAgents"] as? Bool ?? false
    }

    private static func fail(_ reason: String) -> Never {
        FileHandle.standardError.write(Data((reason + "\n").utf8))
        exit(1)
    }
}
