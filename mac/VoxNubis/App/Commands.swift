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
    @AppStorage("sidebar.archivedExpanded") private var archivedExpanded = false
    /// Read so the text size items' dimming follows the size (`TextSize` keeps it here).
    @AppStorage("text.sizeStep") private var sizeStep = 1

    var body: some Commands {
        // The commands live as long as the app: a notification's click opens windows with their action.
        let _ = Notifier.shared.openWindow = openWindow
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
            Button("Save to Downloads") { if let file { timeline?.table?.saveToDownloads(file) } }
                .disabled(file == nil)
            Button("Save As…") { if let file { timeline?.table?.saveAs(file) } }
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
            Button("Copy Link to Message") { if let link { TimelineTable.copy(link) } }
                .keyboardShortcut("c", modifiers: [.command, .option])
                .disabled(link == nil)
        }
        // Edit > Find, as Mail's and Notes': the search of every conversation first (Mail's Mailbox Search), then the
        // conversation's own find bar. The system's Find items (`TextEditingCommands`) are not added: their Find and
        // Replace and Jump to Selection would take ⌥⌘F and ⌘J.
        CommandGroup(replacing: .textEditing) {
            let finding = timeline?.finding
            Menu("Find") {
                // The sidebar's field where it shows; message mode where it does not (the maintainer's decision 6).
                Button("Search All Conversations") {
                    if let commands { commands.search() } else { openWindow(id: "main") }
                }
                .keyboardShortcut("f", modifiers: [.command, .option])
                .disabled(model.account.phase != .signedIn)
                Divider()
                Button(MenuCommand.title("find-in-conversation")) { commands?.run("find-in-conversation") }
                    .menuKey("find-in-conversation")
                    .disabled(timeline == nil)
                Button("Find Next") { finding?.step(1) }
                    .keyboardShortcut("g")
                    .disabled(finding?.canStep != true)
                Button("Find Previous") { finding?.step(-1) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
                    .disabled(finding?.canStep != true)
                Button("Use Selection for Find") {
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
            Button(commands?.detailsShown == true ? "Hide Details" : MenuCommand.title("conversation-details")) {
                commands?.run("conversation-details")
            }
            .menuKey("conversation-details")
            .disabled(commands?.row == nil)
            Divider()
            Picker("Sort Conversations By", selection: Binding(get: { model.account.list.order }, set: { model.account.list.order = $0 })) {
                ForEach(ListOrder.all, id: \.self) { order in
                    Text(order.title).tag(order)
                }
            }
            Toggle("Show Archived", isOn: $archivedExpanded)
            Divider()
            Button(MenuCommand.title("threads")) { commands?.run("threads") }
                .menuKey("threads")
                .disabled(commands?.row?.here.threads != true || commands?.timeline == nil)
            Button("Jump to New Messages") { timeline?.table?.scrollToNewMessages() }
                .keyboardShortcut("j", modifiers: [.command, .shift])
                .disabled(timeline?.hasNewMessagesLine != true)
            Button("Jump to Newest") { timeline?.table?.scrollToBottom() }
                .keyboardShortcut("j")
                .disabled(timeline == nil)
            Divider()
            textSize
            Divider()
        }
    }

    /// Messages' words and keys for the size of the messages' and the composer's text.
    @ViewBuilder private var textSize: some View {
        let _ = sizeStep
        Button("Make Text Bigger") { TextSize.bigger() }
            .keyboardShortcut("+")
            .disabled(!TextSize.canGrow)
        Button("Make Text Normal Size") { TextSize.normalSize() }
            .keyboardShortcut("0", modifiers: [.command, .option])
            .disabled(TextSize.isNormal)
        Button("Make Text Smaller") { TextSize.smaller() }
            .keyboardShortcut("-")
            .disabled(!TextSize.canShrink)
    }

    // MARK: Conversation

    @CommandsBuilder private var conversationMenu: some Commands {
        CommandMenu("Conversation") {
            let signedIn = model.account.phase == .signedIn
            // Messages' keys for moving between conversations, in the sidebar's order (Linux's Alt+Up and Alt+Down).
            Button("Next Conversation") { commands?.step(by: 1, unread: false) }
                .keyboardShortcut(.tab, modifiers: .control)
                .disabled(commands == nil || !signedIn)
            Button("Previous Conversation") { commands?.step(by: -1, unread: false) }
                .keyboardShortcut(.tab, modifiers: [.control, .shift])
                .disabled(commands == nil || !signedIn)
            Button("Next Unread") { commands?.step(by: 1, unread: true) }
                .keyboardShortcut(.downArrow, modifiers: [.command, .option])
                .disabled(commands == nil || !signedIn)
            Button("Previous Unread") { commands?.step(by: -1, unread: true) }
                .keyboardShortcut(.upArrow, modifiers: [.command, .option])
                .disabled(commands == nil || !signedIn)
            Divider()
            Button("Go To…") {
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
            favoritesMenu
            Divider()
            conversationItems
        }
    }

    /// The first nine favourites, ⌘1 to ⌘9, as Messages' pinned conversations.
    private var favoritesMenu: some View {
        let favorites = commands?.favorites ?? []
        return Menu("Favorites") {
            ForEach(Array(favorites.enumerated()), id: \.element.token) { index, row in
                Button(row.name) { commands?.show(row.token) }
                    .keyboardShortcut(KeyEquivalent(Character(String(index + 1))))
            }
            if favorites.isEmpty {
                Button("No Favorites") {}.disabled(true)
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
            Button("Bold") { composer?.format(.bold) }.keyboardShortcut("b").disabled(off)
            Button("Italic") { composer?.format(.italic) }.keyboardShortcut("i").disabled(off)
            Button("Strikethrough") { composer?.format(.strikethrough) }.keyboardShortcut("x", modifiers: [.command, .shift]).disabled(off)
            Button("Code") { composer?.format(.code) }.disabled(off)
            Divider()
            Button("Code Block") { composer?.format(.codeBlock) }.disabled(off)
            Button("Quote") { composer?.format(.quote) }.keyboardShortcut("'").disabled(off)
            Button("Bulleted List") { composer?.format(.bulletedList) }.disabled(off)
            Button("Numbered List") { composer?.format(.numberedList) }.disabled(off)
            Divider()
            // No key: ⌘K is Go To (docs/mac-design.md, "Why these keys").
            Button("Link…") { composer?.format(.link) }.disabled(off)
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
        CommandMenu("Message") {
            let focused = timeline?.focused
            let message = focused?.message
            let offers = message.flatMap { timeline?.offers(for: $0) }
            let either = message ?? timeline?.newestFromOthers
            let eitherOffers = either.flatMap { timeline?.offers(for: $0) }
            Button("Reply") { if let either { timeline?.reply(to: either) } }
                .keyboardShortcut("r")
                .disabled(eitherOffers?.reply != true)
            // The focused message's author, in a one-to-one, with the message quoted.
            Button("Reply Privately") { if let message { timeline?.replyPrivately(message) } }
                .disabled(offers?.replyPrivately != true)
            // The focused message's thread in the thread pane, its field focused.
            Button("Reply in Thread") { if let message { timeline?.replyInThread(message) } }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(offers?.replyInThread != true)
            Button("Forward…") { if let message { timeline?.forwarding = message } }
                .keyboardShortcut("f", modifiers: [.command, .shift])
                .disabled(offers?.forward != true)
            Button("Add Reaction…") { if let either { timeline?.table?.showReactions(for: either.id) } }
                .keyboardShortcut("t")
                .disabled(eitherOffers?.react != true)
            Divider()
            Button("Edit") { if let message { timeline?.startEdit(message) } }
                .disabled(offers?.edit != true)
            Button(message?.pinned == true ? "Unpin" : "Pin for Everyone") {
                if let message { timeline?.pin(message.id, !message.pinned) }
            }
            .keyboardShortcut("p", modifiers: [.command, .option])
            .disabled(offers?.pin != true)
            Button("Mark Unread from Here") { if let message { timeline?.markUnread(from: message.id) } }
                .keyboardShortcut("u", modifiers: [.command, .option, .shift])
                .disabled(offers?.markUnread != true)
            Menu("Remind Me") {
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
            Button("Delete…") { if let message { timeline?.table?.confirmDelete(message) } }
                .keyboardShortcut(.delete)
                .disabled(offers?.delete != true)
        }
    }

    /// Quick Look, Open With and Share… on the focused message's first file (the context menu names each file).
    @ViewBuilder private func fileItems(_ focused: (message: MessageView, files: [FileView])?) -> some View {
        let file = focused?.files.first
        Button("Quick Look") { if let file, let focused { timeline?.table?.quickLook(file, among: focused.files) } }
            .keyboardShortcut("y")
            .disabled(file == nil)
        Menu("Open With") {
            if let file {
                ForEach(TimelineTable.apps(for: file), id: \.url) { app in
                    Button(app.name) { timeline?.table?.open(file, with: app.url) }
                }
            } else {
                Button("No File") {}.disabled(true)
            }
        }
        Button("Share…") { if let focused { timeline?.table?.share(focused.message, files: focused.files) } }
            .disabled(focused == nil)
    }

    /// Send Later, as the composer's + menu has it: the composer's text at a later time.
    private var sendLater: some View {
        // A menu's own `disabled` does not dim it in the menu bar: its items are dimmed.
        let off = composer?.canSendLater != true
        return Menu("Send Later") {
            Button("In an Hour") { composer?.sendLater(at: Later.inAnHour()) }.disabled(off)
            Button(Later.words.tomorrow) { composer?.sendLater(at: Later.tomorrowMorning()) }.disabled(off)
            Divider()
            Button("Custom…") { composer?.choosingTime = true }.disabled(off)
        }
    }

    /// A message not sent yet, focused: Retry where it failed, Discard where its outcome is known.
    @ViewBuilder private var pendingItems: some View {
        let pending = timeline?.focusedPending
        let failed = pending.map { if case .failed = $0.state { true } else { false } } ?? false
        Button("Retry") { if let pending { timeline?.retry(pending.referenceId) } }
            .disabled(!failed)
        Button("Discard") { if let pending { timeline?.discard(pending.referenceId) } }
            .disabled(pending?.canDiscard != true)
    }
}

// MARK: Call

/// The Call menu and Window > Show Call, with the table's titles and keys: start or join (with video), mute, the camera,
/// sharing the screen, the hand, the layout, leave, end for everyone, show.
struct CallCommands: Commands {
    @FocusedValue(\.windowCommands) private var window
    private var calls: CallModel { CallModel.shared }

    var body: some Commands {
        CommandMenu("Call") {
            let token = window?.row?.token
            let buttons = token.map { AppModel.shared.account.account.callButtons(token: $0, canStart: window?.row?.here.call.usable == true) }
            let joining = buttons == .join
            let usable = buttons == .join || buttons == .start(enabled: true)
            Button(MenuCommand.title(joining ? "join-call" : "start-call")) { if let token { calls.begin(token, entry: .start) } }
                .menuKey("start-call")
                .disabled(!usable || calls.active)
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
            Button(calls.sharing == nil ? MenuCommand.title("share-screen") : "Stop Sharing") {
                if calls.sharing == nil { calls.startSharing() } else { calls.stopSharing() }
            }
            .menuKey("share-screen")
            .disabled(calls.stage != .inCall)
            Button(MenuCommand.title(calls.ownHand > 0 ? "lower-hand" : "raise-hand")) { calls.raiseHand(calls.ownHand == 0) }
                .menuKey("raise-hand")
                .disabled(calls.stage != .inCall)
            Divider()
            Toggle(MenuCommand.title("grid-view"), isOn: Binding(get: { calls.layout == .grid }, set: { if $0 { calls.setLayout(.grid) } }))
                .menuKey("grid-view")
                .disabled(calls.stage != .inCall)
            Toggle(MenuCommand.title("speaker-view"), isOn: Binding(get: { calls.layout == .speaker }, set: { if $0 { calls.setLayout(.speaker) } }))
                .menuKey("speaker-view")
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
            Button("Keyboard Shortcuts") { openWindow(id: "shortcuts") }
            Divider()
            Button("Report an Issue…") {
                if let url = URL(string: model.product.issues) { NSWorkspace.shared.open(url) }
            }
            Button("Open Talk in Browser") {
                if let server = model.account.details?.server, let url = URL(string: server.trimmingSlashes + "/apps/spreed") {
                    NSWorkspace.shared.open(url)
                }
            }
            .disabled(model.account.details == nil)
            Button("Copy Troubleshooting Information") { TimelineTable.copy(Troubleshooting.text(model.product)) }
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
