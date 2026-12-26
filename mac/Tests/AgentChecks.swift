// An agent's calls in turn (check.py, `agents`): AgentConnection runs them one after another, and reads the AI Agents
// switches as each comes to its turn, so a burst queued behind a call that waits (a message's sheet) is refused once
// the person turns Allow Acting for You, or AI agents, off meanwhile; an abandoned connection runs nothing more.

import Darwin
import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

/// The switches as the person leaves them, read by the queue as each call comes to its turn.
final class Switches: @unchecked Sendable {
    private let lock = NSLock()
    private var state = (on: true, interface: true, act: true)
    var now: (on: Bool, interface: Bool, act: Bool) { lock.withLock { state } }
    func set(on: Bool, act: Bool) { lock.withLock { state = (on, state.interface, act) } }
}

/// The first call waits until it is let go, as a message waits for the person's answer.
final class Gate: @unchecked Sendable {
    private let lock = NSLock()
    private var open = false
    var isOpen: Bool { lock.withLock { open } }
    func letGo() { lock.withLock { open = true } }
}

/// The lines written back to the agent, read from the other end of the pair, until `count` came or the time ran out.
func answers(_ descriptor: Int32, count: Int) -> [String] {
    var timeout = timeval(tv_sec: 10, tv_usec: 0)
    setsockopt(descriptor, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    var pending = Data()
    var lines: [String] = []
    var buffer = [UInt8](repeating: 0, count: 65_536)
    while lines.count < count {
        let read = Darwin.read(descriptor, &buffer, buffer.count)
        guard read > 0 else { break }
        pending.append(contentsOf: buffer[0..<read])
        while let end = pending.firstIndex(of: UInt8(ascii: "\n")) {
            lines.append(String(decoding: pending[pending.startIndex..<end], as: UTF8.self))
            pending.removeSubrange(pending.startIndex...end)
        }
    }
    return lines
}

/// A burst of `react` calls on a new connection: the first waits at `gate`; the switches change while it waits.
@MainActor func burst(change: (Switches) -> Void, abandon: Bool = false) async -> [String] {
    var pair: [Int32] = [0, 0]
    guard socketpair(AF_UNIX, SOCK_STREAM, 0, &pair) == 0 else { expect(false, "a socket pair"); return [] }
    let connection = AgentConnection(descriptor: pair[0], queue: DispatchQueue(label: "agents"))
    let switches = Switches()
    let gate = Gate()
    let line = { (id: Int) in #"{"jsonrpc":"2.0","id":\#(id),"method":"tools/call","params":{"name":"react","arguments":{}}}"# }
    for id in 1...4 {
        let now = switches.now
        let handled = connection.core.handle(line: line(id), on: now.on, interface: now.interface, act: now.act, version: "0")
        guard let request = handled.request, let tool = handled.tool else { expect(false, "call \(id) is handed to the app"); continue }
        connection.call(tool: tool, request: request, switches: { switches.now }) {
            if id == 1 { while !gate.isOpen { try? await Task.sleep(for: .milliseconds(20)) } }
            return mcpTextResult(request: request, words: "ran \(id)", failed: false)
        }
    }
    try? await Task.sleep(for: .milliseconds(100))
    change(switches)
    if abandon { connection.abandon() }
    gate.letGo()
    // Read off the main actor, where the calls run.
    let other = pair[1]
    let written = await Task.detached { answers(other, count: 4) }.value
    close(pair[1])
    return written
}

@main
struct AgentChecks {
    static func main() async {
        // Nothing changes: every call runs, in the order it came.
        let all = await burst(change: { _ in })
        expect(all.count == 4 && (1...4).allSatisfy { all[$0 - 1].contains("ran \($0)") }, "all four run in turn: \(all)")

        // Allow Acting for You turned off while the first waits: it ends as it was, the queued three are refused.
        let acting = await burst(change: { $0.set(on: true, act: false) })
        expect(acting.count == 4, "every call is answered: \(acting)")
        expect(acting.first?.contains("ran 1") == true, "the call already running ends as it was: \(acting)")
        for answer in acting.dropFirst() {
            expect(!answer.contains("ran ") && answer.contains("Allow Acting for You") && answer.contains("\"isError\":true"),
                   "a queued call is refused with the switch that allows it: \(answer)")
        }

        // Let AI Agents Use Vox Nubis turned off, and the server stopping abandons the connection: none of them runs.
        let off = await burst(change: { $0.set(on: false, act: true) }, abandon: true)
        for answer in off.dropFirst() {
            expect(!answer.contains("ran "), "nothing queued runs once AI agents are off: \(answer)")
        }

        if failures > 0 {
            print("\(failures) agent checks failed")
            exit(1)
        }
        print("agent checks passed")
    }
}
