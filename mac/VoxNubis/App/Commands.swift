import AppKit
import SwiftUI
import VoxCore

extension FocusedValues {
    /// What the menu bar's commands act on, from the key window (`WindowCommands`).
    @Entry var windowCommands: WindowCommands?
    /// The composer of the conversation in front, for File > Attach Files… and the Format menu.
    @Entry var composer: ComposerModel?
    /// The timeline of the conversation in front, for the Message menu, Find and View's jumps.
    @Entry var timeline: TimelineModel?
}

/// The menu bar (docs/mac-design.md, "The menu bar"). Each of Go To's commands is an item here with the title and key
/// of the core's table (`MenuCommand`, held to it by `mac/check.py palette`); a command the Mac does not run yet shows
/// dimmed with its title and key, so its place is learned. Items that do not apply are dimmed, never hidden.
struct ListCommands: Commands {
    let model: AppModel
    @FocusedValue(\.windowCommands) private var commands
    @FocusedValue(\.composer) private var composer
    @FocusedValue(\.timeline) private var timeline
    @Environment(\.openWindow) private var openWindow
    /// Read so the text size items' dimming follows the size (`TextSize` keeps it here).
    @AppStorage("text.sizeStep") private var sizeStep = 1

    var body: some Commands {
        // The commands live as long as the app: a notification's click opens windows with their action.
        let _ = Notifier.shared.openWindow = openWindow
        CommandGroup(after: .appSettings) {
            Menu(tr("Status", comment: "The app menu's submenu, and its list, that set one's status (Online, Away and the rest).")) {
                Picker(tr("Status", comment: "The app menu's submenu, and its list, that set one's status (Online, Away and the rest)."), selection: Binding(get: { model.account.status ?? .offline }, set: { model.account.setStatus($0) })) {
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
            .disabled(!model.account.canSetStatus)
        }
        fileMenu
        editMenu
        FormatCommands(composer: composer)
        viewMenu
        conversationMenu
        MessageCommands(timeline: timeline, composer: composer)
        CallCommands()
        HelpCommands(model: model)
    }

    // MARK: File

    @CommandsBuilder private var fileMenu: some Commands {
        // In place of the conversation windows' New Window item: a window opens from a conversation (Open in New
        // Window), and ⌘N is New Conversation, as in Messages and Mail. The file items are here too: an app with no
        // documents has no Save group to put them after.
        CommandGroup(replacing: .newItem) {
            let connected = model.account.connected
            Button(MenuCommand.title("new-conversation")) { startConversation(.people) }
                .menuKey("new-conversation")
                .disabled(!connected)
            Button(MenuCommand.title("new-group")) { startConversation(.group) }
                .menuKey("new-group")
                .disabled(!connected)
            Button(MenuCommand.title("join-open-conversation")) { startConversation(.open) }
                .menuKey("join-open-conversation")
                .disabled(!connected || !model.account.account.listsOpenConversations())
            Divider()
            Button(MenuCommand.title("open-in-new-window")) { commands?.run("open-in-new-window") }
                .disabled(commands?.row == nil || commands?.ownToken != nil)
            Divider()
            // Mail's key (docs/mac-design.md, "The menu bar"); chosen files are sent at once. Dimmed where the person
            // may not send files here (the core's `Here.attach`), as a menu bar item is never hidden.
            Button(MenuCommand.title("attach-file")) { composer?.chooseFiles() }
                .menuKey("attach-file")
                .disabled(composer == nil || commands?.row?.here.attach != true)
            Divider()
            // The focused message's first file, as Mail's Save As… saves the message in front.
            let file = timeline?.focused?.files.first
            Button(tr("Save to Downloads", comment: "A File menu item: saves the focused message's file in the Downloads folder.")) { if let file { timeline?.table?.saveToDownloads(file) } }
                .disabled(file == nil)
            Button(tr("Save As…", comment: "A File menu item: saves the focused message's file where one chooses.")) { if let file { timeline?.table?.saveAs(file) } }
                .keyboardShortcut("s", modifiers: [.command, .shift])
                .disabled(file == nil)
        }
    }

    /// New Conversation's sheet in the main window, opened first where no window is.
    private func startConversation(_ mode: StartMode) {
        if let commands {
            commands.startConversation(mode)
        } else {
            openWindow(id: "main")
            model.account.list.starting = mode
        }
    }

    // MARK: Edit

    @CommandsBuilder private var editMenu: some Commands {
        CommandGroup(after: .pasteboard) {
            let link = timeline?.focused.flatMap { timeline?.messageLink($0.message.id) }
            Button(tr("Copy Link to Message", comment: "An Edit menu item: copies the focused message's link.")) { if let link { TimelineTable.copy(link) } }
                .keyboardShortcut("c", modifiers: [.command, .option])
                .disabled(link == nil)
        }
        // Edit > Find, as Mail's and Notes': the search of every conversation first (Mail's Mailbox Search), then the
        // conversation's own find bar. The system's Find items (`TextEditingCommands`) are not added: their Find and
        // Replace and Jump to Selection would take ⌥⌘F and ⌘J.
        CommandGroup(replacing: .textEditing) {
            let finding = timeline?.finding
            Menu(tr("Find", comment: "The Edit menu's Find submenu, as macOS names it.")) {
                // The sidebar's field where it shows; message mode where it does not (the maintainer's decision 6).
                Button(tr("Search All Conversations", comment: "An item of Edit > Find: the search of every conversation, in the sidebar.")) {
                    if let commands { commands.search() } else { openWindow(id: "main") }
                }
                .keyboardShortcut("f", modifiers: [.command, .option])
                .disabled(model.account.phase != .signedIn)
                Divider()
                Button(MenuCommand.title("find-in-conversation")) { commands?.run("find-in-conversation") }
                    .menuKey("find-in-conversation")
                    .disabled(timeline == nil)
                Button(tr("Find Next", comment: "An item of Edit > Find: the next match in the conversation, as macOS names it.")) { finding?.step(1) }
                    .keyboardShortcut("g")
                    .disabled(finding?.canStep != true)
                Button(tr("Find Previous", comment: "An item of Edit > Find: the previous match in the conversation, as macOS names it.")) { finding?.step(-1) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
                    .disabled(finding?.canStep != true)
                Button(tr("Use Selection for Find", comment: "An item of Edit > Find, as macOS names it: finds the selected text in the conversation.")) {
                    if let term = GoToModel.selectedText() { finding?.show(term: term) } else { NSSound.beep() }
                }
                .keyboardShortcut("e")
                .disabled(timeline == nil)
            }
        }
    }

    // MARK: View

    @CommandsBuilder private var viewMenu: some Commands {
        SidebarCommands()
        CommandGroup(after: .sidebar) {
            // The window's areas (docs/palette.md, section 7): ⌃1 to ⌃4; ⌘L goes to the message field too.
            Button(MenuCommand.title("go-to-sidebar")) { commands?.run("go-to-sidebar") }
                .menuKey("go-to-sidebar")
                .disabled(commands == nil || commands?.ownToken != nil)
            Button(MenuCommand.title("go-to-messages")) { commands?.run("go-to-messages") }
                .menuKey("go-to-messages")
                .disabled(commands?.row == nil)
            Button(MenuCommand.title("go-to-message-field")) { commands?.run("go-to-message-field") }
                .menuKey("go-to-message-field")
                .disabled(commands?.row?.here.write.usable != true)
            Button(MenuCommand.title("go-to-details")) { commands?.run("go-to-details") }
                .menuKey("go-to-details")
                .disabled(commands?.row == nil)
            Divider()
            // Show Details while it is hidden, Hide Details while it shows, as Xcode's Show and Hide Inspector.
            Button(commands?.detailsShown == true ? tr("Hide Details", comment: "A View menu item: hides the conversation's details beside the messages (Show Details while hidden).") : MenuCommand.title("conversation-details")) {
                commands?.run("conversation-details")
            }
            .menuKey("conversation-details")
            .disabled(commands?.row == nil)
            Divider()
            Picker(tr("Sort Conversations By", comment: "A View menu submenu: the order of the sidebar's conversations."), selection: Binding(get: { model.account.list.order }, set: { model.account.list.order = $0 })) {
                ForEach(ListOrder.all, id: \.self) { order in
                    Text(order.title).tag(order)
                }
            }
            // As Messages' View menu filters its list, its choices in the menu itself; the sidebar's filter button is
            // the same choice.
            Divider()
            Section(tr("Show", comment: "The View menu section and the sidebar filter's section over what the sidebar lists (All Conversations, Unread, Mentions, Favorites, Archived).")) {
                // Archived only where the server can archive, or while it shows, as the sidebar's filter offers it.
                let list = model.account.list
                Picker(tr("Show", comment: "The View menu section and the sidebar filter's section over what the sidebar lists (All Conversations, Unread, Mentions, Favorites, Archived)."), selection: Binding(get: { list.show }, set: { list.show = $0 })) {
                    ForEach(ListShow.choices, id: \.self) { show in
                        if show.offered(canArchive: list.sections.canArchive, current: list.show) {
                            Text(show.title).tag(show)
                        }
                    }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            }
            Divider()
            Button(MenuCommand.title("threads")) { commands?.run("threads") }
                .menuKey("threads")
                .disabled(commands?.row?.here.threads != true || commands?.timeline == nil)
            Button(tr("Jump to New Messages", comment: "A View menu item: scrolls to the first unread message.")) { timeline?.table?.scrollToNewMessages() }
                .keyboardShortcut("j", modifiers: [.command, .shift])
                .disabled(timeline?.hasNewMessagesLine != true)
            Button(tr("Jump to Newest", comment: "A View menu item: scrolls to the newest message.")) { timeline?.table?.scrollToBottom() }
                .keyboardShortcut("j")
                .disabled(timeline == nil)
            Divider()
            textSize
            Divider()
        }
    }

    /// Messages' words and keys for the size of the messages' and the composer's text; while a shared screen's window
    /// is in front, Preview's for its zoom in their place, on the same keys (docs/mac-design.md, "The call window").
    @ViewBuilder private var textSize: some View {
        let _ = sizeStep
        let shares = ShareWindows.shared
        let _ = shares.changes
        if let share = shares.front {
            Button(tr("Zoom In", comment: "A View menu item and a shared screen's toolbar button, as Preview names it.")) { share.zoomIn() }
                .keyboardShortcut("+")
                .disabled(!share.canZoomIn)
            Button(tr("Zoom Out", comment: "A View menu item and a shared screen's toolbar button, as Preview names it.")) { share.zoomOut() }
                .keyboardShortcut("-")
                .disabled(!share.canZoomOut)
            Button(tr("Actual Size", comment: "A View menu item and a shared screen's menu item, as Preview names it: the screen at its own size.")) { share.actualSize() }
            Button(tr("Zoom to Fit", comment: "A View menu item and a shared screen's menu item, as Preview names it.")) { share.fit() }
                .keyboardShortcut("0", modifiers: [.command, .option])
                .disabled(share.fitted)
        } else {
            textSizeItems
        }
    }

    @ViewBuilder private var textSizeItems: some View {
        Button(tr("Make Text Bigger", comment: "A View menu item, as Messages names it: the messages' text larger.")) { TextSize.bigger() }
            .keyboardShortcut("+")
            .disabled(!TextSize.canGrow)
        Button(tr("Make Text Normal Size", comment: "A View menu item, as Messages names it: the messages' text back to its normal size.")) { TextSize.normalSize() }
            .keyboardShortcut("0", modifiers: [.command, .option])
            .disabled(TextSize.isNormal)
        Button(tr("Make Text Smaller", comment: "A View menu item, as Messages names it: the messages' text smaller.")) { TextSize.smaller() }
            .keyboardShortcut("-")
            .disabled(!TextSize.canShrink)
    }

    // MARK: Conversation

    @CommandsBuilder private var conversationMenu: some Commands {
        CommandMenu(tr("Conversation", context: "menu", comment: "The menu bar's Conversation menu: what acts on the conversation in front.")) {
            let signedIn = model.account.phase == .signedIn
            // Messages' keys for moving between conversations, in the sidebar's order (Linux's Alt+Up and Alt+Down).
            Button(tr("Next Conversation", comment: "A Conversation menu item: the next conversation in the sidebar.")) { commands?.step(by: 1, unread: false) }
                .keyboardShortcut(.tab, modifiers: .control)
                .disabled(commands == nil || !signedIn)
            Button(tr("Previous Conversation", comment: "A Conversation menu item: the previous conversation in the sidebar.")) { commands?.step(by: -1, unread: false) }
                .keyboardShortcut(.tab, modifiers: [.control, .shift])
                .disabled(commands == nil || !signedIn)
            Button(tr("Next Unread", comment: "A Conversation menu item: the next conversation with unread messages.")) { commands?.step(by: 1, unread: true) }
                .keyboardShortcut(.downArrow, modifiers: [.command, .option])
                .disabled(commands == nil || !signedIn)
            Button(tr("Previous Unread", comment: "A Conversation menu item: the previous conversation with unread messages.")) { commands?.step(by: -1, unread: true) }
                .keyboardShortcut(.upArrow, modifiers: [.command, .option])
                .disabled(commands == nil || !signedIn)
            Divider()
            Button(tr("Go To…", comment: "A Conversation menu item (Command-K): opens Go To, the search for conversations, people and commands.")) {
                if let commands {
                    commands.goTo(.main)
                } else {
                    openWindow(id: "main")
                    GoToRequest.shared.ask(.main)
                }
            }
            .keyboardShortcut("k")
            .disabled(!signedIn)
            Button(MenuCommand.title("search-messages")) {
                if let commands {
                    commands.run("search-messages")
                } else {
                    openWindow(id: "main")
                    GoToRequest.shared.ask(.messages)
                }
            }
            .menuKey("search-messages")
            .disabled(!signedIn)
            // The open conversation's: its messages, and on a one-to-one the other person's conversations and
            // messages, each opening Go To on that list (docs/palette.md, decision 10).
            Button(MenuCommand.title("search-here")) { commands?.run("search-here") }
                .disabled(!signedIn || commands?.row == nil)
            if let row = commands?.row, row.kind == .oneToOne {
                Button(MenuCommand.title("conversations-with").replacingOccurrences(of: "{name}", with: row.name)) { commands?.run("conversations-with") }
                    .disabled(!signedIn)
                Button(MenuCommand.title("messages-from").replacingOccurrences(of: "{name}", with: row.name)) { commands?.run("messages-from") }
                    .disabled(!signedIn)
            }
            favoritesMenu
            Divider()
            conversationItems
        }
    }

    /// The first nine favourites, ⌘1 to ⌘9, as Messages' pinned conversations.
    private var favoritesMenu: some View {
        let favorites = commands?.favorites ?? []
        return Menu(tr("Favorites", comment: "A Conversation menu submenu: the favourite conversations, Command-1 to Command-9.")) {
            ForEach(Array(favorites.enumerated()), id: \.element.token) { index, row in
                Button(row.name) { commands?.show(row.token) }
                    .keyboardShortcut(KeyEquivalent(Character(String(index + 1))))
            }
            if favorites.isEmpty {
                Button(tr("No Favorites", comment: "The dimmed item of the Favorites submenu while no conversation is a favourite.")) {}.disabled(true)
            }
        }
    }

    @ViewBuilder private var conversationItems: some View {
        let row = commands?.row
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
        Picker(tr("Notifications", comment: "A Conversation menu submenu: which of the conversation's messages notify (All Messages, Mentions Only, Off)."), selection: Binding(get: { row?.notifications ?? .mentionsOnly }, set: { level in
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
        // A federated pair (`vox_core::store::pairs`): which of one's accounts reads the conversation and writes in it.
        let readAs = row.map { AppModel.shared.app.readAsChoices(named: $0.token) } ?? []
        if !readAs.isEmpty {
            Picker(tr("Read and Write As", comment: "A Conversation menu submenu where two of one's accounts take part in the conversation: the account chosen shows it and sends as itself."), selection: Binding(get: { readAs.first(where: \.chosen)?.named ?? "" }, set: { named in
                if AppModel.shared.app.readAs(named: named) { Opening.show(named) }
            })) {
                ForEach(readAs, id: \.named) { choice in
                    Text(choice.name).tag(choice.named)
                }
            }
        }
        Divider()
        // What the details offer (`vox_core::details::Offers`), dimmed where they are not offered, as a menu bar item is
        // never hidden.
        let offers = commands?.details?.offers
        Button(MenuCommand.title("add-people")) { commands?.run("add-people") }
            .disabled(offers?.addPeople != true)
        Button(MenuCommand.title("rename-conversation")) { commands?.run("rename-conversation") }
            .disabled(offers?.edit != true)
        // Where one may write, so the list shows what waits, or "Nothing scheduled" (as Linux's conversation menu).
        Button(MenuCommand.title("scheduled-messages")) { commands?.run("scheduled-messages") }
            .menuKey("scheduled-messages")
            .disabled(row?.here.write.shown != true || commands?.timeline == nil)
        // For moderators, where Talk has them on (`Here.breakoutRooms`); participants have the bar over the room.
        Button(MenuCommand.title("breakout-rooms")) { commands?.run("breakout-rooms") }
            .menuKey("breakout-rooms")
            .disabled(row?.here.breakoutRooms != true || commands?.timeline == nil)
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
        Button(MenuCommand.title("delete-conversation")) { commands?.run("delete-conversation") }
            .disabled(offers?.delete != true)
    }
}

/// A command of the core's table the Mac does not run yet (`MenuCommand.notBuilt`): its title and key, dimmed.
struct NotBuilt: View {
    let name: String

    var body: some View {
        Button(MenuCommand.title(name)) {}
            .menuKey(name)
            .disabled(true)
    }
}

// MARK: Format

/// The Format menu: Talk's Markdown on the composer's selection (`ComposerTextView.format`), enabled while the
/// composer has the focus. As Messages' Format menu, with no Show Fonts, so ⌘T stays Add Reaction.
struct FormatCommands: Commands {
    let composer: ComposerModel?

    var body: some Commands {
        CommandGroup(replacing: .textFormatting) {
            let off = composer?.focused != true
            Button(tr("Bold", comment: "A Format menu item: the selected text in bold.")) { composer?.format(.bold) }.keyboardShortcut("b").disabled(off)
            Button(tr("Italic", comment: "A Format menu item: the selected text in italics.")) { composer?.format(.italic) }.keyboardShortcut("i").disabled(off)
            Button(tr("Strikethrough", comment: "A Format menu item: the selected text struck through.")) { composer?.format(.strikethrough) }.keyboardShortcut("x", modifiers: [.command, .shift]).disabled(off)
            Button(tr("Code", comment: "A Format menu item: the selected text as inline code.")) { composer?.format(.code) }.disabled(off)
            Divider()
            Button(tr("Code Block", comment: "A Format menu item: the selected lines as a block of code.")) { composer?.format(.codeBlock) }.disabled(off)
            Button(tr("Quote", comment: "A Format menu item: the selected lines as a quote.")) { composer?.format(.quote) }.keyboardShortcut("'").disabled(off)
            Button(tr("Bulleted List", comment: "A Format menu item: the selected lines as a bulleted list.")) { composer?.format(.bulletedList) }.disabled(off)
            Button(tr("Numbered List", comment: "A Format menu item: the selected lines as a numbered list.")) { composer?.format(.numberedList) }.disabled(off)
            Divider()
            // No key: ⌘K is Go To (docs/mac-design.md, "Go To").
            Button(tr("Link…", comment: "A Format menu item: makes the selected text a link.")) { composer?.format(.link) }.disabled(off)
        }
    }
}

// MARK: Message

/// The Message menu (docs/mac-design.md, "The message menu"): the focused message's commands, the context menu's in
/// the menu bar. What it offers comes from `TimelineModel.offers(for:)` (the core's `allowed`), as the context menu's
/// and the hover bar's do. Reply and Add Reaction act on the newest message from someone else when no message has the
/// focus, as Messages' do.
struct MessageCommands: Commands {
    let timeline: TimelineModel?
    let composer: ComposerModel?

    var body: some Commands {
        CommandMenu(tr("Message", context: "menu", comment: "The menu bar's Message menu: what acts on the focused message.")) {
            let focused = timeline?.focused
            let message = focused?.message
            let offers = message.flatMap { timeline?.offers(for: $0) }
            let either = message ?? timeline?.newestFromOthers
            let eitherOffers = either.flatMap { timeline?.offers(for: $0) }
            Button(tr("Reply", comment: "The Message menu's item, and a message's action: answer the message.")) { if let either { timeline?.reply(to: either) } }
                .keyboardShortcut("r")
                .disabled(eitherOffers?.reply != true)
            // The focused message's author, in a one-to-one, with the message quoted.
            Button(tr("Reply Privately", comment: "A Message menu item: answer the message's author in a conversation of your own.")) { if let message { timeline?.replyPrivately(message) } }
                .disabled(offers?.replyPrivately != true)
            // The focused message's thread in the thread pane, its field focused.
            Button(tr("Reply in Thread", comment: "A Message menu item: answer the message in its thread.")) { if let message { timeline?.replyInThread(message) } }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(offers?.replyInThread != true)
            Button(tr("Forward…", comment: "A Message menu item: send the message on to another conversation.")) { if let message { timeline?.forwarding = message } }
                .keyboardShortcut("f", modifiers: [.command, .shift])
                .disabled(offers?.forward != true)
            Button(tr("Add Reaction…", comment: "A Message menu item: give the message an emoji.")) { if let either { timeline?.table?.showReactions(for: either.id) } }
                .keyboardShortcut("t")
                .disabled(eitherOffers?.react != true)
            // The system's Translation panel over the focused message, with its text.
            Button(tr("Translate", comment: "A message's menu item, as macOS names it: the system's translation of the message's text.")) { timeline?.table?.showTranslation() }
                .disabled(message?.plain.isEmpty != false)
            Divider()
            Button(tr("Edit", comment: "A Message menu item: change the text of one's message.")) { if let message { timeline?.startEdit(message) } }
                .disabled(offers?.edit != true)
            Button(message?.pinned == true ? tr("Unpin", comment: "A Message menu item: the message no longer kept at the top of the conversation.") : tr("Pin for Everyone", comment: "A Message menu item: keep the message at the top of the conversation for every participant.")) {
                if let message { timeline?.pin(message.id, !message.pinned) }
            }
            .keyboardShortcut("p", modifiers: [.command, .option])
            .disabled(offers?.pin != true)
            Button(tr("Mark Unread from Here", comment: "A Message menu item: this message and those after it count as unread again.")) { if let message { timeline?.markUnread(from: message.id) } }
                .keyboardShortcut("u", modifiers: [.command, .option, .shift])
                .disabled(offers?.markUnread != true)
            Menu(tr("Remind Me", comment: "A Message menu submenu: when a notification brings the message back.")) {
                ForEach(RemindMe.choices(), id: \.title) { choice in
                    Button(choice.title) { if let message { timeline?.remind(message.id, at: choice.date()) } }
                        .disabled(offers?.remind != true)
                }
            }
            Divider()
            fileItems(focused)
            Divider()
            sendLater
            // Where polls may be made (`Here.polls`), as the + menu's Poll….
            Button(MenuCommand.title("new-poll")) { timeline?.creatingPoll = true }
                .menuKey("new-poll")
                .disabled(timeline?.here?.polls != true)
            Button(MenuCommand.title("new-thread")) { timeline?.startingThread = true }
                .menuKey("new-thread")
                .disabled(timeline?.here?.startThread != true)
            Divider()
            pendingItems
            Divider()
            Button(tr("Delete…", comment: "A Message menu item: deletes the message, after asking.")) { if let message { timeline?.table?.confirmDelete(message) } }
                .keyboardShortcut(.delete)
                .disabled(offers?.delete != true)
        }
    }

    /// Quick Look, Open With and Share… on the focused message's first file (the context menu names each file).
    @ViewBuilder private func fileItems(_ focused: (message: MessageView, files: [FileView])?) -> some View {
        let file = focused?.files.first
        Button(tr("Quick Look", comment: "A Message menu item, as Finder names it: a preview of the message's file.")) { if let file, let focused { timeline?.table?.quickLook(file, among: focused.files) } }
            .keyboardShortcut("y")
            .disabled(file == nil)
        Menu(tr("Open With", comment: "A Message menu submenu, as Finder names it: the apps that open the message's file.")) {
            if let file {
                ForEach(TimelineTable.apps(for: file), id: \.url) { app in
                    Button(app.name) { timeline?.table?.open(file, with: app.url) }
                }
            } else {
                Button(tr("No File", comment: "The dimmed item of Open With while the message has no file.")) {}.disabled(true)
            }
        }
        Button(tr("Share…", comment: "A Message menu item, as macOS names it: shares the message's text or files with another app.")) { if let focused { timeline?.table?.share(focused.message, files: focused.files) } }
            .disabled(focused == nil)
    }

    /// Send Later, as the composer's + menu has it: the composer's text at a later time.
    private var sendLater: some View {
        // A menu's own `disabled` does not dim it in the menu bar: its items are dimmed.
        let off = composer?.canSendLater != true
        return Menu(tr("Send Later", comment: "A Message menu submenu: the composer's message sent at a later time.")) {
            Button(tr("In an Hour", comment: "An item of Send Later: the message is sent an hour from now.")) { composer?.sendLater(at: Later.inAnHour()) }.disabled(off)
            Button(Later.words.tomorrow) { composer?.sendLater(at: Later.tomorrowMorning()) }.disabled(off)
            Divider()
            Button(tr("Custom…", comment: "An item of Send Later: choose the date and time.")) { composer?.choosingTime = true }.disabled(off)
        }
    }

    /// A message not sent yet, focused: Retry where it failed, Discard where its outcome is known.
    @ViewBuilder private var pendingItems: some View {
        let pending = timeline?.focusedPending
        let failed = pending.map { if case .failed = $0.state { true } else { false } } ?? false
        Button(tr("Retry", comment: "A Message menu item: sends a message that failed again.")) { if let pending { timeline?.retry(pending.referenceId) } }
            .disabled(!failed)
        Button(tr("Discard", comment: "A Message menu item: drops a message that was not sent.")) { if let pending { timeline?.discard(pending.referenceId) } }
            .disabled(pending?.canDiscard != true)
    }
}

// MARK: Call

/// The Call menu and Window > Show Call, with the table's titles and keys: start or join (with video), mute, the camera,
/// sharing the screen, the hand, reactions, the layout, the Chat inspector, leave, end for everyone, show.
struct CallCommands: Commands {
    @FocusedValue(\.windowCommands) private var window
    private var calls: CallModel { CallModel.shared }

    var body: some Commands {
        CommandMenu(tr("Call", context: "menu", comment: "The menu bar's Call menu.")) {
            let token = window?.row?.token
            let buttons = token.map { AppModel.shared.account.account.callButtons(token: $0, canStart: window?.row?.here.call.usable == true) }
            let joining = buttons == .join
            let usable = buttons == .join || buttons == .start(enabled: true)
            if buttons == .onHold {
                // The open conversation's call is on hold: Resume in Start's place (joining it is Resume, D58).
                Button(callResumeLabel()) { calls.resume() }
            } else {
                Button(MenuCommand.title(joining ? "join-call" : "start-call")) { if let token { calls.begin(token, entry: .start) } }
                    .menuKey("start-call")
                    .disabled(!usable || calls.active)
            }
            Button(MenuCommand.title(joining ? "join-with-video" : "start-video-call")) { if let token { calls.begin(token, entry: .start, video: true) } }
                .menuKey("start-video-call")
                .disabled(!usable || calls.active)
            Divider()
            Button(MenuCommand.title(calls.muted ? "unmute" : "mute")) { calls.setMuted(!calls.muted) }
                .menuKey("mute")
                .disabled(calls.stage != .inCall)
            Button(MenuCommand.title(calls.cameraOn ? "camera-off" : "camera-on")) { Task { await calls.setCamera(!calls.cameraOn) } }
                .menuKey("camera-on")
                .disabled(!calls.active)
            Button(calls.sharing == nil ? MenuCommand.title("share-screen") : tr("Stop Sharing", comment: "A Call menu item while one's screen is shared.")) {
                if calls.sharing == nil { calls.startSharing() } else { calls.stopSharing() }
            }
            .menuKey("share-screen")
            .disabled(calls.stage != .inCall)
            Button(MenuCommand.title(calls.ownHand > 0 ? "lower-hand" : "raise-hand")) { calls.raiseHand(calls.ownHand == 0) }
                .menuKey("raise-hand")
                .disabled(calls.stage != .inCall)
            Menu(tr("Reactions", context: "call", comment: "The Call menu's submenu of the emoji one may send as a reaction in the call.")) {
                ForEach(calls.reactions, id: \.self) { emoji in
                    Button(emoji) { calls.react(emoji) }
                }
            }
            .disabled(calls.stage != .inCall || calls.reactions.isEmpty)
            Divider()
            Toggle(MenuCommand.title("grid-view"), isOn: Binding(get: { calls.layout == .grid }, set: { if $0 { calls.setLayout(.grid) } }))
                .menuKey("grid-view")
                .disabled(calls.stage != .inCall)
            Toggle(MenuCommand.title("speaker-view"), isOn: Binding(get: { calls.layout == .speaker }, set: { if $0 { calls.setLayout(.speaker) } }))
                .menuKey("speaker-view")
                .disabled(calls.stage != .inCall)
            // The call window's Chat inspector, from any window: the call window comes forward to show it.
            Button(MenuCommand.title(calls.chatShown ? "hide-chat" : "show-chat")) { calls.setChatShown(!calls.chatShown) }
                .menuKey("show-chat")
                .disabled(calls.stage != .inCall)
            Divider()
            Button(MenuCommand.title("leave-call")) { calls.hangUp() }
                .menuKey("leave-call")
                .disabled(!calls.active)
            Button(MenuCommand.title("end-call-for-everyone")) { calls.askEndForEveryone() }
                .menuKey("end-call-for-everyone")
                .disabled(calls.stage != .inCall || !calls.canEndForEveryone)
        }
        CommandGroup(before: .windowArrangement) {
            Button(MenuCommand.title("show-call")) { if let token = calls.token { calls.begin(token, entry: .start) } }
                .menuKey("show-call")
                .disabled(!calls.active)
            Divider()
        }
    }
}

// MARK: Help

/// The Help menu: the system's search, then the page of keys, a way to report a problem, Talk's web page and what to
/// paste in a report. The app has no Apple Help Book yet (ROADMAP.md, M3 step 7), so the system's "Vox Nubis Help"
/// item, which would only say help is not available, is replaced.
struct HelpCommands: Commands {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        CommandGroup(replacing: .help) {
            Button(tr("Keyboard Shortcuts", comment: "A Help menu item and the window it opens, which lists the menus' keys.")) { openWindow(id: "shortcuts") }
            Divider()
            Button(tr("Report an Issue…", comment: "A Help menu item: opens the project's issues page.")) {
                if let url = URL(string: model.product.issues) { NSWorkspace.shared.open(url) }
            }
            Button(tr("Open Talk in Browser", comment: "A Help menu item: opens Talk's web app on one's server.")) {
                if let server = model.account.details?.server, let url = URL(string: server.trimmingSlashes + "/apps/spreed") {
                    NSWorkspace.shared.open(url)
                }
            }
            .disabled(model.account.details == nil)
            Button(tr("Copy Troubleshooting Information", comment: "A Help menu item: copies the app's and macOS's versions, for a report.")) { TimelineTable.copy(Troubleshooting.text(model.product)) }
        }
    }
}

/// What a report needs to know of this Mac, with no server or account in it: the app's name and version, and macOS's
/// version and the processor's kind.
enum Troubleshooting {
    static func text(_ product: Product) -> String {
        let system = ProcessInfo.processInfo.operatingSystemVersion
        #if arch(arm64)
        let processor = "Apple silicon"
        #else
        let processor = "Intel"
        #endif
        return "\(product.fullName) \(product.version)\nmacOS \(system.majorVersion).\(system.minorVersion).\(system.patchVersion), \(processor)\n"
    }
}

private extension String {
    var trimmingSlashes: String {
        var text = self
        while text.hasSuffix("/") { text.removeLast() }
        return text
    }
}
