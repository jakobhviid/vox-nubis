// The tools an AI agent runs in Vox Nubis (AgentServer; their names, what each does and what each may tell are the
// shared core's, `vox_core::mcp`). Each does what a person does in the window, through the same paths: opening a
// conversation as a click in the sidebar does, opening Settings at a tab. What they tell of the app is made by the core
// from what the app shows, so a sensitive conversation never reaches an agent. Read's tools (messages, search,
// threads, participants, shared items) are the core's alone, from the account; the app gives the conversation open.

import AppKit
import OSLog
import ScreenCaptureKit
import SwiftUI
import VoxCore

/// What the tools reach that only the windows know: Settings' opener, whether the details or Threads show, and where
/// the sensitive conversations' rows are, to cover them in a picture.
@MainActor final class AgentControl {
    static let shared = AgentControl()

    var openSettings: OpenSettingsAction?
    var detailsShown = false
    var threadsShown = false
    /// The sensitive conversations' rows and tiles on show in the main window, by token, in the window's points from
    /// its top left.
    private(set) var covered: [String: CGRect] = [:]

    func row(_ token: String, sensitive: Bool, frame: CGRect?) {
        covered[token] = sensitive ? frame : nil
    }
}

/// A sensitive conversation's row or tile tells AgentControl where it is, so a picture of the window covers it.
struct AgentCover: ViewModifier {
    let token: String
    let sensitive: Bool

    func body(content: Content) -> some View {
        if sensitive {
            content
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame in
                    AgentControl.shared.row(token, sensitive: true, frame: frame)
                }
                .onDisappear { AgentControl.shared.row(token, sensitive: false, frame: nil) }
        } else {
            content
        }
    }
}

@MainActor enum AgentTools {
    private static var list: ConversationList { AppModel.shared.account.list }
    private static var account: Account { AppModel.shared.account.account }

    /// Runs `tool` with its `arguments` (a JSON object) and answers `request` with its result.
    static func run(_ tool: String, arguments: String, request: String) async -> String {
        // Read's answers are the core's, from the account: the app says only which conversation is open.
        if mcpIsRead(tool: tool) {
            return await account.mcpRead(request: request, tool: tool, arguments: arguments, open: list.openToken)
        }
        let arguments = (try? JSONSerialization.jsonObject(with: Data(arguments.utf8))) as? [String: Any] ?? [:]
        do {
            switch tool {
            case "get_state":
                // Right after a start, the account's first state rather than "signed out" while it loads.
                _ = await account.mcpFirstState()
                return mcpDataResult(request: request, json: account.mcpState(shown: shown(), version: AgentServer.version), untrusted: true)
            case "list_conversations":
                let json = account.mcpConversations(shown: list.allRows.map(\.token), open: list.openToken,
                                                    offset: UInt32(max(arguments["offset"] as? Int ?? 0, 0)),
                                                    limit: UInt32(max(arguments["limit"] as? Int ?? 100, 1)))
                return mcpDataResult(request: request, json: json, untrusted: true)
            case "open_conversation":
                return try await openConversation(arguments["token"] as? String ?? "", request: request)
            case "open_settings":
                return mcpTextResult(request: request, words: try await openSettings(page: arguments["page"] as? String ?? ""), failed: false)
            case "get_settings":
                return mcpDataResult(request: request, json: account.mcpSettings(), untrusted: false)
            case "get_log":
                return mcpTextResult(request: request, words: try log(lines: arguments["lines"] as? Int ?? 100), failed: false)
            case "screenshot":
                let (png, words) = try await screenshot(window: arguments["window"] as? String ?? "main")
                return mcpPictureResult(request: request, png: png, words: words)
            default:
                throw AgentRefusal("Vox Nubis on the Mac has no tool \(tool).")
            }
        } catch {
            return mcpTextResult(request: request, words: (error as? AgentRefusal)?.reason ?? error.localizedDescription, failed: true)
        }
    }

    // MARK: Looking

    private static func shown() -> McpShown {
        let windows = NSApp.windows.filter { $0.isVisible && $0.styleMask.contains(.titled) }.map { window in
            McpWindow(kind: kind(of: window), width: Int32(window.frame.width), height: Int32(window.frame.height),
                      focused: window.isKeyWindow, conversation: kind(of: window) == "main" ? list.openToken : nil)
        }
        var panels: [String] = []
        if AgentControl.shared.detailsShown, list.openToken != nil {
            let thread = list.openToken.flatMap { TimelineModel.find($0) }?.threadPane != nil
            panels.append(thread ? "thread" : "details")
        }
        if AgentControl.shared.threadsShown { panels.append("threads") }
        let account = AppModel.shared.account
        return McpShown(platform: "macos " + ProcessInfo.processInfo.operatingSystemVersionString,
                        connection: account.details == nil ? "signed-out" : account.connected ? "connected" : "connecting",
                        open: list.openToken, panels: panels, filter: listShowKey(show: list.show), order: orderKey(list.order),
                        call: callToken, windows: windows)
    }

    /// The conversation of the call this client is joining or in.
    private static var callToken: String? {
        switch CallModel.shared.stage {
        case .joining, .inCall: CallModel.shared.token
        default: nil
        }
    }

    private static func orderKey(_ order: ListOrder) -> String {
        switch order {
        case .latestActivity: "latest"
        case .oldestActivity: "oldest"
        case .name: "name"
        case .unreadFirst: "unread"
        case .manual: "manual"
        }
    }

    private static func kind(of window: NSWindow) -> String {
        let identifier = window.identifier?.rawValue ?? ""
        if window === Background.shared.mainWindow || identifier.hasPrefix("main") { return "main" }
        if identifier.localizedCaseInsensitiveContains("settings") { return "settings" }
        if identifier.hasPrefix("conversation") { return "conversation" }
        if identifier.hasPrefix("call") { return "call" }
        return identifier.isEmpty ? "other" : identifier
    }

    // MARK: Moving about

    private static func openConversation(_ token: String, request: String) async throws -> String {
        if let refusal = account.mcpRefusesOpening(token: token) { throw AgentRefusal(refusal) }
        guard AppModel.shared.account.details != nil else { throw AgentRefusal("No account is signed in.") }
        Opening.show(token)
        try await Task.sleep(for: .milliseconds(600))
        guard list.openToken == token || list.windowTokens.contains(token) else { throw AgentRefusal("\(token) did not open.") }
        let title = list.row(token)?.name ?? ""
        let opened = (try? JSONSerialization.data(withJSONObject: ["opened": token, "title": title])).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
        return mcpDataResult(request: request, json: opened, untrusted: true)
    }

    private static func openSettings(page: String) async throws -> String {
        let pages = settingsTabs().map(\.key)
        guard pages.contains(page) else { throw AgentRefusal("Settings has no page \(page): \(pages.joined(separator: ", ")).") }
        guard let open = AgentControl.shared.openSettings else { throw AgentRefusal("The main window has not shown yet.") }
        UserDefaults.standard.set(page, forKey: SettingsWindow.tabKey)
        open()
        try await Task.sleep(for: .milliseconds(600))
        return "Settings shows \(page)."
    }

    // MARK: The log

    /// This run's lines in Vox Nubis's subsystem, through the core, which leaves out secrets and the sensitive
    /// conversations' tokens.
    private static func log(lines: Int) throws -> String {
        let store = try OSLogStore(scope: .currentProcessIdentifier)
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withTime, .withColonSeparatorInTime, .withFractionalSeconds]
        let entries = try store.getEntries().compactMap { $0 as? OSLogEntryLog }
            .filter { $0.subsystem.hasPrefix("dev.hviid.VoxNubis") }
            .suffix(max(lines, 1))
            .map { "\(formatter.string(from: $0.date)) \($0.category): \($0.composedMessage)" }
        return mcpLog(lines: Array(entries), count: UInt32(max(lines, 1)), hidden: account.mcpSensitiveTokens())
    }

    // MARK: Pictures

    /// A picture of the main window or Settings as it shows, at its size in points: ScreenCaptureKit's content of the
    /// app itself, which needs no permission. The sensitive conversations' rows are covered; none is taken while one
    /// is open or in the call.
    private static func screenshot(window name: String) async throws -> (Data, String) {
        guard name == "main" || name == "settings" else { throw AgentRefusal("window is main or settings.") }
        if name == "main" {
            let sensitive = [list.openToken, callToken].compactMap { $0 }.contains { account.mcpIsSensitive(token: $0) }
            if sensitive { throw AgentRefusal("A sensitive conversation is open or in the call: no picture of the main window is taken while it is.") }
        }
        guard let window = NSApp.windows.first(where: { $0.isVisible && kind(of: $0) == name }) else {
            throw AgentRefusal("No \(name) window shows\(name == "settings" ? ": open_settings opens it" : "").")
        }
        let content = try await SCShareableContent.currentProcess
        guard let shown = content.windows.first(where: { $0.windowID == CGWindowID(window.windowNumber) }) else {
            throw AgentRefusal("The \(name) window is not on the screen (minimised, or on another Space).")
        }
        let configuration = SCStreamConfiguration()
        configuration.width = Int(shown.frame.width)
        configuration.height = Int(shown.frame.height)
        configuration.showsCursor = false
        var image = try await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(desktopIndependentWindow: shown),
                                                               configuration: configuration)
        let covers = name == "main" ? Array(AgentControl.shared.covered.values) : []
        if !covers.isEmpty, let covered = cover(image, covers, height: window.frame.height) { image = covered }
        guard let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]) else {
            throw AgentRefusal("The picture could not be made.")
        }
        return (png, "Vox Nubis's \(name) window, \(image.width) by \(image.height) points\(covers.isEmpty ? "" : ", sensitive conversations covered").")
    }

    /// The picture with each rectangle (in the window's points from its top left) painted grey.
    private static func cover(_ image: CGImage, _ rectangles: [CGRect], height: CGFloat) -> CGImage? {
        let scale = CGFloat(image.height) / height
        guard let context = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        context.setFillColor(CGColor(gray: 0.5, alpha: 1))
        for rectangle in rectangles {
            // Core Graphics counts from the bottom.
            context.fill(CGRect(x: rectangle.minX * scale, y: CGFloat(image.height) - rectangle.maxY * scale,
                                width: rectangle.width * scale, height: rectangle.height * scale))
        }
        return context.makeImage()
    }
}

/// A tool that cannot do what it was asked, and why, as the agent reads it.
struct AgentRefusal: Error {
    let reason: String
    init(_ reason: String) { self.reason = reason }
}
