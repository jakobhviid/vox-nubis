import AppKit
import SwiftUI
import VoxCore

/// The sidebar (docs/mac-design.md, "The sidebar"): a source list with Favorites, Conversations and Archived (folded
/// by default, its header carrying the badge of what needs the person), each a disclosure; while searching, Go To's
/// rows for the text (docs/palette.md, decision 7: the card's engine, its results in the sidebar's own sections:
/// Conversations, People, Commands) and, once typing rests, a Messages section with the server's matches, ending in
/// "Search messages for", which opens Go To's message mode. The connection's banner and a notice sit at its top, under
/// the search field, as the list's first rows, and the account at its foot.
struct Sidebar: View {
    @Bindable var list: ConversationList
    let account: AccountModel
    /// Asks before leaving a conversation (the window's alert).
    let leave: (ConversationRow) -> Void
    /// ⌃1 and Go To's Go to Sidebar put the focus in the list.
    var focused: FocusState<Bool>.Binding
    /// One of Go To's rows chosen while searching (a person, a command, "Search messages for").
    let activate: (PaletteRow) -> Void

    @Environment(\.openWindow) private var openWindow
    @AppStorage("sidebar.favoritesExpanded") private var favoritesExpanded = true
    @AppStorage("sidebar.conversationsExpanded") private var conversationsExpanded = true
    @AppStorage("sidebar.archivedExpanded") private var archivedExpanded = false

    var body: some View {
        let sections = list.sections
        let searching = !list.filter.isEmpty
        VStack(spacing: 0) {
            conversations(sections, searching: searching)
            Divider()
            AccountFoot(account: account)
        }
    }

    private func conversations(_ sections: ConversationSections, searching: Bool) -> some View {
        ScrollViewReader { proxy in
            rowList(sections, searching: searching, proxy: proxy)
        }
    }

    private func rowList(_ sections: ConversationSections, searching: Bool, proxy: ScrollViewProxy) -> some View {
        List(selection: $list.selection) {
            // The connection's banner and a failure's notice: rows of the source list, not boxes of a colour of
            // their own over it (docs/mac-design.md, "macOS 27's look").
            if account.banner != nil || list.failure != nil {
                Section {
                    if let banner = account.banner {
                        ConnectionBanner(banner: banner, retry: account.retry)
                            .selectionDisabled()
                    }
                    if let failure = list.failure {
                        NoticeView(text: failure) { list.failure = nil }
                            .selectionDisabled()
                    }
                }
            }
            if searching {
                foundSections
                messagesSection
            } else {
                if !sections.favorites.isEmpty {
                    Section(isExpanded: $favoritesExpanded) {
                        rows(sections.favorites, searching: searching)
                    } header: {
                        header("Favorites")
                    }
                }
                if !sections.conversations.isEmpty || sections.favorites.isEmpty {
                    Section(isExpanded: $conversationsExpanded) {
                        rows(sections.conversations, searching: searching)
                    } header: {
                        header("Conversations")
                    }
                }
                if !sections.archived.isEmpty {
                    Section(isExpanded: $archivedExpanded) {
                        rows(sections.archived, searching: searching)
                    } header: {
                        header("Archived", badge: sections.archivedBadge, accent: sections.archivedAttention)
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .focused(focused)
        .contextMenu(forSelectionType: String.self) { tags in
            if let token = tags.first, let row = list.row(token) {
                RowMenu(row: row, list: list, canArchive: sections.canArchive, openInWindow: { openWindow(value: $0) }, leave: leave)
            }
        } primaryAction: { tags in
            if let tag = tags.first, let found = list.foundRow(tag) {
                choose(found)
                return
            }
            // A double click (or Return) opens the conversation in its own window, as Mail opens a message.
            if let token = tags.first.map({ MessageHitTag($0)?.token ?? $0 }) {
                openWindow(value: token)
            }
        }
        .onContinuousHover { phase in
            switch phase {
            case .active: list.pointerMovedInList()
            case .ended: list.pointerLeftList()
            }
        }
        .onChange(of: list.selection) { _, tag in
            // Go To's other rows: a click chooses one; the keyboard only moves onto it (Return chooses).
            if let tag, let found = list.foundRow(tag) {
                if !KeyboardNavigation.justMoved { choose(found) }
                return
            }
            if searching, !KeyboardNavigation.justMoved, let tag, let found = list.foundConversation(tag) {
                list.pickedFound(found)
            }
            // A conversation chosen elsewhere (Go to Conversation, a window) shows its row: its folded section opens.
            if let tag, let row = list.row(tag) {
                if row.archived && !searching { archivedExpanded = true }
                else if row.favorite { favoritesExpanded = true }
                else if !row.archived { conversationsExpanded = true }
                // Once the section is open, the row scrolls into view (a visible row stays where it is).
                DispatchQueue.main.async { proxy.scrollTo(tag) }
            }
            list.selectionChanged(to: tag, byKeyboard: KeyboardNavigation.justMoved) { openWindow(value: $0) }
        }
        .overlay {
            if searching && nothingFound {
                ContentUnavailableView.search(text: list.filter)
            }
        }
    }

    /// Searched, and neither Go To's rows nor the server's messages have anything.
    private var nothingFound: Bool {
        list.found.allSatisfy { $0.kind == .searchMessages } && list.messageHits?.isEmpty == true && !list.searchingMessages
    }

    private func choose(_ row: PaletteRow) {
        list.pickedFound(row)
        list.selection = list.openToken
        activate(row)
    }

    /// Go To's rows for the text, in the sidebar's sections, each in the engine's order: conversations (with their
    /// menus and swipes, archived ones marked), people with no one-to-one, then commands.
    @ViewBuilder private var foundSections: some View {
        let conversations = list.found.compactMap { found in
            found.kind == .conversation ? found.conversation.map { row in list.allRows.first { $0.token == row.token } ?? row } : nil
        }
        let people = list.found.filter { $0.kind == .person }
        let commands = list.found.filter { $0.kind == .command || $0.kind == .setting }
        if !conversations.isEmpty {
            Section("Conversations") {
                rows(conversations, searching: true)
            }
        }
        if !people.isEmpty {
            Section("People") {
                ForEach(people, id: \.id) { row in
                    GoToRowView(row: row, chosen: false).tag(FoundTag.tag(row))
                }
            }
        }
        if !commands.isEmpty {
            Section("Commands") {
                ForEach(commands, id: \.id) { row in
                    GoToRowView(row: row, chosen: false).tag(FoundTag.tag(row))
                }
            }
        }
    }

    @ViewBuilder
    private func rows(_ rows: [ConversationRow], searching: Bool) -> some View {
        ForEach(rows, id: \.token) { row in
            ConversationRowView(row: row, showArchived: searching && row.archived, selected: list.selection == row.token)
                .tag(row.token)
                .swipeActions(edge: .leading, allowsFullSwipe: true) {
                    // As in Mail: a swipe right marks it read or unread.
                    Button(row.unread > 0 ? "Read" : "Unread", systemImage: row.unread > 0 ? "envelope.open" : "envelope.badge") {
                        list.toggleRead(row)
                    }
                    .tint(.blue)
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                    // A swipe left archives it.
                    if list.sections.canArchive {
                        Button(row.archived ? "Unarchive" : "Archive", systemImage: row.archived ? "tray.and.arrow.up" : "archivebox") {
                            list.setArchived(row.token, !row.archived)
                        }
                        .tint(.indigo)
                    }
                }
                // VoiceOver's actions: the swipes are its actions already (Read or Unread, Archive); the menu's others.
                .accessibilityAction(named: row.favorite ? "Remove from Favorites" : "Add to Favorites") { list.setFavorite(row.token, !row.favorite) }
                .accessibilityAction(named: "Open in New Window") { openWindow(value: row.token) }
        }
        .onMove(perform: list.reorderable ? { offsets, destination in list.move(in: rows, from: offsets, to: destination) } : nil)
    }

    private func header(_ title: String, badge: UInt32 = 0, accent: Bool = false) -> some View {
        HStack {
            Text(title)
            Spacer()
            if badge > 0 {
                Badge(count: badge, accent: accent)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(badge > 0 ? "\(title), \(badge) \(accent ? "need attention" : "unread")" : title)
        .contextMenu {
            SortPicker(list: list)
        }
    }

    /// The server's messages for the text and tokens, then "Search messages for", which goes on in Go To's message
    /// mode (local matches first, page after page).
    @ViewBuilder private var messagesSection: some View {
        if !nothingFound {
            Section("Messages") {
                if let hits = list.messageHits {
                    ForEach(hits, id: \.messageId) { hit in
                        MessageHitRow(hit: hit)
                            .tag(MessageHitTag.tag(hit))
                    }
                } else if list.searchingMessages {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.small)
                        Text("Searching messages…").foregroundStyle(.secondary)
                    }
                    .selectionDisabled()
                }
                if let more = list.found.last(where: { $0.kind == .searchMessages }) {
                    GoToRowView(row: more, chosen: false).tag(FoundTag.tag(more))
                }
            }
        }
    }
}

/// A message the search found: its conversation, author and time, and the text around the match.
struct MessageHitRow: View {
    let hit: MessageHit

    var body: some View {
        let time = ConversationRowView.time(hit.timestamp)
        VStack(alignment: .leading, spacing: 1) {
            HStack(alignment: .firstTextBaseline) {
                Text(hit.title).fontWeight(.medium).lineLimit(1)
                Spacer(minLength: 4)
                Text(time).font(.caption).foregroundStyle(.secondary)
            }
            Text(hit.excerpt).font(.callout).foregroundStyle(.secondary).lineLimit(2)
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(hit.title), \(time): \(hit.excerpt)")
    }
}

/// The row menu (docs/mac-design.md, "The sidebar"), for a right click, a Control-click, or the Conversation menu
/// for the open one: Open in New Window; Mark as Read or Unread; Favorite (a check); Notifications; Copy Link and
/// Open in Browser; Archive or Unarchive; Leave Conversation…, which asks first.
struct RowMenu: View {
    let row: ConversationRow
    let list: ConversationList
    let canArchive: Bool
    let openInWindow: (String) -> Void
    let leave: (ConversationRow) -> Void

    var body: some View {
        Button("Open in New Window") { openInWindow(row.token) }
        Divider()
        Button(row.unread > 0 ? "Mark as Read" : "Mark as Unread") { list.toggleRead(row) }
        Toggle("Favorite", isOn: Binding(get: { row.favorite }, set: { list.setFavorite(row.token, $0) }))
        Picker("Notifications", selection: Binding(get: { row.notifications }, set: { list.setNotifications(row.token, $0) })) {
            Text("All Messages").tag(Notifications.allMessages)
            Text("Mentions Only").tag(Notifications.mentionsOnly)
            Text("Off").tag(Notifications.off)
        }
        Divider()
        Button("Copy Link") { list.copyLink(row) }
        Button("Open in Browser") { list.openInBrowser(row) }
        if canArchive {
            Divider()
            Button(row.archived ? "Unarchive" : "Archive") { list.setArchived(row.token, !row.archived) }
        }
        if row.canLeave {
            Divider()
            Button("Leave Conversation…") { leave(row) }
        }
    }
}

/// Sort Conversations By, as radio items (View menu, and a section header's context menu).
struct SortPicker: View {
    @Bindable var list: ConversationList

    var body: some View {
        Picker("Sort Conversations By", selection: $list.order) {
            ForEach(ListOrder.all, id: \.self) { order in
                Text(order.title).tag(order)
            }
        }
    }
}

/// Whether the keyboard just moved a selection (the arrow keys, Page Up and Down, Home and End), as the list's
/// selection changes after the key's event is handled: a local monitor notes when such a key went down.
@MainActor
enum KeyboardNavigation {
    private static var last = Date.distantPast
    private static var monitor: Any?

    /// The arrows, Page Up and Down, Home and End.
    private static let keys: Set<UInt16> = [123, 124, 125, 126, 115, 116, 119, 121]

    static var justMoved: Bool { Date().timeIntervalSince(last) < 0.5 }

    static func start() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            if keys.contains(event.keyCode) {
                MainActor.assumeIsolated { last = Date() }
            }
            return event
        }
    }
}
