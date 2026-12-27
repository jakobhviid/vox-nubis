import AppKit
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// The sidebar (docs/mac-design.md, "The sidebar"): a source list, as Messages' own: the favourites as a grid of large
/// round pictures three across and the conversations under them with no header; or, chosen with the filter at its top
/// (`SidebarFilter`, View's All Conversations, Unread, Mentions, Favorites and Archived, as Messages filters its list),
/// the filter's conversations alone as rows, under its title with Show All; while searching, every conversation, Go To's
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

    var body: some View {
        let sections = list.sections
        let searching = !list.filter.isEmpty
        VStack(spacing: 0) {
            conversations(sections, searching: searching)
            Divider()
            AccountFoot(account: account)
        }
    }

    private func conversations(_ sections: ListSections, searching: Bool) -> some View {
        ScrollViewReader { proxy in
            rowList(sections, searching: searching, proxy: proxy)
        }
    }

    private func rowList(_ sections: ListSections, searching: Bool, proxy: ScrollViewProxy) -> some View {
        List(selection: $list.selection) {
            // The connection's banner and a failure's notice: rows of the source list, not boxes of a colour of
            // their own over it (docs/mac-design.md, "macOS 27's look").
            if account.banner != nil || list.failure != nil || account.unarchiveNote != nil || AppModel.shared.givenNote != nil {
                Section {
                    if let banner = account.banner {
                        ConnectionBanner(banner: banner, retry: account.retry)
                            .selectionDisabled()
                    }
                    if let failure = list.failure {
                        NoticeView(text: failure) { list.failure = nil }
                            .selectionDisabled()
                    }
                    if let given = AppModel.shared.givenNote {
                        GivenNote(text: given.text, undo: { AppModel.shared.undoGiven() }) { AppModel.shared.givenNote = nil }
                            .selectionDisabled()
                    }
                    if let note = account.unarchiveNote {
                        UnarchiveNote(asking: note == .ask, change: {
                            account.unarchiveNote = nil
                            UserDefaults.standard.set("general", forKey: SettingsWindow.tabKey)
                            openSettings()
                        }, choose: { choice in
                            account.unarchiveNote = nil
                            SettingsModel.shared.showTalk { $0.unarchive = choice }
                            SettingsModel.shared.setUnarchive(choice)
                        }) { account.unarchiveNote = nil }
                            .selectionDisabled()
                    }
                }
            }
            if searching {
                foundSections
                messagesSection
            } else if list.show != .all {
                // A filter: its rows alone, favourites as rows, under a title that says which, with the way back.
                Section {
                    rows(list.shownRows, searching: false)
                } header: {
                    FilterTitle(list: list)
                }
            } else {
                // One account's conversations alone, or a Focus filter's accounts': their names over them, with
                // Show All.
                if list.shownAccounts != nil {
                    Section {} header: { FilterTitle(list: list) }
                }
                if !sections.favorites.isEmpty {
                    Section {
                        FavoritesGrid(favorites: sections.favorites, list: list, canArchive: sections.canArchive,
                                      openInWindow: { openWindow(value: $0) }, leave: leave, focused: focused)
                            .selectionDisabled()
                            .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 8, trailing: 0))
                    }
                }
                if !sections.conversations.isEmpty || sections.favorites.isEmpty {
                    Section {
                        rows(sections.conversations, searching: searching)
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
            // A conversation chosen elsewhere (Go to Conversation, a window) shows its row where the list has it: it
            // scrolls into view (a visible row stays where it is). One the filter leaves out says so itself (archived,
            // its bar under the toolbar).
            if let tag, list.row(tag) != nil {
                DispatchQueue.main.async { proxy.scrollTo(tag) }
            }
            list.selectionChanged(to: tag, byKeyboard: KeyboardNavigation.justMoved) { openWindow(value: $0) }
        }
        .overlay {
            if searching && nothingFound {
                ContentUnavailableView.search(text: list.filter)
            } else if !searching && list.show != .all && list.shownRows.isEmpty, let empty = list.show.empty {
                // Each filter's own words (the core's `list_filter`).
                ContentUnavailableView {
                    Label(empty.title, systemImage: list.show.symbol)
                } description: {
                    Text(empty.description)
                }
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
                .background(KeepsSelectionAccent())
                .modifier(AgentCover(token: row.token, sensitive: row.sensitive))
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

/// The favourites as Messages shows its pinned conversations: a grid three across of round pictures filling the
/// sidebar's width (56 points in the narrowest sidebar, to 80 in the widest, in steps of 8 so a picture is drawn again
/// only at a few sizes; a sidebar too narrow for three tiles of 56 has two, then one, at 56, so tiles never overlap),
/// each name truncated under its picture, a one-to-one's presence dot with its mark at the
/// picture's lower trailing edge, the unread mark at its upper leading edge (`UnreadOnPicture`), and a green handset at
/// its upper trailing edge while a call is on, the three growing with the picture. The open one sits on a rounded
/// rectangle behind picture and name, as Messages marks a chosen pin and as the list's rows show theirs: the accent with
/// the name white and semibold in the active window, the focus in the list or in the composer, as Messages keeps it;
/// the system's unemphasized selection in a window behind. A click opens it (and gives the list the focus, as a click
/// on a row does), a double click opens it in its own window, a right click has the row's menu, and in the manual order a picture dragged onto another takes its
/// place. ⌘1 to ⌘9 open the first nine (the Conversation menu's Favorites); VoiceOver reads each as the row it was, a
/// button.
struct FavoritesGrid: View {
    let favorites: [ConversationRow]
    let list: ConversationList
    let canArchive: Bool
    let openInWindow: (String) -> Void
    let leave: (ConversationRow) -> Void
    /// The sidebar's list has the keyboard focus.
    var focused: FocusState<Bool>.Binding

    @Environment(\.appearsActive) private var appearsActive
    /// The grid's width, which sizes the pictures.
    @State private var width: CGFloat = 0
    /// The tile the pointer last entered, whose menu a right click opens. The grid is one row of the sidebar's list,
    /// and AppKit's table asks that row for one menu: a menu on each tile gave the first tile's for all of them.
    @State private var pointed: String?

    /// The pictures' sizes: the narrowest sidebar's, the widest's, and the step between.
    static let pictureRange: ClosedRange<CGFloat> = 56...80
    static let pictureStep: CGFloat = 8
    /// Around a picture inside its tile, so the chosen one's rectangle frames it.
    static let tileInset: CGFloat = 7
    static let columnSpacing: CGFloat = 2
    static let horizontalPadding: CGFloat = 2
    /// The presence dot's share of the picture: 18 points at 56, large enough for its mark (`vox_core::statuses::MARKS_FROM`).
    static let dotShare: CGFloat = 0.32
    /// The chosen tile's rounded rectangle's corners, as Messages' pinned selection has them.
    static let selectionRadius: CGFloat = 10

    /// Three across, as Messages' pins; fewer where three tiles of the smallest picture do not fit.
    static let mostColumns = 3

    /// How many tiles of the smallest picture fit across the width, one at least, three at most.
    static func columns(width: CGFloat) -> Int {
        let tile = pictureRange.lowerBound + tileInset * 2
        let fitting = ((width - horizontalPadding * 2 + columnSpacing) / (tile + columnSpacing)).rounded(.down)
        return min(max(Int(fitting), 1), mostColumns)
    }

    /// A third of the width less the tile's inset, in steps, within the range; the smallest with fewer than three
    /// across, so a narrower sidebar never has larger pictures.
    static func pictureSize(width: CGFloat) -> CGFloat {
        guard columns(width: width) == mostColumns else { return pictureRange.lowerBound }
        let across = CGFloat(mostColumns)
        let column = (width - horizontalPadding * 2 - columnSpacing * (across - 1)) / across - tileInset * 2
        let stepped = (column / pictureStep).rounded(.down) * pictureStep
        return min(max(stepped, pictureRange.lowerBound), pictureRange.upperBound)
    }

    var body: some View {
        let size = Self.pictureSize(width: width)
        let across = Self.columns(width: width)
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: Self.columnSpacing), count: across), spacing: 10) {
            ForEach(favorites, id: \.token) { row in
                tile(row, size: size)
            }
        }
        .contextMenu {
            if let row = favorites.first(where: { $0.token == pointed }) {
                RowMenu(row: row, list: list, canArchive: canArchive, openInWindow: openInWindow, leave: leave)
            }
        }
        .padding(.horizontal, Self.horizontalPadding)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }

    private func tile(_ row: ConversationRow, size: CGFloat) -> some View {
        let chosen = list.selection == row.token
        // As the list's rows show theirs (`KeepsSelectionAccent`): the accent in the window in front, wherever the
        // keyboard is, as Messages shows the open conversation.
        let emphasized = chosen && appearsActive
        let scale = size / Self.pictureRange.lowerBound
        let time = ConversationRowView.time(row.lastActivity)
        return VStack(spacing: 5) {
            ConversationPicture(row: row, size: size, dotShare: Self.dotShare)
                .modifier(UnreadOnPicture(row: row, scale: scale, selected: emphasized))
                .overlay(alignment: .topTrailing) {
                    if row.hasCall || row.callOnHold {
                        Image(systemName: row.callOnHold ? "pause.circle.fill" : "phone.circle.fill").font(.system(size: 16 * scale)).symbolRenderingMode(.palette)
                            .foregroundStyle(.white, .green)
                    }
                }
            // The waiting look before the name, as the row has it before its time.
            (row.waiting ? Text("\(Image(systemName: "clock")) \(row.name)") : Text(row.name))
                .font(.system(size: 11, weight: chosen ? .semibold : .regular))
                .foregroundStyle(emphasized ? Color.white : chosen ? Color.primary : Color.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
                .padding(.horizontal, 4)
                .help(row.waiting ? ConversationRowView.waitingWords : "")
            // With more than one account, its label under the name, as the row has it before its time.
            if !row.accountLabel.isEmpty {
                if let colour = row.accountColour {
                    AccountPill(text: row.accountLabel, colour: colour, selected: emphasized)
                } else {
                    Text(row.accountLabel).font(.system(size: 10)).foregroundStyle(emphasized ? Color.white : Color.secondary).lineLimit(1)
                }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, Self.tileInset).padding(.bottom, Self.tileInset - 1)
        .background(RoundedRectangle(cornerRadius: Self.selectionRadius, style: .continuous)
            .fill(emphasized ? Color.accentColor : chosen ? Color(nsColor: .unemphasizedSelectedContentBackgroundColor) : .clear))
        .modifier(AgentCover(token: row.token, sensitive: row.sensitive))
        .contentShape(.rect)
        .onTapGesture(count: 2) { openInWindow(row.token) }
        .onTapGesture {
            list.selection = row.token
            focused.wrappedValue = true
        }
        // Only entering sets it: leaving as the menu opens would change the open menu's conversation.
        .onHover { inside in
            if inside { pointed = row.token }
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
            + (row.notifications == .off ? ". " + tr("Notifications off", comment: "What VoiceOver says at the end of a conversation's row when its notifications are off.") : "")
            + (row.waiting ? ". " + ConversationRowView.waitingWords : ""))
        .accessibilityAddTraits(chosen ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { list.selection = row.token }
        .accessibilityAction(named: tr("Remove from Favorites", comment: "A VoiceOver action on a favourite conversation.")) { list.setFavorite(row.token, false) }
        .accessibilityAction(named: tr("Open in New Window", comment: "A conversation's menu item and VoiceOver action: the conversation in a window of its own.")) { openInWindow(row.token) }
    }
}

/// The title over the filter's conversations (`ConversationList.show`), with Show All back to every conversation, as
/// Messages heads a filtered list with its name; its context menu has Sort Conversations By.
struct FilterTitle: View {
    @Bindable var list: ConversationList

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(list.narrowedTitle)
                .font(.headline)
                .foregroundStyle(.primary)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Button(tr("Show All", comment: "Over the filter's conversations in the sidebar (Unread, Mentions, Favorites, Archived): back to every conversation.")) { list.showAll() }
                .buttonStyle(.link)
                .controlSize(.small)
                .help(ListShow.all.title)
        }
        .padding(.trailing, 14)
        .textCase(nil)
        .contextMenu {
            SortPicker(list: list)
        }
    }
}

/// Said once, as the account's first list comes in, about Vox Nubis's default for Talk's Unarchive on New Messages,
/// All Messages (SPEC.md, "Archived conversations"): the Mac has no toasts (docs/mac-design.md), so a note in the
/// sidebar's top, as the connection's banner and a failure's notice are. With nothing archived the default was given,
/// and the note says so, with Change…, which opens Settings at General, where the setting is. With archived
/// conversations (`asking`) nothing was changed, and it asks: All Messages or Keep Off, either kept as a choice made in
/// Settings. It stays until answered or closed, and does not come back at the next start.
struct UnarchiveNote: View {
    let asking: Bool
    let change: () -> Void
    let choose: (UnarchiveChoice) -> Void
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Image(systemName: "archivebox").foregroundStyle(.secondary)
                Text(asking
                     ? tr("Unarchive on New Messages is Off. Bring an archived conversation back when someone writes in it?", comment: "A note in the sidebar once, after signing in, where the account has archived conversations and the Talk setting that brings one back with each new message is off. The setting's name and choice as Settings, General shows them.")
                     : tr("Unarchive on New Messages is set to All Messages", comment: "A note in the sidebar once, after signing in, when Vox Nubis turned on the Talk setting that brings an archived conversation back with each new message. The setting's name and choice as Settings, General shows them."))
                    .lineLimit(4)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button(tr("Close", comment: "The button that closes a notice in the window."), systemImage: "xmark", action: close)
                    .labelStyle(.iconOnly).buttonStyle(.borderless)
                    .help(tr("Close", comment: "The button that closes a notice in the window."))
            }
            HStack(spacing: 6) {
                if asking {
                    Button(tr("All Messages", comment: "The note about Unarchive on New Messages in the sidebar: sets it to All Messages.")) { choose(.allMessages) }
                    Button(tr("Keep Off", comment: "The note about Unarchive on New Messages in the sidebar: leaves it off.")) { choose(.off) }
                } else {
                    Button(tr("Change…", comment: "The note about Unarchive on New Messages in the sidebar: opens Settings where the setting is."), action: change)
                }
            }
            .controlSize(.small)
            .padding(.leading, 24)
        }
    }
}

/// Said once after an account was added: it took the settings in Talk the other accounts have (the core's
/// `unified`), listed, with Undo, which gives it its own back. It stays until answered or closed.
struct GivenNote: View {
    let text: String
    let undo: () -> Void
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Image(systemName: "person.2").foregroundStyle(.secondary)
                Text(text).lineLimit(5).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
                Button(tr("Close", comment: "The button that closes a notice in the window."), systemImage: "xmark", action: close)
                    .labelStyle(.iconOnly).buttonStyle(.borderless)
                    .help(tr("Close", comment: "The button that closes a notice in the window."))
            }
            Button(tr("Undo", comment: "The note after an account was added in the sidebar: gives it its own settings in Talk back."), action: undo)
                .controlSize(.small)
                .padding(.leading, 24)
        }
    }
}

/// The filter at the sidebar's top, as Messages' (a toolbar button over the sidebar), a pull-down menu in two
/// sections, as Notes' and Finder's view menus hold what shows and its order: Show (All Conversations, Unread, Mentions,
/// Favorites, Archived where the server archives), each with its symbol, the one shown ticked, the same as View's
/// items; then Sort By, View's Sort Conversations By. Filled while it shows less than all; Archived's attention badge
/// (`archivedBadge`, in the accent while something there needs the person; the core gives none while Archived shows)
/// rides on it, as the archive's sign wherever the list is.
struct SidebarFilter: View {
    @Bindable var list: ConversationList

    var body: some View {
        let sections = list.sections
        Menu {
            Section(tr("Show", comment: "The View menu section and the sidebar filter's section over what the sidebar lists (All Conversations, Unread, Mentions, Favorites, Archived).")) {
                Picker(tr("Show", comment: "The View menu section and the sidebar filter's section over what the sidebar lists (All Conversations, Unread, Mentions, Favorites, Archived)."), selection: $list.show) {
                    ForEach(ListShow.choices, id: \.self) { show in
                        if show.offered(canArchive: sections.canArchive, current: list.show) {
                            Label(show.title, systemImage: show.symbol).tag(show)
                        }
                    }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            }
            // With more than one account, which account's conversations show (SPEC.md, "More than one account").
            if AppModel.shared.others.count > 0 {
                Section(tr("Accounts", comment: "The sidebar filter's section over which account's conversations show, with more than one account.")) {
                    Picker(tr("Accounts", comment: "The sidebar filter's section over which account's conversations show, with more than one account."), selection: $list.accountFilter) {
                        Text(tr("All Accounts", comment: "The filter menu's choice of every account's conversations.")).tag(String?.none)
                        ForEach(AppModel.shared.accounts.compactMap(\.details), id: \.key) { details in
                            Text(AppModel.shared.label(forKey: details.key)?.text ?? details.displayName).tag(String?.some(details.key))
                        }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                }
            }
            Section(tr("Sort By", comment: "The sidebar filter's section over the orders of the conversations.")) {
                Picker(tr("Sort By", comment: "The sidebar filter's section over the orders of the conversations."), selection: $list.order) {
                    ForEach(ListOrder.all, id: \.self) { order in
                        Text(order.title).tag(order)
                    }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            }
        } label: {
            Label(tr("Filter", comment: "The sidebar's filter button: what the list shows; its tooltip and name for VoiceOver."),
                  systemImage: !list.narrowed ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill")
        }
        .menuIndicator(.hidden)
        .overlay(alignment: .topTrailing) {
            if sections.archivedBadge > 0 {
                Badge(text: capsuleText(count: sections.archivedBadge, mentioned: false), accent: sections.archivedAttention)
                    .offset(x: 6, y: -1)
                    .allowsHitTesting(false)
            }
        }
        .help(tr("Filter", comment: "The sidebar's filter button: what the list shows; its tooltip and name for VoiceOver."))
        .accessibilityLabel(filterLabel(sections))
        .accessibilityValue(list.show.title)
    }

    /// What VoiceOver calls the filter, with Archived's badge.
    private func filterLabel(_ sections: ListSections) -> String {
        let badge = Int(sections.archivedBadge)
        guard badge > 0 else {
            return tr("Filter", comment: "The sidebar's filter button: what the list shows; its tooltip and name for VoiceOver.")
        }
        // Worded from the setting, as Linux does: with Count Every Unread Conversation on, the badge counts every
        // unread one, whether it needs the person or not.
        return !sections.archivedCountsAll
            ? tr(one: "Filter, Archived: {count} needs attention", other: "Filter, Archived: {count} need attention", count: badge, comment: "What VoiceOver calls the sidebar's filter when archived conversations mention one or ring.")
            : tr(one: "Filter, Archived: {count} unread", other: "Filter, Archived: {count} unread", count: badge, comment: "What VoiceOver calls the sidebar's filter with unread archived conversations.")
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

/// What a conversation's row takes when something is dropped on it (DESIGN.md, "Drag and drop", on a conversation's
/// row), as Linux's rows do: a message or a file dragged from a timeline is passed on to this conversation (the message
/// as Forward… sends it, a file shared from the account's files; `Conversation.passOn`, on the core's `forward`), where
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
        // Talk forwards within one server: another account's conversation does not take it, and says why.
        if AppModel.shared.accountKey(ofNamed: moved.token) != AppModel.shared.accountKey(ofNamed: token) {
            source.notice = forwardingStaysInAccountWords()
            return
        }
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

/// A sidebar row's selection in the accent colour while its window is the key window, wherever the keyboard focus is,
/// as Messages keeps the open conversation's: the table behind the list shows a selection unemphasized (grey) once it
/// is not the first responder, as when the composer takes the focus. Behind a row, it keeps that row's view
/// emphasized while the window is key, and lets it go grey in a window behind.
struct KeepsSelectionAccent: NSViewRepresentable {
    func makeNSView(context: Context) -> KeepsSelectionAccentView { KeepsSelectionAccentView() }
    func updateNSView(_ view: KeepsSelectionAccentView, context: Context) { view.settle() }
}

final class KeepsSelectionAccentView: NSView {
    private var emphasis: NSKeyValueObservation?
    private var keyChanges: [NSObjectProtocol] = []
    private weak var rowView: NSTableRowView?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        emphasis = nil
        keyChanges.forEach(NotificationCenter.default.removeObserver)
        keyChanges = []
        rowView = sequence(first: superview, next: { $0?.superview }).lazy.compactMap { $0 as? NSTableRowView }.first
        guard let window, let rowView else { return }
        emphasis = rowView.observe(\.isEmphasized) { [weak self] _, _ in
            DispatchQueue.main.async { self?.settle() }
        }
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
            keyChanges.append(NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.settle() }
            })
        }
        settle()
    }

    /// The row's view emphasized exactly while the window is the key window. Taken off the window (the row gone or
    /// reused), it lets go of the observers above.
    func settle() {
        guard let rowView else { return }
        let key = window?.isKeyWindow ?? false
        if rowView.isEmphasized != key { rowView.isEmphasized = key }
    }

}
