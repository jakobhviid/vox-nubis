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
    @State private var goingTo = false
    @State private var leaving: ConversationRow?
    @State private var window: NSWindow?

    var body: some View {
        let list = model.account.list
        let row = list.row(token)
        NavigationStack {
            ConversationDetail(row: row, inOwnWindow: true, account: model.account.account)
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
        .sheet(isPresented: $goingTo) {
            GoToConversation(list: list, open: { chosen in
                goingTo = false
                openWindow(id: "main")
                list.selectionChanged(to: chosen, byKeyboard: false) { openWindow(value: $0) }
            }, cancel: { goingTo = false })
        }
        .modifier(LeaveQuestion(leaving: $leaving, list: list))
        .focusedSceneValue(\.conversationActions, ConversationActions(
            row: row, list: list, canArchive: list.sections.canArchive,
            goTo: { goingTo = true },
            leave: { leaving = $0 },
            search: { openWindow(id: "main") }))
    }
}
