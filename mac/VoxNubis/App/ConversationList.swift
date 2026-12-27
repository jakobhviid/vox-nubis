import AppKit
import Foundation
import Observation
import VoxCore

/// The conversation list as the sidebar shows it (ROADMAP.md, M3, step 4; docs/mac-design.md, "The sidebar"): the
/// core's list view through the bridge's feed (`Account.listFeed`: woken as the list changes, its changes taken here
/// and applied to the rows shown); the order kept in the app's settings, the Manual order with the account in the
/// core; the search's text, tokens and message results; which conversation is open in the main window and which in
/// windows of their own; and the rows holding still under the pointer. The rules are the core's
/// (`vox_core::store::views`, the row kept under Unread while selected among them; `vox_core::conversations`; the
/// row's actions as intents, `Account.act`); this keeps what only the window knows.
@MainActor
@Observable
final class ConversationList {
    /// The sections as shown: the core's, in the order held while the pointer moves over the list.
    private(set) var sections = ListSections()
    /// The sections as the feed delivered them, in the core's order.
    @ObservationIgnored private var delivered = ListSections()
    /// The core's list view for this sidebar (`vox_core::store::feed`): told what to show, taken when it wakes.
    @ObservationIgnored private var feed: ListFeed?

    /// What the sidebar shows (View > Show, the filter at the sidebar's top), as Messages filters its list: all the
    /// conversations, the unread ones, the unread mentions, the favourites or the archived ones, one at a time; kept
    /// in the app's settings, except Archived (the core's `list_filter`: the app opens on a list not archived).
    var show: ListShow = ConversationList.storedShow {
        didSet {
            guard show != oldValue else { return }
            if listShowRemembered(show: show) {
                UserDefaults.standard.set(listShowKey(show: show), forKey: Self.showKey)
            }
            Log.app.info("list: shows \(listShowKey(show: self.show), privacy: .public)")
            reload()
        }
    }

    /// Counts the list's readings: what shows more of a conversation than its row (the details inspector) reads it
    /// again when this changes.
    private(set) var generation = 0

    /// The list's order (View > Sort Conversations By), kept in the app's settings.
    var order: ListOrder = ConversationList.storedOrder {
        didSet {
            guard order != oldValue else { return }
            UserDefaults.standard.set(order.key, forKey: Self.orderKey)
            // Manual starts from the order shown, so nothing jumps.
            if order == .manual && manualOrder.isEmpty {
                manualOrder = (sections.favorites + sections.conversations).map(\.token)
            }
            reload()
        }
    }

    /// The search field's text: the list filters by name as it is typed.
    var filter = "" {
        didSet { if filter != oldValue { reload() } }
    }

    /// The search's tokens, Mail's "From:" and "In:", which narrow the message results.
    var tokens: [SearchToken] = []

    /// Tokens to offer for the text typed: people and conversations whose names match.
    var suggestions: [SearchToken] = []

    /// The server's messages matching the search, once typing rests; nil while there is nothing to search for. Page
    /// after page as the list is scrolled to its last hit (`moreMessageHits`).
    private(set) var messageHits: [MessageHit]?
    private(set) var searchingMessages = false
    /// The server's cursor for the next page of `messageHits`; nil after the last.
    private(set) var messageCursor: String?
    /// What `messageHits` were found for: the term, the conversation and the person, so a later page is not added
    /// to another search's hits.
    @ObservationIgnored private var messageQuery: MessageQuery?
    @ObservationIgnored private var pagingMessages = false

    /// While searching, Go To's rows for the field's text (docs/palette.md, decision 7): the card's own for the same
    /// text, ranked by the core, with the server's people put above "Search messages for" once typing rests.
    private(set) var found: [PaletteRow] = []

    /// The main window's selection: a conversation's token, a message found (`MessageHitTag`), or one of Go To's
    /// other rows (`FoundTag`). The core's view hears it: the read conversation Unread or Mentions kept goes once the
    /// selection leaves it.
    var selection: String? {
        didSet { if selection != oldValue { reload() } }
    }

    /// The conversation open in the main window, kept while the window is closed and across launches (the app's
    /// settings, `openKey`), so the main window comes back with it.
    private(set) var openToken: String?

    /// The main window shows: its conversation is the one the list follows and whose notifications wait while the app
    /// is in use. While it is closed none is, and the conversation's view is told nobody looks (`mainWindowShown`).
    private(set) var mainShown = false

    /// Someone being written to for the first time, in place of the open conversation (`write(to:)`).
    private(set) var writingTo: PersonDraft?

    /// Conversations open in windows of their own: a click in the sidebar brings their window forward instead.
    private(set) var windowTokens: Set<String> = []

    /// Why the last row action failed, shown at the top of the sidebar until closed.
    var failure: String?

    /// New Conversation's sheet, open in the main window, and the way it opened (⌘N, ⇧⌘N, Join Open Conversation…).
    var starting: StartMode?

    /// The gate on opening in passing: the keyboard moves the selection at once, the conversation opens once it rests.
    let passing = Passing()

    private let account: Account
    /// Go To's engine for the field, a palette of its own beside the card's (they share what is learned).
    @ObservationIgnored private var engine: Palette?
    @ObservationIgnored private var foundGeneration: UInt64 = 0
    /// The server's people for `serverPeopleText`, kept while the list is read again under the same text.
    @ObservationIgnored private var serverPeople: [PaletteRow] = []
    @ObservationIgnored private var serverPeopleText = ""
    @ObservationIgnored private var asksServer = false
    private var accountKey = ""
    private var pointerInList = false
    private var pointerMoved = Date.distantPast
    private var resortPending = false

    init(account: Account) {
        self.account = account
        let (wakes, wake) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        feed = account.listFeed(listener: FeedWake(wake), options: viewOptions)
        Task { [weak self] in
            for await _ in wakes { self?.take() }
        }
    }

    // MARK: The list

    /// Every conversation shown, the filter's too.
    var allRows: [ConversationRow] { sections.favorites + sections.conversations + sections.shown }

    func row(_ token: String) -> ConversationRow? {
        allRows.first { $0.token == token } ?? account.conversation(token: token)
    }

    var openRow: ConversationRow? { openToken.flatMap(row) }

    /// The account the list shows alone (the filter's Accounts section; SPEC.md, "More than one account"); none:
    /// every account. Kept in the app's settings by the bridge (`VoxApp.accountFilter`).
    var accountFilter: String? {
        didSet {
            guard accountFilter != oldValue else { return }
            AppModel.shared.app.setAccountFilter(key: accountFilter)
            Log.app.info("list: shows \(self.accountFilter == nil ? "every account" : "one account", privacy: .public)")
            reload()
            Background.shared.refresh()
        }
    }

    /// The accounts a Focus filter keeps while one is on (`VoxFocusFilter`; docs/store.md, D51 to D53), by their keys;
    /// none while no Focus filter is on, or after Show All until the Focus changes. Apart from `accountFilter`, the
    /// one chosen by hand, which shows again when the Focus ends.
    var focusAccounts: [String]? {
        didSet {
            guard focusAccounts != oldValue else { return }
            AppModel.shared.app.setFocusAccounts(keys: focusAccounts)
            reload()
            Background.shared.refresh()
        }
    }

    /// The accounts the list shows, where it shows fewer than every one: the one chosen by hand where the Focus filter
    /// keeps it, else the Focus filter's (`vox_core::list_filter::Accounts::under_focus`).
    var shownAccounts: [String]? {
        let focus = (focusAccounts ?? []).filter { AppModel.shared.model(forKey: $0) != nil }
        let chosen = AppModel.shared.accounts.count > 1 ? accountFilter : nil
        if let chosen, focus.isEmpty || focus.contains(chosen) { return [chosen] }
        return focus.isEmpty ? nil : focus
    }

    /// The list narrows by what it shows or by its accounts: the title over it, with Show All.
    var narrowed: Bool { show != .all || shownAccounts != nil }

    /// The title over a narrowed list: the accounts' labels and the filter's name ("Work · Unread", "Work and School").
    var narrowedTitle: String {
        guard let keys = shownAccounts else { return show.title }
        let labels = keys.map { key in AppModel.shared.label(forKey: key)?.text ?? AppModel.shared.model(forKey: key)?.details?.displayName ?? "" }
        let label = ListFormatter.localizedString(byJoining: labels)
        return show == .all ? label : accountLabelAnd(label: label, line: show.title)
    }

    /// Show All: every conversation of every account, a Focus filter's left out until the Focus changes.
    func showAll() {
        show = .all
        accountFilter = nil
        focusAccounts = nil
    }

    /// Signed in, connected or not: the account's key names its Manual order.
    func signedIn(key: String) {
        accountKey = key
        accountFilter = AppModel.shared.app.accountFilter()
        Spotlight.shared.signedIn(key: key)
        VoxFocusFilter.follow(self)
        ShareInbox.shared.signedIn(key: key)
        if openToken == nil, let kept = UserDefaults.standard.string(forKey: Self.openKey) {
            openToken = kept
            account.setOpen(token: following)
            selection = kept
        }
        reload()
    }

    /// Where the conversation open in the main window is kept.
    private static let openKey = "conversation.open"

    /// The conversation the list follows: the main window's while it shows.
    private var following: String? { mainShown ? openToken : nil }

    /// The main window appeared or closed. SwiftUI keeps a closed window's views, so the open conversation's view stays
    /// open with no window: told it is not shown, its session tells Talk nobody looks (`session-state`), as Linux's
    /// does, and Talk notifies as for a hidden browser tab; shown again, it reads what came meanwhile.
    func mainWindowShown(_ shown: Bool) {
        guard shown != mainShown else { return }
        mainShown = shown
        account.setOpen(token: following)
        if let openToken { TimelineModel.find(openToken)?.setShown(shown) }
        Log.app.info("list: the main window \(shown ? "shows" : "is closed", privacy: .public)")
    }

    /// Signed out: nothing is shown or open.
    func clear() {
        accountKey = ""
        feed?.reset()
        delivered = ListSections()
        sections = ListSections()
        openToken = nil
        UserDefaults.standard.removeObject(forKey: Self.openKey)
        selection = nil
        clearMessageHits()
        found = []
        engine = nil
        serverPeople = []
        account.setOpen(token: nil)
    }

    /// What the sidebar asks the core's view for: the order, the search, what shows, the selected row (kept by Unread
    /// and Mentions once read, until the selection moves, as Messages does), and Settings, General, Count Every Unread
    /// Conversation.
    private var viewOptions: ListViewOptions {
        ListViewOptions(order: order, manual: accountKey.isEmpty ? [] : manualOrder, search: filter, show: show,
                        selected: selection ?? openToken, archivedBadgeAll: account.settings().countEveryUnread)
    }

    /// The view's options changed (the order, the search, what shows, the selection, a setting): the core's view hears,
    /// and its changes are taken at once.
    func reload() {
        feed?.setView(options: viewOptions)
        take()
    }

    /// The list changed (`ListUpdated`; its rows come through the feed): `removed`, conversations gone, close where
    /// they are open, and what reads the list beyond its rows (the details inspector, the field's Go To rows) reads it
    /// again.
    func listUpdated(removed: [String]) {
        generation &+= 1
        if let open = openToken, removed.contains(open) {
            close()
        }
        refreshFound()
    }

    /// The feed's changes since the last take, applied to the rows delivered, then shown.
    private func take() {
        guard let feed else { return }
        let changes = feed.take()
        let before = delivered
        delivered.apply(changes)
        if delivered != before {
            generation &+= 1
            Spotlight.shared.listChanged()
            ShareInbox.shared.listChanged()
            present()
        }
    }

    /// The rows delivered, shown: under the pointer the rows keep their places, and the order catches up once it rests.
    private func present() {
        if pointerBusy {
            sections = ListSections(
                favorites: held(sections.favorites, delivered.favorites),
                conversations: held(sections.conversations, delivered.conversations),
                shown: held(sections.shown, delivered.shown),
                archivedBadge: delivered.archivedBadge, archivedAttention: delivered.archivedAttention, canArchive: delivered.canArchive)
            resortWhenPointerRests()
        } else {
            sections = delivered
        }
        refreshFound()
    }

    private func held(_ shown: [ConversationRow], _ wanted: [ConversationRow]) -> [ConversationRow] {
        let byToken = Dictionary(wanted.map { ($0.token, $0) }, uniquingKeysWith: { first, _ in first })
        return heldOrder(shown: shown.map(\.token), wanted: wanted.map(\.token)).compactMap { byToken[$0] }
    }

    // MARK: Holding still under the pointer

    private var pointerBusy: Bool {
        pointerInList && Date().timeIntervalSince(pointerMoved) * 1000 < Double(pointerRestMillis())
    }

    /// The pointer moved over the list.
    func pointerMovedInList() {
        pointerInList = true
        pointerMoved = Date()
    }

    /// The pointer left the list: a sort held back for it happens now.
    func pointerLeftList() {
        pointerInList = false
        if resortPending {
            resortPending = false
            present()
        }
    }

    private func resortWhenPointerRests() {
        guard !resortPending else { return }
        resortPending = true
        Task { [weak self] in
            while let self, self.resortPending {
                let rest = Double(pointerRestMillis()) / 1000 - Date().timeIntervalSince(self.pointerMoved)
                try? await Task.sleep(for: .seconds(max(rest, 0) + 0.05))
                guard self.resortPending else { return }
                if !self.pointerBusy {
                    self.resortPending = false
                    self.present()
                    return
                }
            }
        }
    }

    // MARK: What shows

    private static let showKey = "sidebar.show"
    private static var storedShow: ListShow {
        listShowAtLaunch(key: UserDefaults.standard.string(forKey: showKey) ?? "")
    }

    /// The rows the sidebar lists while not searching, for what it shows (`show`): under All Conversations, those
    /// under the favourites' grid.
    var shownRows: [ConversationRow] {
        show == .all ? sections.conversations : sections.shown
    }

    // MARK: The order

    private static let orderKey = "conversationOrder"
    private static var storedOrder: ListOrder {
        ListOrder(key: UserDefaults.standard.string(forKey: orderKey) ?? "")
    }

    /// The account's own order, for Manual, by token: kept with the account in the core (`Account.manualOrder`). The
    /// order kept in the app's settings before (`manualOrder.<account>`) is handed over once and left there, for a
    /// version before the account's database to find.
    private var manualOrder: [String] {
        get {
            let handedOver = UserDefaults.standard.stringArray(forKey: "manualOrder." + accountKey) ?? []
            return account.manualOrder(handedOver: handedOver)
        }
        set { account.setManualOrder(order: newValue) }
    }

    /// Whether rows can be dragged into another place: in Manual order, while not searching.
    var reorderable: Bool { order == .manual && filter.isEmpty && tokens.isEmpty }

    /// A row dragged within its section, from `offsets` to before the row at `destination` (or to the section's end).
    func move(in section: [ConversationRow], from offsets: IndexSet, to destination: Int) {
        guard reorderable, let moved = offsets.first.map({ section[$0].token }) else { return }
        // Each account keeps its own order (D18): a row dropped among another account's stays where it was, and the
        // note at the list's top says why. Next to a row of its own account (the end of its account's rows too), it
        // moves.
        let account = AppModel.shared.accountKey(ofNamed: moved)
        let neighbours = [destination - 1, destination].filter { section.indices.contains($0) }.map { section[$0].token }.filter { $0 != moved }
        if !neighbours.isEmpty, !neighbours.contains(where: { AppModel.shared.accountKey(ofNamed: $0) == account }) {
            failure = orderStaysInAccountWords()
            return
        }
        let shown = (sections.favorites + sections.conversations).map(\.token)
        // Before the row now at the destination, or before the next section's first (the end of the list for the last).
        let before = destination < section.count ? section[destination].token : nextToken(after: section)
        manualOrder = moveInOrder(shown: shown, moved: moved, before: before)
        reload()
    }

    private func nextToken(after section: [ConversationRow]) -> String? {
        guard let last = section.last?.token else { return nil }
        let shown = (sections.favorites + sections.conversations).map(\.token)
        guard let index = shown.firstIndex(of: last), index + 1 < shown.count else { return nil }
        return shown[index + 1]
    }

    // MARK: Opening

    /// The selection moved in the main window's list. The keyboard moves it at once and the conversation opens once
    /// it rests (`Passing`); a click opens at once. A conversation open in a window of its own is not opened here too:
    /// `bringForward` shows its window, and the selection goes back.
    /// A message found opens its conversation at the message, as Go To's message hits do.
    func selectionChanged(to tag: String?, byKeyboard: Bool, bringForward: (String) -> Void) {
        guard let tag else { return }
        let hit = MessageHitTag(tag)
        let token = hit?.token ?? tag
        if windowTokens.contains(token) {
            bringForward(token)
            selection = openToken
            if let hit { goToHit(hit) }
            return
        }
        guard byKeyboard else {
            passing.opened()
            open(token)
            if let hit { goToHit(hit) }
            return
        }
        let wait = passing.movedTo(token: token)
        Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(Int(wait)))
            guard let self, let rested = self.passing.rested() else { return }
            self.open(rested)
            // The hit the selection rested on, if it is one in that conversation.
            if let hit = MessageHitTag(self.selection ?? ""), hit.token == rested { self.goToHit(hit) }
        }
    }

    /// Goes to a message found once its conversation's timeline has loaded; the focus stays in the list, so the
    /// arrow keys go on through the hits.
    private func goToHit(_ hit: MessageHitTag) {
        Task {
            let went = await Opening.whenLoaded(hit.token) { $0.goTo(hit.messageId) }
            if !went { Log.app.info("list: the conversation did not load to go to the message found") }
        }
    }

    /// Opens a conversation in the main window (a click, Go To, a message found).
    func open(_ token: String) {
        passing.opened()
        writingTo = nil
        if openToken != token {
            openToken = token
            UserDefaults.standard.set(token, forKey: Self.openKey)
            account.setOpen(token: following)
            account.paletteUsed(token: token)
            Log.app.info("list: opened a conversation in the main window")
        }
        if selection != token, MessageHitTag(selection ?? "")?.token != token {
            selection = token
        }
    }

    /// Closes the main window's conversation (it was left, or it went).
    func close() {
        openToken = nil
        UserDefaults.standard.removeObject(forKey: Self.openKey)
        selection = nil
        account.setOpen(token: nil)
    }

    /// A window of its own opened or closed for a conversation. Opened, it is closed in the main window.
    func windowOpened(_ token: String) {
        windowTokens.insert(token)
        account.paletteUsed(token: token)
        if openToken == token { close() }
    }

    func windowClosed(_ token: String) {
        windowTokens.remove(token)
        account.setOpen(token: following)
    }

    /// A conversation window became the key window: the list follows its conversation.
    func windowBecameKey(_ token: String?) {
        account.setOpen(token: token ?? following)
    }

    // MARK: The row's actions

    /// Runs an action on a conversation as an intent (`Account.act`): the row shows it at once through the feed, the
    /// server's answer ends it, and a refusal puts the row back and is said at the sidebar's top.
    private func act(_ what: String, _ attempt: Attempt, _ token: String, _ action: ListAction, gesture: ListGesture = .menu,
                     done: (@MainActor () -> Void)? = nil) {
        Task { [account] in
            do {
                try await account.act(token: token, action: action, gesture: gesture)
                done?()
                Log.app.info("list: \(what, privacy: .public) done")
            } catch {
                failure = error.saying(attempt)
                Log.app.error("list: \(what, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    func setFavorite(_ token: String, _ favorite: Bool) {
        act(favorite ? "adding to Favorites" : "removing from Favorites", .favorite, token, .favorite(favorite: favorite))
    }

    /// Archive and Unarchive, the same every time. Archived, Edit > Undo Archive brings it back, on the undo manager
    /// of the window it was archived in (Linux's toast's Undo), once the server took it; Redo archives it again. No
    /// note says so, as Mail says nothing after its Archive.
    func setArchived(_ token: String, _ archived: Bool, gesture: ListGesture = .menu) {
        let manager = archived ? UndoAction.manager : nil
        act(archived ? "archiving" : "unarchiving", archived ? .archive : .unarchive, token, .archive(archived: archived), gesture: gesture,
            done: { [weak self] in if archived { self?.archived(token, manager: manager) } })
    }

    /// The Edit menu's Undo item's name after an archive: Undo Archive.
    private static var archiveUndoName: String {
        tr("Archive", context: "verb", comment: "A conversation's action: moves it out of the list, into Archived.")
    }

    private func archived(_ token: String, manager: UndoManager?) {
        UndoAction.register(manager, name: Self.archiveUndoName) { [weak self] in
            guard let self else { return }
            self.act("unarchiving", .unarchive, token, .archive(archived: false), gesture: .undo)
            Log.app.info("list: undid Archive")
            UndoAction.register(manager, name: Self.archiveUndoName) { [weak self] in self?.setArchived(token, true, gesture: .undo) }
        }
    }

    func toggleRead(_ row: ConversationRow) {
        if row.unread > 0 {
            act("marking as read", .markRead, row.token, .markRead)
        } else {
            act("marking as unread", .markUnread, row.token, .markUnread)
        }
    }

    /// Mark as Read by its token (a notification's action): its notifications go with it, here and on the server.
    func markRead(_ token: String) {
        act("marking as read", .markRead, token, .markRead, gesture: .notificationAction)
    }

    func setNotifications(_ token: String, _ level: Notifications) {
        act("setting the notifications", .notifications, token, .notifications(level: level))
    }

    func leave(_ token: String) {
        act("leaving", .leave, token, .leave, gesture: .confirm)
    }

    func copyLink(_ row: ConversationRow) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(row.link, forType: .string)
    }

    func openInBrowser(_ row: ConversationRow) {
        if let url = URL(string: row.link) { NSWorkspace.shared.open(url) }
    }

    // MARK: Go to Conversation

    func quickSwitch(_ term: String) -> [ConversationRow] {
        account.quickSwitch(term: term, limit: 8)
    }

    func people(_ term: String) async -> [PersonHit] {
        guard term.trimmingCharacters(in: .whitespaces).count >= 2 else { return [] }
        return (try? await account.people(term: term, limit: 5)) ?? []
    }

    /// The one-to-one with someone, started if there is none yet.
    func oneToOne(with person: PersonHit) async -> String? {
        if let token = person.oneToOne { return token }
        do {
            return try await account.oneToOne(userId: person.userId)
        } catch {
            failure = error.saying(.startConversation)
            return nil
        }
    }

    /// Someone Go To found with no one-to-one: the main window shows an empty composer for them, and nothing is made
    /// on the server until the first message (docs/palette.md, the maintainer's first decision).
    func write(to person: PersonDraft) {
        writingTo = person
        selection = nil
    }

    /// The first message to `person`: the one-to-one is made (or found, as Talk answers the one there is), opened, and
    /// the message sent in it once its timeline is there. False where the conversation could not be made.
    func start(with person: PersonDraft, text: String) async -> Bool {
        guard let token = await oneToOne(withUser: person.user, name: person.name, account: person.account) else { return false }
        open(token)
        for _ in 0..<150 {
            if let timeline = TimelineModel.find(token), let conversation = timeline.conversation, timeline.loaded {
                _ = conversation.submit(parts: [.text(text: text)], files: [])
                timeline.table?.scrollToBottom()
                Log.app.info("list: started a one-to-one with its first message")
                return true
            }
            try? await Task.sleep(for: .milliseconds(100))
        }
        // The timeline never came: the text waits in its composer, so nothing typed is lost.
        TimelineModel.find(token)?.composer.setText([.text(text: text)])
        return true
    }

    /// The one-to-one with a user of account `key` (the first account where none is given), started if there is none
    /// yet; named as the list names conversations (`AppModel.named`).
    func oneToOne(withUser user: String, name: String, account key: String? = nil) async -> String? {
        do {
            return try await (AppModel.shared.model(forKey: key)?.account ?? account).oneToOne(userId: user)
        } catch {
            failure = error.saying(.startConversation)
            return nil
        }
    }

    // MARK: The field on Go To's engine

    /// Ranks the field's text with Go To's engine, as the card does: places, people and commands, then "Search
    /// messages for". The list read again (an update, an action) ranks again under the same text.
    private func refreshFound() {
        let text = filter.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty, !accountKey.isEmpty else {
            found = []
            asksServer = false
            return
        }
        let engine = self.engine ?? account.palette()
        self.engine = engine
        engine.open(context: PaletteContext(open: openToken, window: .main, commands: MenuCommand.runs, call: nil))
        let results = engine.query(text: filter)
        foundGeneration = results.generation
        asksServer = results.askServer
        var rows = results.rows
        if serverPeopleText == filter, !serverPeople.isEmpty {
            let shown = Set(rows.map(\.id))
            let at = rows.firstIndex { $0.kind == .searchMessages } ?? rows.count
            rows.insert(contentsOf: serverPeople.filter { !shown.contains($0.id) }, at: at)
        }
        found = rows
    }

    /// The server's people for the field's text, once typing rests: those not shown yet, above "Search messages for".
    func searchPeople() async {
        guard let engine, asksServer, serverPeopleText != filter else { return }
        let (text, generation, cancel) = (filter, foundGeneration, Cancel())
        let people = (try? await withTaskCancellationHandler {
            try await engine.serverPeople(text: text, generation: generation, cancel: cancel)
        } onCancel: {
            cancel.cancel()
        }) ?? []
        guard !Task.isCancelled, text == filter else { return }
        serverPeopleText = text
        serverPeople = people
        if !people.isEmpty { refreshFound() }
    }

    /// Message mode's filter from the field's tokens: In: first, else From: (message mode takes one).
    var messageFilter: MessageFilter {
        for token in tokens { if case .in(let token, let name) = token { return .in(token: token, name: name) } }
        for token in tokens { if case .from(let user, let name) = token { return .from(user: user, name: name) } }
        return .everywhere
    }

    /// A row of the field's chosen: what was typed is learned for it, as in the card.
    func pickedFound(_ row: PaletteRow) {
        engine?.picked(id: row.id, text: filter)
    }

    /// The found conversation `token`'s row, for learning when the sidebar opens it.
    func foundConversation(_ token: String) -> PaletteRow? {
        found.first { $0.kind == .conversation && $0.conversation?.token == token }
    }

    func foundRow(_ tag: String) -> PaletteRow? {
        guard let id = FoundTag.id(tag) else { return nil }
        return found.first { $0.id == id || $0.kind == .searchMessages && id == FoundTag.searchMessages }
    }

    // MARK: Searching messages

    /// Searches the server's messages for the field's text and tokens, once typing rests: the first page.
    func searchMessages() async {
        let term = filter.trimmingCharacters(in: .whitespaces)
        guard term.count >= 2 else {
            clearMessageHits()
            return
        }
        let query = MessageQuery(term: term, conversation: tokens.lazy.compactMap(\.conversationToken).first,
                                 person: tokens.lazy.compactMap(\.userId).first)
        messageQuery = query
        searchingMessages = true
        defer { searchingMessages = false }
        do {
            let page = try await account.searchMessages(term: query.term, conversation: query.conversation, person: query.person, cursor: nil)
            guard messageQuery == query else { return }
            messageHits = page.hits
            messageCursor = page.cursor
            Log.app.info("search: \(page.hits.count, privacy: .public) messages found")
        } catch {
            guard messageQuery == query else { return }
            messageHits = []
            messageCursor = nil
            Log.app.error("search failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// The next page of message hits, once the list shows the last one; nothing while a page is on its way or after
    /// the last. A failed page keeps the hits shown, and is asked again when the last hit shows again.
    func moreMessageHits() async {
        guard let query = messageQuery, let cursor = messageCursor, !searchingMessages, !pagingMessages,
              let shown = messageHits else { return }
        pagingMessages = true
        defer { pagingMessages = false }
        do {
            let page = try await account.searchMessages(term: query.term, conversation: query.conversation, person: query.person, cursor: cursor)
            guard messageQuery == query, messageCursor == cursor else { return }
            let known = Set(shown.map(\.messageId))
            messageHits = shown + page.hits.filter { !known.contains($0.messageId) }
            messageCursor = page.cursor
            Log.app.info("search: \(page.hits.count, privacy: .public) more messages found")
        } catch {
            Log.app.error("search's next page failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Clears the message results. A selection resting on one of them goes back to the open conversation's row.
    func clearMessageHits() {
        messageHits = nil
        messageCursor = nil
        messageQuery = nil
        if MessageHitTag(selection ?? "") != nil { selection = openToken }
    }

    /// Suggestions for tokens as the text is typed: In: for conversations whose names match, From: for people.
    func tokenSuggestions(_ term: String) async -> [SearchToken] {
        let term = term.trimmingCharacters(in: .whitespaces)
        guard term.count >= 2 else { return [] }
        let conversations = quickSwitch(term).prefix(3).map { SearchToken.in(token: $0.token, name: $0.name) }
        let people = await people(term).prefix(3).map { SearchToken.from(userId: $0.userId, name: $0.name) }
        return people + conversations
    }
}

/// The list in the sidebar's sections, as the core's feed delivers them (`ListChanges`).
struct ListSections: Equatable {
    var favorites: [ConversationRow] = []
    /// The rest not archived; while searching, the archived matches after them (marked by their `archived`).
    var conversations: [ConversationRow] = []
    /// While the filter narrows the list (Unread, Mentions, Favorites, Archived), its rows alone; empty for All
    /// Conversations and while searching.
    var shown: [ConversationRow] = []
    /// The Archived filter's badge: how many archived ones need the person; zero shows none.
    var archivedBadge: UInt32 = 0
    /// Something archived needs the person: the badge in the accent colour.
    var archivedAttention = false
    /// The badge counts every unread archived conversation (Count Every Unread Conversation): VoiceOver says it as
    /// unread ones.
    var archivedCountsAll = false
    /// The server archives conversations: Archive in the row menu, and Archive Instead when leaving.
    var canArchive = false

    /// A take's changes applied: each section's rows in the core's order, the new and changed ones from the take, the
    /// rest as they were.
    mutating func apply(_ changes: ListChanges) {
        favorites = Self.applied(changes.favorites, to: favorites, reset: changes.reset)
        conversations = Self.applied(changes.conversations, to: conversations, reset: changes.reset)
        shown = Self.applied(changes.shown, to: shown, reset: changes.reset)
        archivedBadge = changes.archivedBadge
        archivedAttention = changes.archivedAttention
        archivedCountsAll = changes.archivedCountsAll
        canArchive = changes.canArchive
    }

    private static func applied(_ changes: SectionChanges, to rows: [ConversationRow], reset: Bool) -> [ConversationRow] {
        var byToken = reset ? [:] : Dictionary(rows.map { ($0.token, $0) }, uniquingKeysWith: { first, _ in first })
        for row in changes.rows { byToken[row.token] = row }
        return changes.order.compactMap { byToken[$0] }
    }
}

/// The feed's wake, from the core's thread to the main actor's take: at most one waits.
private final class FeedWake: ListListener, @unchecked Sendable {
    let continuation: AsyncStream<Void>.Continuation

    init(_ continuation: AsyncStream<Void>.Continuation) {
        self.continuation = continuation
    }

    func changed() {
        continuation.yield()
    }
}

/// A token in the search field, as Mail's: messages from someone, or in one conversation.
enum SearchToken: Identifiable, Hashable {
    case from(userId: String, name: String)
    case `in`(token: String, name: String)

    var id: String {
        switch self {
        case .from(let userId, _): "from:" + userId
        case .in(let token, _): "in:" + token
        }
    }

    var title: String {
        switch self {
        case .from(_, let name): tr("From: {name}", ["name": name], comment: "A search token in the sidebar's search field: messages from one person. {name} is the person's name.")
        case .in(_, let name): tr("In: {name}", ["name": name], comment: "A search token in the sidebar's search field: messages in one conversation. {name} is the conversation's name.")
        }
    }

    var userId: String? { if case .from(let userId, _) = self { userId } else { nil } }
    var conversationToken: String? { if case .in(let token, _) = self { token } else { nil } }
}

/// Someone to write to who has no one-to-one yet.
struct PersonDraft: Equatable {
    let user: String
    let name: String
    /// The key of the account they were found on (Go To's row), written to as it; none: the first account.
    var account: String? = nil
}

/// One of Go To's rows in the sidebar's selection (a person, a command, "Search messages for"): `found:<row id>`.
enum FoundTag {
    static let searchMessages = "search-messages"

    static func tag(_ row: PaletteRow) -> String {
        "found:" + (row.kind == .searchMessages ? searchMessages : row.id)
    }

    static func id(_ tag: String) -> String? {
        tag.hasPrefix("found:") ? String(tag.dropFirst("found:".count)) : nil
    }
}

/// What a page of message hits was asked for.
private struct MessageQuery: Equatable {
    let term: String
    let conversation: String?
    let person: String?
}

/// A found message's tag in the list's selection: `message:<token>:<id>`.
struct MessageHitTag {
    let token: String
    let messageId: Int64

    init?(_ tag: String) {
        let parts = tag.split(separator: ":", maxSplits: 2).map(String.init)
        guard parts.count == 3, parts[0] == "message", let id = Int64(parts[2]) else { return nil }
        token = parts[1]
        messageId = id
    }

    static func tag(_ hit: MessageHit) -> String { "message:\(hit.token):\(hit.messageId)" }
}

extension ListOrder {
    /// Its name in the settings, the same as Linux's.
    var key: String {
        switch self {
        case .latestActivity: "latest"
        case .oldestActivity: "oldest"
        case .name: "name"
        case .unreadFirst: "unread"
        case .manual: "manual"
        }
    }

    init(key: String) {
        self = ListOrder.all.first { $0.key == key } ?? .latestActivity
    }

    static let all: [ListOrder] = [.latestActivity, .oldestActivity, .name, .unreadFirst, .manual]

    var title: String {
        switch self {
        case .latestActivity: tr("Latest Activity", comment: "The orders of the conversation list: by the latest message, the oldest, the name, unread first, or as one drags them.")
        case .oldestActivity: tr("Oldest Activity", comment: "The orders of the conversation list: by the latest message, the oldest, the name, unread first, or as one drags them.")
        case .name: tr("Name", comment: "The orders of the conversation list: by the latest message, the oldest, the name, unread first, or as one drags them.")
        case .unreadFirst: tr("Unread First", comment: "The orders of the conversation list: by the latest message, the oldest, the name, unread first, or as one drags them.")
        case .manual: tr("Manual", comment: "The orders of the conversation list: by the latest message, the oldest, the name, unread first, or as one drags them.")
        }
    }
}

/// What the sidebar lists (View > Show, the filter at its top), as Messages for Mac filters its list: the core's
/// choices (`vox_core::list_filter::Show`), their names and empty states the core's words.
extension ListShow {
    /// Every choice, in the menu's order.
    static var choices: [ListShow] { listShows() }

    /// Its name in View > Show, the filter's menu, and over the list.
    var title: String { listShowTitle(show: self) }

    /// What the list says while it keeps nothing; none for All Conversations.
    var empty: ListShowEmpty? { listShowEmpty(show: self) }

    /// The filter's symbol, as Messages' and Mail's filters have them.
    var symbol: String {
        switch self {
        case .all: "bubble.left.and.bubble.right"
        case .unread: "envelope.badge"
        case .mentions: "at"
        case .favorites: "star"
        case .archived: "archivebox"
        }
    }

    /// Whether the menus offer it: Archived only where the server archives, or while it shows.
    func offered(canArchive: Bool, current: ListShow) -> Bool {
        listShowOffered(show: self, canArchive: canArchive, current: current)
    }
}
