import AppKit
import Foundation
import Observation
import VoxCore

/// The open conversation's timeline (ROADMAP.md, M3, step 5; ARCHITECTURE.md, "The timeline on the Mac"): the bridge's
/// `Conversation`, its rows as the table shows them, and what comes with them (link cards, the typing line, the pin,
/// the jump button's count). The bridge tells each change as removals, insertions and changes in place; they come here
/// in order through an `AsyncStream`, on the main actor, and the table applies the same (`TimelineTable`).
@MainActor
@Observable
final class TimelineModel {
    let token: String
    let isGroup: Bool
    private(set) var rows: [TimelineRow] = []
    private(set) var hasOlder = true
    private(set) var lastCommonRead: Int64?
    private(set) var typingLine = ""
    private(set) var pin: PinView?
    private(set) var unreadBelow: UInt32 = 0
    /// The threads whose summaries have new replies, the newest first (`vox_core::threads`): the pill at the foot,
    /// the toolbar's Threads count and the popover's marked rows.
    private(set) var unreadThreads: [UnreadThread] = []
    /// The pill's words while threads have new replies ("New reply in Release date").
    private(set) var threadAttention: String?
    /// Link cards by message, once asked for: none when the message has none.
    private(set) var cards: [Int64: LinkCard?] = [:]
    /// What failed, said under the toolbar until closed.
    var problem: String?
    /// The breakout bar's words and buttons over this conversation, where its place has them (`BreakoutBannerLoader`).
    var breakoutBanner: BreakoutBanner? {
        didSet { if (oldValue == nil) != (breakoutBanner == nil) { table?.pinChanged() } }
    }
    /// An outcome said in passing under the toolbar ("Scheduled for ..."), for a few seconds.
    var notice: String? {
        didSet {
            noticeTask?.cancel()
            guard notice != nil else { return }
            noticeTask = Task { [weak self] in
                try? await Task.sleep(for: .seconds(6))
                guard !Task.isCancelled else { return }
                self?.notice = nil
            }
        }
    }
    @ObservationIgnored private var noticeTask: Task<Void, Never>?
    /// The view is at the foot, following it: the jump button hides.
    var atFoot = true
    /// The composer at the foot (step 6).
    let composer: ComposerModel
    /// Files on their way: how far each got, 0 to 1, by the pending message's reference.
    private(set) var progress: [String: Double] = [:]
    /// Folded runs of system messages opened by a click on "N more".
    private(set) var unfolded: Set<UInt64> = []
    /// Waiting for older messages.
    private(set) var loadingOlder = false
    /// The server's messages have come (not only the cache).
    private(set) var loaded = false
    /// The message with the keyboard's focus (the timeline's selected row, while the timeline or a bubble's text has
    /// the focus): what the Message menu acts on, and where the hover bar shows without the pointer.
    private(set) var focusedRow: UInt64?
    /// The row under the pointer, from the table (`TimelineTable.pointerMayHaveMoved`): the one row whose hover bar
    /// shows by the pointer; while the pointer is over a row, the focused message's bar gives way to it. One value for
    /// the whole table, worked out again after each move, scroll and change, as a row that moves under a still pointer
    /// gets no exit of its own.
    var hoveredRow: UInt64?
    /// The message whose reaction popover is open: its hover bar stays while it is.
    var reactingTo: Int64?
    /// Forward…'s sheet: the message it forwards.
    var forwarding: MessageView?
    /// Scheduled Messages' sheet shows.
    var showingScheduled = false
    /// The poll sheet: the poll it shows (its card, the inspector's Shared).
    var openingPoll: PollRef?
    /// New Poll…'s sheet shows.
    var creatingPoll = false
    /// New Thread…'s sheet shows.
    var startingThread = false
    /// The thread pane, in the inspector's place: the thread it shows (docs/mac-design.md, "Threads").
    var threadPane: ThreadRef?
    /// Reply in Thread asked for the pane's field: it takes the focus when this changes.
    var threadFieldSerial = 0
    /// Breakout Rooms…' sheet shows (moderators).
    var showingBreakoutRooms = false
    /// Where the conversation opened (`vox_core::reading_place`), once open: the table places its view there.
    private(set) var opening: ReadingOpening?
    /// Find in Conversation (⌘F): the find bar and what it found (`FindModel`).
    let finding = FindModel()
    /// What the person may do here now, as the store has it (the bridge tells it as the conversation opens and as it
    /// changes, `TimelineEvent.here`): observed, so the rows' chips, hover bars and VoiceOver actions, and the
    /// composer, are drawn again when it changes. None before the conversation is open.
    private(set) var here: Here?
    /// The conversation's details and participants as the store has them (`TimelineEvent.details`, `.people`), for
    /// the details inspector (`DetailsModel`): told as the conversation opens and as they change, from any device.
    /// The participants come once the inspector wants them (`Account.wantParticipants`), with why they could not be
    /// fetched where they could not.
    private(set) var details: ConversationDetails?
    private(set) var people: People?
    private(set) var peopleFailure: String?

    /// The table, told each change after the rows are updated.
    @ObservationIgnored weak var table: TimelineTable?

    /// Observed: rows drawn from the cache before the conversation is open ask for their pictures once it is.
    private(set) var conversation: Conversation?
    @ObservationIgnored private let account: Account
    @ObservationIgnored private var events: Task<Void, Never>?
    @ObservationIgnored private var asked: Set<Int64> = []

    /// The call window's Chat inspector's timeline, beside the call (ARCHITECTURE.md, "One conversation in two
    /// places"): a second view of the conversation where the main window shows it too, opened at the newest, keeping no
    /// reading place, and not the one the menus and Go To find for the conversation (`find`), which is the main
    /// window's.
    let besideCall: Bool

    init(token: String, name: String, isGroup: Bool, account: Account, besideCall: Bool = false) {
        self.token = token
        self.isGroup = isGroup
        self.account = account
        self.besideCall = besideCall
        composer = ComposerModel(name: name)
        composer.timeline = self
        finding.timeline = self
    }

    /// The account, for what reaches beyond the conversation (Find's search).
    var accountForSearch: Account { account }

    /// Opens it: the cached newest messages come at once, then the server's.
    func open(shown: Bool) {
        guard conversation == nil else { return }
        // The bridge tells the rows from none: a model opened again would keep the ones it had under them.
        if !rows.isEmpty { Log.app.error("timeline: opened again holding \(self.rows.count, privacy: .public) rows") }
        let (stream, continuation) = AsyncStream<TimelineEvent>.makeStream()
        events = Task { [weak self] in
            for await event in stream {
                self?.handle(event)
            }
        }
        do {
            let listener = TimelineListenerBox(continuation)
            conversation = besideCall
                ? try account.openConversationBesideCall(token: token, listener: listener, files: OutgoingFiles.shared, shown: shown)
                : try account.openConversation(token: token, listener: listener, files: OutgoingFiles.shared, shown: shown)
            Log.app.info("timeline: opened a conversation\(self.besideCall ? " beside the call" : "", privacy: .public)")
            registerOpen()
            conversation?.setSaying(saying: saying)
            opening = conversation?.opening()
            composer.restoreDraft()
        } catch {
            problem = error.saying(.openConversation)
            Log.app.error("timeline: opening failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Opens it where it could not open yet: picked from the cached list before the account had connected.
    func openIfNotOpened() {
        guard conversation == nil, problem != nil else { return }
        problem = nil
        open(shown: true)
    }

    func close() {
        unregisterOpen()
        // A voice message of this conversation stops with it, as a conversation left in Messages stops its audio.
        VoicePlayback.shared.closed(table: table)
        composer.saveDraft()
        conversation?.close()
        conversation = nil
        events?.cancel()
        events = nil
        Log.app.info("timeline: closed a conversation")
    }

    // MARK: Events

    private func handle(_ event: TimelineEvent) {
        switch event {
        case .changed:
            // Woken once for however many changes came: one diff, laid out now (docs/store.md, 7.1).
            if let change = conversation?.take() { apply(change) }
        case .typing(let line):
            typingLine = line
            table?.typingChanged()
        case .preview(let id, let card):
            cards[id] = .some(card)
            table?.contentChanged(message: id)
        case .pin(let pin):
            self.pin = pin
            table?.pinChanged()
        case .here(let here):
            follow(here)
        case .details(let details):
            self.details = details
        case .people(let people, let failure):
            if let people { self.people = people }
            peopleFailure = failure
        case .problem(let text):
            // The line in the composer's place already says it (the lobby holding the history back), as on Linux.
            if here?.silence != text { problem = text }
        case .problemOver(let text):
            // The connection is back: the bar goes if it still says that.
            if problem == text { problem = nil }
        case .done:
            break
        case .gone, .signedOut:
            break
        case .takenBack(let text, let replyTo, let replyFrom):
            composer.takenBack(text, replyTo: replyTo, replyFrom: replyFrom)
        case .progress(let reference, let done, let total):
            progress[reference] = total > 0 ? Double(done) / Double(total) : 0
            if done >= total { progress[reference] = nil }
        case .revealed(let id, let found):
            // The place the conversation was left at, loaded around it, or not found (the newest stay).
            if table?.revealedPlace(id, found: found) == true { break }
            if found == true { table?.scrollTo(message: id) }
        case .editFailed(let id, let text, let reason):
            composer.editFailed(id, text: text, reason: reason)
        case .markedUnread(let done, let before):
            if done, let before { markedUnread(before: before) }
        case .composerBar(let bar):
            composer.barChanged(bar)
        case .draft(let parts, let bar):
            composer.followDraft(parts, bar: bar)
        case .arrived(let text):
            // New messages from others, gathered and worded by the core (`vox_core::arrivals`), said at a low priority
            // so they wait for what VoiceOver is saying.
            guard saying else { break }
            NSAccessibility.post(element: table?.table.window ?? NSApp as Any, notification: .announcementRequested,
                                 userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.low.rawValue])
        }
    }

    // MARK: Arrivals

    /// Whether new messages from others are said as they arrive: the timeline shows in the key window of the active
    /// app (`TimelineTable.followSaying`), as Linux says them while its window has the focus.
    @ObservationIgnored private(set) var saying = false

    func setSaying(_ saying: Bool) {
        guard saying != self.saying else { return }
        self.saying = saying
        conversation?.setSaying(saying: saying)
        Log.app.info("timeline: new messages said \(saying, privacy: .public)\(self.besideCall ? " beside the call" : "", privacy: .public)")
    }

    private func apply(_ change: TimelineChange) {
        var next = rows
        for index in change.removed.sorted(by: >) where Int(index) < next.count {
            next.remove(at: Int(index))
        }
        for placed in change.inserted.sorted(by: { $0.index < $1.index }) {
            next.insert(placed.row, at: min(Int(placed.index), next.count))
        }
        for placed in change.changed where Int(placed.index) < next.count {
            next[Int(placed.index)] = placed.row
        }
        let commonReadMoved = change.lastCommonRead != lastCommonRead
        rows = next
        hasOlder = change.hasOlder
        lastCommonRead = change.lastCommonRead
        unreadBelow = change.unreadBelow
        unreadThreads = change.unreadThreads
        let pillChanged = (threadAttention == nil) != (change.threadAttention == nil)
        threadAttention = change.threadAttention
        if !change.cached { loaded = true }
        loadingOlder = false
        table?.apply(change, commonReadMoved: commonReadMoved)
        // The pill's room at the foot, once the rows are in.
        if pillChanged { table?.pinChanged() }
    }

    /// What the person may do here changed in the store (a list, a fetch after a refusal, another device; the bridge's
    /// `TimelineEvent.here`, in every view of the conversation): the composer gives way to the line, or comes back
    /// with its draft, and the rows follow.
    private func follow(_ here: Here) {
        guard here != self.here else { return }
        let wrote = self.here.map { $0.silence == nil } ?? true
        self.here = here
        if wrote && here.silence != nil { composer.silenced() }
        if problem != nil && problem == here.silence { problem = nil }
        Log.app.info("timeline: what may be done here changed")
    }

    // MARK: What the table asks

    /// A message's link card, asked for once when its row is first shown.
    func card(for message: MessageView) -> LinkCard? {
        guard message.link != nil else { return nil }
        if let known = cards[message.id] { return known }
        if !asked.contains(message.id) {
            asked.insert(message.id)
            conversation?.preview(id: message.id)
        }
        return nil
    }

    func toggleFold(_ row: UInt64) {
        if unfolded.contains(row) { unfolded.remove(row) } else { unfolded.insert(row) }
    }

    func loadOlder() {
        guard hasOlder, !loadingOlder, loaded, let conversation else { return }
        loadingOlder = true
        conversation.loadOlder()
    }

    /// Reply: the composer replies to the message.
    func reply(to message: MessageView) {
        guard message.replyable else { return }
        composer.startReply(message.id)
    }

    /// Edit: one's own message in the composer, mentions as tokens.
    func startEdit(_ message: MessageView) {
        composer.startEdit(message.id)
    }

    /// The rows on screen were seen: the newest message they stand for, their keys (a thread's summary or a reply
    /// under it sees its thread), and whether the view is at the foot (`Conversation.saw`).
    func seen(_ newest: Int64, keys: [String], atFoot: Bool) {
        guard let conversation else { return }
        conversation.saw(newest: newest, keys: keys, atFoot: atFoot)
        unreadBelow = conversation.unreadBelow()
    }

    func react(_ message: Int64, _ emoji: String) { conversation?.react(id: message, emoji: emoji) }
    func delete(_ message: Int64) { conversation?.delete(id: message) }
    func edit(_ message: Int64, _ text: String) { conversation?.edit(id: message, text: text) }
    func pin(_ message: Int64, _ pinned: Bool) { conversation?.pin(id: message, pinned: pinned) }
    func hidePin(_ message: Int64) { conversation?.hidePin(id: message) }
    func retry(_ reference: String) { conversation?.retry(referenceId: reference) }
    func discard(_ reference: String) { conversation?.discard(referenceId: reference) }
    func takeBack(_ reference: String) { conversation?.takeBack(referenceId: reference) }
    func markUnread(from message: Int64) {
        markUnreadFrom = message
        conversation?.markUnreadFrom(id: message)
    }
    func openThread(_ root: Int64, _ open: Bool) { conversation?.openThread(root: root, open: open) }
    func fillGap(after: Int64, before: Int64) { conversation?.fillGap(after: after, before: before, fromNewer: true) }
    func quickReactions() -> [String] { conversation?.quickReactions() ?? ["👍", "❤️", "😂", "😮", "😢", "🎉"] }
    func messageLink(_ message: Int64) -> String? { conversation?.messageLink(id: message) }
    /// What the person may do to a message now (the core's `allowed`), asked as its menu opens.
    func actions(_ message: Int64) -> MessageActions {
        conversation?.actions(id: message) ?? MessageActions(react: false, reply: false, replyInThread: false, edit: false, delete: false,
                                                             pin: false, forward: false, remind: false, markUnread: false)
    }

    /// Whether Reply Privately is offered on a message (the core's `allowed`, `Conversation.privateReply`): never in a
    /// one-to-one.
    func offersPrivateReply(_ message: Int64) -> Bool {
        isGroup && conversation?.privateReply(id: message) != nil
    }

    /// The conversations a message may be forwarded to, for what is typed, in the core's order
    /// (`vox_core::forward::targets`).
    func forwardTargets(_ filter: String) -> [ConversationRow] {
        account.forwardTargets(from: token, filter: filter)
    }

    /// What forwarding `message` would leave out, said as Forward…'s sheet opens, and whether anything goes.
    func forwardPreview(_ message: MessageView) -> ForwardPreview {
        conversation?.forwardPreview(id: message.id) ?? ForwardPreview(withheld: nil, sends: false)
    }

    /// Forwards `message` to each of `targets`, with `note` first: where it went said in passing, what failed in the
    /// problem bar, each in the core's words.
    func forward(_ message: MessageView, to targets: [String], note: String) {
        guard let conversation else { return }
        Task {
            do {
                let outcome = try await conversation.forward(id: message.id, targets: targets, note: note)
                if let said = outcome.said { notice = said }
                if !outcome.problems.isEmpty { problem = outcome.problems.joined(separator: "\n") }
                Log.app.info("timeline: forwarded a message to \(outcome.reached, privacy: .public) of \(targets.count, privacy: .public) conversations")
            } catch {
                problem = error.saying(.send)
            }
        }
    }

    /// The account, for the scheduled messages and the conversation's picture.
    var accountForDetails: Account { account }

    /// Remind Me: Talk notifies the account about the message at `date`; a failure is said in the problem bar.
    func remind(_ message: Int64, at date: Date) {
        guard let conversation else { return }
        Task {
            do {
                try await conversation.setReminder(id: message, at: Later.seconds(date))
                notice = tr("Reminder set for {when}", ["when": date.formatted(date: .abbreviated, time: .shortened)], comment: "Said once Remind Me is set. {when} is the date and time of the reminder.")
                Log.app.info("timeline: reminder set")
            } catch {
                problem = error.saying(.remind)
            }
        }
    }

    // MARK: Undo

    /// The message Mark Unread from Here was last asked for, for Redo.
    @ObservationIgnored private var markUnreadFrom: Int64?

    /// Mark Unread from Here was taken: Edit > Undo Mark Unread puts the read marker back (Linux's toast's Undo). While
    /// the conversation is open, the line and the marker go back together; after it closed, the marker alone. Redo
    /// marks it unread from the same message again.
    private func markedUnread(before marker: Int64) {
        let token = self.token, from = markUnreadFrom
        let account = self.account
        let manager = table?.table.window?.undoManager ?? UndoAction.manager
        UndoAction.register(manager, name: tr("Mark Unread", comment: "The Edit menu's Undo item's name after Mark Unread from Here: Undo Mark Unread.")) {
            if let open = TimelineModel.find(token), open.conversation?.undoMarkUnread() == true {
                Log.app.info("timeline: undid Mark Unread from Here")
            } else {
                Task { try? await account.act(token: token, action: .moveReadMarker(marker: marker), gesture: .undo) }
                Log.app.info("timeline: undid Mark Unread from Here, closed")
            }
            if let from {
                UndoAction.register(manager, name: tr("Mark Unread", comment: "The Edit menu's Undo item's name after Mark Unread from Here: Undo Mark Unread.")) { TimelineModel.find(token)?.markUnread(from: from) }
            }
        }
    }

    // MARK: The focused message

    /// The timeline's focus moved (its selection, or the focus into or out of it): the Message menu follows.
    func focusChanged(row: UInt64?) {
        if focusedRow != row { focusedRow = row }
    }

    /// The focused message, with all its row's files (a run of pictures is one row).
    var focused: (message: MessageView, files: [FileView])? {
        guard let id = focusedRow, let row = rows.first(where: { $0.id == id }) else { return nil }
        return row.content.messageAndFiles
    }

    /// The "New Messages" line shows: View > Jump to New Messages goes to it.
    var hasNewMessagesLine: Bool { rows.contains { if case .newMessages = $0.content { true } else { false } } }

    /// The focused row's message not sent yet, for Message > Retry and Discard.
    var focusedPending: PendingView? {
        guard let id = focusedRow, let row = rows.first(where: { $0.id == id }), case .pending(let pending) = row.content else { return nil }
        return pending
    }

    /// The newest message from someone else, for ⌘T with no message focused (as Messages does).
    var newestFromOthers: MessageView? {
        for row in rows.reversed() {
            if let (message, _) = row.content.messageAndFiles, !message.own, !message.deleted { return message }
        }
        return nil
    }

    /// Goes to a message: its row if shown, else the server loads around it. Going to a message wins over the place
    /// the conversation was left at.
    func goTo(_ message: Int64) {
        table?.dropPlace()
        if conversation?.indexOfMessage(id: message) != nil {
            table?.scrollTo(message: message)
        } else {
            conversation?.reveal(id: message)
        }
    }

    // MARK: Reply Privately

    /// Reply Privately (the message menu, the Message menu, VoiceOver's actions), where the core offers it
    /// (`Conversation.privateReply`): the one-to-one with the author, opened or made (the server answers the one there
    /// is), shown, and the reply started in its composer with the message quoted. A refusal is said in the problem
    /// bar, in the core's words.
    func replyPrivately(_ message: MessageView) {
        guard let start = conversation?.privateReply(id: message.id) else { return }
        let account = self.account
        Task {
            do {
                try await Opening.replyPrivately(start, account: account)
            } catch {
                problem = error.saying(.startConversation)
            }
        }
    }

    /// Where a reply's quote goes when it is a private reply's (a one-to-one's message quoting a group's): the group,
    /// at the message, and the quote's author line ("Ben in Plans"). None for a quote of this conversation.
    func quotedPlace(_ message: Int64) -> QuotedPlace? {
        guard !isGroup else { return nil }
        return conversation?.quotedPlace(id: message)
    }

    /// A reply's quote was clicked: a private reply's opens the group at the message, any other goes to the message
    /// here.
    func openQuote(of message: MessageView) {
        guard let reply = message.reply else { return }
        if let place = quotedPlace(message.id) {
            Log.app.info("timeline: a private reply's quote opens the group")
            Opening.show(place.token, at: place.messageId)
        } else {
            goTo(reply.id)
        }
    }

    func setShown(_ shown: Bool) { conversation?.setShown(shown: shown) }

    /// The pane's window has the focus or not: shown without it, the session turns inactive a minute later
    /// (`vox_core::attention`), as Talk web's does.
    func setFocused(_ focused: Bool) { conversation?.setFocused(focused: focused) }

    /// Loads the messages around one not shown (the place left at), without going to it: `Revealed` answers.
    func reveal(_ message: Int64) { conversation?.reveal(id: message) }

    /// The view was left (another conversation opened, the window closed, the app quit): where it was, for opening it
    /// there again, in this session or after a new start (`vox_core::reading_place`).
    func leaveReadingPlace(atNewest: Bool, onScreen: [OnScreen]) {
        // Beside a call the chat is read as it goes: the main window's place stays.
        guard !besideCall else { return }
        account.leaveReadingPlace(token: token, atNewest: atNewest, onScreen: onScreen)
    }

    // MARK: Threads and polls

    /// Opens a thread in the thread pane, in the inspector's place.
    func showThread(_ id: Int64, title: String) {
        if threadPane?.id != id { threadPane = ThreadRef(id: id, title: title) }
        Log.app.info("threads: opened the thread pane")
    }

    /// Reply in Thread (⇧⌘R, the hover bar, the menus): the message's thread in the pane, its field focused.
    func replyInThread(_ message: MessageView) {
        guard let thread = message.threadId else { return }
        showThread(thread, title: threadTitle(thread) ?? "")
        threadFieldSerial += 1
    }

    /// A thread was renamed here (the pane's header, the Threads list): the pane, where it shows it, takes the new title
    /// at once, before the server's `thread_renamed` comes back.
    func threadRenamed(_ item: ThreadItem) {
        if threadPane?.id == item.id { threadPane?.title = item.title }
    }

    /// The new replies of one thread, 0 for none.
    func unreadReplies(in thread: Int64) -> UInt32 { unreadThreads.first { $0.root == thread }?.replies ?? 0 }

    /// The pill's click: the newest thread with new replies, its summary gone to and opened in place, where its replies
    /// are seen.
    func goToUnreadThread() {
        guard let first = unreadThreads.first else { return }
        openThread(first.root, true)
        table?.scrollTo(key: "t\(first.root)")
        Log.app.info("threads: went to a thread with new replies")
    }

    /// The thread pane shows a thread up to this reply: its summary drops its mark.
    func sawThread(_ root: Int64, upTo: Int64) { conversation?.sawThread(root: root, upTo: upTo) }

    /// A thread's title where the timeline shows its summary.
    func threadTitle(_ thread: Int64) -> String? {
        for row in rows {
            if case .thread(let view) = row.content, view.root == thread { return view.title }
        }
        return nil
    }

    /// A thread's summary as the timeline shows it, for the pane to follow its count.
    func threadSummary(_ thread: Int64) -> ThreadView? {
        for row in rows {
            if case .thread(let view) = row.content, view.root == thread { return view }
        }
        return nil
    }

    func openPoll(_ id: Int64) { openingPoll = PollRef(id: id) }
    func cameBack() { conversation?.cameBack() }
}

/// A poll to show in the poll sheet, by its id.
struct PollRef: Identifiable, Hashable {
    let id: Int64
}

/// The thread the thread pane shows: its first message's id, and its title as known when it opened.
struct ThreadRef: Equatable {
    let id: Int64
    var title: String
}

/// The bridge's events into the stream the model reads, in order; the day and the time as the person's calendar and
/// clock say them, asked while the bridge lays rows out.
final class TimelineListenerBox: TimelineListener {
    let continuation: AsyncStream<TimelineEvent>.Continuation

    init(_ continuation: AsyncStream<TimelineEvent>.Continuation) {
        self.continuation = continuation
    }

    func event(event: TimelineEvent) {
        continuation.yield(event)
    }

    func day(timestamp: Int64) -> Int32 {
        TimelineFormat.dayNumber(timestamp)
    }

    func clock(timestamp: Int64) -> String {
        TimelineFormat.clock(timestamp)
    }
}

/// Days and times as the person's calendar and clock say them.
enum TimelineFormat {
    static func date(_ timestamp: Int64) -> Date { Date(timeIntervalSince1970: TimeInterval(timestamp)) }

    /// A number that grows by one a day, in the person's calendar and time zone.
    static func dayNumber(_ timestamp: Int64) -> Int32 {
        let calendar = Calendar.current
        let start = calendar.startOfDay(for: date(timestamp))
        let days = calendar.dateComponents([.day], from: Date(timeIntervalSince1970: 0), to: start).day ?? 0
        return Int32(clamping: days)
    }

    static func clock(_ timestamp: Int64) -> String {
        date(timestamp).formatted(date: .omitted, time: .shortened)
    }

    /// The time line between runs, as Messages words it: "Today 15.09", "Yesterday 15.09", the weekday and the time
    /// within a week, else "Sun 6 Dec at 15.09" (the year too in another year), in the Mac's own formats.
    static func line(_ timestamp: Int64, now: Date = Date()) -> String {
        let calendar = Calendar.current
        let day = date(timestamp)
        let time = clock(timestamp)
        if calendar.isDateInToday(day) { return tr("Today {time}", ["time": time], comment: "The time line between messages, as Messages words it. {time} is the time of day (15.09).") }
        if calendar.isDateInYesterday(day) { return tr("Yesterday {time}", ["time": time], comment: "The time line between messages, as Messages words it. {time} is the time of day (15.09).") }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: day), to: calendar.startOfDay(for: now)).day ?? 0
        if days < 7 && days > 0 { return tr("{weekday} {time}", ["weekday": day.formatted(.dateTime.weekday(.wide)), "time": time], comment: "The time line between messages within a week. {weekday} is the day's name from the system (Tuesday), {time} the time of day.") }
        if calendar.isDate(day, equalTo: now, toGranularity: .year) {
            return tr("{date} at {time}", ["date": day.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated)), "time": time], comment: "The time line between messages before this week. {date} is the date from the system (Sun 6 Dec), {time} the time of day.")
        }
        return tr("{date} at {time}", ["date": day.formatted(.dateTime.day().month(.abbreviated).year()), "time": time], comment: "The time line between messages before this week. {date} is the date from the system (Sun 6 Dec), {time} the time of day.")
    }

    /// The exact time, for the tooltip and the message menu: "Tuesday 24 December 2026 at 15.09".
    static func full(_ timestamp: Int64) -> String {
        date(timestamp).formatted(.dateTime.weekday(.wide).day().month(.wide).year().hour().minute())
    }

    /// A day's heading: Today, Yesterday, the weekday within a week, else the date.
    static func day(_ timestamp: Int64, now: Date = Date()) -> String {
        let calendar = Calendar.current
        let day = date(timestamp)
        if calendar.isDateInToday(day) { return tr("Today", comment: "A day's heading in the timeline.") }
        if calendar.isDateInYesterday(day) { return tr("Yesterday", comment: "A day's heading in the timeline, and a conversation's time in the list.") }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: day), to: calendar.startOfDay(for: now)).day ?? 0
        if days < 7 && days > 0 { return day.formatted(.dateTime.weekday(.wide)) }
        if calendar.isDate(day, equalTo: now, toGranularity: .year) {
            return day.formatted(.dateTime.weekday(.wide).day().month(.wide))
        }
        return day.formatted(.dateTime.day().month(.wide).year())
    }
}
