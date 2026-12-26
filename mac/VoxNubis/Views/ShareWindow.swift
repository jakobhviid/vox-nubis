import AppKit
import Observation
import SwiftUI
import VoxCore

/// A participant's shared screen in a window of its own (docs/mac-design.md, "The call window"; Linux's share window),
/// opened from its tile's menu (Open in New Window) or a double click on the tile: the screen on black, fitted to the
/// window, or zoomed and moved about. A pinch zooms about the fingers; ⌘+ and ⌘− step in and out, the View menu (and
/// the screen's own menu) has Zoom to Fit (⌥⌘0) and Actual Size too, and the toolbar has Zoom Out, the zoom ("Fit" while
/// fitted, a press fits again) and Zoom In. Dragging moves a zoomed screen about, as two fingers do. Its steps and
/// words are the core's (`call_basics::zoom_step`, `zoom_label`). It is a window of its own, not kept over the call's,
/// so it can go to another display or full screen. While it is open the share is not on the call's stage; closing it
/// brings the share back there, and it closes when the share ends (`CallModel`).
@MainActor
final class ShareWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate {
    /// The windows open, by their share's tile key: a second Open in New Window brings the first forward.
    private static var shown: [String: ShareWindowController] = [:]

    /// Opens the share of `key` in its window, or brings that window forward; `onClose` runs when the person closes
    /// it (not when the share ends).
    static func show(key: String, title: String, onClose: @escaping () -> Void) {
        if let open = shown[key], let window = open.window {
            window.makeKeyAndOrderFront(nil)
            return
        }
        let controller = ShareWindowController(key: key, title: title, onClose: onClose)
        shown[key] = controller
        controller.showWindow(nil)
        Log.call.info("call: a shared screen opened in a window of its own")
    }

    /// The share ended: its window closes, and `onClose` does not run.
    static func close(_ key: String) {
        guard let controller = shown[key] else { return }
        controller.onClose = nil
        controller.window?.close()
    }

    /// The call is over: every share's window closes.
    static func closeAll() {
        for key in Array(shown.keys) { close(key) }
    }

    /// The share's name came, or changed ("Bob's screen"): the window's title follows.
    static func retitle(_ key: String, _ title: String) {
        guard let controller = shown[key], !title.isEmpty else { return }
        controller.window?.title = title
        controller.canvas.setAccessibilityLabel(title)
    }

    private let key: String
    private var onClose: (() -> Void)?
    private let scroll = NSScrollView()
    private let canvas = ShareCanvas()
    /// The zoom chosen, as a share of the screen's pixels; none while it fits the window.
    private(set) var zoom: Double?
    private var observers: [NSObjectProtocol] = []

    private init(key: String, title: String, onClose: @escaping () -> Void) {
        self.key = key
        self.onClose = onClose
        let frame = Self.frame()
        let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.title = title
        window.identifier = NSUserInterfaceItemIdentifier("share")
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.collectionBehavior.insert(.fullScreenPrimary)
        window.contentMinSize = NSSize(width: 360, height: 240)
        // A screen's pictures read best on black, as the call window is dark whatever the system's appearance.
        window.appearance = NSAppearance(named: .darkAqua)
        window.backgroundColor = .black
        super.init(window: window)
        window.delegate = self
        let toolbar = NSToolbar(identifier: "share")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = false
        window.toolbar = toolbar
        window.toolbarStyle = .unified

        scroll.contentView = CentringClipView()
        scroll.drawsBackground = true
        scroll.backgroundColor = .black
        scroll.hasHorizontalScroller = true
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.allowsMagnification = true
        scroll.maxMagnification = shareZoomMost()
        scroll.minMagnification = 0.05
        scroll.documentView = canvas
        canvas.frame = NSRect(x: 0, y: 0, width: 1280, height: 720)
        canvas.picture.configure(key: key, fit: true, mirrored: false)
        canvas.picture.onSize = { [weak self] size in self?.pictureSized(size) }
        canvas.setAccessibilityLabel(title)
        canvas.owner = self
        window.contentView = scroll
        // A picture the share had already came as the picture was set up, before its size was asked for.
        pictureSized(canvas.picture.pictureSize)

        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: NSScrollView.didEndLiveMagnifyNotification, object: scroll, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.magnified() }
        })
        observers.append(center.addObserver(forName: NSView.frameDidChangeNotification, object: scroll, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.resized() }
        })
        scroll.postsFrameChangedNotifications = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// 1024 by 640 points, as Linux's, within most of the screen, over the call's window where it is.
    private static func frame() -> NSRect {
        let screen = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let size = NSSize(width: min(1024, screen.width * 0.9), height: min(640, screen.height * 0.9))
        return NSRect(x: screen.midX - size.width / 2, y: screen.midY - size.height / 2, width: size.width, height: size.height)
    }

    // MARK: The zoom

    /// The screen's size in its own pixels, from its pictures.
    private var natural: CGSize { canvas.frame.size }

    /// The scale at which the screen fits the window.
    private var fitScale: Double {
        let view = scroll.contentView.frame.size
        guard natural.width > 0, natural.height > 0, view.width > 0, view.height > 0 else { return 1 }
        return min(view.width / natural.width, view.height / natural.height)
    }

    /// The scale shown now.
    private var scale: Double { zoom ?? fitScale }

    var canZoomIn: Bool { scale < shareZoomMost() * 0.99 }
    var canZoomOut: Bool { zoom != nil }
    var fitted: Bool { zoom == nil }

    func zoomIn() { step(inwards: true) }
    func zoomOut() { step(inwards: false) }
    func fit() { setZoom(nil) }
    func actualSize() { setZoom(abs(1 - fitScale) < 0.01 ? nil : 1) }

    /// One of the core's steps in or out, about the middle of what shows; out past the fit is the fit.
    private func step(inwards: Bool) {
        setZoom(shareZoomStep(now: scale, fit: fitScale, zoom: zoom, inwards: inwards))
    }

    /// Zooms to `zoom` (none fits), about `point` in the screen's pixels (else the middle of what shows).
    func setZoom(_ zoom: Double?, about point: NSPoint? = nil) {
        self.zoom = zoom
        scroll.minMagnification = min(fitScale, 1)
        if let zoom {
            let bounds = scroll.contentView.bounds
            scroll.setMagnification(zoom, centeredAt: point ?? NSPoint(x: bounds.midX, y: bounds.midY))
        } else {
            scroll.magnify(toFit: canvas.bounds)
        }
        zoomChanged()
    }

    /// A pinch ended: the zoom it left, the fit where it is at or below it.
    private func magnified() {
        let magnification = scroll.magnification
        zoom = magnification > fitScale * 1.01 ? magnification : nil
        if zoom == nil { scroll.magnify(toFit: canvas.bounds) }
        zoomChanged()
    }

    /// The window changed size: a fitted screen fits again.
    private func resized() {
        scroll.minMagnification = min(fitScale, 1)
        if zoom == nil { scroll.magnify(toFit: canvas.bounds) }
        zoomChanged()
    }

    /// The first picture, or another size: the screen is laid out at its own size, fitted again where it was.
    private func pictureSized(_ size: CGSize) {
        guard size.width > 0, size.height > 0 else { return }
        canvas.frame = NSRect(origin: .zero, size: size)
        if zoom == nil { scroll.magnify(toFit: canvas.bounds) } else { scroll.magnification = zoom ?? 1 }
        resized()
    }

    private func zoomChanged() {
        zoomLabel?.title = shareZoomLabel(zoom: zoom)
        zoomOutItem?.isEnabled = canZoomOut
        zoomInItem?.isEnabled = canZoomIn
        canvas.zoomed = zoom != nil
        canvas.setAccessibilityValue(shareZoomLabel(zoom: zoom))
        ShareWindows.shared.changed()
    }

    // MARK: The window

    func windowDidBecomeKey(_ notification: Notification) {
        ShareWindows.shared.front = self
    }

    func windowDidResignKey(_ notification: Notification) {
        if ShareWindows.shared.front === self { ShareWindows.shared.front = nil }
    }

    func windowWillClose(_ notification: Notification) {
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        canvas.picture.onSize = nil
        canvas.picture.stop()
        if ShareWindows.shared.front === self { ShareWindows.shared.front = nil }
        Self.shown[key] = nil
        let closed = onClose
        onClose = nil
        closed?()
        Log.call.info("call: a shared screen's window closed")
    }

    // MARK: The toolbar

    private static let zoomItem = NSToolbarItem.Identifier("zoom")
    private weak var zoomOutItem: NSToolbarItem?
    private weak var zoomLabel: NSToolbarItem?
    private weak var zoomInItem: NSToolbarItem?

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace, Self.zoomItem]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier identifier: NSToolbarItem.Identifier,
                 willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        guard identifier == Self.zoomItem else { return nil }
        let out = item("zoom-out", tr("Zoom Out", comment: "A View menu item and a shared screen's toolbar button, as Preview names it."),
                       tooltip: tr("Zoom Out (⌘−)", comment: "The tooltip of a shared screen's toolbar button, with its key."), symbol: "minus.magnifyingglass", action: #selector(zoomOutPressed(_:)))
        let label = item("zoom-level", shareZoomLabel(zoom: zoom), tooltip: tr("Zoom to Fit (⌥⌘0)", comment: "The tooltip of the zoom's percentage in a shared screen's window: a press fits the screen to the window again, with its key."), symbol: nil, action: #selector(fitPressed(_:)))
        label.label = tr("Zoom", comment: "What VoiceOver calls the zoom's percentage in a shared screen's toolbar.")
        let into = item("zoom-in", tr("Zoom In", comment: "A View menu item and a shared screen's toolbar button, as Preview names it."),
                        tooltip: tr("Zoom In (⌘+)", comment: "The tooltip of a shared screen's toolbar button, with its key."), symbol: "plus.magnifyingglass", action: #selector(zoomInPressed(_:)))
        zoomOutItem = out
        zoomLabel = label
        zoomInItem = into
        let group = NSToolbarItemGroup(itemIdentifier: identifier)
        group.subitems = [out, label, into]
        group.label = tr("Zoom", comment: "What VoiceOver calls the zoom's percentage in a shared screen's toolbar.")
        DispatchQueue.main.async { [weak self] in self?.zoomChanged() }
        return group
    }

    private func item(_ identifier: String, _ title: String, tooltip: String, symbol: String?, action: Selector) -> NSToolbarItem {
        let item = NSToolbarItem(itemIdentifier: NSToolbarItem.Identifier(identifier))
        item.label = title
        item.toolTip = tooltip
        if let symbol {
            item.image = NSImage(systemSymbolName: symbol, accessibilityDescription: title)
        } else {
            item.title = title
        }
        item.isBordered = true
        item.autovalidates = false
        item.target = self
        item.action = action
        return item
    }

    @objc private func zoomOutPressed(_ sender: Any?) { zoomOut() }
    @objc private func zoomInPressed(_ sender: Any?) { zoomIn() }
    @objc private func fitPressed(_ sender: Any?) { fit() }
}

/// The share window in front, for the View menu's zoom items (`Commands`), and a count of its zoom's changes, read so
/// those items follow it.
@MainActor
@Observable
final class ShareWindows {
    static let shared = ShareWindows()
    var front: ShareWindowController?
    private(set) var changes = 0

    func changed() { changes += 1 }
}

/// Keeps a screen smaller than its window in the middle, rather than at the corner a scroll view puts it.
private final class CentringClipView: NSClipView {
    override func constrainBoundsRect(_ proposedBounds: NSRect) -> NSRect {
        var rect = super.constrainBoundsRect(proposedBounds)
        guard let document = documentView else { return rect }
        if rect.width > document.frame.width { rect.origin.x = (document.frame.width - rect.width) / 2 }
        if rect.height > document.frame.height { rect.origin.y = (document.frame.height - rect.height) / 2 }
        return rect
    }
}

/// The screen at its own size, in the scroll view that zooms it: its picture, a drag that moves a zoomed screen about
/// (the open hand while it can), and its menu of the zoom's commands. VoiceOver reads it as a picture, named as the
/// window, with the zoom as its value.
private final class ShareCanvas: NSView {
    let picture = VideoTileNSView()
    weak var owner: ShareWindowController?
    var zoomed = false {
        didSet { if zoomed != oldValue { window?.invalidateCursorRects(for: self) } }
    }
    private var dragStart: (point: NSPoint, origin: NSPoint)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        picture.autoresizingMask = [.width, .height]
        picture.frame = bounds
        addSubview(picture)
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
    }

    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? {
        super.hitTest(point) == nil ? nil : self
    }

    override func resetCursorRects() {
        if zoomed { addCursorRect(visibleRect, cursor: dragStart == nil ? .openHand : .closedHand) }
    }

    override func mouseDown(with event: NSEvent) {
        guard zoomed, let clip = enclosingScrollView?.contentView else { return }
        dragStart = (event.locationInWindow, clip.bounds.origin)
        NSCursor.closedHand.push()
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start = dragStart, let scroll = enclosingScrollView else { return }
        let clip = scroll.contentView
        let magnification = max(scroll.magnification, 0.01)
        let origin = NSPoint(x: start.origin.x - (event.locationInWindow.x - start.point.x) / magnification,
                             y: start.origin.y - (event.locationInWindow.y - start.point.y) / magnification)
        clip.scroll(to: clip.constrainBoundsRect(NSRect(origin: origin, size: clip.bounds.size)).origin)
        scroll.reflectScrolledClipView(clip)
    }

    override func mouseUp(with event: NSEvent) {
        guard dragStart != nil else { return }
        dragStart = nil
        NSCursor.pop()
        window?.invalidateCursorRects(for: self)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let owner else { return nil }
        let menu = NSMenu()
        let entries: [(String, Bool, @MainActor () -> Void)] = [
            (tr("Zoom In", comment: "A View menu item and a shared screen's toolbar button, as Preview names it."), owner.canZoomIn, { owner.zoomIn() }),
            (tr("Zoom Out", comment: "A View menu item and a shared screen's toolbar button, as Preview names it."), owner.canZoomOut, { owner.zoomOut() }),
            (tr("Actual Size", comment: "A View menu item and a shared screen's menu item, as Preview names it: the screen at its own size."), true, { owner.actualSize() }),
            (tr("Zoom to Fit", comment: "A View menu item and a shared screen's menu item, as Preview names it."), !owner.fitted, { owner.fit() }),
        ]
        for (title, enabled, act) in entries {
            let item = TimelineTable.item(title) { act() }
            item.isEnabled = enabled
            menu.addItem(item)
        }
        menu.autoenablesItems = false
        return menu
    }
}
