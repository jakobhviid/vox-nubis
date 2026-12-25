import AppKit
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// The sidebar (docs/mac-design.md, "The sidebar"): a source list, as Messages' own: the favourites as a grid of large
/// round pictures three across, the conversations under them with no header, and Archived (folded by default, its
/// header carrying the badge of what needs the person) as a disclosure; while searching, Go To's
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
    @Environment(\.openSettings) private var openSettings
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
            if account.banner != nil || list.failure != nil || list.archiveNote != nil {
                Section {
                    if let banner = account.banner {
                        ConnectionBanner(banner: banner, retry: account.retry)
                            .selectionDisabled()
                    }
                    if let failure = list.failure {
                        NoticeView(text: failure) { list.failure = nil }
                            .selectionDisabled()
                    }
                    if list.archiveNote != nil {
                        ArchiveNote(change: {
                            UserDefaults.standard.set("general", forKey: SettingsWindow.tabKey)
                            openSettings()
                        }, undo: list.undoArchiveNote) { list.archiveNote = nil }
                            .selectionDisabled()
                    }
                }
            }
            if searching {
                foundSections
                messagesSection
            } else {
                if !sections.favorites.isEmpty {
                    Section {
                        FavoritesGrid(favorites: sections.favorites, list: list, canArchive: sections.canArchive,
                                      openInWindow: { openWindow(value: $0) }, leave: leave)
                            .selectionDisabled()
                            .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 8, trailing: 0))
                    }
                }
                if !sections.conversations.isEmpty || sections.favorites.isEmpty {
                    Section {
                        rows(sections.conversations, searching: searching)
                    }
                }
                if !sections.archived.isEmpty {
                    Section(isExpanded: $archivedExpanded) {
                        rows(sections.archived, searching: searching)
                    } header: {
                        header(tr("Archived", comment: "The sidebar's heading over the archived conversations."), badge: sections.archivedBadge, accent: sections.archivedAttention)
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
            Section(tr("Conversations", comment: "The sidebar's search: the heading over the conversations found.")) {
                rows(conversations, searching: true)
            }
        }
        if !people.isEmpty {
            Section(tr("People", comment: "The sidebar's search: the heading over the people found.")) {
                ForEach(people, id: \.id) { row in
                    GoToRowView(row: row, chosen: false).tag(FoundTag.tag(row))
                }
            }
        }
        if !commands.isEmpty {
            Section(tr("Commands", comment: "The sidebar's search: the heading over the commands and settings found.")) {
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
                .modifier(RowDrop(token: row.token, list: list))
                .swipeActions(edge: .leading, allowsFullSwipe: true) {
                    // As in Mail: a swipe right marks it read or unread.
                    Button(row.unread > 0 ? tr("Read", comment: "A conversation's swipe action: marks it read.") : tr("Unread", comment: "A conversation's swipe action: marks it unread."), systemImage: row.unread > 0 ? "envelope.open" : "envelope.badge") {
                        list.toggleRead(row)
                    }
                    .tint(.blue)
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                    // A swipe left archives it.
                    if list.sections.canArchive {
                        Button(row.archived ? tr("Unarchive", comment: "An archived conversation's action: brings it back to the list.") : tr("Archive", context: "verb", comment: "A conversation's action: moves it out of the list, into Archived."), systemImage: row.archived ? "tray.and.arrow.up" : "archivebox") {
                            list.setArchived(row.token, !row.archived)
                        }
                        .tint(.indigo)
                    }
                }
                // VoiceOver's actions: the swipes are its actions already (Read or Unread, Archive); the menu's others.
                .accessibilityAction(named: row.favorite ? tr("Remove from Favorites", comment: "A VoiceOver action on a favourite conversation.") : tr("Add to Favorites", comment: "A VoiceOver action on a conversation: makes it a favourite.")) { list.setFavorite(row.token, !row.favorite) }
                .accessibilityAction(named: tr("Open in New Window", comment: "A conversation's menu item and VoiceOver action: the conversation in a window of its own.")) { openWindow(value: row.token) }
        }
        .onMove(perform: list.reorderable ? { offsets, destination in list.move(in: rows, from: offsets, to: destination) } : nil)
    }

    private func header(_ title: String, badge: UInt32 = 0, accent: Bool = false) -> some View {
        HStack {
            Text(title)
            Spacer()
            if badge > 0 {
                Badge(text: capsuleText(count: badge, mentioned: false), accent: accent)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(badge == 0 ? title : accent
            ? tr(one: "{title}, {count} needs attention", other: "{title}, {count} need attention", count: Int(badge), ["title": title], comment: "What VoiceOver says of the sidebar's Archived heading when archived conversations mention one or ring. {title} is Archived.")
            : tr(one: "{title}, {count} unread", other: "{title}, {count} unread", count: Int(badge), ["title": title], comment: "What VoiceOver says of the sidebar's Archived heading with unread archived conversations. {title} is Archived."))
        .contextMenu {
            SortPicker(list: list)
        }
    }

    /// The server's messages for the text and tokens, page after page as the last one shows, each opening its
    /// conversation at the message; then "Search messages for", which goes on in Go To's message mode (local matches
    /// first).
    @ViewBuilder private var messagesSection: some View {
        if !nothingFound {
            Section(tr("Messages", context: "heading", comment: "The sidebar's search: the heading over the messages found.")) {
                if let hits = list.messageHits {
                    ForEach(hits, id: \.messageId) { hit in
                        MessageHitRow(hit: hit)
                            .tag(MessageHitTag.tag(hit))
                            .onAppear {
                                // The last hit showing asks the server's next page.
                                if hit.messageId == hits.last?.messageId { Task { await list.moreMessageHits() } }
                            }
                    }
                } else if list.searchingMessages {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.small)
                        Text(tr("Searching messages…", comment: "The sidebar's search, while the server is searched for messages.")).foregroundStyle(.secondary)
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

/// The favourites as Messages shows its pinned conversations: a grid three across of round pictures at 56 points, each
/// name truncated under its picture, a one-to-one's presence dot with its mark at the picture's lower trailing edge,
/// the unread capsule at its upper trailing edge as an app's badge (the accent while it alerts, grey otherwise, never
/// red), and a green handset at its upper leading edge while a call is on. A click opens it, a double click opens it in its own window, a right click has the row's menu, and in the
/// manual order a picture dragged onto another takes its place. ⌘1 to ⌘9 open the first nine (the Conversation menu's
/// Favorites); VoiceOver reads each as the row it was, a button.
struct FavoritesGrid: View {
    let favorites: [ConversationRow]
    let list: ConversationList
    let canArchive: Bool
    let openInWindow: (String) -> Void
    let leave: (ConversationRow) -> Void

    static let pictureSize: CGFloat = 56
    /// The presence dot's share of the picture: 18 points, large enough for its mark (`vox_core::statuses::MARKS_FROM`).
    static let dotShare: CGFloat = 0.32

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 2), count: 3), spacing: 10) {
            ForEach(favorites, id: \.token) { row in
                tile(row)
            }
        }
        .padding(.horizontal, 2)
    }

    private func tile(_ row: ConversationRow) -> some View {
        let chosen = list.selection == row.token
        let time = ConversationRowView.time(row.lastActivity)
        return VStack(spacing: 5) {
            ConversationPicture(row: row, size: Self.pictureSize, dotShare: Self.dotShare)
                .modifier(UnreadOnPicture(row: row))
                .overlay(alignment: .topTrailing) {
                    if row.hasCall {
                        Image(systemName: "phone.circle.fill").font(.system(size: 16)).symbolRenderingMode(.palette)
                            .foregroundStyle(.white, .green)
                    }
                }
            Text(row.name)
                .font(.system(size: 11, weight: chosen ? .semibold : .regular))
                .foregroundStyle(chosen ? Color.white : Color.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
                .padding(.horizontal, 6).padding(.vertical, 1.5)
                .background(Capsule().fill(chosen ? Color.accentColor : .clear))
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 2)
        .contentShape(.rect)
        .onTapGesture(count: 2) { openInWindow(row.token) }
        .onTapGesture { list.selection = row.token }
        .contextMenu {
            RowMenu(row: row, list: list, canArchive: canArchive, openInWindow: openInWindow, leave: leave)
        }
        .modifier(RowDrop(token: row.token, list: list, round: true))
        .draggable(row.token)
        .dropDestination(for: String.self) { tokens, _ in
            guard list.reorderable, let moved = tokens.first, let from = favorites.firstIndex(where: { $0.token == moved }),
                  let to = favorites.firstIndex(where: { $0.token == row.token }), from != to else { return false }
            list.move(in: favorites, from: IndexSet(integer: from), to: from < to ? to + 1 : to)
            return true
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(rowLabel(row: row, time: time)
            + (row.notifications == .off ? ". " + tr("Notifications off", comment: "What VoiceOver says at the end of a conversation's row when its notifications are off.") : ""))
        .accessibilityAddTraits(chosen ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { list.selection = row.token }
        .accessibilityAction(named: tr("Remove from Favorites", comment: "A VoiceOver action on a favourite conversation.")) { list.setFavorite(row.token, false) }
        .accessibilityAction(named: tr("Open in New Window", comment: "A conversation's menu item and VoiceOver action: the conversation in a window of its own.")) { openInWindow(row.token) }
    }
}

/// The first archive's note (Linux's first archive toast): an archived conversation comes back when someone writes,
/// since that archive turned Unarchive on New Messages to All Messages; Change… opens Settings at General, where the
/// setting is, and Undo brings the conversation back (Edit > Undo Archive too).
struct ArchiveNote: View {
    let change: () -> Void
    let undo: () -> Void
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Image(systemName: "archivebox").foregroundStyle(.secondary)
                Text(tr("Archived. It comes back when someone writes.", comment: "The note after the first archive: an archived conversation comes back to the list when a message comes.")).lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button(tr("Close", comment: "The button that closes a notice in the window."), systemImage: "xmark", action: close)
                    .labelStyle(.iconOnly).buttonStyle(.borderless)
                    .help(tr("Close", comment: "The button that closes a notice in the window."))
            }
            HStack(spacing: 8) {
                Button(tr("Change…", comment: "The note after the first archive: opens Settings where the setting is."), action: change)
                Button(tr("Undo", comment: "The note after the first archive: brings the conversation back."), action: undo)
            }
            .controlSize(.small)
            .padding(.leading, 24)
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
        .accessibilityLabel(tr("{title}, {time}: {text}", ["title": hit.title, "time": time, "text": hit.excerpt], comment: "What VoiceOver says of a message found by the sidebar's search. {title} is its conversation, {time} when it was written, {text} its words."))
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
        Button(tr("Open in New Window", comment: "A conversation's menu item and VoiceOver action: the conversation in a window of its own.")) { openInWindow(row.token) }
        Divider()
        Button(row.unread > 0 ? tr("Mark as Read", comment: "A conversation's menu item.") : tr("Mark as Unread", comment: "A conversation's menu item.")) { list.toggleRead(row) }
        Toggle(tr("Favorite", comment: "A conversation's menu item, ticked while it is a favourite."), isOn: Binding(get: { row.favorite }, set: { list.setFavorite(row.token, $0) }))
        Picker(tr("Notifications", comment: "A Conversation menu submenu: which of the conversation's messages notify (All Messages, Mentions Only, Off)."), selection: Binding(get: { row.notifications }, set: { list.setNotifications(row.token, $0) })) {
            Text(tr("All Messages", comment: "A conversation's notifications: for every message, only when one is mentioned, or none.")).tag(Notifications.allMessages)
            Text(tr("Mentions Only", comment: "A conversation's notifications: for every message, only when one is mentioned, or none.")).tag(Notifications.mentionsOnly)
            Text(tr("Off", comment: "A conversation's notifications: for every message, only when one is mentioned, or none.")).tag(Notifications.off)
        }
        Divider()
        Button(tr("Copy Link", comment: "A conversation's menu item: copies its link.")) { list.copyLink(row) }
        Button(tr("Open in Browser", comment: "A conversation's menu item: opens it in Talk's web app.")) { list.openInBrowser(row) }
        if canArchive {
            Divider()
            Button(row.archived ? tr("Unarchive", comment: "An archived conversation's action: brings it back to the list.") : tr("Archive", context: "verb", comment: "A conversation's action: moves it out of the list, into Archived.")) { list.setArchived(row.token, !row.archived) }
        }
        if row.canLeave {
            Divider()
            Button(tr("Leave Conversation…", comment: "A conversation's menu item: leaves it, after asking.")) { leave(row) }
        }
    }
}

/// Sort Conversations By, as radio items (View menu, and a section header's context menu).
struct SortPicker: View {
    @Bindable var list: ConversationList

    var body: some View {
        Picker(tr("Sort Conversations By", comment: "A View menu submenu: the order of the sidebar's conversations."), selection: $list.order) {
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

/// What a conversation's row takes when something is dropped on it (ROADMAP.md, "Drag and drop", cases 2, 8 and 9), as
/// Linux's rows do: a message or a file dragged from a timeline is passed on to this conversation (the message as
/// Forward… sends it, a file shared from the account's files; `Conversation.passOn`, on the core's `forward`), where
/// it went said in passing in the conversation it came from; files, a picture, a link or text from elsewhere open this
/// conversation and go in as a drop on it would (`ComposerModel.drop`: files sent, a link or text into the
/// composer). The row lights up in the accent while a drop is over it.
struct RowDrop: ViewModifier {
    let token: String
    let list: ConversationList
    /// A favourite's round picture rather than a row.
    var round = false
    @State private var targeted = false

    static let types: [UTType] = [TimelineTable.passedType, .fileURL, .url, .png, .tiff, .utf8PlainText, .plainText]

    func body(content: Content) -> some View {
        content
            .background {
                RoundedRectangle(cornerRadius: round ? 14 : 8, style: .continuous)
                    .fill(Color.accentColor.opacity(targeted ? 0.22 : 0))
                    .overlay {
                        RoundedRectangle(cornerRadius: round ? 14 : 8, style: .continuous)
                            .strokeBorder(Color.accentColor, lineWidth: targeted ? 2 : 0)
                    }
                    .padding(round ? -2 : -4)
            }
            .onDrop(of: Self.types, isTargeted: $targeted) { providers in
                RowDropper.take(providers, token: token, list: list)
            }
    }
}

/// Reads a drop on a row, off the drop's own call, and passes it on.
@MainActor
enum RowDropper {
    static func take(_ providers: [NSItemProvider], token: String, list: ConversationList) -> Bool {
        if let passed = providers.first(where: { $0.hasItemConformingToTypeIdentifier(TimelineTable.passedType.identifier) }) {
            _ = passed.loadDataRepresentation(forTypeIdentifier: TimelineTable.passedType.identifier) { data, _ in
                guard let data, let moved = try? JSONDecoder().decode(TimelineTable.Passed.self, from: data) else { return }
                Task { @MainActor in passOn(moved, to: token) }
            }
            return true
        }
        Log.app.info("row drop: \(providers.map { $0.registeredTypeIdentifiers.joined(separator: ",") }.joined(separator: "; "), privacy: .public)")
        Task { @MainActor in
            let board = await pasteboard(of: providers)
            guard board.pasteboardItems?.isEmpty == false else { return }
            list.selection = token
            // The conversation opens in the window; its composer takes the drop once it is there.
            for _ in 0..<60 {
                if let model = TimelineModel.find(token), model.conversation != nil, model.composer.textView != nil {
                    if !model.composer.drop(from: board) {
                        Log.app.info("row drop: the conversation took nothing of it")
                    }
                    return
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
            Log.app.error("row drop: the conversation did not open in time")
        }
        return true
    }

    /// A message or file from another conversation, forwarded here; said in the conversation it came from.
    private static func passOn(_ moved: TimelineTable.Passed, to token: String) {
        guard moved.token != token, let source = TimelineModel.find(moved.token), let conversation = source.conversation else { return }
        Task {
            do {
                let outcome = try await conversation.passOn(id: moved.message, file: moved.file, target: token)
                if let said = outcome.said { source.notice = said }
                if !outcome.problems.isEmpty { source.problem = outcome.problems.joined(separator: "\n") }
                Log.app.info("row drop: passed \(moved.file == nil ? "a message" : "a file", privacy: .public) on")
            } catch {
                source.problem = error.saying(.send)
            }
        }
    }

    /// The drop's items on a pasteboard of the app's own, as the composer reads a drop: files, else a picture without
    /// a file, else a link, else text.
    private static func pasteboard(of providers: [NSItemProvider]) async -> NSPasteboard {
        let board = NSPasteboard(name: NSPasteboard.Name("dev.hviid.VoxNubis.row-drop"))
        board.clearContents()
        var urls: [URL] = []
        var text: String?
        var picture: (Data, NSPasteboard.PasteboardType)?
        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) || provider.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
                if let url = await url(provider) { urls.append(url) }
            } else if let file = await fileInPlace(provider) {
                // Finder hands a file over as its own kind (a picture's as png, a note's as text), kept where it is.
                urls.append(file)
            } else if provider.hasItemConformingToTypeIdentifier(UTType.png.identifier) {
                if let data = await data(provider, .png) { picture = (data, .png) }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.tiff.identifier) {
                if let data = await data(provider, .tiff) { picture = (data, .tiff) }
            } else if provider.canLoadObject(ofClass: NSString.self) {
                text = await string(provider)
            }
        }
        if !urls.isEmpty {
            board.writeObjects(urls as [NSURL])
        } else if let picture {
            board.setData(picture.0, forType: picture.1)
        } else if let text, !text.isEmpty {
            board.setString(text, forType: .string)
        }
        return board
    }

    /// The file itself where a drop offers its content as a file that stays where it is, as Finder does.
    private static func fileInPlace(_ provider: NSItemProvider) async -> URL? {
        // Text dragged out of a document comes as data too, but not as a file kept in place.
        guard let kind = provider.registeredTypeIdentifiers.first(where: { UTType($0)?.conforms(to: .data) == true }) else { return nil }
        return await withCheckedContinuation { continuation in
            _ = provider.loadInPlaceFileRepresentation(forTypeIdentifier: kind) { url, inPlace, _ in
                continuation.resume(returning: inPlace ? url : nil)
            }
        }
    }

    private static func url(_ provider: NSItemProvider) async -> URL? {
        await withCheckedContinuation { continuation in
            _ = provider.loadObject(ofClass: NSURL.self) { object, _ in continuation.resume(returning: (object as? NSURL) as URL?) }
        }
    }

    private static func string(_ provider: NSItemProvider) async -> String? {
        await withCheckedContinuation { continuation in
            _ = provider.loadObject(ofClass: NSString.self) { object, _ in continuation.resume(returning: (object as? NSString) as String?) }
        }
    }

    private static func data(_ provider: NSItemProvider, _ type: UTType) async -> Data? {
        await withCheckedContinuation { continuation in
            _ = provider.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in continuation.resume(returning: data) }
        }
    }
}
