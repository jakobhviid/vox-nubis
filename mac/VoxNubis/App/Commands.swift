import AppKit
import SwiftUI
import VoxCore

/// What the menu bar's conversation commands act on, from the key window: its open conversation, and the window's
/// own questions (Go to Conversation, Leave Conversation…).
struct ConversationActions {
    let row: ConversationRow?
    let list: ConversationList
    let canArchive: Bool
    let goTo: () -> Void
    let leave: (ConversationRow) -> Void
    let search: () -> Void
}

extension FocusedValues {
    @Entry var conversationActions: ConversationActions?
    /// The composer of the conversation in front, for File > Attach Files….
    @Entry var composer: ComposerModel?
}

/// The list's commands in the menu bar (docs/mac-design.md, "The menu bar"), those step 4 brings: View > Sort
/// Conversations By and Show Archived; the Conversation menu for the open conversation, with Mail's and Messages'
/// keys; Edit > Find > Search All Conversations (⌥⌘F). Items that do not apply are dimmed, never hidden. The rest of
/// the menus come with step 7.
struct ListCommands: Commands {
    let model: AppModel
    @FocusedValue(\.conversationActions) private var actions
    @Environment(\.openWindow) private var openWindow
    @AppStorage("sidebar.archivedExpanded") private var archivedExpanded = false

    @FocusedValue(\.composer) private var composer

    var body: some Commands {
        CommandGroup(after: .newItem) {
            // Mail's key (docs/mac-design.md, "The menu bar"); chosen files are sent at once.
            Button("Attach Files…") { composer?.chooseFiles() }
                .keyboardShortcut("a", modifiers: [.command, .shift])
                .disabled(composer == nil)
        }
        CommandGroup(after: .sidebar) {
            Picker("Sort Conversations By", selection: Binding(get: { model.account.list.order }, set: { model.account.list.order = $0 })) {
                ForEach(ListOrder.all, id: \.self) { order in
                    Text(order.title).tag(order)
                }
            }
            Toggle("Show Archived", isOn: $archivedExpanded)
            Divider()
        }
        CommandGroup(after: .textEditing) {
            Button("Search All Conversations") {
                if let actions { actions.search() } else { openWindow(id: "main") }
            }
            .keyboardShortcut("f", modifiers: [.command, .option])
        }
        CommandMenu("Conversation") {
            Button("Go to Conversation…") {
                if let actions { actions.goTo() } else { openWindow(id: "main") }
            }
            .keyboardShortcut("k")
            Divider()
            let row = actions?.row
            Button("Open in New Window") { if let row { openWindow(value: row.token) } }
                .disabled(row == nil)
            Button(row.map { $0.unread > 0 ? "Mark as Read" : "Mark as Unread" } ?? "Mark as Read") {
                if let row { actions?.list.toggleRead(row) }
            }
            .keyboardShortcut("u", modifiers: [.command, .shift])
            .disabled(row == nil)
            Toggle("Favorite", isOn: Binding(get: { row?.favorite ?? false }, set: { favorite in
                if let row { actions?.list.setFavorite(row.token, favorite) }
            }))
            .disabled(row == nil)
            Picker("Notifications", selection: Binding(get: { row?.notifications ?? .mentionsOnly }, set: { level in
                if let row { actions?.list.setNotifications(row.token, level) }
            })) {
                Text("All Messages").tag(Notifications.allMessages)
                Text("Mentions Only").tag(Notifications.mentionsOnly)
                Text("Off").tag(Notifications.off)
            }
            .disabled(row == nil)
            Divider()
            Button("Copy Link") { if let row { actions?.list.copyLink(row) } }
                .disabled(row == nil)
            Button("Open in Browser") { if let row { actions?.list.openInBrowser(row) } }
                .disabled(row == nil)
            Divider()
            Button(row?.archived == true ? "Unarchive" : "Archive") {
                if let row { actions?.list.setArchived(row.token, !row.archived) }
            }
            .keyboardShortcut("a", modifiers: [.command, .control])
            .disabled(row == nil || actions?.canArchive != true)
            Button("Leave Conversation…") { if let row { actions?.leave(row) } }
                .disabled(row?.canLeave != true)
        }
    }
}
