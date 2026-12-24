import AppKit
import SwiftUI
import VoxCore

/// The incoming call panel (docs/mac-design.md, "An incoming call"): a glass panel of our own at the top centre of the
/// screen with the menu bar, below it and clear of the notch, where no banner of the system's sits: the caller's
/// picture, "Bob Smith is calling" (a group's "Call in Design review" with who started it), and three round buttons
/// with words under them, Decline (red), Answer with Video and Answer (green); for a group's call Dismiss, Join with
/// Video and Join. It shows on every Space and over full-screen apps, and never takes the keyboard as it appears (a
/// non-activating panel), so a Return typed in another app never answers; once clicked, Return answers and Escape
/// declines. VoiceOver announces it at high priority. It goes when the call stops ringing (the core's ring, through
/// `Notifier.ringEnded`), and rings with the app's own sound while the call is audible, never during a call.
@MainActor
final class IncomingCallPanel {
    static let shared = IncomingCallPanel()

    private var panel: NSPanel?
    private(set) var token: String?
    private var sound: NSSound?
    private var ringTimer: Timer?
    private var ringStarted = Date.distantPast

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
        let announcement = "\(call.title). \(call.answer), \(call.answerWithVideo), \(call.decline)"
        NSAccessibility.post(element: panel, notification: .announcementRequested,
                             userInfo: [.announcement: announcement, .priority: NSAccessibilityPriorityLevel.high.rawValue])
        Log.app.info("notifications: a call rings in the panel, audible \(call.audible, privacy: .public)")
        startRinging(audible: call.audible && !CallModel.shared.active)
    }

    /// The call in `token` stopped ringing, was answered or declined: the panel goes.
    func hide(_ token: String? = nil) {
        guard let shown = self.token, token == nil || token == shown else { return }
        self.token = nil
        ringTimer?.invalidate()
        ringTimer = nil
        sound?.stop()
        sound = nil
        panel?.orderOut(nil)
    }

    func answer(video: Bool) {
        guard let token else { return }
        Log.app.info("notifications: answered in the panel, video \(video, privacy: .public)")
        hide()
        Notifier.shared.withdrawRing(token)
        CallModel.shared.begin(token, entry: .answer, video: video)
    }

    func decline() {
        guard let token else { return }
        hide()
        Notifier.shared.withdrawRing(token)
        let rang = AppModel.shared.account.account.stopRinging(token: token)
        Log.app.info("notifications: declined in the panel, it rang \(rang, privacy: .public)")
    }

    /// The app's own ring (`Devices.ring`), again every two seconds, at most for the core's 45 seconds of ringing.
    private func startRinging(audible: Bool) {
        ringTimer?.invalidate()
        ringTimer = nil
        sound?.stop()
        guard audible else { return }
        ringStarted = Date()
        ring()
        ringTimer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { _ in
            MainActor.assumeIsolated { IncomingCallPanel.shared.ringAgain() }
        }
    }

    private func ringAgain() {
        guard Date().timeIntervalSince(ringStarted) <= 45, !CallModel.shared.active else {
            ringTimer?.invalidate()
            ringTimer = nil
            return
        }
        ring()
    }

    private func ring() {
        guard let sound = NSSound(data: Devices.ring) else { return }
        sound.playbackDeviceIdentifier = Devices.speakers(named: SettingsModel.shared.app.speakers)
        sound.play()
        self.sound = sound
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
        panel.title = "Incoming Call"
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

    var body: some View {
        HStack(spacing: 14) {
            PictureCircle(drawn: drawn, fallback: .initials(row?.name ?? call.title), size: 56)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(call.title).font(.headline).lineLimit(2)
                if let body = call.body { Text(body).font(.callout).lineLimit(1) }
                Text("Vox Nubis · Call").font(.caption).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 10) {
                choice(call.decline, symbol: "phone.down.fill", tint: .red) { IncomingCallPanel.shared.decline() }
                    .keyboardShortcut(.cancelAction)
                choice(call.answerWithVideo, symbol: "video.fill", tint: nil) { IncomingCallPanel.shared.answer(video: true) }
                choice(call.answer, symbol: "phone.fill", tint: .green) { IncomingCallPanel.shared.answer(video: false) }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(16)
        .frame(width: 420, height: 150)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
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
            .glassEffect(tint.map { .regular.tint($0).interactive() } ?? .regular.interactive(), in: .circle)
            .accessibilityLabel(words)
            Text(words).font(.caption2).lineLimit(1).fixedSize()
        }
    }
}
