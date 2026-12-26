import AppKit
import SwiftUI
import VoxCore

/// The mini window (docs/mac-design.md, "The mini window"): a small floating panel that keeps the call in view while its
/// window is not: closed, minimized, hidden with the app, covered for more than a second, or on another Space (the last
/// four unless Settings, Audio and Video, turns them off; `vox_core::mini_call`, through `MiniWindowRule`). Video first:
/// the stage's picture edge to edge at 16:9, one's own state always over it, the controls in a glass capsule on hover.
/// It floats on every Space and over full-screen apps, settles into the nearest corner when let go, resizes at 16:9, is
/// remembered across launches, and never takes the keyboard from the app in front (a non-activating panel).
@MainActor
final class MiniWindow: NSObject, NSWindowDelegate {
    static let shared = MiniWindow()

    private var panel: NSPanel?
    private var explained = false
    private(set) var isShown = false
    /// A move or resize ended a moment ago and has not settled into its corner yet.
    private var settle: Task<Void, Never>?
    /// The panel moves itself into its corner: those moves are not the person's.
    private var settling = false
    /// Where a drag began: the pointer and the panel's origin.
    private var dragStart: (mouse: NSPoint, origin: NSPoint)?

    func show() {
        let panel = panel ?? make()
        self.panel = panel
        if !isShown {
            place(panel)
            Log.call.info("call: the mini window shows")
        }
        isShown = true
        panel.orderFrontRegardless()
        if !explained {
            explained = true
            MiniCallState.shared.explaining = true
            Task {
                try? await Task.sleep(for: .seconds(4))
                MiniCallState.shared.explaining = false
            }
        }
        announce()
    }

    func hide() {
        guard isShown else { return }
        isShown = false
        panel?.orderOut(nil)
        if !CallModel.shared.active { explained = false }
    }

    /// VoiceOver hears the panel as it appears: the call and its line.
    private func announce() {
        let model = CallModel.shared
        let line = model.miniLine(explaining: false).text
        let words = [model.plan?.name ?? "", line].filter { !$0.isEmpty }.joined(separator: ", ")
        Self.say(words)
    }

    static func say(_ words: String) {
        guard !words.isEmpty else { return }
        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                             userInfo: [.announcement: words, .priority: NSAccessibilityPriorityLevel.high.rawValue])
    }

    private func make() -> NSPanel {
        let size = miniSize(width: Double(SettingsModel.shared.app.miniWindowWidth))
        let panel = MiniPanel(contentRect: NSRect(x: 0, y: 0, width: size.first, height: size.second),
                              styleMask: [.borderless, .nonactivatingPanel, .resizable], backing: .buffered, defer: false)
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.isMovableByWindowBackground = true
        panel.hidesOnDeactivate = false
        // Shown while the app is hidden (⌘H): that is one of the times it is for.
        panel.canHide = false
        panel.isReleasedWhenClosed = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.contentAspectRatio = NSSize(width: 16, height: 9)
        let smallest = miniSize(width: 1)
        let largest = miniSize(width: 10_000)
        panel.contentMinSize = NSSize(width: smallest.first, height: smallest.second)
        panel.contentMaxSize = NSSize(width: largest.first, height: largest.second)
        panel.title = tr("Call", context: "window", comment: "The call window's title in the Window menu.")
        panel.delegate = self
        panel.contentView = FirstClickHostingView(rootView: MiniCallPanel())
        panel.setAccessibilityLabel(tr("Call", context: "window", comment: "The call window's title in the Window menu."))
        return panel
    }

    // MARK: Its place

    /// Where it was left (its corner, width and display), else the lower right of the screen with the pointer, 16
    /// points clear of the Dock and the menu bar.
    private func place(_ panel: NSPanel) {
        let app = SettingsModel.shared.app
        let screen = NSScreen.screens.first { !app.miniWindowDisplay.isEmpty && $0.localizedName == app.miniWindowDisplay }
            ?? NSScreen.screens.first { NSMouseInRect(NSEvent.mouseLocation, $0.frame, false) }
            ?? NSScreen.main ?? NSScreen.screens.first
        guard let area = screen?.visibleFrame else { return }
        let size = miniSize(width: Double(app.miniWindowWidth))
        let origin = miniCornerOrigin(corner: app.miniWindowCorner, width: size.first, height: size.second, area: Self.rect(area))
        settling = true
        panel.setFrame(NSRect(x: origin.first, y: origin.second, width: size.first, height: size.second), display: true)
        settling = false
    }

    /// Dragged by its picture (the SwiftUI content takes the mouse, so the window server's own drag never starts).
    func dragMoved() {
        guard let panel else { return }
        let mouse = NSEvent.mouseLocation
        let start = dragStart ?? (mouse, panel.frame.origin)
        dragStart = start
        settling = true
        panel.setFrameOrigin(NSPoint(x: start.origin.x + mouse.x - start.mouse.x, y: start.origin.y + mouse.y - start.mouse.y))
        settling = false
    }

    func dragEnded() {
        dragStart = nil
        settleIntoCorner()
    }

    func windowDidMove(_ notification: Notification) {
        guard !settling else { return }
        settleSoon()
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        settleSoon()
    }

    /// Once the person lets go, it settles into the nearest corner of its screen, and the place is kept.
    private func settleSoon() {
        settle?.cancel()
        settle = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(150))
            guard let self, !Task.isCancelled else { return }
            if NSEvent.pressedMouseButtons != 0 {
                self.settleSoon()
                return
            }
            self.settleIntoCorner()
        }
    }

    private func settleIntoCorner() {
        guard let panel, let screen = panel.screen ?? NSScreen.main else { return }
        let area = Self.rect(screen.visibleFrame)
        let size = miniSize(width: panel.frame.width)
        let corner = miniNearestCorner(frame: Self.rect(panel.frame), area: area)
        let origin = miniCornerOrigin(corner: corner, width: size.first, height: size.second, area: area)
        let target = NSRect(x: origin.first, y: origin.second, width: size.first, height: size.second)
        if target != panel.frame {
            settling = true
            if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
                panel.setFrame(target, display: true)
            } else {
                panel.setFrame(target, display: true, animate: true)
            }
            settling = false
        }
        let display = screen.localizedName
        SettingsModel.shared.change {
            $0.miniWindowCorner = corner
            $0.miniWindowWidth = Int32(size.first.rounded())
            $0.miniWindowDisplay = display
        }
    }

    private static func rect(_ frame: NSRect) -> MiniRect {
        MiniRect(x: frame.minX, y: frame.minY, width: frame.width, height: frame.height)
    }
}

/// Whether the mini window should show, from the call window's state (closed, minimized, hidden, covered, on another
/// Space) and the setting, by the core's rule; a covered window waits a second first.
@MainActor
final class CallWindowWatch {
    static let shared = CallWindowWatch()

    private let rule = MiniWindowRule()
    private var observers: [NSObjectProtocol] = []
    private var ticking: Task<Void, Never>?
    /// The call's window is open (shown, minimized, hidden or covered), as against closed.
    var windowOpen = false {
        didSet { if windowOpen != oldValue { update() } }
    }

    private init() {
        let center = NotificationCenter.default
        let names: [Notification.Name] = [NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification,
                                          NSWindow.didChangeOcclusionStateNotification, NSWindow.didChangeScreenNotification]
        for name in names {
            // Delivered on the main queue (`queue: .main`), so on the main actor, where a window's identifier is read;
            // the notification itself stays behind, the window passed over by its identity.
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { note in
                guard let window = note.object as? NSWindow else { return }
                let sender = ObjectIdentifier(window)
                MainActor.assumeIsolated {
                    let isCall = NSApp.windows.first { ObjectIdentifier($0) == sender }?.identifier?.rawValue.hasPrefix("call") == true
                    guard isCall else { return }
                    CallWindowWatch.shared.update()
                }
            })
        }
        for name in [NSApplication.didHideNotification, NSApplication.didUnhideNotification] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { _ in
                Task { @MainActor in CallWindowWatch.shared.update() }
            })
        }
        observers.append(NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.activeSpaceDidChangeNotification,
                                                                           object: nil, queue: .main) { _ in
            Task { @MainActor in CallWindowWatch.shared.update() }
        })
    }

    private static var nowMs: UInt64 { UInt64(ProcessInfo.processInfo.systemUptime * 1000) }

    /// The call window as it is now.
    private var view: MiniCallView {
        guard windowOpen, let window = NSApp.windows.first(where: { $0.identifier?.rawValue.hasPrefix("call") == true }) else {
            return .closed
        }
        if NSApp.isHidden { return .hidden }
        if window.isMiniaturized { return .minimised }
        if !window.isVisible { return .closed }
        if !window.isOnActiveSpace { return .otherSpace }
        if !window.occlusionState.contains(.visible) { return .covered }
        return .shown
    }

    /// The call window shows where the person can see it: open, not minimised or hidden, on this Space, and not covered
    /// long enough for the mini window to take its place. The Chat inspector counts as shown only then.
    var callWindowInView: Bool {
        switch view {
        case .shown: true
        case .covered: !MiniWindow.shared.isShown
        default: false
        }
    }

    /// Asks the rule again; while it waits on a covered window, again until it decides.
    func update() {
        defer { CallModel.shared.followChatShown() }
        let model = CallModel.shared
        guard model.active || model.miniEnding != nil else {
            apply(rule.reset())
            return
        }
        let seen = MiniSeen(view: view, mainWindowConversation: nil, sharing: model.sharing != nil,
                            whenHidden: SettingsModel.shared.app.miniWindowWhenHidden)
        apply(rule.update(seen: seen, nowMs: Self.nowMs))
        if rule.isWaiting(), ticking == nil {
            ticking = Task { [weak self] in
                while let self, self.rule.isWaiting(), !Task.isCancelled {
                    try? await Task.sleep(for: .milliseconds(250))
                    self.apply(self.rule.tick(nowMs: Self.nowMs))
                }
                self?.ticking = nil
            }
        }
    }

    /// The call is over: the rule starts afresh and the panel goes. `keepingWindow`: the call window stays for another
    /// call (a swap with the call on hold), so it is still watched as open.
    func reset(keepingWindow: Bool = false) {
        ticking?.cancel()
        ticking = nil
        if !keepingWindow { windowOpen = false }
        _ = rule.reset()
        MiniWindow.shared.hide()
    }

    private func apply(_ change: Bool?) {
        switch change {
        case true?: MiniWindow.shared.show()
        case false?: MiniWindow.shared.hide()
        case nil: break
        }
        // The mini window taking the call window's place closes the chat beside the call, and giving it back opens it.
        if change != nil { CallModel.shared.followChatShown() }
    }
}

/// What the mini window shows for a moment only.
@MainActor
@Observable
final class MiniCallState {
    static let shared = MiniCallState()
    var explaining = false
}

/// A borderless panel that can still take a click and, once clicked, the keyboard (Escape goes back to the call).
private final class MiniPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

/// A click on a button in the panel acts at once, without a first click to bring it forward.
private final class FirstClickHostingView<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

private struct MiniCallPanel: View {
    @State private var model = CallModel.shared
    @State private var state = MiniCallState.shared
    @State private var hovering = false
    @State private var controlsShown = false
    @State private var hideControls: Task<Void, Never>?
    @State private var heard: MiniHeard?
    @FocusState private var focusedControl: Int?
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @Environment(\.accessibilityReduceTransparency) private var solid
    @Environment(\.colorSchemeContrast) private var contrast
    /// The pills over the picture, solid under Reduce Transparency and Increase Contrast.
    private var pillFill: Color { solid || contrast == .increased ? .black : .black.opacity(0.6) }

    var body: some View {
        let key = model.miniKey
        let line = model.miniLine(explaining: state.explaining)
        ZStack {
            Color.black
            picture(key)
        }
        .overlay(alignment: .topLeading) { badges(line) }
        .overlay(alignment: .topTrailing) {
            // The call's length, and under it one's own share while sharing.
            GeometryReader { geometry in
                VStack(alignment: .trailing, spacing: 0) {
                    length
                    OwnSharePreview(within: geometry.size.width).padding(.horizontal, 8)
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
        .overlay(alignment: .bottomLeading) {
            if !controlsShown, let key {
                Text(model.name(of: key))
                    .font(.callout).lineLimit(1)
                    .padding(.horizontal, 10).padding(.vertical, 4)
                    .glassEffect(.regular, in: .capsule)
                    .padding(8)
            }
        }
        .overlay(alignment: .bottom) {
            if controlsShown && model.miniEnding == nil {
                controls.padding(.bottom, 8).transition(.opacity)
            }
        }
        .overlay {
            if let key, model.speaking.contains(key) {
                RoundedRectangle(cornerRadius: 16).strokeBorder(Color.accentColor, lineWidth: 3)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 16))
        .contentShape(Rectangle())
        .onTapGesture { model.showCall() }
        .gesture(DragGesture(minimumDistance: 3)
            .onChanged { _ in MiniWindow.shared.dragMoved() }
            .onEnded { _ in MiniWindow.shared.dragEnded() })
        .accessibilityElement(children: .contain)
        .accessibilityLabel(model.plan?.name ?? tr("Call", context: "window", comment: "The call window's title in the Window menu."))
        .onHover { inside in
            hovering = inside
            if inside { reveal() } else { hideLater() }
        }
        .onChange(of: focusedControl) { if focusedControl != nil { reveal() } else if !hovering { hideLater() } }
        .onChange(of: voiceOver, initial: true) { if voiceOver { reveal() } }
        .onChange(of: model.miniHeard, initial: true) {
            let now = model.miniHeard
            if let heard, let said = miniAnnouncement(before: heard, now: now) { MiniWindow.say(said) }
            heard = now
        }
        .task {
            while !Task.isCancelled {
                model.refreshMiniStage()
                try? await Task.sleep(for: .milliseconds(500))
            }
        }
        .animation(.easeInOut(duration: 0.2), value: controlsShown)
        .preferredColorScheme(.dark)
    }

    @ViewBuilder private func picture(_ key: String?) -> some View {
        if let key, model.pictured.contains(key) {
            VideoTile(key: key, fit: key.hasPrefix("screen:"))
        } else {
            PictureCircle(drawn: nil, fallback: .initials(key.map { model.name(of: $0) } ?? (model.plan?.name ?? "")), size: 56)
        }
    }

    /// One's own state, always shown: muted, raised hands, unread chat, and the line ("Sharing Your Screen" in red,
    /// "Reconnecting…", the end).
    private func badges(_ line: MiniLine) -> some View {
        HStack(spacing: 6) {
            if model.muted {
                pill { Image(systemName: "mic.slash.fill") }
                    .accessibilityLabel(miniMutedLabel())
            }
            let hands = model.miniHands
            if hands > 0 {
                pill { Label("\(hands)", systemImage: "hand.raised.fill").labelStyle(.titleAndIcon) }
                    .accessibilityLabel(miniHandsLabel(count: hands))
            }
            let unread = model.miniUnread
            if unread > 0 {
                Button { model.openCallChat() } label: {
                    pill { Label("\(unread)", systemImage: "bubble.left.fill").labelStyle(.titleAndIcon) }
                }
                .buttonStyle(.plain)
                .help(miniUnreadLabel(count: unread))
                .accessibilityLabel(miniUnreadLabel(count: unread))
            }
            if !line.text.isEmpty {
                Text(line.text)
                    .font(.callout.weight(.semibold)).lineLimit(1)
                    .padding(.horizontal, 8).padding(.vertical, 3)
                    .background(line.alert ? Color.red : pillFill, in: .capsule)
            }
        }
        .padding(8)
    }

    /// The call's length and, while it is recorded, the red dot.
    @ViewBuilder private var length: some View {
        if let connectedAt = model.connectedAt, model.miniEnding == nil {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                pill {
                    HStack(spacing: 4) {
                        let mark = recordingMark(recording: model.recording)
                        if mark.badge {
                            Circle().fill(.red).frame(width: 8, height: 8).help(mark.tooltip).accessibilityLabel(mark.label)
                        }
                        Text(callLength(seconds: UInt64(max(0, context.date.timeIntervalSince(connectedAt))))).monospacedDigit()
                    }
                }
            }
            .padding(8)
        }
    }

    private func pill<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        content()
            .font(.callout)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(pillFill, in: .capsule)
    }

    private var controls: some View {
        HStack(spacing: 8) {
            round(model.muted ? "mic.slash.fill" : "mic.fill", model.muted ? tr("Unmute", comment: "A call's button that turns the microphone on.") : tr("Mute", comment: "A call's button that turns the microphone off."), tag: 0) { model.setMuted(!model.muted) }
                .disabled(model.stage != .inCall)
            round(model.cameraOn ? "video.fill" : "video.slash.fill", model.cameraOn ? tr("Turn Camera Off", comment: "The conversation's toolbar button during a call.") : tr("Turn Camera On", comment: "The conversation's toolbar button during a call."), tag: 1) {
                Task { await model.setCamera(!model.cameraOn) }
            }
            .disabled(model.stage != .inCall)
            round(model.ownHand > 0 ? "hand.raised.slash.fill" : "hand.raised.fill", model.ownHand > 0 ? tr("Lower Hand", comment: "A call's button: put one's raised hand down.") : tr("Raise Hand", comment: "A call's button: ask to speak."), tag: 2) {
                model.raiseHand(model.ownHand == 0)
            }
            .disabled(model.stage != .inCall)
            if model.sharing != nil {
                Button(tr("Stop", comment: "The small call window's button that stops sharing one's screen.")) { model.stopSharing() }
                    .buttonStyle(.borderedProminent)
                    .tint(.red)
                    .focused($focusedControl, equals: 3)
                    .help(tr("Stop Sharing", comment: "A Call menu item while one's screen is shared."))
            }
            round("arrow.up.left.and.arrow.down.right", tr("Back to Call", comment: "The small call window's button that opens the call window again."), tag: 4) { model.showCall() }
            // Solid red, as the call window's Leave: a fill, since tinted glass turns grey in a window that is not key,
            // and this panel never is.
            Button {
                model.hangUp()
            } label: {
                Image(systemName: "phone.down.fill").foregroundStyle(.white).frame(width: 44, height: 30)
            }
            .buttonStyle(.plain)
            .background(Color.red, in: .capsule)
            .contentShape(.capsule)
            .focused($focusedControl, equals: 5)
            .help(tr("Leave (⇧⌘H)", comment: "The tooltip of a call's red button that leaves the call, with its key."))
            .accessibilityLabel(tr("Leave", comment: "What VoiceOver calls a call's red button that leaves the call."))
        }
        .padding(6)
        // The capsule's glass is a layer behind the buttons, not an effect around them: Leave's red fill inside a glass
        // effect came out as light glass with a red handset.
        .background { Capsule().fill(.clear).glassEffect(.regular, in: .capsule) }
    }

    private func round(_ symbol: String, _ label: String, tag: Int, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).frame(width: 30, height: 30)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .focused($focusedControl, equals: tag)
        .help(label)
        .accessibilityLabel(label)
    }

    private func reveal() {
        hideControls?.cancel()
        hideControls = nil
        controlsShown = true
    }

    /// The controls go a while after the pointer leaves, never while the keyboard or VoiceOver is in them.
    private func hideLater() {
        hideControls?.cancel()
        hideControls = Task {
            try? await Task.sleep(for: .milliseconds(Int(miniTimings().controlsHideMs)))
            guard !Task.isCancelled, !hovering, focusedControl == nil, !voiceOver else { return }
            controlsShown = false
        }
    }
}
