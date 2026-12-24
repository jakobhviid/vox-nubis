import AppKit
import SwiftUI
import VoxCore

/// The mini window (docs/mac-design.md, "The mini window"): closing the call's window during a call leaves this small
/// floating panel in place of leaving the call, so a call is never on unseen. It shows who speaks (their picture, or
/// their video), with Mute, Camera, back to the call and Leave; while this client shares its screen, what is shared
/// and a red Stop. It floats on every Space and over full-screen apps, in a corner the person can drag it to, and never
/// takes the keyboard from the app in front (a non-activating panel). The first time in a call it says "Still in the
/// call".
@MainActor
final class MiniWindow {
    static let shared = MiniWindow()

    private var panel: NSPanel?
    private var explained = false
    private(set) var isShown = false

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
    }

    func hide() {
        guard isShown else { return }
        isShown = false
        panel?.orderOut(nil)
        if !CallModel.shared.active { explained = false }
    }

    private func make() -> NSPanel {
        let panel = MiniPanel(contentRect: NSRect(x: 0, y: 0, width: 300, height: 212),
                              styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.isMovableByWindowBackground = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.title = "Call"
        panel.contentView = FirstClickHostingView(rootView: MiniCallView())
        panel.setAccessibilityLabel("Call")
        return panel
    }

    /// The bottom right of the screen with the pointer, clear of the Dock; where it was dragged once, it stays.
    private func place(_ panel: NSPanel) {
        guard panel.frame.origin == .zero else { return }
        let screen = NSScreen.main ?? NSScreen.screens.first
        guard let area = screen?.visibleFrame else { return }
        panel.setFrameOrigin(NSPoint(x: area.maxX - panel.frame.width - 20, y: area.minY + 20))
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

private struct MiniCallView: View {
    @State private var model = CallModel.shared
    @State private var state = MiniCallState.shared

    var body: some View {
        VStack(spacing: 8) {
            stage
                .frame(height: 136)
                .clipShape(RoundedRectangle(cornerRadius: 12))
                .contentShape(Rectangle())
                .onTapGesture { model.showCall() }
                .help("Back to the Call")
                .accessibilityAddTraits(.isButton)
                .accessibilityLabel("Back to the Call")
            Text(line).font(.callout).lineLimit(1).foregroundStyle(model.sharing != nil ? .red : .secondary)
            controls
        }
        .padding(10)
        .frame(width: 300, height: 212)
        .glassEffect(.regular, in: .rect(cornerRadius: 20))
        .preferredColorScheme(.dark)
    }

    private var line: String {
        if let sharing = model.sharing { return sharing }
        if state.explaining { return "Still in the call" }
        guard let key = model.speakerKey else { return model.plan?.name ?? "" }
        return model.name(of: key)
    }

    @ViewBuilder private var stage: some View {
        let key = model.speakerKey
        ZStack {
            Color(white: 0.16)
            if let key, model.pictured.contains(key) {
                VideoTile(key: key, fit: key.hasPrefix("screen:"))
            } else {
                PictureCircle(drawn: nil, fallback: .initials(key.map { model.name(of: $0) } ?? (model.plan?.name ?? "")), size: 64)
            }
        }
        .overlay {
            if let key, model.speaking.contains(key) {
                RoundedRectangle(cornerRadius: 12).strokeBorder(Color.accentColor, lineWidth: 3)
            }
        }
    }

    private var controls: some View {
        HStack(spacing: 10) {
            round(model.muted ? "mic.slash.fill" : "mic.fill", model.muted ? "Unmute" : "Mute") { model.setMuted(!model.muted) }
                .disabled(model.stage != .inCall)
            round(model.cameraOn ? "video.fill" : "video.slash.fill", model.cameraOn ? "Turn Camera Off" : "Turn Camera On") {
                Task { await model.setCamera(!model.cameraOn) }
            }
            .disabled(model.stage != .inCall)
            if model.sharing != nil {
                Button("Stop") { model.stopSharing() }
                    .buttonStyle(.borderedProminent)
                    .tint(.red)
                    .help("Stop Sharing")
            } else {
                round("arrow.up.left.and.arrow.down.right", "Back to the Call") { model.showCall() }
            }
            Button {
                model.hangUp()
            } label: {
                Image(systemName: "phone.down.fill").foregroundStyle(.white).frame(width: 48, height: 32)
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.tint(.red).interactive(), in: .capsule)
            .help("Leave (⇧⌘H)")
            .accessibilityLabel("Leave")
        }
    }

    private func round(_ symbol: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).frame(width: 32, height: 32)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .help(label)
        .accessibilityLabel(label)
    }
}
