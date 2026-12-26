import AppKit
import Quartz
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// The timeline's table (docs/mac-design.md, "The timeline"; ARCHITECTURE.md, "The timeline on the Mac"): AppKit's
/// `NSTableView` with each row a SwiftUI view (`TimelineRowView`) in an `NSHostingView`, because the timeline's hard
/// parts are where the view stays, which a table leaves to us and SwiftUI's lazy stacks guess (the spike in
/// docs/mac-design.md). The bridge's changes are applied as they come: removals, insertions, rows changed in place,
/// with the first row on screen kept where it was, or the foot followed while the view is at it. Heights are measured
/// once per row and width, and again when the row changes.
@MainActor
final class TimelineTable: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate {
    let model: TimelineModel
    let scrollView = NSScrollView()
    let table = TimelineTableView()

    /// The rows' identities as the table has them, to find the first row on screen across a change.
    private var shown: [UInt64] = []
    private var heights: [UInt64: CGFloat] = [:]
    /// The context each height was measured in (`RowContext.key`): a row whose context changed is measured again.
    private var heightKeys: [UInt64: String] = [:]
    private var measuredWidth: CGFloat = 0
    private let sizing = NSHostingController(rootView: AnyView(EmptyView()))

    /// Following the foot: new messages and pictures keep the newest in view.
    private(set) var stuck = true
    /// The "New Messages" line was put at the view's top once (or the person scrolled first).
    private var linePlaced = false
    private var scrollingOurselves = false
    private var menuOpen = false
    private var readTask: Task<Void, Never>?
    private var gapsAsked: Set<UInt64> = []
    private var previewItems: [URL] = []
    private var observers: [NSObjectProtocol] = []
    /// The toolbar's height: the table runs on under the toolbar's glass, and keeps this much room at its top.
    private var underToolbar: CGFloat = 0
    /// The model's opening (`vox_core::reading_place`) was read.
    private var openingTaken = false
    /// Opened again where it was left: the message that was at the view's top and its top's distance below it, until
    /// the server's rows are placed there, the person scrolls or goes to a message first, or it cannot be found.
    private var returning: (id: Int64, offset: CGFloat)?
    /// The messages around the place were asked for (once).
    private var returningAsked = false
    /// The place was told as the app quit (`quitting`).
    private var placeTold = false

    init(model: TimelineModel) {
        self.model = model
        super.init()
        let column = NSTableColumn(identifier: .init("row"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.selectionHighlightStyle = .none
        // The content's background, as Messages' transcript and Mail's message have it on macOS 27 (white in light
        // mode), under the sidebar's and the toolbar's glass, not the window's grey.
        table.backgroundColor = .textBackgroundColor
        table.usesAutomaticRowHeights = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.dataSource = self
        table.delegate = self
        table.controller = self
        table.rotors = RotorKind.allCases.map { NSAccessibilityCustomRotor(label: $0.label, itemSearchDelegate: self) }
        table.setAccessibilityLabel(tr("Messages", context: "heading", comment: "What VoiceOver calls the conversation's list of messages."))
        let menu = NSMenu()
        menu.delegate = self
        table.menu = menu
        scrollView.documentView = table
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.drawsBackground = true
        scrollView.backgroundColor = .textBackgroundColor
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.contentInsets = NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0)
        let clip = scrollView.contentView
        clip.postsBoundsChangedNotifications = true
        clip.postsFrameChangedNotifications = true
        observers.append(NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: clip, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.scrolled() }
        })
        observers.append(NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: clip, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.resized() }
        })
        // The rows measured again at a new width (the thread pane or the details opening or closing beside the
        // timeline) change the table's height under the view: one following the foot stays at it.
        table.postsFrameChangedNotifications = true
        observers.append(NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: table, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.keepFoot() }
        })
        // View > Make Text Bigger or Smaller: every row measured and drawn again, the view held.
        observers.append(NotificationCenter.default.addObserver(forName: TextSize.changed, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.textSizeChanged() }
        })
        for name in [NSWindow.didBecomeKeyNotification, NSApplication.didBecomeActiveNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.scheduleRead() }
            })
        }
        // The session's state (`vox_core::attention`): the conversation shows while its window is on screen, not
        // minimised, hidden, on another Space or covered; inactive at once otherwise, as a hidden browser tab is.
        observers.append(NotificationCenter.default.addObserver(forName: NSWindow.didChangeOcclusionStateNotification, object: nil, queue: .main) { [weak self] note in
            let changed = (note.object as AnyObject?).map(ObjectIdentifier.init)
            MainActor.assumeIsolated {
                guard let self, let window = self.table.window, changed == ObjectIdentifier(window) else { return }
                self.model.setShown(window.occlusionState.contains(.visible))
            }
        })
        // New messages are said while the timeline shows in the key window of the active app.
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification, NSApplication.didBecomeActiveNotification,
                     NSApplication.didResignActiveNotification, NSWindow.didMiniaturizeNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.followSaying() }
            })
        }
        // The hover bar follows the app: none while another app is in front, worked out again as it comes back.
        for name in [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification,
                     NSWindow.didResignKeyNotification, NSWindow.didBecomeKeyNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.pointerMayHaveMoved() }
            })
        }
        // Files and pictures dropped on the timeline are sent; links and text go into the composer.
        table.registerForDraggedTypes([.fileURL, .URL, .string, .png, .tiff])
        table.draggingDestinationFeedbackStyle = .none
        // A message is dragged sideways, toward the sidebar; an up or down drag stays the table's own.
        table.verticalMotionCanBeginDrag = false
        table.setDraggingSourceOperationMask(.copy, forLocal: true)
        table.setDraggingSourceOperationMask(.copy, forLocal: false)
        model.table = self
        scrollView.contentInsets.top = topInset
        scrollView.contentInsets.bottom = bottomInset
        shown = model.rows.map(\.id)
        table.reloadData()
        DispatchQueue.main.async { [weak self] in self?.settleOpening() }
    }

    /// The room at the table's top: the toolbar's height, and the pin bar's, the find bar's and the breakout bar's while
    /// they show, so the first row can still be scrolled clear of them.
    private var topInset: CGFloat {
        toolbarHeight + (model.pin == nil ? 8 : 52) + (model.finding.showing ? 46 : 0) + (model.breakoutBanner == nil ? 0 : 44)
    }

    /// The room at the table's foot: the threads' pill's while it shows, so it never covers the newest message.
    private var bottomInset: CGFloat {
        model.threadAttention == nil ? 8 : 58
    }

    /// The pin bar (or the find bar, or the breakout bar) lies over the timeline's top, the threads' pill over its foot:
    /// while they show, the first and the last row can still be scrolled clear of them.
    func pinChanged() {
        insetsChanged()
    }

    private func textSizeChanged() {
        let anchor = firstOnScreen()
        heights = [:]
        marks = nil
        table.reloadData()
        place(keeping: anchor)
    }

    /// The toolbar's height, as SwiftUI lays the table out under it.
    func toolbarChanged(_ height: CGFloat) {
        guard underToolbar != height else { return }
        underToolbar = height
        insetsChanged()
    }

    /// The toolbar's height over the table: SwiftUI's safe area where it tells one, else the window's own, the
    /// titlebar and toolbar over its content layout rectangle (SwiftUI reports none for a table laid out under it).
    private var toolbarHeight: CGFloat {
        guard let window = scrollView.window, let content = window.contentView else { return underToolbar }
        return max(underToolbar, content.bounds.height - window.contentLayoutRect.height)
    }

    private func insetsChanged() {
        let (top, bottom) = (topInset, bottomInset)
        guard scrollView.contentInsets.top != top || scrollView.contentInsets.bottom != bottom else { return }
        let anchor = firstOnScreen()
        // The inset's change scrolls the clip view; ours, so following the foot goes on.
        scrollingOurselves = true
        scrollView.contentInsets.top = top
        scrollView.contentInsets.bottom = bottom
        scrollingOurselves = false
        place(keeping: anchor)
    }

    /// The app quits: the place is told now, as the window shows it, and not again as the view is taken down after it
    /// (by then the window may be gone and the view no longer where the person left it).
    func quitting() {
        leavePlace(why: "quitting")
        placeTold = true
    }

    func stop() {
        if placeTold {
            Log.app.info("timeline: taken down after quitting, the place told before (it would say at the newest \(self.stuck, privacy: .public))")
        } else {
            leavePlace(why: "closed")
        }
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        readTask?.cancel()
        model.setSaying(false)
    }

    /// Whether the conversation's new messages are said as they arrive (`vox_core::arrivals`): while the table shows
    /// in the key window of the active app.
    func followSaying() {
        let window = table.window
        model.setSaying(NSApp.isActive && window?.isKeyWindow == true && window?.isVisible == true && !scrollView.isHiddenOrHasHiddenAncestor)
    }

    // MARK: Data source and rows

    func numberOfRows(in tableView: NSTableView) -> Int { model.rows.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard row < model.rows.count else { return nil }
        let content = rowView(row)
        let identifier = NSUserInterfaceItemIdentifier("cell")
        if let cell = tableView.makeView(withIdentifier: identifier, owner: nil) as? NSHostingView<AnyView> {
            cell.rootView = content
            return cell
        }
        let cell = NSHostingView(rootView: content)
        cell.identifier = identifier
        cell.sizingOptions = []
        return cell
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard row < model.rows.count else { return 1 }
        let width = tableView.bounds.width > 0 ? tableView.bounds.width : 600
        if width != measuredWidth {
            measuredWidth = width
            heights = [:]
        }
        let id = model.rows[row].id
        let context = context(for: row)
        if let height = heights[id], heightKeys[id] == context.key { return height }
        sizing.rootView = rowView(row, context: context)
        let size = sizing.sizeThatFits(in: CGSize(width: width, height: 100_000))
        let height = max(1, ceil(size.height))
        heights[id] = height
        heightKeys[id] = context.key
        return height
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        guard row < model.rows.count else { return false }
        switch model.rows[row].content {
        case .message, .pictures, .pending, .threadReply: return true
        default: return false
        }
    }

    /// The SwiftUI view for a row, with what it needs from around it.
    private func rowView(_ index: Int, context: RowContext? = nil) -> AnyView {
        let row = model.rows[index]
        // Its own identity per row: a reused cell starts with fresh state (a picture, who reacted), not the last row's.
        return AnyView(TimelineRowView(row: row, context: context ?? self.context(for: index)).id(row.id))
    }

    /// What a row needs from around it: whether it ends its author's run, the time line over it, the time a day's
    /// line shows, and Read or Delivered under one's own last messages.
    private func context(for index: Int) -> RowContext {
        let row = model.rows[index]
        let next = index + 1 < model.rows.count ? model.rows[index + 1] : nil
        var state = RowContext.OwnState.none
        if let message = row.content.lastMessage, message.own {
            let marks = ownMarks()
            if message.id == marks.read { state = .read } else if message.id == marks.delivered { state = .delivered }
        }
        var dayTime: Int64?
        if case .day = row.content {
            dayTime = model.rows[(index + 1)...].prefix(4).lazy.compactMap(\.content.dayTime).first
        }
        return RowContext(isGroup: model.isGroup, lastOfRun: Self.lastOfRun(row, next: next), model: model, table: self, wide: wide,
                          timeLine: timeLine(at: index), dayTime: dayTime, ownState: state)
    }

    /// Messages' pause: a message more than this after the one before it has the time over it, centred.
    static let pause: Int64 = 15 * 60

    /// The time line over a message or pictures: their time where the row before with a time is a pause earlier. A
    /// day's line says it after a new day, so none follows one.
    private func timeLine(at index: Int) -> Int64? {
        guard let time = model.rows[index].content.firstTime else { return nil }
        var before = index - 1
        while before >= 0 {
            let content = model.rows[before].content
            if case .day = content { return nil }
            if let earlier = content.lastTime { return time - earlier >= Self.pause ? time : nil }
            before -= 1
        }
        return nil
    }

    private var marks: (read: Int64?, delivered: Int64?)?

    /// One's own newest message everyone has read (Read under it), and one's own newest if nobody has read it yet
    /// (Delivered under it), as Messages marks them; Talk's common read is what it tells (`lastCommonRead`). A message
    /// sent as one's other account (a federated pair, `sentAs`) is not this account's own: it takes no mark.
    private func ownMarks() -> (read: Int64?, delivered: Int64?) {
        if let marks { return marks }
        var newest: Int64?
        var read: Int64?
        for row in model.rows.reversed() {
            guard let message = row.content.lastMessage, message.own, message.sentAs == nil, !message.deleted else { continue }
            if newest == nil { newest = message.id }
            guard let common = model.lastCommonRead else { break }
            if message.id <= common {
                read = message.id
                break
            }
        }
        let found = (read: read, delivered: newest == read ? nil : newest)
        marks = found
        return found
    }

    /// The rows Read and Delivered stand under.
    private var markedRows: IndexSet {
        let found = ownMarks()
        let ids = [found.read, found.delivered].compactMap { $0 }
        return IndexSet(model.rows.indices.filter { index in ids.contains { model.rows[index].content.lastMessage?.id == $0 } })
    }

    /// Whether a message is the last of its author's run, where their picture goes: the next row is not theirs, grouped.
    static func lastOfRun(_ row: TimelineRow, next: TimelineRow?) -> Bool {
        guard let author = row.content.author else { return true }
        guard let next, let nextAuthor = next.content.author, next.content.grouped else { return true }
        return nextAuthor != author
    }

    // MARK: Changes

    /// Applies one change from the bridge, holding the first row on screen where it was, or following the foot.
    func apply(_ change: TimelineChange, commonReadMoved: Bool) {
        let anchor = firstOnScreen()
        for placed in change.changed { heights[placed.row.id] = nil }
        let markedBefore = Set(markedRows.map { model.rows.indices.contains($0) ? model.rows[$0].id : 0 })
        marks = nil
        table.beginUpdates()
        if !change.removed.isEmpty {
            table.removeRows(at: IndexSet(change.removed.map { Int($0) }), withAnimation: [])
        }
        if !change.inserted.isEmpty {
            table.insertRows(at: IndexSet(change.inserted.map { Int($0.index) }), withAnimation: [])
        }
        table.endUpdates()
        // Rows changed in place, and the row before each new or changed one, whose picture may move to it.
        var reload = IndexSet(change.changed.map { Int($0.index) })
        for index in change.inserted.map({ Int($0.index) }) + change.changed.map({ Int($0.index) }) where index > 0 {
            reload.insert(index - 1)
        }
        if commonReadMoved {
            let visible = table.rows(in: table.visibleRect)
            reload.formUnion(IndexSet(integersIn: visible.location..<(visible.location + visible.length)))
        }
        // Rows whose context may have changed, measured again where it did: the row after each new one (its time
        // line), and where Read and Delivered stood and stand.
        var remeasure = IndexSet(change.changed.map { Int($0.index) })
        for index in change.inserted.map({ Int($0.index) }) { remeasure.insert(index + 1) }
        remeasure.formUnion(markedRows)
        remeasure.formUnion(IndexSet(model.rows.indices.filter { markedBefore.contains(model.rows[$0].id) }))
        reload.formUnion(remeasure)
        reload = reload.filteredIndexSet { $0 < model.rows.count }
        if !reload.isEmpty {
            table.reloadData(forRowIndexes: reload, columnIndexes: [0])
            table.noteHeightOfRows(withIndexesChanged: remeasure.filteredIndexSet { $0 < model.rows.count })
        }
        shown = model.rows.map(\.id)
        place(keeping: anchor)
        // The ask into a gap has its answer: what is still a gap on screen may be asked again.
        if change.filledGap { gapsAsked.removeAll() }
        fillGapsInView()
        scheduleRead()
        pointerMayHaveMoved()
    }

    /// A row's content changed here (a link card came): measured again, the view held.
    func contentChanged(message id: Int64) {
        guard let index = model.rows.firstIndex(where: { $0.content.holds(id) }) else { return }
        rowChanged(index)
    }

    func typingChanged() {
        guard let index = model.rows.lastIndex(where: { if case .typing = $0.content { true } else { false } }) else { return }
        table.reloadData(forRowIndexes: [index], columnIndexes: [0])
    }

    func rowChanged(_ index: Int) {
        let anchor = firstOnScreen()
        heights[model.rows[index].id] = nil
        table.reloadData(forRowIndexes: [index], columnIndexes: [0])
        table.noteHeightOfRows(withIndexesChanged: [index])
        place(keeping: anchor)
        pointerMayHaveMoved()
    }

    /// After a change: the "New Messages" line at the top the first time it is there (unless the person scrolled);
    /// else the foot while following it, not while a menu is open; else the first row on screen where it was.
    private func place(keeping anchor: (id: UInt64, offset: CGFloat)?) {
        if goBackToPlace() { return }
        if !linePlaced, stuck, let line = model.rows.firstIndex(where: { if case .newMessages = $0.content { true } else { false } }) {
            linePlaced = true
            stuck = false
            scroll(to: table.rect(ofRow: line).minY - scrollView.contentInsets.top)
            return
        }
        if stuck && !menuOpen {
            scrollToBottom()
        } else if let anchor, let index = model.rows.firstIndex(where: { $0.id == anchor.id }) {
            scroll(to: table.rect(ofRow: index).minY - anchor.offset)
        }
        model.atFoot = stuck
    }

    // MARK: The reading place

    /// Opened again where it was left (`ReadingOpening.place`): the message that was at the view's top, where it was,
    /// once the rows hold it; else the messages around it are asked for, once (`revealedPlace` drops the place where
    /// they do not come). Found among the cached rows the conversation opens with, the place is kept for the
    /// server's, which replace them. Whether it placed the view.
    private func goBackToPlace() -> Bool {
        if !openingTaken, let opening = model.opening {
            openingTaken = true
            if case .place(let message, let offset) = opening {
                returning = (message, CGFloat(offset))
                Log.app.info("timeline: opening where it was left")
            }
        }
        guard let target = returning else { return false }
        guard let index = model.rows.firstIndex(where: { $0.content.holds(target.id) }) else {
            if model.loaded && !returningAsked {
                returningAsked = true
                Log.app.info("timeline: the place's message is not held, asked for around it")
                model.reveal(target.id)
            }
            return false
        }
        if model.loaded {
            returning = nil
            Log.app.info("timeline: placed where it was left")
        }
        stuck = false
        linePlaced = true
        scroll(to: table.rect(ofRow: index).minY - scrollView.contentInsets.top - target.offset)
        model.atFoot = stuck
        return true
    }

    /// After the messages around the place were asked for: placed there where they came, else the place is dropped
    /// and the conversation stays at its newest, without a word. False when `id` is not the place.
    func revealedPlace(_ id: Int64, found: Bool?) -> Bool {
        guard let target = returning, target.id == id else { return false }
        Log.app.info("timeline: the messages around the place came: \(found.map { "\($0)" } ?? "none", privacy: .public)")
        if found == true, goBackToPlace() { return true }
        returning = nil
        return true
    }

    /// A message gone to wins over the place the conversation was left at.
    func dropPlace() {
        returning = nil
        openingTaken = true
    }

    /// Where the view is as the conversation is left: following the newest, or each row on screen from the view's top
    /// (under the toolbar and the bars) down with the newest message it stands for and its top's distance below it.
    private func leavePlace(why: String) {
        guard !model.rows.isEmpty else { return }
        let visible = scrollView.contentView.bounds
        let top = visible.minY + scrollView.contentInsets.top
        let range = table.rows(in: visible)
        var onScreen: [OnScreen] = []
        for index in range.location..<(range.location + range.length) where index < model.rows.count {
            let rect = table.rect(ofRow: index)
            // Rows wholly under the toolbar are not read.
            guard rect.maxY > top else { continue }
            // A thread's summary is found again by its first message; the rest by the newest they stand for.
            let row = model.rows[index]
            var message = row.newest
            if case .thread(let thread) = row.content { message = thread.root }
            onScreen.append(OnScreen(messageId: message, offset: Double(rect.minY - top)))
        }
        Log.app.info("timeline: left (\(why, privacy: .public)), at the newest \(self.stuck, privacy: .public), \(onScreen.count, privacy: .public) rows on screen")
        model.leaveReadingPlace(atNewest: stuck, onScreen: onScreen)
    }

    private func settleOpening() {
        place(keeping: nil)
        scheduleRead()
        followSaying()
    }

    /// The first row on screen and how far its top is from the view's top.
    private func firstOnScreen() -> (id: UInt64, offset: CGFloat)? {
        let visible = scrollView.contentView.bounds
        let range = table.rows(in: visible)
        guard range.length > 0, range.location < shown.count else { return nil }
        let index = range.location
        return (shown[index], table.rect(ofRow: index).minY - visible.minY)
    }

    private func scroll(to y: CGFloat) {
        let clip = scrollView.contentView
        let top = -scrollView.contentInsets.top
        let bottom = max(top, table.frame.height - clip.bounds.height + scrollView.contentInsets.bottom)
        scrollingOurselves = true
        clip.scroll(to: NSPoint(x: 0, y: min(max(y, top), bottom)))
        scrollView.reflectScrolledClipView(clip)
        scrollingOurselves = false
        // A place that ends at the foot (the "New Messages" line with every new message on screen, a message near
        // the newest) follows the foot from then on, as a scroll of the person's there does (`scrolled`): else the
        // next layout (the thread pane or the details opening beside it) kept the top and left the foot.
        if !stuck, y >= bottom - 4 {
            stuck = true
            model.atFoot = true
        }
    }

    func scrollToBottom() {
        stuck = true
        model.atFoot = true
        scroll(to: .greatestFiniteMagnitude)
        scheduleRead()
    }

    /// View > Jump to New Messages (⇧⌘J): the "New Messages" line at the view's top, as the timeline opens with it.
    func scrollToNewMessages() {
        guard let line = model.rows.firstIndex(where: { if case .newMessages = $0.content { true } else { false } }) else { return }
        stuck = false
        model.atFoot = false
        scroll(to: table.rect(ofRow: line).minY - scrollView.contentInsets.top)
        scheduleRead()
    }

    func scrollTo(message id: Int64) {
        guard let index = model.rows.firstIndex(where: { $0.content.holds(id) }) else { return }
        scrollTo(index: index)
    }

    /// Goes to the row under the core's key (`t<root>` for a thread's summary).
    func scrollTo(key: String) {
        guard let index = model.rows.firstIndex(where: { $0.key == key }) else { return }
        scrollTo(index: index)
    }

    private func scrollTo(index: Int) {
        stuck = false
        model.atFoot = false
        // A cut, not a scroll, so Reduce Motion has nothing to reduce.
        // In the middle of what shows, under the toolbar and the pin bar.
        let insets = scrollView.contentInsets
        let shown = scrollView.contentView.bounds.height - insets.top - insets.bottom
        scroll(to: table.rect(ofRow: index).midY - insets.top - shown / 2)
        table.selectRowIndexes([index], byExtendingSelection: false)
        scheduleRead()
    }

    // MARK: The pointer

    private var pointerPending = false

    /// The row under the pointer may have changed (the pointer moved, or the rows moved under it): worked out once,
    /// at the end of this turn of the run loop, after the table has laid its rows out (`hoveredRow`).
    func pointerMayHaveMoved() {
        guard !pointerPending else { return }
        pointerPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.pointerPending = false
            let row = self.rowUnderPointer()
            if self.model.hoveredRow != row { self.model.hoveredRow = row }
        }
    }

    /// The row under the pointer: where the pointer is over the table's own part of the window, in the active app, in
    /// front of any other window (not a menu or a popover over it), and not under the toolbar, the pin bar or the
    /// sidebar's glass.
    private func rowUnderPointer() -> UInt64? {
        guard NSApp.isActive, let window = table.window, window.isVisible, !scrollView.isHiddenOrHasHiddenAncestor,
              NSWindow.windowNumber(at: NSEvent.mouseLocation, belowWindowWithWindowNumber: 0) == window.windowNumber
        else { return nil }
        let inWindow = window.mouseLocationOutsideOfEventStream
        var seen = scrollView.contentView.bounds
        seen.origin.y += scrollView.contentInsets.top
        seen.size.height = max(0, seen.height - scrollView.contentInsets.top - scrollView.contentInsets.bottom)
        let point = table.convert(inWindow, from: nil)
        guard seen.contains(point) else { return nil }
        // What lies over the table there (the toolbar, the sidebar's or the inspector's glass) takes the pointer.
        if let frame = window.contentView?.superview ?? window.contentView,
           let hit = frame.hitTest(frame.superview.map { $0.convert(inWindow, from: nil) } ?? inWindow),
           !hit.isDescendant(of: table) {
            return nil
        }
        let index = table.row(at: point)
        guard index >= 0, index < model.rows.count else { return nil }
        return model.rows[index].id
    }

    // MARK: Scrolling

    private func scrolled() {
        // The rows move under the pointer, whoever scrolls.
        pointerMayHaveMoved()
        guard !scrollingOurselves else { return }
        let clip = scrollView.contentView.bounds
        let fromFoot = table.frame.height + scrollView.contentInsets.bottom - clip.maxY
        // Only the person lets go of the foot, as on Linux: a layout moving the view up (the split view settling as
        // the thread pane or the details open or close beside it) leaves it following the foot.
        if stuck, fromFoot >= 4 {
            guard personMoving else {
                keepFoot()
                return
            }
            Log.app.info("timeline: left the foot by the person, \(Int(fromFoot), privacy: .public) points up")
        }
        stuck = fromFoot < 4
        linePlaced = true
        // The person moving the view first wins over the place it was left at; a layout moving it does not (the rows
        // and the window settling as the conversation opens).
        if returning != nil, personScrolling {
            returning = nil
            Log.app.info("timeline: scrolled before the place was reached, the place dropped")
        }
        if model.atFoot != stuck { model.atFoot = stuck }
        // Older messages as the top comes near; a gap filled as it comes into view.
        if clip.minY < clip.height { model.loadOlder() }
        fillGapsInView()
        scheduleRead()
    }

    /// Whether the view moves because the person moves it now (the wheel, a trackpad, the scroller), not by a layout.
    private var personScrolling: Bool {
        guard let event = NSApp.currentEvent else { return false }
        let moving: Set<NSEvent.EventType> = [.scrollWheel, .leftMouseDragged, .swipe, .gesture]
        return moving.contains(event.type) && ProcessInfo.processInfo.systemUptime - event.timestamp < 0.5
    }

    /// Whether the person moves the view now: scrolling (`personScrolling`), a click on the scroller, a key with the
    /// timeline focused (Page Up, Home, the arrows), or VoiceOver, whose moves carry no event of their own.
    private var personMoving: Bool {
        if personScrolling || NSWorkspace.shared.isVoiceOverEnabled { return true }
        guard let event = NSApp.currentEvent, ProcessInfo.processInfo.systemUptime - event.timestamp < 0.5 else { return false }
        switch event.type {
        case .leftMouseDown, .leftMouseUp:
            guard let scroller = scrollView.verticalScroller, event.window === scrollView.window else { return false }
            return scroller.bounds.contains(scroller.convert(event.locationInWindow, from: nil))
        case .keyDown:
            guard let focused = scrollView.window?.firstResponder as? NSView else { return false }
            return focused.isDescendant(of: scrollView)
        default:
            return false
        }
    }

    /// A gap on screen is asked for once, until the core answers the ask (`filledGap`): a page came, which leaves a
    /// narrower gap (a row of its own) or none, or the page failed for the connection and the core says when it may be
    /// asked again, as Linux's view does.
    private func fillGapsInView() {
        guard model.conversation != nil else { return }
        let range = table.rows(in: scrollView.contentView.bounds)
        for index in range.location..<(range.location + range.length) where index < model.rows.count {
            let row = model.rows[index]
            if case .gap(let after, let before) = row.content, !gapsAsked.contains(row.id) {
                gapsAsked.insert(row.id)
                model.fillGap(after: after, before: before)
            }
        }
    }

    private func resized() {
        // The Chat inspector's table comes into its window hidden and grows as the inspector opens.
        followSaying()
        if scrollView.contentInsets.top != topInset { insetsChanged() }
        // Taller or shorter (the split view settling as a pane opens or closes): at the foot still, where it was.
        keepFoot()
        let width = table.bounds.width
        guard width > 0, width != measuredWidth else { return }
        let anchor = firstOnScreen()
        heights = [:]
        measuredWidth = width
        // Across 520 points the hover bar's room comes or goes: the rows are made again with it.
        if wide != (width >= 520) {
            wide = width >= 520
            table.reloadData()
        }
        table.noteHeightOfRows(withIndexesChanged: IndexSet(integersIn: 0..<model.rows.count))
        place(keeping: anchor)
        pointerMayHaveMoved()
    }

    /// The table's height or the visible area changed: a view following the foot stays at it.
    private func keepFoot() {
        guard stuck, !menuOpen, !scrollingOurselves, returning == nil else { return }
        let clip = scrollView.contentView.bounds
        if table.frame.height + scrollView.contentInsets.bottom - clip.maxY >= 4 { scrollToBottom() }
    }

    /// Wide enough for the hover bar's room (docs/mac-design.md, "Narrow sizes").
    private var wide = true

    /// The hover bar's More, or VoiceOver's Show Menu: the message's menu, at the pointer where it is over the message,
    /// else at the message's top.
    func showMenu(forMessage id: Int64) {
        guard let index = model.rows.firstIndex(where: { $0.content.holds(id) }) else { return }
        let menu = NSMenu()
        menu.delegate = self
        for item in menuItems(for: index, selection: nil) { menu.addItem(item) }
        let rect = table.rect(ofRow: index)
        var point = table.convert(table.window?.mouseLocationOutsideOfEventStream ?? .zero, from: nil)
        if !rect.contains(point) { point = NSPoint(x: rect.midX, y: rect.minY + 12) }
        menuOpen = true
        table.selectRowIndexes([index], byExtendingSelection: false)
        menu.popUp(positioning: nil, at: point, in: table)
    }

    /// Read marks: once the view rests for half a second, with the window in front, the newest message on screen is
    /// seen.
    func scheduleRead() {
        readTask?.cancel()
        readTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            guard !Task.isCancelled, let self else { return }
            self.markSeen()
        }
    }

    private func markSeen() {
        guard let window = table.window, window.isKeyWindow, NSApp.isActive, window.occlusionState.contains(.visible) else { return }
        // What the person can see: not what lies under the toolbar or the pin bar.
        var seen = scrollView.contentView.bounds
        seen.origin.y += scrollView.contentInsets.top
        seen.size.height = max(0, seen.height - scrollView.contentInsets.top)
        let range = table.rows(in: seen)
        var newest: Int64 = 0
        var keys: [String] = []
        for index in range.location..<(range.location + range.length) where index < model.rows.count {
            newest = max(newest, model.rows[index].newest)
            keys.append(model.rows[index].key)
        }
        if newest > 0 || !keys.isEmpty { model.seen(newest, keys: keys, atFoot: stuck) }
    }

    // MARK: The message menu

    func menuNeedsUpdate(_ menu: NSMenu) {
        // The table's own menu is filled for the clicked row; a text view's menu came filled (`textMenu`).
        guard menu === table.menu else { return }
        menu.removeAllItems()
        let index = table.clickedRow
        guard index >= 0, index < model.rows.count else { return }
        for item in menuItems(for: index, selection: nil) { menu.addItem(item) }
    }

    func menuWillOpen(_ menu: NSMenu) {
        menuOpen = true
        if table.clickedRow >= 0 { table.selectRowIndexes([table.clickedRow], byExtendingSelection: false) }
    }

    func menuDidClose(_ menu: NSMenu) {
        menuOpen = false
        // The pointer moved over the menu, which the table did not see.
        pointerMayHaveMoved()
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            if self.stuck { self.scrollToBottom() }
        }
    }

    /// The menu for a bubble's text: ours, then the system's for the selection (Look Up, Translate, Services).
    func textMenu(for event: NSEvent, system: NSMenu?, selection: String?) -> NSMenu? {
        // The row under the click: a SwiftUI cell's inner views do not always lead `row(for:)` to their row.
        let index = table.row(at: table.convert(event.locationInWindow, from: nil))
        guard index >= 0, index < model.rows.count else { return system }
        let menu = NSMenu()
        menu.delegate = self
        for item in menuItems(for: index, selection: selection) { menu.addItem(item) }
        if let system, selection?.isEmpty == false {
            // The system's items for a selection in text that cannot be edited, as Mail's menu for a message has
            // them (Look Up, Translate, Search With, Speech, Services): no Cut or Paste, no Font, Spelling and
            // Grammar or Substitutions, and no second Share.
            let ours = Set(menu.items.map(\.title))
            let editing: Set<Selector> = [#selector(NSFontManager.orderFrontFontPanel(_:)), #selector(NSText.showGuessPanel(_:)),
                                          #selector(NSTextView.orderFrontSubstitutionsPanel(_:))]
            let keep = system.items.filter { item in
                guard !item.isSeparatorItem, item.isEnabled, item.action != #selector(NSText.copy(_:)),
                      item.action != #selector(NSText.cut(_:)), item.action != #selector(NSText.paste(_:)),
                      !ours.contains(item.title) else { return false }
                return !(item.submenu?.items.contains { $0.action.map(editing.contains) ?? false } ?? false)
            }
            if !keep.isEmpty { menu.addItem(.separator()) }
            for item in keep {
                system.removeItem(item)
                menu.addItem(item)
            }
        }
        return menu
    }

    private func menuItems(for index: Int, selection: String?) -> [NSMenuItem] {
        let row = model.rows[index]
        var groups: [[NSMenuItem]] = []
        switch row.content {
        case .message, .threadReply, .pictures:
            if let (message, files) = row.content.messageAndFiles {
                groups = messageGroups(message, files: files, selection: selection)
            }
        case .pending(let pending):
            // A message not sent yet (docs/mac-design.md, "The message menu"): Retry, Edit, Copy, Discard.
            var group: [NSMenuItem] = []
            if case .failed = pending.state { group.append(Self.item(tr("Retry", comment: "A message not sent yet, its menu: sends it again.")) { [model] in model.retry(pending.referenceId) }) }
            if pending.canTakeBack { group.append(Self.item(tr("Edit", comment: "A message's menu item: change the text of one's message.")) { [model] in model.takeBack(pending.referenceId) }) }
            var copy: [NSMenuItem] = []
            if !pending.text.isEmpty { copy.append(Self.item(tr("Copy", comment: "A message's menu item: copies its text."), key: "c") { Self.copy(pending.text) }) }
            // While it is on its way its outcome is not known yet: nothing to discard.
            var last: [NSMenuItem] = []
            if pending.canDiscard { last.append(Self.item(tr("Discard", comment: "A message not sent yet, its menu: drops it.")) { [model] in model.discard(pending.referenceId) }) }
            groups = [group, copy, last]
        default:
            break
        }
        var items: [NSMenuItem] = []
        for group in groups where !group.isEmpty {
            if !items.isEmpty { items.append(.separator()) }
            items += group
        }
        return items
    }

    /// A menu item that runs `action`, its key shown as the Message menu's (a context menu's keys are for learning
    /// them: the menu bar's item takes the key).
    static func item(_ title: String, key: String = "", _ modifiers: NSEvent.ModifierFlags = .command, _ action: @escaping @MainActor () -> Void) -> NSMenuItem {
        let item = ClosureMenuItem(title: title, action: action)
        item.keyEquivalent = key
        item.keyEquivalentModifierMask = key.isEmpty ? [] : modifiers
        return item
    }

    /// The message's menu, in the design's groups by meaning (docs/mac-design.md, "The message menu"): what is done with
    /// it (Reply), reacting, its files, copying and its link, changing it and coming back to it, then Delete…, last.
    /// What it offers is `TimelineModel.offers(for:)`'s, as the Message menu's and the hover bar's.
    private func messageGroups(_ message: MessageView, files: [FileView], selection: String?) -> [[NSMenuItem]] {
        let offers = model.offers(for: message)
        guard offers.copy else { return [] }
        let model = self.model
        var respond: [NSMenuItem] = []
        if offers.reply {
            respond.append(Self.item(tr("Reply", comment: "The Message menu's item, and a message's action: answer the message."), key: "r") { model.reply(to: message) })
        }
        if offers.replyPrivately {
            respond.append(Self.item(tr("Reply Privately", comment: "A Message menu item: answer the message's author in a conversation of your own.")) { model.replyPrivately(message) })
        }
        if offers.replyInThread {
            respond.append(Self.item(tr("Reply in Thread", comment: "A Message menu item: answer the message in its thread."), key: "r", [.command, .shift]) { model.replyInThread(message) })
        }
        if offers.forward {
            respond.append(Self.item(tr("Forward…", comment: "A Message menu item: send the message on to another conversation."), key: "f", [.command, .shift]) { model.forwarding = message })
        }
        if let poll = message.pollId {
            respond.append(Self.item(tr("Open Poll", comment: "A poll message's menu item: opens the poll's sheet.")) { model.openPoll(poll) })
        }
        var react: [NSMenuItem] = []
        if offers.react {
            react.append(Self.item(tr("Add Reaction…", comment: "A Message menu item: give the message an emoji."), key: "t") { [weak self] in self?.showReactions(for: message.id) })
        }
        var fileGroup: [NSMenuItem] = []
        let several = files.count > 1
        for (index, file) in files.enumerated() {
            // The first file's items carry the Message menu's keys, which act on it.
            let first = index == 0
            if file.play != nil {
                fileGroup.append(Self.item(several ? tr("Play “{name}”", ["name": file.name], comment: "A message's menu item for one of its files. {name} is the file's name.") : tr("Play", comment: "A message's menu item: plays its video or sound file.")) { [weak self] in self?.play(file) })
            }
            fileGroup.append(Self.item(several ? tr("Save “{name}” to Downloads", ["name": file.name], comment: "A message's menu item for one of its files. {name} is the file's name.") : tr("Save to Downloads", comment: "A File menu item: saves the focused message's file in the Downloads folder.")) { [weak self] in self?.saveToDownloads(file) })
            fileGroup.append(Self.item(several ? tr("Save “{name}” As…", ["name": file.name], comment: "A message's menu item for one of its files. {name} is the file's name.") : tr("Save As…", comment: "A File menu item: saves the focused message's file where one chooses."), key: first ? "s" : "", [.command, .shift]) { [weak self] in self?.saveAs(file) })
            fileGroup.append(Self.item(several ? tr("Quick Look “{name}”", ["name": file.name], comment: "A message's menu item for one of its files. {name} is the file's name.") : tr("Quick Look", comment: "A Message menu item, as Finder names it: a preview of the message's file."), key: first ? "y" : "") { [weak self] in self?.quickLook(file, among: files) })
            fileGroup.append(openWithItem(file, title: several ? tr("Open “{name}” With", ["name": file.name], comment: "A message's menu item for one of its files: a submenu of apps. {name} is the file's name.") : tr("Open With", comment: "A Message menu submenu, as Finder names it: the apps that open the message's file.")))
        }
        fileGroup.append(shareItem(message, files: files))
        var copyGroup: [NSMenuItem] = []
        copyGroup.append(Self.item(tr("Copy", comment: "A message's menu item: copies its text."), key: "c") { Self.copy(selection?.isEmpty == false ? selection! : message.plain) })
        // The whole message's text, beside the system's own Translate “…” for a selection, among its items below (a
        // right click on text selects the word under it).
        if !message.plain.isEmpty {
            copyGroup.append(Self.item(tr("Translate", comment: "A message's menu item, as macOS names it: the system's translation of the message's text.")) { [weak self] in self?.showTranslation(for: message.id) })
        }
        if let link = model.messageLink(message.id) {
            copyGroup.append(Self.item(tr("Copy Link to Message", comment: "An Edit menu item: copies the focused message's link."), key: "c", [.command, .option]) { Self.copy(link) })
            copyGroup.append(Self.item(tr("Open in Browser", comment: "A message's menu item: opens the message in Talk's web app.")) { if let url = URL(string: link) { NSWorkspace.shared.open(url) } })
        }
        var changeGroup: [NSMenuItem] = []
        if offers.edit {
            changeGroup.append(Self.item(tr("Edit", comment: "A Message menu item: change the text of one's message.")) { model.startEdit(message) })
        }
        if offers.pin {
            changeGroup.append(Self.item(message.pinned ? tr("Unpin", comment: "A Message menu item: the message no longer kept at the top of the conversation.") : tr("Pin for Everyone", comment: "A Message menu item: keep the message at the top of the conversation for every participant."), key: "p", [.command, .option]) { model.pin(message.id, !message.pinned) })
        }
        if offers.markUnread {
            changeGroup.append(Self.item(tr("Mark Unread from Here", comment: "A Message menu item: this message and those after it count as unread again."), key: "u", [.command, .option, .shift]) { model.markUnread(from: message.id) })
        }
        if offers.remind {
            let remind = NSMenuItem(title: tr("Remind Me", comment: "A Message menu submenu: when a notification brings the message back."), action: nil, keyEquivalent: "")
            let submenu = NSMenu()
            for (title, date) in RemindMe.choices() {
                submenu.addItem(Self.item(title) { model.remind(message.id, at: date()) })
            }
            remind.submenu = submenu
            changeGroup.append(remind)
        }
        var last: [NSMenuItem] = []
        if offers.delete {
            last.append(Self.item(tr("Delete…", comment: "A Message menu item: deletes the message, after asking."), key: "\u{8}") { [weak self] in self?.confirmDelete(message) })
        }
        // The exact time first, as a line that is not a command (Messages shows a message's time on hover only).
        let time = NSMenuItem(title: TimelineFormat.full(message.timestamp), action: nil, keyEquivalent: "")
        time.isEnabled = false
        return [[time], respond, react, fileGroup, copyGroup, changeGroup, last]
    }

    /// Open With: the apps that open the file's type, its default first, as Finder's submenu lists them.
    private func openWithItem(_ file: FileView, title: String) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        let submenu = NSMenu()
        for app in Self.apps(for: file) {
            let entry = Self.item(app.name) { [weak self] in self?.open(file, with: app.url) }
            entry.image = app.icon
            submenu.addItem(entry)
        }
        if submenu.items.isEmpty {
            submenu.addItem(NSMenuItem(title: tr("No Apps", comment: "The dimmed item of Open With when no app opens the file."), action: nil, keyEquivalent: ""))
            submenu.items.first?.isEnabled = false
        }
        item.submenu = submenu
        return item
    }

    /// The apps that open a file's type, its default first. For a video or sound file the app's player does not open
    /// (WebM, Matroska, Ogg), QuickTime Player is left out: it claims WebM and plays it no more than AVFoundation does.
    static func apps(for file: FileView) -> [(name: String, url: URL, icon: NSImage)] {
        let type = UTType(mimeType: file.mimetype) ?? UTType(filenameExtension: (file.name as NSString).pathExtension) ?? .data
        let workspace = NSWorkspace.shared
        var urls = workspace.urlsForApplications(toOpen: type)
        if file.play != nil && !file.playsHere {
            urls.removeAll { Bundle(url: $0)?.bundleIdentifier == "com.apple.QuickTimePlayerX" }
        }
        if let preferred = workspace.urlForApplication(toOpen: type), urls.contains(preferred) {
            urls.removeAll { $0 == preferred }
            urls.insert(preferred, at: 0)
        }
        var seen = Set<String>()
        return urls.compactMap { url in
            let name = FileManager.default.displayName(atPath: url.path(percentEncoded: false)).replacingOccurrences(of: ".app", with: "")
            guard seen.insert(name).inserted else { return nil }
            let icon = workspace.icon(forFile: url.path(percentEncoded: false))
            icon.size = NSSize(width: 16, height: 16)
            return (name, url, icon)
        }
    }

    /// Share…: the system's share picker at the message, with its files or its text, as the Message menu's Share…
    /// (the system's own menu item points its picker at the window's top once the menu has gone).
    private func shareItem(_ message: MessageView, files: [FileView]) -> NSMenuItem {
        Self.item(tr("Share…", comment: "A Message menu item, as macOS names it: shares the message's text or files with another app.")) { [weak self] in self?.share(message, files: files) }
    }

    static func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    func confirmDelete(_ message: MessageView) {
        let alert = NSAlert()
        alert.messageText = tr("Delete this message?", comment: "The question before a message is deleted.")
        alert.informativeText = tr("It is deleted for everyone in the conversation.", comment: "Below the question before a message is deleted.")
        alert.addButton(withTitle: tr("Delete", comment: "The button that deletes, in its question.")).hasDestructiveAction = true
        alert.addButton(withTitle: tr("Cancel", comment: "The button that closes a question without doing anything."))
        guard let window = table.window else { return }
        alert.beginSheetModal(for: window) { [model] response in
            if response == .alertFirstButtonReturn { model.delete(message.id) }
        }
    }

    // MARK: Adding a reaction

    private var reactionPopover: NSPopover?

    /// Add Reaction… (⌘T, the hover bar's first button, the menus): a small popover over the message with the quick
    /// reactions and a search into the full emoji set (docs/mac-design.md, "Reactions"). With no message given, the
    /// focused one, else the newest from someone else, as Messages does.
    func showReactions(for id: Int64? = nil) {
        guard let id = id ?? model.focused?.message.id ?? model.newestFromOthers?.id,
              let index = model.rows.firstIndex(where: { $0.content.holds(id) }) else { return }
        reactionPopover?.close()
        if !table.rows(in: table.visibleRect).contains(index) { scrollTo(message: id) }
        let popover = NSPopover()
        popover.behavior = .transient
        let picker = ReactionPicker(quick: model.quickReactions()) { [weak self, weak popover] emoji in
            popover?.close()
            self?.model.react(id, emoji)
        }
        popover.contentViewController = NSHostingController(rootView: picker)
        popover.delegate = self
        reactionPopover = popover
        model.reactingTo = id
        popover.show(relativeTo: bubbleAnchor(row: index, own: model.rows[index].content.messageAndFiles?.0.own ?? false),
                     of: table, preferredEdge: .minY)
    }

    // MARK: Translate

    private var translationAnchor: NSView?

    /// Translate (the message's menu, the Message menu): the system's Translation panel over the message, as
    /// `translationPresentation` draws it, with the message's text, offering to copy the translation. The panel is
    /// SwiftUI's, so a small hosting view sits over the bubble as its anchor while it shows. With no message given, the
    /// focused one.
    func showTranslation(for id: Int64? = nil) {
        guard let id = id ?? model.focused?.message.id,
              let index = model.rows.firstIndex(where: { $0.content.holds(id) }),
              let message = model.rows[index].content.messageAndFiles?.0, !message.plain.isEmpty else { return }
        translationAnchor?.removeFromSuperview()
        if !table.rows(in: table.visibleRect).contains(index) { scrollTo(message: id) }
        let anchor = TranslationAnchorView(rootView: TranslationAnchor(text: message.plain) { [weak self] in
            self?.translationAnchor?.removeFromSuperview()
            self?.translationAnchor = nil
        })
        anchor.frame = bubbleAnchor(row: index, own: message.own)
        table.addSubview(anchor)
        translationAnchor = anchor
        Log.app.info("translate: the system's panel over a message")
    }

    // MARK: Files and the focused message

    /// Save As… (⇧⌘S): where the person picks, as a sheet on the window, then downloaded there.
    /// Where a popover over a message points (Add Reaction's, Share's): the hover bar's button that was clicked, else
    /// the bubble's side of the row
    /// (the start of it for others' messages, the end for one's own), at its top.
    private func bubbleAnchor(row index: Int, own: Bool) -> NSRect {
        let rect = table.rect(ofRow: index)
        if let event = NSApp.currentEvent, event.window === table.window,
           [.leftMouseUp, .leftMouseDown].contains(event.type) {
            let point = table.convert(event.locationInWindow, from: nil)
            if rect.contains(point) { return NSRect(x: point.x - 8, y: point.y - 8, width: 16, height: 16) }
        }
        let width: CGFloat = 120
        let x = own ? rect.maxX - 16 - width : rect.minX + 48
        return NSRect(x: x, y: rect.minY, width: width, height: min(rect.height, 24))
    }

    func saveAs(_ file: FileView, on sheetWindow: NSWindow? = nil) {
        guard let window = sheetWindow ?? table.window else { return }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = file.name
        panel.canCreateDirectories = true
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let target = panel.url else { return }
            Task { @MainActor in
                guard let self, let url = await self.download(file) else { return }
                do {
                    if FileManager.default.fileExists(atPath: target.path(percentEncoded: false)) {
                        try FileManager.default.removeItem(at: target)
                    }
                    try FileManager.default.copyItem(at: url, to: target)
                    Log.app.info("timeline: saved a file where the person chose")
                } catch {
                    self.model.problem = error.saying(.saveFile, on: file.name)
                }
            }
        }
    }

    /// Open With: the file, downloaded, in the app chosen.
    func open(_ file: FileView, with app: URL) {
        Task {
            guard let url = await download(file) else { return }
            do {
                _ = try await NSWorkspace.shared.open([url], withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration())
            } catch {
                Log.app.error("open with: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// The table's selected row, while the timeline or a bubble's text has the focus: the focused message.
    func focusMayHaveMoved() {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            let responder = self.table.window?.firstResponder as? NSView
            let inside = responder.map { $0 === self.table || $0.isDescendant(of: self.table) } ?? false
            let index = self.table.selectedRow
            let row = inside && index >= 0 && index < self.model.rows.count && self.tableView(self.table, shouldSelectRow: index)
                ? self.model.rows[index].id : nil
            self.model.focusChanged(row: row)
        }
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        focusMayHaveMoved()
    }

    /// A click on a bubble's text focuses its message, as a click beside it does.
    func select(rowOf view: NSView) {
        let index = table.row(for: view)
        guard index >= 0 else { return }
        if table.selectedRow != index { table.selectRowIndexes([index], byExtendingSelection: false) }
        focusMayHaveMoved()
    }

    // MARK: Drops

    /// What a drag over the timeline would do: files and pictures are sent (the conversation lights up), links and
    /// text go into the composer. A drag from the app itself (a file card) is not taken, so nothing is sent twice.
    /// Where the person may not send files or write here (the core's `Here`), the drop is not taken at all.
    func dropOperation(_ info: any NSDraggingInfo) -> NSDragOperation {
        guard info.draggingSource == nil, model.composer.mayWrite else { return [] }
        let pasteboard = info.draggingPasteboard
        let files = !ComposerModel.fileURLs(on: pasteboard).isEmpty || ComposerTextView.imageWithoutFile(pasteboard)
        if files && !model.composer.mayAttach { return [] }
        model.composer.dropTargeted = files
        if files { return .copy }
        return pasteboard.availableType(from: [.URL, .string]) != nil ? .copy : []
    }

    func dropEnded() {
        model.composer.dropTargeted = false
    }

    func performDrop(_ info: any NSDraggingInfo) -> Bool {
        model.composer.dropTargeted = false
        guard info.draggingSource == nil else { return false }
        return model.composer.drop(from: info.draggingPasteboard)
    }

    /// Replies to the message in a row (a swipe, the hover bar).
    func reply(row index: Int) {
        guard index >= 0, index < model.rows.count else { return }
        switch model.rows[index].content {
        case .message(let message), .threadReply(let message):
            model.reply(to: message)
        case .pictures(let messages):
            if let last = messages.last { model.reply(to: last) }
        default:
            break
        }
    }

    // MARK: Passing on

    /// What a drag from the timeline carries to another conversation's row (`RowDrop`): the conversation, the message,
    /// and the file where one file was dragged from its card. Inside the app only.
    struct Passed: Codable {
        let token: String
        let message: Int64
        let file: String?
    }

    nonisolated static let passedType = UTType(exportedAs: "dev.hviid.VoxNubis.passed", conformingTo: .data)

    /// A message dragged from its row, as a message is dragged from Mail's list: from the row's room beside the bubble
    /// (the bubble's text selects, its files and pictures drag themselves). Its text for other apps, and for another
    /// conversation's row, the message, which is forwarded there (`Conversation.passOn`).
    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> (any NSPasteboardWriting)? {
        guard row >= 0, row < model.rows.count else { return nil }
        let message: MessageView
        switch model.rows[row].content {
        case .message(let shown), .threadReply(let shown): message = shown
        default: return nil
        }
        guard !message.deleted, let passed = try? JSONEncoder().encode(Passed(token: model.token, message: message.id, file: nil)) else { return nil }
        let item = NSPasteboardItem()
        item.setData(passed, forType: NSPasteboard.PasteboardType(Self.passedType.identifier))
        if !message.plain.isEmpty { item.setString(message.plain, forType: .string) }
        return item
    }

    // MARK: Files

    private var cacheFolder: String { Self.filesFolder }

    /// The cache's files fetched for Quick Look, Open With, Save and a drag out, one folder per file: trimmed to the
    /// core's limits as the app starts (`trimFetchedFiles`).
    static var filesFolder: String {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        return caches.appending(path: "files").path(percentEncoded: false)
    }

    func download(_ file: FileView) async -> URL? {
        guard let conversation = model.conversation else { return nil }
        do {
            return URL(fileURLWithPath: try await conversation.download(file: file, folder: cacheFolder))
        } catch {
            model.problem = error.saying(.download, on: file.name)
            return nil
        }
    }

    /// Quick Look on a file, with the others of its message as the panel's list.
    func quickLook(_ file: FileView, among files: [FileView]) {
        Task {
            guard let url = await download(file) else { return }
            previewItems = [url]
            table.window?.makeFirstResponder(table)
            if let panel = QLPreviewPanel.shared() {
                panel.makeKeyAndOrderFront(nil)
                panel.reloadData()
            }
            for other in files where other != file {
                if let more = await download(other) {
                    previewItems.append(more)
                    QLPreviewPanel.shared()?.reloadData()
                }
            }
        }
    }

    /// Space on the selected message: its first file played where it is a video or sound file, else in Quick Look.
    func quickLookSelected() {
        let index = table.selectedRow
        guard index >= 0, index < model.rows.count else { return }
        let files = model.rows[index].content.files
        guard let first = files.first else { return }
        if first.play != nil { play(first) } else { quickLook(first, among: files) }
    }

    /// A video or sound file in the app's player (docs/mac-design.md, "Videos"), streamed through the core; a voice
    /// message plays or pauses in its bubble.
    func play(_ file: FileView) {
        if file.voice && file.playsHere {
            VoicePlayback.shared.toggle(file, table: self)
            return
        }
        guard let conversation = model.conversation else { return }
        PlayerWindowController.show(file, conversation: conversation, table: self)
    }

    /// A click on a file or picture: a video or sound file plays, anything else opens in Quick Look.
    func open(_ file: FileView, among files: [FileView]) {
        if file.play != nil { play(file) } else { quickLook(file, among: files) }
    }

    func openFile(_ file: FileView) {
        Task {
            if let url = await download(file) { NSWorkspace.shared.open(url) }
        }
    }

    /// Save to Downloads: no question, as Safari and Messages save; the Downloads stack bounces.
    func saveToDownloads(_ file: FileView) {
        Task {
            guard let url = await download(file) else { return }
            let downloads = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask)[0]
            var target = downloads.appending(path: file.name)
            var number = 2
            let stem = (file.name as NSString).deletingPathExtension
            let ext = (file.name as NSString).pathExtension
            while FileManager.default.fileExists(atPath: target.path(percentEncoded: false)) {
                target = downloads.appending(path: ext.isEmpty ? "\(stem) \(number)" : "\(stem) \(number).\(ext)")
                number += 1
            }
            do {
                try FileManager.default.copyItem(at: url, to: target)
                DistributedNotificationCenter.default().post(name: .init("com.apple.DownloadFileFinished"), object: target.path(percentEncoded: false))
                Log.app.info("timeline: saved a file to Downloads")
            } catch {
                model.problem = error.saying(.saveFile, on: file.name)
            }
        }
    }

    /// The system's share picker, by the message's row, for its files (downloaded first) or its text.
    func share(_ message: MessageView, files: [FileView]) {
        Task {
            var items: [Any] = []
            for file in files {
                if let url = await download(file) { items.append(url) }
            }
            if items.isEmpty { items = [message.plain] }
            guard let index = model.rows.firstIndex(where: { $0.content.holds(message.id) }) else { return }
            let picker = NSSharingServicePicker(items: items)
            let own = model.rows[index].content.messageAndFiles?.0.own ?? false
            picker.show(relativeTo: bubbleAnchor(row: index, own: own), of: table, preferredEdge: .minY)
        }
    }

    /// A file dragged out: given as a file promise, downloaded only when the receiver asks; dropped on another
    /// conversation's row, it is passed on there from the account's files (`RowDrop`).
    func dragProvider(_ file: FileView) -> NSItemProvider {
        let provider = NSItemProvider()
        provider.suggestedName = file.name
        if let message = model.rows.lazy.compactMap({ $0.content.messageAndFiles?.0 }).first(where: { $0.files.contains(file) }) ?? model.rows.lazy.flatMap({ row -> [MessageView] in
            if case .pictures(let messages) = row.content { return messages }
            return []
        }).first(where: { $0.files.contains(file) }),
           let passed = try? JSONEncoder().encode(Passed(token: model.token, message: message.id, file: file.id)) {
            provider.registerDataRepresentation(forTypeIdentifier: Self.passedType.identifier, visibility: .ownProcess) { completion in
                completion(passed, nil)
                return nil
            }
        }
        let type = UTType(mimeType: file.mimetype) ?? UTType(filenameExtension: (file.name as NSString).pathExtension) ?? .data
        provider.registerFileRepresentation(forTypeIdentifier: type.identifier, fileOptions: [], visibility: .all) { [weak self] completion in
            Task { @MainActor in
                if let url = await self?.download(file) { completion(url, false, nil) } else { completion(nil, false, CocoaError(.fileNoSuchFile)) }
            }
            return nil
        }
        return provider
    }
}

extension TimelineTable: NSPopoverDelegate {
    func popoverDidClose(_ notification: Notification) {
        guard (notification.object as? NSPopover) === reactionPopover else { return }
        reactionPopover = nil
        model.reactingTo = nil
        pointerMayHaveMoved()
    }
}

extension TimelineTable: @preconcurrency QLPreviewPanelDataSource, QLPreviewPanelDelegate {
    func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int { previewItems.count }

    func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int) -> (any QLPreviewItem)! {
        previewItems[index] as NSURL
    }
}

/// The table: Quick Look's panel controlled from it, Space for Quick Look, and a two-finger swipe to the right on a
/// message to reply, the row following the fingers a little.
final class TimelineTableView: NSTableView, @MainActor NSAccessibilityElementLoading {
    weak var controller: TimelineTable?
    private var swipeRow = -1
    private var swipeX: CGFloat = 0
    private var swipeDecided = false
    private var swiping = false

    override func acceptsPreviewPanelControl(_ panel: QLPreviewPanel!) -> Bool { true }

    /// VoiceOver's rotors (`TimelineRotors.swift`), made with the table.
    nonisolated(unsafe) var rotors: [NSAccessibilityCustomRotor] = []

    override func accessibilityCustomRotors() -> [NSAccessibilityCustomRotor] { rotors }

    /// A rotor's item, as VoiceOver goes to it (`TimelineTable.rotorElement`).
    func accessibilityElement(withToken token: any NSAccessibilityLoadingToken) -> (any NSAccessibilityElementProtocol)? {
        controller?.rotorElement(token: token)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        MainActor.assumeIsolated { controller?.followSaying() }
    }

    /// The pointer over the visible rows, for the hover bar (`TimelineTable.pointerMayHaveMoved`): one area for the
    /// table, not one per row, so the bar follows the row under the pointer even as rows move under a still one.
    private var pointerArea: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard pointerArea == nil else { return }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(area)
        pointerArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        MainActor.assumeIsolated { controller?.pointerMayHaveMoved() }
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        MainActor.assumeIsolated { controller?.pointerMayHaveMoved() }
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        MainActor.assumeIsolated { controller?.pointerMayHaveMoved() }
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        MainActor.assumeIsolated { controller?.focusMayHaveMoved() }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        MainActor.assumeIsolated { controller?.focusMayHaveMoved() }
        return resigned
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        MainActor.assumeIsolated { controller?.dropOperation(sender) ?? [] }
    }

    override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation {
        MainActor.assumeIsolated { controller?.dropOperation(sender) ?? [] }
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        MainActor.assumeIsolated { controller?.dropEnded() }
    }

    override func prepareForDragOperation(_ sender: any NSDraggingInfo) -> Bool { true }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        MainActor.assumeIsolated { controller?.performDrop(sender) ?? false }
    }

    override func concludeDragOperation(_ sender: (any NSDraggingInfo)?) {
        MainActor.assumeIsolated { controller?.dropEnded() }
    }

    // A drag given up over the conversation (Escape, or let go where nothing takes it) ends the highlight too.
    override func draggingEnded(_ sender: any NSDraggingInfo) {
        MainActor.assumeIsolated { controller?.dropEnded() }
    }

    override func beginPreviewPanelControl(_ panel: QLPreviewPanel!) {
        MainActor.assumeIsolated {
            panel.dataSource = controller
            panel.delegate = controller
        }
    }

    override func endPreviewPanelControl(_ panel: QLPreviewPanel!) {
        MainActor.assumeIsolated {
            panel.dataSource = nil
            panel.delegate = nil
        }
    }

    override func keyDown(with event: NSEvent) {
        if MainActor.assumeIsolated({ typeIntoComposer(event) }) { return }
        if event.charactersIgnoringModifiers == " " {
            if let panel = QLPreviewPanel.sharedPreviewPanelExists() ? QLPreviewPanel.shared() : nil, panel.isVisible {
                panel.orderOut(nil)
            } else {
                controller?.quickLookSelected()
            }
            return
        }
        super.keyDown(with: event)
    }

    /// Edit > Copy (⌘C) on the focused message: its whole text, as the message menu's Copy without a selection.
    @objc func copy(_ sender: Any?) {
        MainActor.assumeIsolated {
            guard let message = controller?.model.focused?.message else { return }
            TimelineTable.copy(message.plain)
        }
    }

    override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
        if item.action == #selector(copy(_:)) {
            return MainActor.assumeIsolated { controller?.model.focused != nil }
        }
        return super.validateUserInterfaceItem(item)
    }

    /// Escape in the messages goes back to the composer (docs/palette.md, "Keyboard areas").
    override func cancelOperation(_ sender: Any?) {
        MainActor.assumeIsolated {
            guard let composer = controller?.model.composer, let field = composer.textView, field.window != nil else { return }
            composer.focus()
        }
    }

    /// A character typed while the messages have the focus goes to the composer, which takes the focus with it, as in
    /// Slack and Telegram: letters, digits and punctuation, with Shift or Option for the character, never with ⌘ or ⌃.
    /// The arrows, Page Up and Down, Home and End, Return, Space, Tab and Escape stay the timeline's. Only where the
    /// composer can write: a read-only conversation has no field.
    @MainActor
    private func typeIntoComposer(_ event: NSEvent) -> Bool {
        guard event.modifierFlags.intersection([.command, .control, .function]).isEmpty,
              let characters = event.characters, let first = characters.unicodeScalars.first,
              !CharacterSet.controlCharacters.contains(first), !CharacterSet.whitespacesAndNewlines.contains(first),
              first.value < 0xF700 || first.value > 0xF8FF,
              let composer = controller?.model.composer, let field = composer.textView, field.window === window, field.isEditable
        else { return false }
        composer.focus()
        guard window?.firstResponder === field else { return false }
        // The key again, to the field: its input method takes it as typed there (dead keys, accents).
        NSApp.postEvent(event, atStart: true)
        return true
    }

    override func scrollWheel(with event: NSEvent) {
        if event.phase == .began {
            swipeDecided = false
            swiping = false
            swipeX = 0
            swipeRow = -1
        }
        if event.momentumPhase != [] && swiping { return }
        if !swipeDecided && (event.phase == .began || event.phase == .changed) {
            let dx = event.scrollingDeltaX, dy = event.scrollingDeltaY
            if abs(dx) > abs(dy) * 1.5 && abs(dx) > 0.5 {
                swipeDecided = true
                swiping = true
                swipeRow = row(at: convert(event.locationInWindow, from: nil))
            } else if abs(dy) > 0.5 {
                swipeDecided = true
            }
        }
        guard swiping, swipeRow >= 0 else {
            super.scrollWheel(with: event)
            return
        }
        // Fingers to the right, whichever way the person's scrolling goes.
        swipeX += event.isDirectionInvertedFromDevice ? event.scrollingDeltaX : -event.scrollingDeltaX
        let offset = min(max(swipeX, 0), 80)
        if let cell = view(atColumn: 0, row: swipeRow, makeIfNecessary: false) {
            cell.frame.origin.x = offset * 0.6
        }
        if event.phase == .ended || event.phase == .cancelled {
            if swipeX > 60 { controller?.reply(row: swipeRow) }
            if let cell = view(atColumn: 0, row: swipeRow, makeIfNecessary: false) {
                if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
                    cell.frame.origin.x = 0
                } else {
                    NSAnimationContext.runAnimationGroup { context in
                        context.duration = 0.15
                        cell.animator().frame.origin.x = 0
                    }
                }
            }
            swiping = false
        }
    }
}

/// A menu item that runs a closure.
@MainActor
final class ClosureMenuItem: NSMenuItem {
    private let run: @MainActor () -> Void

    init(title: String, action: @escaping @MainActor () -> Void) {
        run = action
        super.init(title: title, action: #selector(fire), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) { fatalError("not from a nib") }

    @objc private func fire() {
        run()
    }
}

extension RowContent {
    /// The message's author, for runs.
    var author: String? {
        switch self {
        case .message(let message), .threadReply(let message): "\(message.actorType)/\(message.actorId)"
        case .pictures(let messages): messages.first.map { "\($0.actorType)/\($0.actorId)" }
        default: nil
        }
    }

    /// The message a row ends with, for Read and Delivered: a message, or a run of pictures' last.
    var lastMessage: MessageView? {
        switch self {
        case .message(let message): message
        case .pictures(let messages): messages.last
        default: nil
        }
    }

    /// The time a message row starts with, for the time lines.
    var firstTime: Int64? {
        switch self {
        case .message(let message): message.timestamp
        case .pictures(let messages): messages.first?.timestamp
        default: nil
        }
    }

    /// The time a day's line shows: its first row's, a system line's too.
    var dayTime: Int64? {
        if case .system(let shown, let more, _) = self { return min(shown.timestamp, more.map(\.timestamp).min() ?? .max) }
        return firstTime
    }

    /// The time a row ends with, for the pause before the next.
    var lastTime: Int64? {
        switch self {
        case .message(let message), .threadReply(let message): message.timestamp
        case .pictures(let messages): messages.last?.timestamp
        case .system(let shown, let more, _): max(shown.timestamp, more.map(\.timestamp).max() ?? 0)
        default: nil
        }
    }

    var grouped: Bool {
        switch self {
        case .message(let message), .threadReply(let message): message.grouped
        case .pictures(let messages): messages.first?.grouped ?? false
        default: false
        }
    }

    func holds(_ id: Int64) -> Bool {
        switch self {
        case .message(let message), .threadReply(let message): message.id == id
        case .pictures(let messages): messages.contains { $0.id == id }
        case .thread(let thread): thread.root == id
        case .system(let shown, let more, _): shown.id == id || more.contains { $0.id == id }
        default: false
        }
    }

    /// The message a row stands for (a run of pictures: its last) and all the row's files, for its menus.
    var messageAndFiles: (MessageView, [FileView])? {
        switch self {
        case .message(let message), .threadReply(let message): (message, message.files)
        case .pictures(let messages): messages.last.map { ($0, messages.flatMap(\.files)) }
        default: nil
        }
    }

    var files: [FileView] {
        switch self {
        case .message(let message), .threadReply(let message): message.files
        case .pictures(let messages): messages.flatMap(\.files)
        default: []
        }
    }
}

/// The table in SwiftUI, laid out under the toolbar: `underToolbar` is the toolbar's height, which the table keeps as
/// room at its top.
struct TimelineTableRepresentable: NSViewRepresentable {
    let model: TimelineModel
    var underToolbar: CGFloat = 0

    func makeCoordinator() -> TimelineTable { TimelineTable(model: model) }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.toolbarChanged(underToolbar)
        return context.coordinator.scrollView
    }

    func updateNSView(_ nsView: NSScrollView, context: Context) {
        context.coordinator.toolbarChanged(underToolbar)
    }

    static func dismantleNSView(_ nsView: NSScrollView, coordinator: TimelineTable) {
        coordinator.stop()
    }
}
