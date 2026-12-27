import AppKit
import Foundation
import Observation
import VoxCore

/// The window's keyboard areas (docs/palette.md, section 7): ⌃1 to ⌃4, and Go To's Go to commands.
enum WindowArea {
    case sidebar, messages, composer, details
}

/// What a window does for the menu bar's commands and Go To's, from its own state (the open conversation, its
/// questions, its focus). One `run` for both, so a command picked in Go To does what its menu item does.
@MainActor
struct WindowCommands {
    let row: ConversationRow?
    let list: ConversationList
    let account: AccountModel
    let canArchive: Bool
    /// The conversation window's own conversation, or none for the main window.
    let ownToken: String?
    let openWindow: (String) -> Void
    /// Brings the main window forward (a conversation window's choices open there).
    let openMain: () -> Void
    let openSettings: () -> Void
    let leave: (ConversationRow) -> Void
    /// The details inspector shows, and shows or hides it.
    let detailsShown: Bool
    let showDetails: (Bool) -> Void
    let focus: (WindowArea) -> Void
    /// Opens Go To in the window: the main list, or message mode.
    let goTo: (GoToModel.Mode) -> Void
    /// Opens Go To on one of its own lists (`GoToModel.inPlace`): Search Messages Here, Conversations with and Messages
    /// from the open conversation, from their menu items.
    let goToList: (String) -> Void
    /// ⌥⌘F: the sidebar's field where it shows, message mode where it does not.
    let search: () -> Void

    /// The composer of the conversation in the window.
    var composer: ComposerModel? { timeline?.composer }

    /// The details of the conversation in the window.
    var details: DetailsModel? { (row?.token).flatMap { DetailsModel.find($0) } }

    /// The timeline of the conversation in the window.
    var timeline: TimelineModel? { (row?.token).flatMap { TimelineModel.find($0) } }

    /// Shows a conversation: its own window where it has one, else the main window (a conversation window keeps its
    /// own conversation, so its choices open there too).
    func show(_ token: String) {
        if list.windowTokens.contains(token) {
            openWindow(token)
            return
        }
        if ownToken != nil { openMain() }
        list.open(token)
    }

    /// Next and Previous Conversation (⌃Tab, ⌃⇧Tab), Next and Previous Unread (⌥⌘↓, ⌥⌘↑): the conversation `by` rows on
    /// in the sidebar as shown, among the unread ones for `unread`, wrapping round (`vox_core::sidebar::step`, as on
    /// Linux).
    func step(by: Int32, unread: Bool) {
        // The favourites lead the whole list; a filter lists its rows alone.
        let rows = list.show == .all ? list.sections.favorites + list.shownRows : list.shownRows
        let shown = rows.filter { !unread || $0.unread > 0 }.map(\.token)
        if let next = stepConversation(shown: shown, open: ownToken ?? list.openToken, by: by) {
            show(next)
        }
    }

    /// New Conversation's sheet, in the main window.
    func startConversation(_ mode: StartMode) {
        if ownToken != nil { openMain() }
        list.starting = mode
    }

    /// The first nine favourites, for ⌘1 to ⌘9, as Messages' pinned conversations.
    var favorites: [ConversationRow] { Array(list.sections.favorites.prefix(9)) }

    /// Runs one of the table's commands (`MenuCommand.runs`), as its menu item does.
    func run(_ name: String) {
        switch name {
        case "search-messages": goTo(.messages)
        case "search-here", "conversations-with", "messages-from": goToList(name)
        case "mark-read", "mark-unread": if let row { list.toggleRead(row) }
        case "add-favorite": if let row { list.setFavorite(row.token, true) }
        case "remove-favorite": if let row { list.setFavorite(row.token, false) }
        case "notify-all": if let row { list.setNotifications(row.token, .allMessages) }
        case "notify-mentions": if let row { list.setNotifications(row.token, .mentionsOnly) }
        case "notify-off": if let row { list.setNotifications(row.token, .off) }
        case "archive": if let row { list.setArchived(row.token, true) }
        case "unarchive": if let row { list.setArchived(row.token, false) }
        case "copy-link": if let row { list.copyLink(row) }
        case "open-in-browser": if let row { list.openInBrowser(row) }
        case "open-in-new-window": if let row { openWindow(row.token) }
        case "attach-file": composer?.chooseFiles()
        case "find-in-conversation": timeline?.finding.show()
        case "leave-conversation": if let row { leave(row) }
        case "status-online": account.setStatus(.online)
        case "status-away": account.setStatus(.away)
        case "status-busy": account.setStatus(.busy)
        case "status-dnd": account.setStatus(.doNotDisturb)
        case "status-invisible": account.setStatus(.invisible)
        case "status-message": account.editingStatusMessage = true
        case "preferences": openSettings()
        case "go-to-sidebar": focus(.sidebar)
        case "go-to-messages": focus(.messages)
        case "go-to-message-field": focus(.composer)
        case "conversation-details": showDetails(!detailsShown)
        case "go-to-details":
            showDetails(true)
            DispatchQueue.main.async { focus(.details) }
        case "add-people":
            showDetails(true)
            details?.tab = .people
            details?.addingPeople = true
        case "rename-conversation": details?.editing = true
        case "new-conversation": startConversation(.people)
        case "new-group": startConversation(.group)
        case "join-open-conversation": startConversation(.open)
        case "scheduled-messages": timeline?.showingScheduled = true
        case "threads": if let row { NotificationCenter.default.post(name: .showThreads, object: row.token) }
        case "breakout-rooms": timeline?.showingBreakoutRooms = true
        case "new-poll": timeline?.creatingPoll = true
        case "new-thread": timeline?.startingThread = true
        case "delete-conversation": details?.question = .delete
        case "start-call", "join-call": if let row { CallModel.shared.begin(row.token, entry: .start) }
        case "start-video-call", "join-with-video": if let row { CallModel.shared.begin(row.token, entry: .start, video: true) }
        case "mute": CallModel.shared.setMuted(true)
        case "unmute": CallModel.shared.setMuted(false)
        case "camera-on": Task { await CallModel.shared.setCamera(true) }
        case "camera-off": Task { await CallModel.shared.setCamera(false) }
        case "share-screen": CallModel.shared.startSharing()
        case "raise-hand": CallModel.shared.raiseHand(true)
        case "lower-hand": CallModel.shared.raiseHand(false)
        case "grid-view": CallModel.shared.setLayout(.grid)
        case "speaker-view": CallModel.shared.setLayout(.speaker)
        case "show-call": CallModel.shared.showCall()
        case "show-chat": CallModel.shared.setChatShown(true)
        case "hide-chat": CallModel.shared.setChatShown(false)
        case "leave-call": CallModel.shared.hangUp()
        case "end-call-for-everyone": CallModel.shared.askEndForEveryone()
        default: Log.app.error("go to: no way to run \(name, privacy: .public)")
        }
    }
}

/// ⌘K or ⇧⌘K from a window without Go To of its own (the call window, or none in front): the main window comes forward
/// and opens it, with the focus in its field.
@MainActor
@Observable
final class GoToRequest {
    static let shared = GoToRequest()
    private(set) var serial = 0
    @ObservationIgnored private var pending: GoToModel.Mode?

    func ask(_ mode: GoToModel.Mode) {
        pending = mode
        serial += 1
    }

    /// The mode asked for, once.
    func take() -> GoToModel.Mode? {
        defer { pending = nil }
        return pending
    }
}

/// Go To (docs/palette.md): one presentation of the core's palette, a window's glass card. The core gathers, matches
/// and ranks (`Palette`); this keeps what the card shows: the text, the rows, the selection, the mode and its filter,
/// the conversations with someone shown in place, and the server's late rows put above the list's tail. Return is
/// the only key that acts on a row (docs/palette.md, rule 1).
@MainActor
@Observable
final class GoToModel {
    enum Mode { case main, messages }

    private(set) var showing = false
    private(set) var mode = Mode.main
    /// The field's text; each change ranks again (or searches messages).
    var text = "" {
        didSet { if text != oldValue && !settingText { refresh() } }
    }
    /// The text is being set without ranking again (a list in place, and back from it).
    @ObservationIgnored private var settingText = false
    private(set) var rows: [PaletteRow] = []
    /// The selected row's index, a selectable row's.
    var selected: Int?
    private(set) var filter = MessageFilter.everywhere
    /// The conversations with someone show in place of the results; Escape, or Delete in the empty field, goes back
    /// to them as they were, with the text typed.
    private(set) var aside: (rows: [PaletteRow], selected: Int?, text: String)?
    /// The conversations with someone, as found so far, under their heading: typing narrows them.
    @ObservationIgnored private var with: (heading: PaletteRow, name: String, rows: [PaletteRow], waiting: Bool)?
    /// Message mode came from the main list, whose text this was: Escape goes back to it.
    @ObservationIgnored private var fromMain: String?
    /// Whether the card opened straight at one of its lists (a menu's Conversations with or Messages from), which is
    /// then its top: Escape closes it.
    @ObservationIgnored private var openedAtList = false
    /// Said to VoiceOver now and then (results added, a mode changing); the card announces it.
    private(set) var announcement: (text: String, serial: Int) = ("", 0)
    /// Asks the field to take the focus.
    var focusSerial = 0
    /// What had the focus as the card opened: it has it again after the card closes with nothing chosen (Escape), as
    /// a menu gives the focus back, so VoiceOver and the keyboard go on where they were rather than at the toolbar.
    @ObservationIgnored private weak var focusBefore: NSResponder?

    @ObservationIgnored private let palette: Palette
    @ObservationIgnored private let account: AccountModel
    @ObservationIgnored var commands: WindowCommands?
    @ObservationIgnored private var generation: UInt64 = 0
    @ObservationIgnored private var waiting: Task<Void, Never>?
    @ObservationIgnored private var cancel: Cancel?
    @ObservationIgnored private var hasMore = false
    @ObservationIgnored private var asking = false

    /// The command that is Go To's own message mode.
    static let searchMessages = "search-messages"

    /// The pause in typing before the server is asked.
    private static let serverPause = Duration.milliseconds(250)
    /// In message mode, the server's next page is asked for when the selection is this near the last row.
    private static let nearTheEnd = 4

    init(account: AccountModel) {
        self.account = account
        palette = account.account.palette()
    }

    // MARK: Opening and closing

    /// ⌘K: opens it, or closes it while it shows.
    func toggle() {
        if showing { close(givingFocusBack: true) } else { open(mode: .main, text: "") }
    }

    /// ⇧⌘K: message mode, with `term` (the text selected in the timeline) or nothing. Showing already, the main list
    /// goes to message mode with its text, and message mode closes.
    func openMessages(term: String?) {
        if showing {
            if mode == .messages { close() } else { toMessages(term ?? text.trimmingCharacters(in: .whitespaces)) }
            return
        }
        open(mode: .messages, text: term ?? "")
    }

    func open(mode: Mode, text: String, filter: MessageFilter = .everywhere) {
        guard account.phase == .signedIn else { return }
        palette.open(context: PaletteContext(open: commands?.row?.token, window: commands?.ownToken == nil ? .main : .conversation,
                                             commands: MenuCommand.runs, call: CallModel.shared.paletteCall))
        aside = nil
        with = nil
        fromMain = nil
        openedAtList = false
        self.filter = filter
        self.mode = mode
        if !showing { focusBefore = NSApp.keyWindow?.firstResponder }
        showing = true
        if self.text == text { refresh() } else { self.text = text }
        focusSerial += 1
        Log.app.info("go to: opened in \(mode == .main ? "the main list" : "message mode", privacy: .public)")
    }

    /// Closes the card. `givingFocusBack`: closed with nothing chosen (Escape, a click outside, ⌘K again), so the
    /// focus goes back to what had it as the card opened.
    func close(givingFocusBack: Bool = false) {
        guard showing else { return }
        showing = false
        stopAsking()
        account.account.paletteSave()
        let before = focusBefore
        focusBefore = nil
        guard givingFocusBack, let view = before as? NSView else { return }
        // Once SwiftUI has taken the card's field away, which leaves the window holding the focus.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
            guard let window = view.window, window.isKeyWindow else { return }
            window.makeFirstResponder(view)
        }
    }

    // MARK: Ranking

    private func stopAsking() {
        waiting?.cancel()
        waiting = nil
        cancel?.cancel()
        cancel = nil
        asking = false
    }

    /// Ranks again for the field's text: the main list, or message mode's.
    func refresh() {
        guard showing else { return }
        // Typing narrows the conversations with someone, while they show.
        if aside != nil, with != nil {
            rows = withRows()
            selectFirst()
            return
        }
        aside = nil
        with = nil
        stopAsking()
        if mode == .messages {
            refreshMessages()
            return
        }
        let results = palette.query(text: text)
        generation = results.generation
        rows = results.rows
        selectFirst()
        if results.askServer { askPeople(text, generation: results.generation) }
    }

    private func askPeople(_ asked: String, generation: UInt64) {
        let cancel = Cancel()
        self.cancel = cancel
        waiting = Task { [weak self, palette] in
            try? await Task.sleep(for: Self.serverPause)
            guard !Task.isCancelled, let self else { return }
            self.insertBeforeTail([paletteSearchingRow()])
            let found = (try? await palette.serverPeople(text: asked, generation: generation, cancel: cancel)) ?? []
            guard !Task.isCancelled, self.generation == generation else { return }
            self.removeSearching()
            if !found.isEmpty {
                self.insertBeforeTail(found)
                self.announce(paletteMoreResults(count: UInt32(found.count)))
            }
        }
    }

    private func refreshMessages() {
        let timeline = (commands?.row?.token).flatMap(TimelineModel.find)
        // Some account's server can be searched: message mode asks every connected account's.
        let connected = AppModel.shared.accounts.contains { $0.connected && $0.banner == nil }
        let page = palette.messages(text: text, filter: filter, open: timeline?.conversation, connected: connected)
        generation = page.generation
        rows = page.rows + (page.note.map { [$0] } ?? [])
        hasMore = false
        selectFirst()
        if let note = page.note, !page.rows.isEmpty { announce(note.title) }
        if page.askServer { askMessages(generation: page.generation, pause: true) }
    }

    private func askMessages(generation: UInt64, pause: Bool) {
        guard !asking else { return }
        asking = true
        let cancel = Cancel()
        self.cancel = cancel
        let (asked, filter) = (text, filter)
        waiting = Task { [weak self, palette] in
            if pause { try? await Task.sleep(for: Self.serverPause) }
            guard !Task.isCancelled, let self else { return }
            self.insertBeforeTail([paletteSearchingRow()])
            let page = try? await palette.moreMessages(text: asked, filter: filter, generation: generation, cancel: cancel)
            guard !Task.isCancelled, self.generation == generation else { return }
            self.asking = false
            self.removeSearching()
            guard let page else { return }
            self.hasMore = page.askServer
            if !page.rows.isEmpty {
                self.insertBeforeTail(page.rows)
                self.announce(paletteMoreResults(count: UInt32(page.rows.count)))
            } else if let note = page.note {
                self.insertBeforeTail([note])
                self.announce(note.title)
            }
            if self.selected == nil { self.selectFirst() }
        }
    }

    /// The rows after the results: "Searching the server…", a note, "Search messages for".
    private var tail: Int {
        rows.reversed().prefix { !Self.isResult($0) }.count
    }

    private static func isResult(_ row: PaletteRow) -> Bool {
        switch row.kind {
        case .searchMessages, .searching, .note: false
        default: true
        }
    }

    /// Rows put above the tail; the selected row stays selected wherever it moves.
    private func insertBeforeTail(_ added: [PaletteRow]) {
        let at = rows.count - tail
        rows.insert(contentsOf: added, at: at)
        if let selected, selected >= at { self.selected = selected + added.count }
    }

    private func removeSearching() {
        guard let index = rows.firstIndex(where: { $0.kind == .searching }) else { return }
        rows.remove(at: index)
        if let selected, selected > index { self.selected = selected - 1 }
    }

    private func announce(_ text: String) {
        announcement = (text, announcement.serial + 1)
    }

    // MARK: The selection

    private func selectFirst() {
        selected = rows.firstIndex(where: \.selectable)
    }

    /// Up, Down, Page Up and Page Down: the selection moves over the rows that can be chosen.
    func move(by step: Int) {
        let choosable = rows.indices.filter { rows[$0].selectable }
        guard !choosable.isEmpty else { return }
        let now = selected.flatMap { choosable.firstIndex(of: $0) } ?? (step > 0 ? -1 : choosable.count)
        selected = choosable[min(max(now + step, 0), choosable.count - 1)]
        if mode == .messages, hasMore, !asking, let selected, selected + Self.nearTheEnd >= rows.count - tail {
            askMessages(generation: generation, pause: false)
        }
    }

    var selectedRow: PaletteRow? { selected.flatMap { rows.indices.contains($0) ? rows[$0] : nil } }

    // MARK: Doing

    /// Return on a row: its one thing. A place opens, a command runs, a call row starts or joins its conversation's
    /// call, "Search messages for" goes to message mode, and a command that opens a list opens it in place.
    func activate() {
        guard let row = selectedRow, let commands else { return }
        switch row.kind {
        case .searching, .note, .heading:
            return
        case .searchMessages:
            toMessages(text.trimmingCharacters(in: .whitespaces))
        case .message:
            close()
            if let token = row.conversation?.token ?? row.id.split(separator: ":").dropFirst().first.map(String.init), let id = row.messageId {
                openMessage(token: token, id: id)
            }
        case .conversation:
            palette.picked(id: row.id, text: text)
            close()
            if let token = row.conversation?.token { openConversation(token, typing: true) }
        case .person:
            palette.picked(id: row.id, text: text)
            close()
            if let user = row.user { openPerson(user, name: row.title, account: row.account) }
        case .call, .videoCall:
            // The conversation opens and its call begins, or is joined, as its toolbar's call button does.
            palette.picked(id: row.id, text: text)
            close()
            if let token = row.conversation?.token {
                openConversation(token)
                CallModel.shared.begin(token, entry: .start, video: row.kind == .videoCall)
            }
        case .command:
            palette.picked(id: row.id, text: text)
            let name = String(row.id.dropFirst("cmd:".count))
            // Go To's own lists change the card in place, its field empty for typing. Closed first and shown again by
            // the command, the card would go as it came back (Linux's bug).
            if row.opensList {
                inPlace(name)
                return
            }
            close()
            // After the card has gone and the focus is back, so an area or a sheet keeps it.
            DispatchQueue.main.async { commands.run(name) }
        case .setting:
            palette.picked(id: row.id, text: text)
            close()
            commands.openSettings()
        }
    }

    /// A command that opens one of Go To's lists in place: message mode, narrowed to the open conversation or its
    /// other person for Search Messages Here and Messages from, or the conversations with them.
    func inPlace(_ name: String) {
        let open = palette.openRow()
        switch name {
        case "search-here":
            guard let conversation = open?.conversation else { return }
            filter = .in(token: conversation.token, name: conversation.name)
            toMessages("")
        case "messages-from":
            guard let open, let user = open.user else { return }
            filter = .from(user: user, name: open.title)
            toMessages("")
        case "conversations-with":
            guard let open, let user = open.user else { return }
            showConversationsWith(user: user, name: open.title, account: open.account)
        default:
            toMessages("")
        }
        focusSerial += 1
    }

    /// A menu item of one of Go To's lists (Search Messages Here, Conversations with, Messages from): the card opens on
    /// it.
    func openList(_ name: String) {
        open(mode: .main, text: "")
        inPlace(name)
        openedAtList = true
    }

    /// One of Go To's rows chosen in the sidebar's field (a person, a command, "Search messages for"): what the card
    /// does with it. Message mode opens with the field's text and its first token as the filter.
    func run(_ row: PaletteRow, typed: String, filter: MessageFilter) {
        guard let commands else { return }
        switch row.kind {
        case .searchMessages:
            open(mode: .messages, text: typed.trimmingCharacters(in: .whitespaces), filter: filter)
        case .person:
            if let user = row.user { openPerson(user, name: row.title, account: row.account) }
        case .command:
            let name = String(row.id.dropFirst("cmd:".count))
            // Search Messages opens the card in message mode with an empty field, not with the timeline's selection
            // as ⇧⌘K does.
            if name == Self.searchMessages {
                open(mode: .messages, text: "")
                return
            }
            if row.opensList {
                openList(name)
                return
            }
            DispatchQueue.main.async { commands.run(name) }
        case .setting:
            commands.openSettings()
        case .conversation:
            if let token = row.conversation?.token { openConversation(token, typing: true) }
        default:
            return
        }
    }

    /// Opens a conversation in the main window, as the sidebar does; a conversation window's choice opens there too.
    /// With `typing`, the focus goes to its composer once it shows, as ⌘L puts it, so the next keys write; where the
    /// person may not write (no composer), to its messages.
    private func openConversation(_ token: String, typing: Bool = false) {
        guard let commands else { return }
        if commands.ownToken != nil { commands.openMain() }
        commands.list.selectionChanged(to: token, byKeyboard: false, bringForward: commands.openWindow)
        guard typing else { return }
        Task {
            // Up to 6 s for the conversation to load, then a second for its composer to be drawn.
            var drawnFor = 0
            for _ in 0..<70 {
                if let timeline = TimelineModel.find(token), timeline.conversation != nil, timeline.loaded {
                    if timeline.composer.focus() { return }
                    drawnFor += 1
                    if drawnFor >= 10 {
                        if let table = timeline.table?.table { table.window?.makeFirstResponder(table) }
                        return
                    }
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    /// Someone without a one-to-one (or its row's Chat): an empty composer for them in the main window; the
    /// conversation is made with the first message.
    private func openPerson(_ user: String, name: String, account: String?) {
        guard let commands else { return }
        if commands.ownToken != nil { commands.openMain() }
        commands.list.write(to: PersonDraft(user: user, name: name, account: account))
    }

    /// Goes to a message: its conversation opens, the timeline goes to it once it is there, and the composer takes the
    /// focus, so the next keys write the answer.
    private func openMessage(token: String, id: Int64) {
        guard let commands else { return }
        openConversation(token)
        Task {
            for _ in 0..<60 {
                if let timeline = TimelineModel.find(token), timeline.conversation != nil, timeline.loaded {
                    timeline.goTo(id)
                    timeline.composer.focus()
                    return
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
            _ = commands
        }
    }

    /// From the main list to message mode, with `term` typed.
    func toMessages(_ term: String) {
        // From the main list (or a list in place over it): Escape goes back to it, with the text it had.
        if mode == .main { fromMain = aside?.text ?? text }
        aside = nil
        with = nil
        mode = .messages
        announce(palettePlaceholder(messages: true) + (paletteFilterChip(filter: filter).map { ", " + $0 } ?? ""))
        if text == term { refresh() } else { text = term }
    }

    /// ⌘K in message mode: back to the main list with the text.
    func toMain() {
        aside = nil
        with = nil
        fromMain = nil
        openedAtList = false
        filter = .everywhere
        mode = .main
        refresh()
    }

    /// Escape: from the conversations with someone back to the results, from message mode back to the main list it
    /// came from, with the text it had; at the top, the card closes.
    func escape() {
        if openedAtList {
            close(givingFocusBack: true)
            return
        }
        if leaveAside() { return }
        if mode == .messages, let back = fromMain {
            fromMain = nil
            filter = .everywhere
            mode = .main
            if text == back { refresh() } else { text = back }
            announce(tr("Go To", comment: "What VoiceOver hears when Escape goes back from Go To's message search to its main list."))
            return
        }
        close(givingFocusBack: true)
    }

    /// Backspace in an empty field: back from the conversations with someone; in message mode the filter goes first,
    /// then message mode.
    func backspaceAtStart() -> Bool {
        if aside != nil, text.isEmpty { return openedAtList || leaveAside() }
        guard mode == .messages else { return false }
        if filter != .everywhere {
            filter = .everywhere
            refresh()
        } else if text.isEmpty {
            toMain()
        } else {
            return false
        }
        return true
    }

    private func showAside(_ shown: [PaletteRow]) {
        if aside == nil { aside = (rows, selected, text) }
        stopAsking()
        rows = shown
        // The text that found the command is not what narrows the list: emptied without ranking again.
        settingText = true
        text = ""
        settingText = false
        selectFirst()
    }

    /// Escape or Delete in the empty field over the conversations with someone: back to the results as they were.
    @discardableResult func leaveAside() -> Bool {
        guard let aside else { return false }
        with = nil
        self.aside = nil
        stopAsking()
        // The rows kept are this text's: not ranked again.
        settingText = true
        text = aside.text
        settingText = false
        rows = aside.rows
        selected = aside.selected
        return true
    }

    /// The conversations with someone (Conversations with Anna), in place of the results: those the app has seen at
    /// once, then the groups not seen yet are asked for their members, and those holding them added below. Typing
    /// narrows them.
    private func showConversationsWith(user: String, name: String, account: String?) {
        let found = palette.conversationsWith(user: user, name: name, account: account)
        guard let heading = found.first else { return }
        with = (heading, name, Array(found.dropFirst()), true)
        showAside(withRows())
        announce(heading.title)
        let cancel = Cancel()
        self.cancel = cancel
        waiting = Task { [weak self, palette] in
            let more = (try? await palette.moreConversationsWith(user: user, account: account, cancel: cancel)) ?? []
            guard !Task.isCancelled, let self, self.aside != nil, var with = self.with else { return }
            let shown = Set(with.rows.map(\.id))
            let added = more.filter { !shown.contains($0.id) }
            with.rows += added
            with.waiting = false
            self.with = with
            self.rows = self.withRows()
            if !added.isEmpty { self.announce(paletteMoreResults(count: UInt32(added.count))) }
            if self.selected == nil { self.selectFirst() }
        }
    }

    /// The conversations with someone that match the text (all of them for none), under their heading, with
    /// "Searching the server…" while groups are asked for their members, and a note when none shows once they answered.
    private func withRows() -> [PaletteRow] {
        guard let with else { return [] }
        let narrowed = palette.narrow(rows: with.rows, text: text)
        let typed = !text.trimmingCharacters(in: .whitespaces).isEmpty
        let end = with.waiting ? [paletteSearchingRow()] : (narrowed.isEmpty ? [paletteNoneWithRow(name: with.name, typed: typed)] : [])
        return [with.heading] + narrowed + end
    }

    /// The text selected in the key window's message (a read-only text view), for ⇧⌘K to search for.
    static func selectedText() -> String? {
        guard let view = NSApp.keyWindow?.firstResponder as? NSTextView, !view.isEditable else { return nil }
        let text = (view.string as NSString).substring(with: view.selectedRange())
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return text.isEmpty ? nil : text
    }

    /// The filter's chip, in message mode.
    var chip: String? { paletteFilterChip(filter: filter) }
}

extension TimelineModel {
    private static var open: [String: WeakTimeline] = [:]
    /// The call window's Chat inspector's timeline, while it is open: not found by `find`, closed at Quit.
    private static var besideCallOpen = WeakTimeline()

    /// The open timeline of a conversation, in the main window or a window of its own (not the call window's Chat
    /// inspector, a second view of it).
    static func find(_ token: String) -> TimelineModel? {
        open[token]?.model
    }

    func registerOpen() {
        if besideCall { Self.besideCallOpen = WeakTimeline(model: self) } else { Self.open[token] = WeakTimeline(model: self) }
    }

    func unregisterOpen() {
        if besideCall {
            if Self.besideCallOpen.model === self { Self.besideCallOpen = WeakTimeline() }
        } else if Self.open[token]?.model === self {
            Self.open[token] = nil
        }
    }

    /// The app quits: every open timeline tells where its view is now, while its window still shows as it was left,
    /// keeps its draft, and closes, waiting (two seconds at most, the bridge's) for each conversation to leave and
    /// write its cache with the run around that place, as Linux's Quit does. Otherwise the next launch has the place
    /// without the messages around it, and Talk lists the person in the conversation until the session expires.
    static func quitting() async {
        var closing: [Conversation] = []
        for model in open.values.compactMap(\.model) + [besideCallOpen.model].compactMap({ $0 }) {
            model.table?.quitting()
            model.composer.saveDraft()
            if let conversation = model.conversation { closing.append(conversation) }
        }
        await withTaskGroup(of: Void.self) { group in
            for conversation in closing { group.addTask { await conversation.closeForQuit() } }
        }
        Log.app.info("quit: \(closing.count, privacy: .public) conversations closed")
    }
}

struct WeakTimeline {
    weak var model: TimelineModel?
}
