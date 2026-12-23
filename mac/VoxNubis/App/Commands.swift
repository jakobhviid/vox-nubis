import AppKit
import SwiftUI
import VoxCore

extension FocusedValues {
    /// What the menu bar's commands act on, from the key window (`WindowCommands`).
    @Entry var windowCommands: WindowCommands?
    /// The composer of the conversation in front, for File > Attach Files….
    @Entry var composer: ComposerModel?
}

/// The commands in the menu bar so far (docs/mac-design.md, "The menu bar"): Go To… and Search Messages, the
/// Conversation menu for the open conversation, View's areas, sorting and Show Archived, the app menu's Status, and
/// Edit > Find > Search All Conversations (⌥⌘F). Each of Go To's commands is an item here with the title and key of
/// the core's table (`MenuCommand`, held to it by `mac/check.py palette`). Items that do not apply are dimmed, never
/// hidden. The rest of the menus come with step 7.
struct ListCommands: Commands {
    let model: AppModel
    @FocusedValue(\.windowCommands) private var commands
    @Environment(\.openWindow) private var openWindow
    @AppStorage("sidebar.archivedExpanded") private var archivedExpanded = false

    @FocusedValue(\.composer) private var composer

    var body: some Commands {
        CommandGroup(after: .appSettings) {
            Menu("Status") {
                Picker("Status", selection: Binding(get: { model.account.status ?? .offline }, set: { model.account.setStatus($0) })) {
                    Text(MenuCommand.title("status-online")).tag(Status.online)
                    Text(MenuCommand.title("status-away")).tag(Status.away)
                    Text(MenuCommand.title("status-busy")).tag(Status.busy)
                    Text(MenuCommand.title("status-dnd")).tag(Status.doNotDisturb)
                    Text(MenuCommand.title("status-invisible")).tag(Status.invisible)
                }
                .pickerStyle(.inline)
                Divider()
                Button(MenuCommand.title("status-message")) {
                    openWindow(id: "main")
                    model.account.editingStatusMessage = true
                }
            }
            .disabled(!model.account.connected)
        }
        CommandGroup(after: .newItem) {
            // Mail's key (docs/mac-design.md, "The menu bar"); chosen files are sent at once.
            Button(MenuCommand.title("attach-file")) { composer?.chooseFiles() }
                .menuKey("attach-file")
                .disabled(composer == nil)
        }
        CommandGroup(after: .sidebar) {
            // The window's areas (docs/palette.md, section 7): ⌃1 to ⌃3; ⌘L goes to the message field too.
            Button(MenuCommand.title("go-to-sidebar")) { commands?.run("go-to-sidebar") }
                .menuKey("go-to-sidebar")
                .disabled(commands == nil || commands?.ownToken != nil)
            Button(MenuCommand.title("go-to-messages")) { commands?.run("go-to-messages") }
                .menuKey("go-to-messages")
                .disabled(commands?.row == nil)
            Button(MenuCommand.title("go-to-message-field")) { commands?.run("go-to-message-field") }
                .menuKey("go-to-message-field")
                .disabled(commands?.row?.canChat != true)
            Divider()
            Picker("Sort Conversations By", selection: Binding(get: { model.account.list.order }, set: { model.account.list.order = $0 })) {
                ForEach(ListOrder.all, id: \.self) { order in
                    Text(order.title).tag(order)
                }
            }
            Toggle("Show Archived", isOn: $archivedExpanded)
            Divider()
        }
        CommandGroup(after: .textEditing) {
            // The sidebar's field where it shows; message mode where it does not (the maintainer's decision 6).
            Button("Search All Conversations") {
                if let commands { commands.search() } else { openWindow(id: "main") }
            }
            .keyboardShortcut("f", modifiers: [.command, .option])
        }
        CommandMenu("Conversation") {
            Button("Go To…") {
                if let commands { commands.goTo(.main) } else { openWindow(id: "main") }
            }
            .keyboardShortcut("k")
            .disabled(model.account.phase != .signedIn)
            Button(MenuCommand.title("search-messages")) {
                if let commands { commands.run("search-messages") } else { openWindow(id: "main") }
            }
            .menuKey("search-messages")
            .disabled(model.account.phase != .signedIn)
            Divider()
            let row = commands?.row
            Button(MenuCommand.title("open-in-new-window")) { commands?.run("open-in-new-window") }
                .disabled(row == nil || commands?.ownToken != nil)
            // Mark as Read and Mark as Unread are one item, its title the one that applies; ⇧⌘U does both, as Mail's.
            Button(MenuCommand.title(row.map { $0.unread > 0 ? "mark-read" : "mark-unread" } ?? "mark-read")) {
                commands?.run("mark-unread")
            }
            .menuKey("mark-unread")
            .disabled(row == nil)
            Button(MenuCommand.title(row?.favorite == true ? "remove-favorite" : "add-favorite")) {
                commands?.run(row?.favorite == true ? "remove-favorite" : "add-favorite")
            }
            .disabled(row == nil)
            Picker("Notifications", selection: Binding(get: { row?.notifications ?? .mentionsOnly }, set: { level in
                switch level {
                case .allMessages: commands?.run("notify-all")
                case .mentionsOnly: commands?.run("notify-mentions")
                case .off: commands?.run("notify-off")
                }
            })) {
                Text(MenuCommand.itemTitle("notify-all")).tag(Notifications.allMessages)
                Text(MenuCommand.itemTitle("notify-mentions")).tag(Notifications.mentionsOnly)
                Text(MenuCommand.itemTitle("notify-off")).tag(Notifications.off)
            }
            .disabled(row == nil)
            Divider()
            Button(MenuCommand.title("copy-link")) { commands?.run("copy-link") }
                .disabled(row == nil)
            Button(MenuCommand.title("open-in-browser")) { commands?.run("open-in-browser") }
                .disabled(row == nil)
            Divider()
            Button(MenuCommand.title(row?.archived == true ? "unarchive" : "archive")) {
                commands?.run(row?.archived == true ? "unarchive" : "archive")
            }
            .menuKey("archive")
            .disabled(row == nil || commands?.canArchive != true)
            Button(MenuCommand.title("leave-conversation")) { commands?.run("leave-conversation") }
                .disabled(row?.canLeave != true)
        }
    }
}
