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
    /// Link cards by message, once asked for: none when the message has none.
    private(set) var cards: [Int64: LinkCard?] = [:]
    /// What failed, said under the toolbar until closed.
    var problem: String?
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

    /// The table, told each change after the rows are updated.
    @ObservationIgnored weak var table: TimelineTable?

    /// Observed: rows drawn from the cache before the conversation is open ask for their pictures once it is.
    private(set) var conversation: Conversation?
    @ObservationIgnored private let account: Account
    @ObservationIgnored private var events: Task<Void, Never>?
    @ObservationIgnored private var asked: Set<Int64> = []

    init(token: String, name: String, isGroup: Bool, account: Account) {
        self.token = token
        self.isGroup = isGroup
        self.account = account
        composer = ComposerModel(name: name)
        composer.timeline = self
    }

    /// Opens it: the cached newest messages come at once, then the server's.
    func open(shown: Bool) {
        guard conversation == nil else { return }
        let (stream, continuation) = AsyncStream<TimelineEvent>.makeStream()
        events = Task { [weak self] in
            for await event in stream {
                self?.handle(event)
            }
        }
        do {
            conversation = try account.openConversation(token: token, listener: TimelineListenerBox(continuation), files: OutgoingFiles.shared, shown: shown)
            Log.app.info("timeline: opened a conversation")
            registerOpen()
            composer.restoreDraft()
        } catch {
            problem = "The conversation could not be opened. \(error.briefly)"
            Log.app.error("timeline: opening failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    func close() {
        unregisterOpen()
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
        case .changed(let change):
            apply(change)
        case .typing(let line):
            typingLine = line
            table?.typingChanged()
        case .preview(let id, let card):
            cards[id] = .some(card)
            table?.contentChanged(message: id)
        case .pin(let pin):
            self.pin = pin
            table?.pinChanged()
        case .problem(let text):
            problem = text
        case .problemOver(let text):
            // The connection is back: the bar goes if it still says that.
            if problem == text { problem = nil }
        case .done:
            break
        case .read(_, let unreadBelow):
            self.unreadBelow = unreadBelow
        case .gone, .signedOut:
            break
        case .takenBack(let text, let replyTo):
            composer.takenBack(text, replyTo: replyTo)
        case .progress(let reference, let done, let total):
            progress[reference] = total > 0 ? Double(done) / Double(total) : 0
            if done >= total { progress[reference] = nil }
        case .revealed(let id, let found):
            if found == true { table?.scrollTo(message: id) }
        case .editFailed(let id, let text, let reason):
            composer.editFailed(id, text: text, reason: reason)
        case .markedUnread:
            break
        case .composerBar(let bar):
            composer.barChanged(bar)
        }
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
        if !change.cached { loaded = true }
        loadingOlder = false
        table?.apply(change, commonReadMoved: commonReadMoved)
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

    func seen(_ newest: Int64) {
        guard let conversation else { return }
        conversation.saw(newest: newest)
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
    func markUnread(from message: Int64) { conversation?.markUnreadFrom(id: message) }
    func openThread(_ root: Int64, _ open: Bool) { conversation?.openThread(root: root, open: open) }
    func fillGap(after: Int64, before: Int64) { conversation?.fillGap(after: after, before: before, fromNewer: true) }
    func quickReactions() -> [String] { conversation?.quickReactions() ?? ["👍", "❤️", "😂", "😮", "😢", "🎉"] }
    func messageLink(_ message: Int64) -> String? { conversation?.messageLink(id: message) }
    /// What the person may do to a message now (the core's `allowed`), asked as its menu opens.
    func actions(_ message: Int64) -> MessageActions {
        conversation?.actions(id: message) ?? MessageActions(react: false, reply: false, edit: false, delete: false, pin: false, forward: false)
    }

    /// Goes to a message: its row if shown, else the server loads around it.
    func goTo(_ message: Int64) {
        if conversation?.indexOfMessage(id: message) != nil {
            table?.scrollTo(message: message)
        } else {
            conversation?.reveal(id: message)
        }
    }

    func setShown(_ shown: Bool) { conversation?.setShown(shown: shown) }
    func cameBack() { conversation?.cameBack() }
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

    /// A day's heading: Today, Yesterday, the weekday within a week, else the date.
    static func day(_ timestamp: Int64, now: Date = Date()) -> String {
        let calendar = Calendar.current
        let day = date(timestamp)
        if calendar.isDateInToday(day) { return "Today" }
        if calendar.isDateInYesterday(day) { return "Yesterday" }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: day), to: calendar.startOfDay(for: now)).day ?? 0
        if days < 7 && days > 0 { return day.formatted(.dateTime.weekday(.wide)) }
        if calendar.isDate(day, equalTo: now, toGranularity: .year) {
            return day.formatted(.dateTime.weekday(.wide).day().month(.wide))
        }
        return day.formatted(.dateTime.day().month(.wide).year())
    }
}
