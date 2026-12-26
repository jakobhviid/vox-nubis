import AppKit
import SwiftUI
import VoxCore

/// A conversation in a window of its own (docs/mac-design.md, "Conversation windows"): Open in New Window, or a double
/// click on a row, as Mail opens a message in its own window. No sidebar; ⌘K works in it, and opens its choice in the
/// main window, as this window stays the one conversation it was opened for. Its conversation is not also opened in
/// the main window: a click in the sidebar brings this window forward. Conversation windows share their tabbing, so
/// with "Prefer tabs" they become tabs of one window.
struct ConversationWindow: View {
    let token: String
    let model: AppModel
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.openSettings) private var openSettings
    @State private var leaving: ConversationRow?
    @State private var window: NSWindow?
    @State private var goTo: GoToModel
    @SceneStorage("details.shown") private var detailsShown = false

    init(token: String, model: AppModel) {
        self.token = token
        self.model = model
        _goTo = State(initialValue: GoToModel(account: model.account))
    }

    var body: some View {
        let list = model.account.list
        let row = list.row(token)
        NavigationStack {
            ConversationDetail(row: row, inOwnWindow: true, account: model.account.account, detailsShown: $detailsShown,
                               leave: { leaving = $0 })
        }
        .frame(minWidth: 360, minHeight: 400)
        .background(WindowAccessor { window = $0 })
        .onAppear { list.windowOpened(token) }
        .onDisappear { list.windowClosed(token) }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
            if let window, note.object as? NSWindow === window { list.windowBecameKey(token) }
        }
        .onChange(of: row == nil) { _, gone in
            // Left, gone, or signed out: its window closes.
            if gone { dismissWindow() }
        }
        // Go To, as in the main window; a place picked here opens in the main window, so this one keeps its own.
        .overlay {
            if goTo.showing { GoToCard(model: goTo) }
        }
        .animation(.easeOut(duration: 0.15), value: goTo.showing)
        .background { MessageFieldKey { commands(row).run("go-to-message-field") } }
        .modifier(LeaveQuestion(leaving: $leaving, list: list))
        .focusedSceneValue(\.windowCommands, commands(row))
    }

    private func commands(_ row: ConversationRow?) -> WindowCommands {
        let list = model.account.list
        return WindowCommands(
            row: row, list: list, account: model.account, canArchive: list.sections.canArchive, ownToken: token,
            openWindow: { openWindow(value: $0) }, openMain: { openWindow(id: "main") },
            openSettings: { openSettings() },
            leave: { leaving = $0 },
            detailsShown: detailsShown,
            showDetails: { detailsShown = $0 },
            focus: { area in
                switch area {
                case .messages:
                    if let table = TimelineModel.find(token)?.table?.table { table.window?.makeFirstResponder(table) }
                case .composer:
                    TimelineModel.find(token)?.composer.focus()
                case .details:
                    DetailsModel.find(token)?.focusSerial += 1
                case .sidebar:
                    break
                }
            },
            goTo: { mode in
                goTo.commands = commands(row)
                if mode == .main { goTo.toggle() } else { goTo.openMessages(term: GoToModel.selectedText()) }
            },
            goToList: { name in
                goTo.commands = commands(row)
                goTo.openList(name)
            },
            // No sidebar here: ⌥⌘F opens message mode (the maintainer's decision 6).
            search: {
                goTo.commands = commands(row)
                goTo.openMessages(term: nil)
            })
    }
}
