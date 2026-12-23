import AppKit
import SwiftUI
import VoxCore

/// The main window, signed in (docs/mac-design.md, "The main window"): a `NavigationSplitView` with the conversations
/// in its sidebar and the open conversation in its detail; the toolbar unified with the title, New Conversation over
/// the sidebar and, over the conversation, Threads, the call group and Details. The buttons whose steps are to come
/// are there but dimmed, so their places are learned.
struct MainWindow: View {
    let account: AccountModel
    @Bindable var list: ConversationList
    @Environment(\.openWindow) private var openWindow
    @State private var columns = NavigationSplitViewVisibility.automatic
    @State private var goingTo = false
    @State private var leaving: ConversationRow?
    @FocusState private var searchFocused: Bool

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            Sidebar(list: list, account: account, leave: { leaving = $0 })
                .navigationSplitViewColumnWidth(min: 220, ideal: 290, max: 400)
                .toolbar {
                    ToolbarItem(placement: .primaryAction) {
                        // New Conversation comes with the people picker (step 8).
                        Button("New Conversation", systemImage: "square.and.pencil") {}
                            .disabled(true)
                            .help("New Conversation")
                    }
                }
        } detail: {
            ConversationDetail(row: list.openRow, inOwnWindow: false, account: account.account)
        }
        .searchable(text: $list.filter, tokens: $list.tokens, placement: .sidebar, prompt: Text("Search")) { token in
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
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            await list.searchMessages()
        }
        // Below about 760 points the sidebar hides by itself; the sidebar button brings it back.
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
        .sheet(isPresented: $goingTo) {
            GoToConversation(list: list, open: { token in
                goingTo = false
                list.selectionChanged(to: token, byKeyboard: false) { openWindow(value: $0) }
            }, cancel: { goingTo = false })
        }
        .modifier(LeaveQuestion(leaving: $leaving, list: list))
        .focusedSceneValue(\.conversationActions, ConversationActions(
            row: list.openRow, list: list, canArchive: list.sections.canArchive,
            goTo: { goingTo = true },
            leave: { leaving = $0 },
            search: { columns = .automatic; searchFocused = true }))
    }
}

/// The conversation's side: its timeline (`ConversationPane`), its name and header line as the window's title and
/// subtitle, and the toolbar's buttons over it.
struct ConversationDetail: View {
    let row: ConversationRow?
    let inOwnWindow: Bool
    let account: Account

    var body: some View {
        Group {
            if let row {
                ConversationPane(row: row, account: account)
                    .id(row.token)
                    .navigationTitle(row.name)
                    .navigationSubtitle(subtitle(row))
            } else {
                ContentUnavailableView("No Conversation Open", systemImage: "bubble.left.and.bubble.right",
                                       description: Text("Choose one from the list, or press ⌘K to go to one."))
                    // No title over nothing: a window is not titled with the app's name (HIG, "Toolbars", titles);
                    // the Window menu keeps the scene's name.
                    .toolbar(removing: .title)
            }
        }
        // A conversation window's toolbar has other items than the main window's (no sidebar), so it is its own
        // family: AppKit keeps the toolbars of one identifier alike across windows, and asserts when they differ.
        // Three groups, each its own glass (HIG, "Toolbars", item groupings): Threads; the call, whose two buttons
        // share one glass as neighbours do; and Details at the trailing edge, where inspectors' buttons go. The call
        // stays longest as the window narrows. The flexible space keeps them at the trailing edge when no title is
        // shown.
        .toolbar(id: inOwnWindow ? "conversationWindow" : "conversation") {
            ToolbarSpacer(.flexible, placement: .primaryAction)
            ToolbarItem(id: "threads", placement: .primaryAction) {
                // A popover of the recent threads, with the timeline's threads (step 5).
                Button("Threads", systemImage: "bubble.left.and.text.bubble.right") {}
                    .disabled(true).help("Threads")
            }
            ToolbarSpacer(.fixed, placement: .primaryAction)
            // Calling comes with step 12.
            if #available(macOS 26.1, *) {
                callItems.visibilityPriority(.high)
            } else {
                callItems
            }
            ToolbarSpacer(.fixed, placement: .primaryAction)
            ToolbarItem(id: "details", placement: .primaryAction) {
                // The details inspector comes with step 8.
                Button("Details", systemImage: "sidebar.trailing") {}
                    .disabled(true).help("Show Details (⌥⌘I)")
            }
        }
    }

    /// Start Audio Call and Start Video Call, side by side in one glass.
    @ToolbarContentBuilder private var callItems: some CustomizableToolbarContent {
        ToolbarItem(id: "audioCall", placement: .primaryAction) {
            Button("Start Audio Call", systemImage: "phone") {}.help("Start Audio Call").disabled(true)
        }
        ToolbarItem(id: "videoCall", placement: .primaryAction) {
            Button("Start Video Call", systemImage: "video") {}.help("Start Video Call").disabled(true)
        }
    }

    /// The header's line: a one-to-one's status message or status; a call that is on.
    private func subtitle(_ row: ConversationRow) -> String {
        var parts: [String] = []
        if row.hasCall { parts.append("A call is on") }
        if row.kind == .oneToOne {
            if let message = row.statusMessage { parts.append(message) } else if let status = row.otherStatus { parts.append(status.words) }
        }
        return parts.joined(separator: " · ")
    }
}

/// Leave Conversation…'s question: leaving needs an invitation to come back, so archiving is offered instead where the
/// server archives (as on Linux).
struct LeaveQuestion: ViewModifier {
    @Binding var leaving: ConversationRow?
    let list: ConversationList

    func body(content: Content) -> some View {
        content.alert("Leave \(leaving?.name ?? "Conversation")?", isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }),
                      presenting: leaving) { row in
            Button("Leave", role: .destructive) { list.leave(row.token) }
            if list.sections.canArchive && !row.archived {
                Button("Archive Instead") { list.setArchived(row.token, true) }
            }
            // No default button, and Cancel never the default (HIG, "Alerts"): Escape cancels.
            Button("Cancel", role: .cancel) {}
        } message: { row in
            Text(list.sections.canArchive && !row.archived
                 ? "You can only come back if someone adds you, or it is open to join. Archived instead, it stays yours, out of the list."
                 : "You can only come back if someone adds you, or it is open to join.")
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
