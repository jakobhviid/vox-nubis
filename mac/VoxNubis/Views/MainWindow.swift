import AppKit
import SwiftUI
import VoxCore

/// The main window, signed in (docs/mac-design.md, "The main window"): a `NavigationSplitView` with the conversations
/// in its sidebar and the open conversation in its detail; the toolbar unified with the title, the filter alone over the
/// sidebar (no sidebar button, as Messages has none: View's Show Sidebar and the divider bring it back) and, over the
/// conversation, New Conversation at its leading edge and Threads, the call group and Details at its trailing edge.
/// The buttons whose steps are to come are there but dimmed, so their places are learned.
struct MainWindow: View {
    let account: AccountModel
    @Bindable var list: ConversationList
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings
    @State private var columns = NavigationSplitViewVisibility.automatic
    @State private var leaving: ConversationRow?
    @State private var goTo: GoToModel
    /// The details inspector shows (⌥⌘I, the toolbar's Details), for every conversation opened in the window.
    @SceneStorage("details.shown") private var detailsShown = false
    @FocusState private var searchFocused: Bool
    @FocusState private var sidebarFocused: Bool

    init(account: AccountModel, list: ConversationList) {
        self.account = account
        self.list = list
        _goTo = State(initialValue: GoToModel(account: account))
    }

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            Sidebar(list: list, account: account, leave: { leaving = $0 }, focused: $sidebarFocused) { row in
                goTo.commands = commands
                goTo.run(row, typed: list.filter, filter: list.messageFilter)
            }
                .focusSection()
                // The minimum as the sidebar's own too: the split view alone opened it at 144 points and let it stay
                // there, room for one favourite's tile a row (`FavoritesGrid`).
                .frame(minWidth: 220)
                .navigationSplitViewColumnWidth(min: 220, ideal: 290, max: 400)
                .toolbar(removing: .sidebarToggle)
                .toolbar {
                    // What the list shows, as Messages' filter over its sidebar: alone, as it acts on the list.
                    ToolbarItem(placement: .primaryAction) {
                        SidebarFilter(list: list)
                    }
                }
        } detail: {
            Group {
                if let person = list.writingTo {
                    PersonComposer(person: person, list: list)
                } else {
                    ConversationDetail(row: list.openRow, inOwnWindow: false, account: account.account, detailsShown: $detailsShown,
                                       leave: { leaving = $0 })
                }
            }
            .focusSection()
            // New Conversation over the conversation's leading edge, by the divider, as Messages has it: what it
            // makes fills this side. Here, not in ConversationDetail, so a conversation's own window has none.
            .toolbar {
                ToolbarItem(placement: .navigation) {
                    Button(tr("New Conversation", comment: "The toolbar button that starts a conversation."), systemImage: "square.and.pencil") { list.starting = .people }
                        .disabled(!account.connected)
                        .help(tr("New Conversation (⌘N)", comment: "The tooltip of the toolbar's new conversation button, with its key."))
                }
            }
        }
        .searchable(text: $list.filter, tokens: $list.tokens, placement: .sidebar, prompt: Text(tr("Search", comment: "The sidebar's search field, empty."))) { token in
            Text(token.title)
        }
        .searchFocused($searchFocused)
        .searchSuggestions {
            TokenSuggestions(list: list)
        }
        // Token suggestions and message results once typing rests; the list itself filters as it is typed. Here, not
        // in the suggestions' view, which is not there to ask while it has nothing to show.
        .task(id: "\(list.filter)|\(list.tokens.map(\.id).joined(separator: ","))") {
            if list.filter.trimmingCharacters(in: .whitespaces).count < 2 {
                list.clearMessageHits()
                list.suggestions = []
                return
            }
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            let found = await list.tokenSuggestions(list.filter)
            guard !Task.isCancelled else { return }
            list.suggestions = found.filter { !list.tokens.contains($0) }
            await list.searchPeople()
            guard !Task.isCancelled else { return }
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            await list.searchMessages()
        }
        // Below about 760 points the sidebar hides by itself; View's Show Sidebar (⌃⌘S) brings it back.
        .onGeometryChange(for: Bool.self) { $0.size.width < 760 } action: { narrow in
            columns = narrow ? .detailOnly : .automatic
        }
        .frame(minWidth: 480, minHeight: 480)
        .background(WindowAccessor { window in
            // The only main window: it takes no part in window tabs.
            window.tabbingMode = .disallowed
            // Signed in from the narrow sign-in window: it grows to the main window's own size, once.
            if account.signedInThisRun, window.frame.width < 760, let screen = window.screen?.visibleFrame {
                account.signedInThisRun = false
                let size = CGSize(width: min(980, screen.width), height: min(680, screen.height))
                window.setFrame(CGRect(x: screen.midX - size.width / 2, y: screen.midY - size.height / 2,
                                       width: size.width, height: size.height), display: true, animate: false)
            }
        })
        .onAppear { KeyboardNavigation.start() }
        // What AI agents' tools reach (AgentTools): Settings' opener, and whether the details show.
        .onAppear {
            AgentControl.shared.openSettings = openSettings
            AgentControl.shared.detailsShown = detailsShown
        }
        .onChange(of: detailsShown) { _, shown in AgentControl.shared.detailsShown = shown }
        // Go To, the glass card over the window (⌘K, ⇧⌘K), in place of a sheet.
        .overlay {
            if goTo.showing { GoToCard(model: goTo) }
        }
        .animation(.easeOut(duration: 0.15), value: goTo.showing)
        // Send To, the same card for files dropped on the Dock icon.
        .overlay {
            if SendTo.shared.showing { SendToCard(model: SendTo.shared) }
        }
        .animation(.easeOut(duration: 0.15), value: SendTo.shared.showing)
        .onChange(of: GoToRequest.shared.serial) { _, _ in takeGoToRequest() }
        .onAppear { takeGoToRequest() }
        .background { MessageFieldKey { commands.run("go-to-message-field") } }
        .modifier(LeaveQuestion(leaving: $leaving, list: list))
        .sheet(item: $list.starting) { mode in
            NewConversationAs(list: list, mode: mode)
        }
        .sheet(isPresented: Binding(get: { account.editingStatusMessage }, set: { account.editingStatusMessage = $0 })) {
            StatusMessageSheet(account: account) { account.editingStatusMessage = false }
        }
        .focusedSceneValue(\.windowCommands, commands)
    }

    /// Go To asked for from a window without one (the call window): opened here, the window in front.
    private func takeGoToRequest() {
        guard let mode = GoToRequest.shared.take() else { return }
        goTo.commands = commands
        if goTo.showing { goTo.focusSerial += 1 } else { goTo.open(mode: mode, text: "") }
    }

    /// The sidebar shows: not hidden by the window's width or by the person.
    private var sidebarShows: Bool { columns != .detailOnly }

    private var commands: WindowCommands {
        WindowCommands(
            row: list.openRow, list: list, account: account, canArchive: list.sections.canArchive, ownToken: nil,
            openWindow: { openWindow(value: $0) }, openMain: {}, openSettings: { openSettings() },
            leave: { leaving = $0 },
            detailsShown: detailsShown,
            showDetails: { detailsShown = $0 },
            focus: { area in focus(area) },
            goTo: { mode in
                goTo.commands = self.commands
                if mode == .main { goTo.toggle() } else { goTo.openMessages(term: GoToModel.selectedText()) }
            },
            goToList: { name in
                goTo.commands = self.commands
                goTo.openList(name)
            },
            search: {
                if sidebarShows {
                    goTo.close()
                    searchFocused = true
                } else {
                    goTo.commands = self.commands
                    goTo.openMessages(term: nil)
                }
            })
    }

    /// ⌃1 to ⌃3, ⌘L and Go To's Go to commands.
    private func focus(_ area: WindowArea) {
        switch area {
        case .sidebar:
            if !sidebarShows { columns = .automatic }
            DispatchQueue.main.async { sidebarFocused = true }
        case .messages:
            if let table = list.openToken.flatMap(TimelineModel.find)?.table?.table {
                table.window?.makeFirstResponder(table)
            }
        case .composer:
            list.openToken.flatMap(TimelineModel.find)?.composer.focus()
        case .details:
            if let token = list.openToken { DetailsModel.find(token)?.focusSerial += 1 }
        }
    }
}

/// ⌘L to the message field, as Linux's Ctrl+L: a key of the window's own beside the menu's ⌃3, which shows in View.
struct MessageFieldKey: View {
    let action: () -> Void

    var body: some View {
        Button(tr("Go to Message Field", comment: "A hidden button for Command-L, which goes to the message field."), action: action)
            .keyboardShortcut("l", modifiers: .command)
            .frame(width: 0, height: 0)
            .opacity(0)
            .accessibilityHidden(true)
    }
}

/// The conversation's side: its timeline (`ConversationPane`), its name and header line as the window's title and
/// subtitle, and the toolbar's buttons over it.
struct ConversationDetail: View {
    let row: ConversationRow?
    let inOwnWindow: Bool
    let account: Account
    @Binding var detailsShown: Bool
    let leave: (ConversationRow) -> Void
    /// The Threads popover under the toolbar's button.
    @State private var threadsShown = false

    var body: some View {
        Group {
            if let row {
                OpenConversation(row: row, account: account, detailsShown: $detailsShown, leave: leave)
                    .id(row.token)
                    // The window's title stays for the Window menu and Mission Control; the toolbar shows the
                    // conversation's picture and name in the middle instead, as Messages does.
                    .navigationTitle(row.name)
                    .toolbar(removing: .title)
            } else {
                ContentUnavailableView(tr("No Conversation Open", comment: "The main window's right side while no conversation is chosen."), systemImage: "bubble.left.and.bubble.right",
                                       description: Text(tr("Choose one from the list, or press ⌘K to go to one.", comment: "Under No Conversation Open.")))
                    // No title over nothing: a window is not titled with the app's name (HIG, "Toolbars", titles);
                    // the Window menu keeps the scene's name.
                    .toolbar(removing: .title)
            }
        }
        // Handoff: the conversation in the key window is the current activity, with its Talk link.
        .background(HandoffActivity(row: row))
        .onReceive(NotificationCenter.default.publisher(for: .showThreads)) { note in
            if let row, row.here.threads, note.object as? String == row.token { threadsShown = true }
        }
        // The main window's Threads popover, for AI agents' get_state (AgentTools).
        .onChange(of: threadsShown) { _, shown in if !inOwnWindow { AgentControl.shared.threadsShown = shown } }
        // A conversation window's toolbar has other items than the main window's (no sidebar), so it is its own
        // family: AppKit keeps the toolbars of one identifier alike across windows, and asserts when they differ.
        // Three groups, each its own glass (HIG, "Toolbars", item groupings): Threads; the call, whose two buttons
        // share one glass as neighbours do; and Details at the trailing edge, where inspectors' buttons go. The call
        // stays longest as the window narrows. The flexible space keeps them at the trailing edge when no title is
        // shown.
        .toolbar(id: inOwnWindow ? "conversationWindow" : "conversation") {
            ToolbarItem(id: "title", placement: .principal) {
                if let row {
                    ConversationTitle(row: row) { detailsShown.toggle() }
                }
            }
            .sharedBackgroundVisibility(.hidden)
            ToolbarSpacer(.flexible, placement: .primaryAction)
            ToolbarItem(id: "threads", placement: .primaryAction) {
                // A popover of the recent threads, each opening in the thread pane (step 8). Where the server has no
                // threads it is dimmed, so the toolbar keeps the same items in every window of its kind.
                // New replies in its threads in an accent pill beside the symbol, as the call window's Chat button counts:
                // inside the button, as the toolbar's glass cuts off what lies over its edge.
                // The store's count (`ConversationRow.threadReplies`), there whether the timeline opened first or not.
                let unread = row?.threadReplies ?? 0
                Button { threadsShown.toggle() } label: {
                    Label {
                        Text(tr("Threads", comment: "The conversation's toolbar button that shows its threads, and its tooltip."))
                    } icon: {
                        HStack(spacing: 4) {
                            Image(systemName: "bubble.left.and.text.bubble.right")
                            if unread > 0 {
                                Text(unread > 99 ? "99+" : "\(unread)")
                                    .font(.caption2.bold()).monospacedDigit().foregroundStyle(.white)
                                    .padding(.horizontal, 5).padding(.vertical, 1)
                                    .background(Capsule().fill(Color.accentColor))
                                    .accessibilityHidden(true)
                            }
                        }
                    }
                }
                    .disabled(row?.here.threads != true)
                    .help(tr("Threads", comment: "The conversation's toolbar button that shows its threads, and its tooltip."))
                    .accessibilityValue(unread > 0 ? threadNewRepliesLine(count: unread) : "")
                    .popover(isPresented: $threadsShown, arrowEdge: .bottom) {
                        if let row { threadsPopover(row) }
                    }
            }
            // Over no conversation, Threads and Details have nothing to act on: hidden, as Messages shows neither
            // there, rather than left out, so the toolbar keeps its items (as the call's).
            .hidden(row == nil)
            ToolbarSpacer(.fixed, placement: .primaryAction)
            // Audio calls (step 12's first half); video comes with its second.
            if #available(macOS 26.1, *) {
                callItems.visibilityPriority(.high)
            } else {
                callItems
            }
            ToolbarSpacer(.fixed, placement: .primaryAction)
            ToolbarItem(id: "details", placement: .primaryAction) {
                Button(tr("Details", comment: "The conversation's toolbar button that shows or hides its details."), systemImage: "sidebar.trailing") { detailsShown.toggle() }
                    .disabled(row == nil)
                    .help(detailsShown ? tr("Hide Details (⌥⌘I)", comment: "The tooltip of the details button, with its key.") : tr("Show Details (⌥⌘I)", comment: "The tooltip of the details button, with its key."))
            }
            .hidden(row == nil)
        }
    }

    /// Start Audio Call and Start Video Call, side by side in one glass, as the core's `Here.call` says (DESIGN.md,
    /// "What cannot be done"): hidden where the person can never be in a call here (a read-only conversation, a note to
    /// self, the join permission taken), disabled with why while it is only for now (the lobby, a call one may join
    /// but not start). Hidden rather than left out, so the toolbar keeps the same items in every window of its kind.
    @ToolbarContentBuilder private var callItems: some CustomizableToolbarContent {
        let call = row?.here.call ?? .no
        ToolbarItem(id: "audioCall", placement: .primaryAction) {
            CallButton(title: tr("Start Audio Call", comment: "The conversation's toolbar button that starts a call without the camera."), symbol: "phone", call: call, token: row?.token)
        }
        .hidden(!call.shown)
        ToolbarItem(id: "videoCall", placement: .primaryAction) {
            CallButton(title: tr("Start Video Call", comment: "The conversation's toolbar button that starts a call with the camera."), symbol: "video", call: call, token: row?.token, video: true)
        }
        .hidden(!call.shown)
    }

    private func threadsPopover(_ row: ConversationRow) -> some View {
        ThreadsPopover(model: TimelineModel.find(row.token), token: row.token, account: account, canStart: row.here.startThread, open: { thread in
            threadsShown = false
            TimelineModel.find(row.token)?.showThread(thread.id, title: thread.title)
        }, start: {
            threadsShown = false
            TimelineModel.find(row.token)?.startingThread = true
        })
    }
}

/// The toolbar's middle, as Messages' (docs/mac-design.md, "The toolbar and the title"): the conversation's
/// picture, with a one-to-one's status dot, and just under it, touching it, a glass pill with the name (semibold, a
/// tertiary chevron after it) and, when there is one, the header's line under the name, smaller and secondary (a status
/// message or status, a call that is on). One line is a capsule; two, a rounded rectangle. Both lines are cut at 280
/// points. A click on either shows or hides the details; the line is also VoiceOver's value.
struct ConversationTitle: View {
    let row: ConversationRow
    let action: () -> Void

    static let pictureSize: CGFloat = 40
    /// How much of the pill lies inside the toolbar: the unified toolbar is 52 points, and the item, as tall as the
    /// picture, sits in its middle, so the pill's top 8 points are in it and the rest hangs below (`TitleHang`).
    static let pillInToolbar: CGFloat = 8

    /// The header's line: the account's label with more than one account; a one-to-one's status message or status; a
    /// call that is on.
    static func line(_ row: ConversationRow) -> String {
        var parts: [String] = []
        if !row.accountLabel.isEmpty { parts.append(row.accountLabel) }
        if row.callOnHold {
            parts.append(tr("On hold", comment: "Under the conversation's name in its toolbar, while one's own call in it is on hold (call waiting's Hold & Answer)."))
        } else if row.hasCall {
            parts.append(tr("A call is on", comment: "Under the conversation's name in its toolbar, while its call runs."))
        }
        if row.kind == .oneToOne {
            if let message = row.statusMessage { parts.append(message) } else if let status = row.otherStatus { parts.append(status.words) }
        }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        let line = Self.line(row)
        Button(action: action) {
            VStack(spacing: -2) {
                ConversationPicture(row: row, size: Self.pictureSize)
                    .zIndex(1)
                TitlePill(row: row, line: line)
            }
            .contentShape(.rect)
            // The toolbar is shorter than picture and pill: the item is as tall as the picture, in the toolbar's
            // middle, and the pill hangs below it over the conversation's top, as Messages' does.
            .frame(height: Self.pictureSize, alignment: .top)
        }
        .buttonStyle(.plain)
        .help(tr("Details (⌥⌘I)", comment: "The tooltip of the conversation's name in the toolbar, which shows the details, with its key."))
        .accessibilityLabel(row.name)
        .accessibilityValue(line)
        .accessibilityHint(tr("Shows or hides the details", comment: "What VoiceOver says of the conversation's name in the toolbar."))
    }
}

/// The title's pill: the name, semibold, with a tertiary chevron, and the header's line under it when there is one,
/// smaller and secondary; a capsule for one line, a rounded rectangle for two; as wide as the longer line, to 280
/// points, then cut, as the toolbar would otherwise squeeze it.
struct TitlePill: View {
    let row: ConversationRow
    let line: String

    static let radius: CGFloat = 12

    var body: some View {
        let twoLines = !line.isEmpty
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                Text(row.name).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                Image(systemName: "chevron.right").font(.system(size: 9, weight: .semibold)).foregroundStyle(.tertiary)
            }
            if twoLines {
                Text(line).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, twoLines ? 5 : 5.5)
        .glassEffect(.regular.interactive(), in: twoLines
                     ? AnyShape(RoundedRectangle(cornerRadius: Self.radius, style: .continuous)) : AnyShape(Capsule()))
        .frame(maxWidth: 280)
        .fixedSize()
    }
}

/// Where the toolbar's title hangs below the toolbar (`ConversationTitle`): room at the conversation's top, so the
/// call bar, the pin bar and the first rows sit under the pill, and a click on the pill there shows or hides the
/// details as on the rest of the title, the toolbar taking clicks within its own height only.
struct TitleHang: View {
    let row: ConversationRow
    let action: () -> Void

    var body: some View {
        TitlePill(row: row, line: ConversationTitle.line(row))
            .hidden()
            .overlay { Color.clear.contentShape(.rect).onTapGesture(perform: action) }
            .padding(.top, -ConversationTitle.pillInToolbar)
            .frame(maxWidth: .infinity)
            .accessibilityHidden(true)
    }
}

/// The open conversation with its details: the timeline and composer (`ConversationPane`), the details inspector at
/// the split view's trailing edge, 300 points wide (`DetailsInspector`), and the details' questions and sheets, which
/// the menus reach with the inspector closed too. One per conversation: opening another makes them again.
struct OpenConversation: View {
    let row: ConversationRow
    let account: Account
    @Binding var detailsShown: Bool
    let leave: (ConversationRow) -> Void
    @State private var details: DetailsModel
    /// The timeline, here so the inspector's place can show its thread pane.
    @State private var timeline: TimelineModel
    /// The inspector was opened for the thread pane: closing the thread closes it again.
    @State private var openedForThread = false

    init(row: ConversationRow, account: Account, detailsShown: Binding<Bool>, leave: @escaping (ConversationRow) -> Void) {
        self.row = row
        self.account = account
        _detailsShown = detailsShown
        self.leave = leave
        let isGroup = row.kind != .oneToOne && row.kind != .formerOneToOne && row.kind != .noteToSelf
        let timeline = TimelineModel(token: row.token, name: row.name, isGroup: isGroup, account: account)
        _timeline = State(initialValue: timeline)
        _details = State(initialValue: DetailsModel(token: row.token, account: account, timeline: timeline))
    }

    var body: some View {
        ConversationPane(model: timeline, here: row.here)
            // The title's pill hanging below the toolbar; under it, a call this client is not in: the bar with
            // Join; an archived conversation's bar under that, with Unarchive.
            .safeAreaInset(edge: .top, spacing: 0) {
                VStack(spacing: 0) {
                    TitleHang(row: row) { detailsShown.toggle() }
                    CallBar(row: row)
                    ArchivedBar(row: row)
                }
            }
            // The thread pane takes the inspector's place while a thread is open (docs/mac-design.md, "Threads"),
            // wider than the details, as a conversation of its own.
            .inspector(isPresented: $detailsShown) {
                if let thread = timeline.threadPane {
                    ThreadPane(model: timeline, thread: thread, here: row.here) { closeThread() }
                        .inspectorColumnWidth(min: 300, ideal: 360, max: 520)
                } else {
                    DetailsInspector(model: details, row: row, leave: { leave(row) }, archive: { archived in
                        AppModel.shared.account.list.setArchived(row.token, archived)
                    })
                        .inspectorColumnWidth(min: 300, ideal: 300, max: 300)
                }
            }
            .onChange(of: timeline.threadPane) { _, thread in
                if thread != nil && !detailsShown {
                    openedForThread = true
                    detailsShown = true
                }
            }
            .onChange(of: detailsShown) { _, shown in
                if !shown {
                    timeline.threadPane = nil
                    openedForThread = false
                }
            }
            .modifier(DetailsQuestions(model: details))
            // The store's details changed (here or on another device): a change shown ahead of the server gives way.
            .onChange(of: timeline.details) { _, _ in details.storeChanged() }
            .onAppear { details.registerOpen() }
            .onDisappear { details.unregisterOpen() }
    }

    /// The thread pane's close button: back to the details where they showed, else the inspector closes.
    private func closeThread() {
        timeline.threadPane = nil
        if openedForThread { detailsShown = false }
        openedForThread = false
    }
}

extension Notification.Name {
    /// View > Threads and Go To's Threads: the conversation's window opens its Threads popover (the object is the
    /// conversation's token).
    static let showThreads = Notification.Name("VoxNubisShowThreads")
}

/// A call button in the toolbar. Calls come with step 12, so it stays disabled; where the core says it is only for now
/// (`Offer.notNow`), its tooltip and VoiceOver's hint say why ("You are waiting in the lobby until a moderator opens
/// the conversation.").
/// Leave Conversation…'s question: leaving needs an invitation to come back, so archiving is offered instead where the
/// server archives (as on Linux).
struct LeaveQuestion: ViewModifier {
    @Binding var leaving: ConversationRow?
    let list: ConversationList

    func body(content: Content) -> some View {
        content.alert(tr("Leave {name}?", ["name": leaving?.name ?? tr("Conversation", comment: "A conversation without a name, in the question before leaving it.")], comment: "The question before leaving a conversation. {name} is its name."), isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }),
                      presenting: leaving) { row in
            Button(tr("Leave", comment: "The button that leaves the conversation, in its question."), role: .destructive) { list.leave(row.token) }
            if list.sections.canArchive && !row.archived {
                Button(tr("Archive Instead", comment: "The button in the question before leaving that archives the conversation instead.")) { list.setArchived(row.token, true) }
            }
            // No default button, and Cancel never the default (HIG, "Alerts"): Escape cancels.
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
        } message: { row in
            Text(list.sections.canArchive && !row.archived
                 ? tr("You can only come back if someone adds you, or it is open to join. Archived instead, it stays yours, out of the list.", comment: "Below the question before leaving a conversation.")
                 : tr("You can only come back if someone adds you, or it is open to join.", comment: "Below the question before leaving a conversation."))
        }
    }
}

/// The search field's suggestions as one types: Mail's tokens, From: for people and In: for conversations.
struct TokenSuggestions: View {
    let list: ConversationList

    var body: some View {
        ForEach(list.suggestions) { token in
            Label(token.title, systemImage: token.userId == nil ? "bubble.left" : "person")
                .searchCompletion(token)
        }
    }
}

/// The NSWindow a view is in, for what SwiftUI does not set (tabbing).
struct WindowAccessor: NSViewRepresentable {
    let configure: (NSWindow) -> Void

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        DispatchQueue.main.async { [weak view] in
            if let window = view?.window { configure(window) }
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}

/// Hands over the AppKit view behind a SwiftUI view, as large as it: where something is placed at a control (the emoji
/// palette at the emoji button).
struct ViewGrabber: NSViewRepresentable {
    let take: (NSView) -> Void

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        take(view)
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}
