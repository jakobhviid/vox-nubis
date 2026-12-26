// An agent's connection to the app's server (AgentServer), and the socket's plumbing: apart from the server, so the
// checks (check.py, `agents`) run its queue of calls without the app.

import Darwin
import Foundation
import VoxCore

/// An agent's connection: lines read as they come on the agents' queue; its tools run one after another on the main
/// actor, in the order they came; and lines written whole on a queue of its own, so an agent that stops reading holds
/// up neither the window nor another agent. The agent closing its end stops the reading, and the connection closes
/// once every call it made has been answered; the server stopping closes it without waiting.
final class AgentConnection: @unchecked Sendable {
    /// A line longer than this ends the connection: no request of the protocol's comes near it.
    static let longestLine = 1 << 20

    /// The core's side of it, which names the agent in the activity and ends it there once dropped.
    let core = McpConnection()
    private let descriptor: Int32
    private let queue: DispatchQueue
    private let writes = DispatchQueue(label: "dev.hviid.VoxNubis.agent")
    private let lock = NSLock()
    private var reading: DispatchSourceRead?
    private var pending = Data()
    private var readingDone = false
    private var abandoned = false
    private var closed = false
    private var calls = 0
    private var lastCall: Task<Void, Never>?
    private var ended: (@Sendable () -> Void)?

    init(descriptor: Int32, queue: DispatchQueue) {
        self.descriptor = descriptor
        self.queue = queue
        // A write the agent does not take within half a minute fails, and the connection with it.
        var timeout = timeval(tv_sec: 30, tv_usec: 0)
        setsockopt(descriptor, SOL_SOCKET, SO_SNDTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    }

    func start(line: @escaping @Sendable (String) -> Void, ended: @escaping @Sendable () -> Void) {
        self.ended = ended
        let source = DispatchSource.makeReadSource(fileDescriptor: descriptor, queue: queue)
        source.setEventHandler { [self] in
            var buffer = [UInt8](repeating: 0, count: 65_536)
            let count = read(descriptor, &buffer, buffer.count)
            if count < 0, errno == EAGAIN || errno == EINTR { return }
            guard count > 0 else { source.cancel(); return }
            pending.append(contentsOf: buffer[0..<count])
            while let end = pending.firstIndex(of: UInt8(ascii: "\n")) {
                let text = String(decoding: pending[pending.startIndex..<end], as: UTF8.self)
                pending.removeSubrange(pending.startIndex...end)
                if !text.trimmingCharacters(in: .whitespaces).isEmpty { line(text) }
            }
            if pending.count > Self.longestLine { abandon() }
        }
        // The descriptor closes only after the source is cancelled, and once no call waits to be answered.
        source.setCancelHandler { [self] in
            lock.lock()
            readingDone = true
            let finished = calls == 0 || abandoned
            lock.unlock()
            if finished { closeAfterWrites() }
        }
        reading = source
        source.resume()
    }

    /// A tool's call for `request`: run after the calls before it, its result written back. `switches` (Let AI Agents
    /// Use Vox Nubis, Allow Using the Window, Allow Acting for You) are read as it comes to its turn, not as its line
    /// was read: a call queued behind one waiting for the person (a message's sheet) is refused, not run, once the
    /// person turned its switch off meanwhile (`mcpRefusedNow`), as Linux, which reads the next line only after
    /// answering, refuses it. A connection abandoned meanwhile runs nothing more.
    func call(tool: String, request: String, switches: @escaping @Sendable () -> (on: Bool, interface: Bool, act: Bool),
              _ run: @escaping @MainActor @Sendable () async -> String) {
        lock.lock()
        calls += 1
        let before = lastCall
        let call = Task { @MainActor in
            await before?.value
            let now = switches()
            let result: String
            if let refused = mcpRefusedNow(request: request, tool: tool, on: now.on && !self.isAbandoned,
                                           interface: now.interface, act: now.act) {
                result = refused
            } else {
                result = await run()
            }
            self.write(result)
            self.answered()
        }
        lastCall = call
        lock.unlock()
    }

    private func answered() {
        lock.lock()
        calls -= 1
        let finished = readingDone && calls == 0
        lock.unlock()
        if finished { closeAfterWrites() }
    }

    func write(_ line: String) {
        writes.async { [self] in
            lock.lock()
            let gone = closed
            lock.unlock()
            guard !gone else { return }
            if !AgentSocket.writeAll(descriptor, Data((line + "\n").utf8)) { abandon() }
        }
    }

    /// Whether it was abandoned ([`abandon`]): what is queued then is refused, not run.
    var isAbandoned: Bool {
        lock.lock()
        defer { lock.unlock() }
        return abandoned
    }

    /// Closes it without waiting for the calls in flight: the server stopping, a line too long, an agent gone.
    func abandon() {
        lock.lock()
        abandoned = true
        lock.unlock()
        queue.async { [self] in reading?.cancel() }
    }

    /// The descriptor closed after what was written before, once.
    private func closeAfterWrites() {
        writes.async { [self] in
            lock.lock()
            let already = closed
            closed = true
            lock.unlock()
            guard !already else { return }
            Darwin.close(descriptor)
            ended?()
        }
    }
}

/// The socket's plumbing, for the server and the bridge.
enum AgentSocket {
    static func address(_ path: String) -> sockaddr_un? {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8) + [0]
        guard bytes.count <= MemoryLayout.size(ofValue: address.sun_path) else { return nil }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: bytes) }
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
        return address
    }

    /// A connection to the socket at `path`; nil where nothing serves there.
    static func connect(_ path: String) -> Int32? {
        guard var address = address(path) else { return nil }
        let socket = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard socket >= 0 else { return nil }
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { Darwin.connect(socket, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        guard connected == 0 else { Darwin.close(socket); return nil }
        return socket
    }

    /// Writes all of `data`; false once the other end is gone.
    @discardableResult
    static func writeAll(_ descriptor: Int32, _ data: Data) -> Bool {
        data.withUnsafeBytes { raw in
            var offset = 0
            while offset < raw.count {
                let written = Darwin.write(descriptor, raw.baseAddress! + offset, raw.count - offset)
                if written < 0, errno == EINTR { continue }
                guard written > 0 else { return false }
                offset += written
            }
            return true
        }
    }
}
