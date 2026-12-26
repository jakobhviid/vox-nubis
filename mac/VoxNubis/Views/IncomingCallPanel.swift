import AppKit
import SwiftUI
import VoxCore

/// The incoming call panel (docs/mac-design.md, "An incoming call"): a glass panel of our own at the top centre of the
/// screen with the menu bar, below it and clear of the notch, where no banner of the system's sits: the caller's
/// picture, "Bob Smith is calling" (a group's "Call in Design review" with who started it), and three round buttons
/// with words under them, Decline (red), Answer with Video and Answer (green); for a group's call Dismiss, Join with
/// Video and Join. It shows on every Space and over full-screen apps, and never takes the keyboard as it appears (a
/// non-activating panel), so a Return typed in another app never answers; once clicked, Return answers and Escape
/// declines. VoiceOver announces it at high priority. It goes when the call stops ringing (the store's calls state,
/// through `Notifier.draw`), and rings with the chosen ringtone (`Ringer`) while the call is audible, never during a call.
@MainActor
final class IncomingCallPanel {
    static let shared = IncomingCallPanel()

    private var panel: NSPanel?
    private(set) var token: String?

    var isShown: Bool { token != nil }

    func show(_ call: RingingCall) {
        let panel = panel ?? make()
        self.panel = panel
        token = call.token
        let row = AppModel.shared.account.list.row(call.token)
        panel.contentView = FirstClickHosting(rootView: IncomingCallView(call: call, row: row))
        panel.setContentSize(NSSize(width: 420, height: 150))
        place(panel)
        panel.orderFrontRegardless()
        let announcement = call.waiting
            ? "\(call.waitingTitle). \(call.title). \(call.holdable ? call.holdAndAnswer + ", " : "")\(call.endAndAnswer), \(call.decline)"
            : "\(call.title). \(call.answer), \(call.answerWithVideo), \(call.decline)"
        NSAccessibility.post(element: panel, notification: .announcementRequested,
                             userInfo: [.announcement: announcement, .priority: NSAccessibilityPriorityLevel.high.rawValue])
        Log.app.info("notifications: a call rings in the panel, audible \(call.audible, privacy: .public)")
        // During another call it rings softly, a short tone once over the call (docs/store.md, D55).
        if call.waiting {
            Ringer.shared.stop()
            if call.audible { NSSound(named: "Tink")?.play() }
        } else if call.audible { Ringer.shared.start(call.token) } else { Ringer.shared.stop() }
    }

    /// The call in `token` stopped ringing, was answered or declined: the panel goes.
    /// The ring stops with it, and without a panel (Ring in a Panel off) too.
    func hide(_ token: String? = nil) {
        Ringer.shared.stop(token)
        guard let shown = self.token, token == nil || token == shown else { return }
        self.token = nil
        panel?.orderOut(nil)
    }

    func answer(video: Bool) {
        guard let token else { return }
        Log.app.info("notifications: answered in the panel, video \(video, privacy: .public)")
        hide()
        CallModel.shared.begin(token, entry: .answer, video: video)
    }

    /// A waiting call's Hold & Answer: the call this client is in goes on hold, and this one is answered.
    func holdAndAnswer() {
        guard let token else { return }
        Log.app.info("notifications: held and answered in the panel")
        hide()
        CallModel.shared.holdAndAnswer(token)
    }

    func decline() {
        guard let token else { return }
        hide()
        // Its notification goes at the store's next take (`Notifier.draw`).
        let rang = AppModel.shared.account.account.declineCall(token: token)
        Log.app.info("notifications: declined in the panel, it rang \(rang, privacy: .public)")
    }

    private func make() -> NSPanel {
        let panel = RingPanel(contentRect: NSRect(x: 0, y: 0, width: 420, height: 150),
                              styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.title = tr("Incoming Call", comment: "The title of the panel that rings for a call.")
        return panel
    }

    /// Top centre of the screen with the menu bar, under the menu bar (and the notch, which `visibleFrame` leaves out).
    private func place(_ panel: NSPanel) {
        guard let screen = NSScreen.screens.first else { return }
        let area = screen.visibleFrame
        panel.setFrameOrigin(NSPoint(x: area.midX - panel.frame.width / 2, y: area.maxY - panel.frame.height - 8))
    }
}

private final class RingPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

private final class FirstClickHosting<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

private struct IncomingCallView: View {
    let call: RingingCall
    let row: ConversationRow?
    @State private var drawn: Pictures.Drawn?

    /// "Vox Nubis · Call", with the account's label before it where there are two or more ("Work · Vox Nubis · Call").
    private var appLine: String {
        let line = tr("Vox Nubis · Call", comment: "The small line in the panel that rings for a call, as a notification names its app.")
        return AppModel.shared.label(ofNamed: call.token).map { accountLabelAnd(label: $0.text, line: line) } ?? line
    }

    var body: some View {
        HStack(spacing: 14) {
            PictureCircle(drawn: drawn, fallback: .initials(row?.name ?? call.title), size: 56)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(call.title).font(.headline).lineLimit(2)
                if let body = call.body { Text(body).font(.callout).lineLimit(1) }
                Text(call.waiting ? call.waitingTitle : appLine).font(.caption).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 10) {
                choice(call.decline, symbol: "phone.down.fill", tint: .red) { IncomingCallPanel.shared.decline() }
                    .keyboardShortcut(.cancelAction)
                if call.waiting {
                    // End & Answer hangs up the call this client is in, as Answer does during a call.
                    choice(call.endAndAnswer, symbol: "phone.arrow.right.fill", tint: nil) { IncomingCallPanel.shared.answer(video: false) }
                    if call.holdable {
                        choice(call.holdAndAnswer, symbol: "pause.fill", tint: .green) { IncomingCallPanel.shared.holdAndAnswer() }
                            .keyboardShortcut(.defaultAction)
                    }
                } else {
                    choice(call.answerWithVideo, symbol: "video.fill", tint: nil) { IncomingCallPanel.shared.answer(video: true) }
                    choice(call.answer, symbol: "phone.fill", tint: .green) { IncomingCallPanel.shared.answer(video: false) }
                        .keyboardShortcut(.defaultAction)
                }
            }
        }
        .padding(16)
        .frame(width: 420, height: 150)
        // The panel's glass is a layer behind the content, not an effect around it, so the buttons' colours are their
        // own.
        .background { RoundedRectangle(cornerRadius: 26).fill(.clear).glassEffect(.regular, in: .rect(cornerRadius: 26)) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(call.title)
        .task(id: call.token) {
            guard let row else { return }
            drawn = await Pictures.shared.conversation(row, dark: NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua,
                                                       points: 56, account: AppModel.shared.account.account)
        }
    }

    private func choice(_ words: String, symbol: String, tint: Color?, action: @escaping () -> Void) -> some View {
        VStack(spacing: 4) {
            Button(action: action) {
                Image(systemName: symbol).font(.title3).foregroundStyle(.white).frame(width: 44, height: 44)
            }
            .buttonStyle(.plain)
            .modifier(RoundFill(tint: tint))
            .accessibilityLabel(words)
            // The button says it: VoiceOver would read the word twice.
            Text(words).font(.caption2).lineLimit(1).fixedSize()
                .accessibilityHidden(true)
        }
    }
}

/// Decline's red and Answer's green are solid fills, as FaceTime's: tinted glass turns grey in a window that is not
/// key, and this panel never is until clicked. The other button is plain glass.
private struct RoundFill: ViewModifier {
    let tint: Color?

    func body(content: Content) -> some View {
        if let tint {
            content.background(tint, in: .circle).contentShape(.circle)
        } else {
            content.glassEffect(.regular.interactive(), in: .circle)
        }
    }
}
