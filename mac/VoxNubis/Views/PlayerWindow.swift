import AppKit
import AVKit
import SwiftUI
import VoxCore

/// The app's player for a video or sound file in a message (docs/mac-design.md, "Videos"): AVKit's `AVPlayerView` in
/// a window of its own, so its controls, full screen, Picture in Picture, AirPlay and the media keys are the system's.
/// Its toolbar has Save to Downloads, Save As… and Open With, as a file's menu has them.
///
/// How the file comes is the core's to say (`Conversation.openPlaying`): streamed through `FileLoader` from the
/// bridge's ranged reads, so a file of any size starts after its first pieces and a seek reads from where it lands;
/// fetched whole first where the server sends no parts and the file is small; or not here, with the core's words and
/// Open With (WebM, Matroska and Ogg, which AVFoundation does not open).
@MainActor
final class PlayerWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate {
    /// The players open, by file id: a second click brings the first forward.
    private static var shown: [String: PlayerWindowController] = [:]

    /// Opens the player for `file`, or brings its open one forward.
    static func show(_ file: FileView, conversation: Conversation, table: TimelineTable) {
        if let open = shown[file.id], let window = open.window {
            window.makeKeyAndOrderFront(nil)
            return
        }
        let controller = PlayerWindowController(file: file, conversation: conversation, table: table)
        shown[file.id] = controller
        controller.showWindow(nil)
        controller.start()
    }

    /// The folder a file fetched whole waits in while it plays, emptied as the player closes.
    static var playingFolder: URL {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appending(path: "playing")
    }

    let file: FileView
    private let conversation: Conversation
    private weak var table: TimelineTable?
    private let playerView = AVPlayerView()
    private let opening = Cancel()
    private var loader: FileLoader?
    private var source: FileSource?
    private var fetched = false
    private var status: NSKeyValueObservation?
    private var openedAt = Date()

    private var sound: Bool { file.play == .sound }

    private init(file: FileView, conversation: Conversation, table: TimelineTable) {
        self.file = file
        self.conversation = conversation
        self.table = table
        let sound = file.play == .sound
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: sound ? NSSize(width: 520, height: 140) : Self.size(for: file)),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = file.name
        window.isReleasedWhenClosed = false
        window.collectionBehavior.insert(.fullScreenPrimary)
        window.contentMinSize = sound ? NSSize(width: 360, height: 100) : NSSize(width: 320, height: 200)
        super.init(window: window)
        window.delegate = self
        let toolbar = NSToolbar(identifier: "player")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        toolbar.allowsUserCustomization = false
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        playerView.controlsStyle = sound ? .inline : .floating
        playerView.allowsPictureInPicturePlayback = !sound
        playerView.showsFullScreenToggleButton = !sound
        playerView.showsSharingServiceButton = false
        playerView.setAccessibilityLabel(sound ? tr("Sound file {name}", ["name": file.name], comment: "What VoiceOver calls the player of a sound file. {name} is the file's name.") : tr("Video {name}", ["name": file.name], comment: "What VoiceOver calls the player of a video. {name} is the file's name."))
        window.contentView = NSHostingView(rootView: ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity))
        if let main = NSApp.keyWindow {
            window.setFrameTopLeftPoint(NSPoint(x: main.frame.midX - window.frame.width / 2, y: main.frame.maxY - 60))
        } else {
            window.center()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// A video's window: its proportions where Talk gave them, within most of the screen.
    private static func size(for file: FileView) -> NSSize {
        let screen = NSScreen.main?.visibleFrame.size ?? NSSize(width: 1440, height: 900)
        let largest = NSSize(width: min(1280, screen.width * 0.8), height: min(800, screen.height * 0.8))
        guard let width = file.width, let height = file.height, width > 0, height > 0 else { return NSSize(width: 854, height: 480) }
        let scale = min(largest.width / CGFloat(width), largest.height / CGFloat(height), 1)
        return NSSize(width: max(320, CGFloat(width) * scale), height: max(200, CGFloat(height) * scale))
    }

    /// Asks the core how the file plays, then plays it that way.
    private func start() {
        openedAt = Date()
        let folder = Self.playingFolder
        Task {
            do {
                let playing = try await conversation.openPlaying(file: file, folder: folder.path(percentEncoded: false), cancel: opening)
                guard window?.isVisible == true else {
                    if case .stream(let source, _, _) = playing { source.close() }
                    return
                }
                switch playing {
                case .stream(let source, _, let contentType):
                    self.source = source
                    let loader = FileLoader(source: source, contentType: FileLoader.uti(contentType: contentType, name: file.name))
                    loader.asked = { offset, length in
                        Log.player.info("player: AVFoundation asked for \(length, privacy: .public) bytes from byte \(offset, privacy: .public)")
                    }
                    self.loader = loader
                    play(AVPlayerItem(asset: loader.asset(fileID: file.id)))
                case .fetched(let path):
                    fetched = true
                    play(AVPlayerItem(url: URL(fileURLWithPath: path)))
                case .cannot(let problem, let words):
                    Log.player.info("player: does not play here: \(String(describing: problem), privacy: .public)")
                    showProblem(words)
                }
            } catch {
                if FileLoader.isCancellation(error) { return }
                showProblem(playWords(problem: .unreadable(kind: Self.kind(of: error))))
            }
        }
    }

    private func play(_ item: AVPlayerItem) {
        let player = AVPlayer(playerItem: item)
        playerView.player = player
        window?.contentView = playerView
        window?.makeFirstResponder(playerView)
        status = item.observe(\.status) { [weak self] item, _ in
            let state = item.status
            let size = item.presentationSize
            let reason = item.error?.localizedDescription
            Task { @MainActor in self?.itemChanged(state, size: size, reason: reason) }
        }
        player.play()
    }

    private func itemChanged(_ state: AVPlayerItem.Status, size: CGSize, reason: String?) {
        switch state {
        case .readyToPlay:
            let stats = source?.stats()
            Log.player.info("player: ready in \(Date().timeIntervalSince(self.openedAt), format: .fixed(precision: 2), privacy: .public) s, \(stats?.bytesRead ?? 0, privacy: .public) bytes read in \(stats?.requests ?? 0, privacy: .public) requests")
            if !sound, size.width > 0, size.height > 0, let window {
                fit(window, to: size)
            }
        case .failed:
            Log.player.error("player: AVFoundation could not play it: \(reason ?? "", privacy: .public)")
            let problem: PlayProblem = if let failure = loader?.lastFailure { .unreadable(kind: Self.kind(of: failure)) } else { .other }
            showProblem(playWords(problem: problem))
        default:
            break
        }
    }

    /// The kind of a failure to read the file, where the bridge knows it.
    private static func kind(of error: any Error) -> FailureKind? {
        switch error as? BridgeError {
        case .Failed(_, let kind): kind
        case .Unreachable: .unreachable
        case .Maintenance: .maintenance
        case .UntrustedCertificate: .certificate
        default: nil
        }
    }

    /// The window at the picture's proportions, within most of the screen, kept as it is resized.
    private func fit(_ window: NSWindow, to picture: CGSize) {
        guard !window.styleMask.contains(.fullScreen) else { return }
        let screen = window.screen?.visibleFrame.size ?? NSSize(width: 1440, height: 900)
        let scale = min(screen.width * 0.8 / picture.width, screen.height * 0.8 / picture.height, 1)
        let size = NSSize(width: max(320, picture.width * scale), height: max(200, picture.height * scale))
        let frame = window.frameRect(forContentRect: NSRect(origin: .zero, size: size))
        var placed = window.frame
        placed.origin.y += placed.height - frame.height
        placed.origin.x += (placed.width - frame.width) / 2
        placed.size = frame.size
        window.setFrame(placed, display: true, animate: false)
        window.contentAspectRatio = size
    }

    /// The core's words for why it does not play, with Open With and Save As…
    private func showProblem(_ words: PlayWords) {
        status = nil
        playerView.player?.pause()
        playerView.player = nil
        let file = self.file
        let view = PlayerProblem(words: words, apps: TimelineTable.apps(for: file).map { PlayerProblem.App(name: $0.name, url: $0.url, icon: $0.icon) },
                                 openWith: { [weak self] app in self?.table?.open(file, with: app) },
                                 saveAs: { [weak self] in self?.saveAs(nil) })
        window?.contentView = NSHostingView(rootView: view)
        if let window, sound || window.frame.height < 260 {
            window.setContentSize(NSSize(width: max(window.frame.width, 480), height: 260))
        }
    }

    // MARK: Closing

    func windowWillClose(_ notification: Notification) {
        status = nil
        playerView.player?.pause()
        playerView.player?.replaceCurrentItem(with: nil)
        playerView.player = nil
        opening.cancel()
        loader?.cancelAll()
        if let source {
            source.close()
            // What is still running a moment after: none, as nothing reads for a closed player.
            Task.detached {
                try? await Task.sleep(for: .seconds(1))
                let stats = source.stats()
                Log.player.info("player: closed, \(stats.bytesRead, privacy: .public) bytes read of \(source.length(), privacy: .public) in \(stats.requests, privacy: .public) requests, \(stats.readsRunning, privacy: .public) reads running")
            }
        }
        if fetched {
            try? FileManager.default.removeItem(at: Self.playingFolder)
        }
        Self.shown[file.id] = nil
    }

    // MARK: The toolbar

    private static let saveToDownloadsItem = NSToolbarItem.Identifier("save-to-downloads")
    private static let saveAsItem = NSToolbarItem.Identifier("save-as")
    private static let openWithItem = NSToolbarItem.Identifier("open-with")

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace, Self.saveToDownloadsItem, Self.saveAsItem, Self.openWithItem]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier identifier: NSToolbarItem.Identifier,
                 willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        switch identifier {
        case Self.saveToDownloadsItem:
            return button(identifier, tr("Save to Downloads", comment: "The player's toolbar button, and a File menu item: saves the file in the Downloads folder."), symbol: "arrow.down.circle", action: #selector(saveToDownloads(_:)))
        case Self.saveAsItem:
            return button(identifier, tr("Save As…", comment: "The player's toolbar button, and a File menu item: saves the file where one chooses."), symbol: "square.and.arrow.down", action: #selector(saveAs(_:)))
        case Self.openWithItem:
            let item = NSMenuToolbarItem(itemIdentifier: identifier)
            item.label = tr("Open With", comment: "The player's toolbar menu, as Finder names it: the apps that open the file.")
            item.toolTip = tr("Open With", comment: "The player's toolbar menu, as Finder names it: the apps that open the file.")
            item.image = NSImage(systemSymbolName: "arrow.up.forward.app", accessibilityDescription: tr("Open With", comment: "The player's toolbar menu, as Finder names it: the apps that open the file."))
            item.showsIndicator = true
            item.menu = openWithMenu()
            return item
        default:
            return nil
        }
    }

    private func button(_ identifier: NSToolbarItem.Identifier, _ title: String, symbol: String, action: Selector) -> NSToolbarItem {
        let item = NSToolbarItem(itemIdentifier: identifier)
        item.label = title
        item.toolTip = title
        item.image = NSImage(systemSymbolName: symbol, accessibilityDescription: title)
        item.isBordered = true
        item.target = self
        item.action = action
        return item
    }

    /// The apps that open the file's kind, its default first, as the message menu's Open With lists them.
    private func openWithMenu() -> NSMenu {
        let menu = NSMenu()
        for app in TimelineTable.apps(for: file) {
            let entry = TimelineTable.item(app.name) { [weak self] in
                guard let self else { return }
                self.table?.open(self.file, with: app.url)
            }
            entry.image = app.icon
            menu.addItem(entry)
        }
        if menu.items.isEmpty {
            let none = NSMenuItem(title: tr("No Apps", comment: "The dimmed item of Open With when no app opens the file."), action: nil, keyEquivalent: "")
            none.isEnabled = false
            menu.addItem(none)
        }
        return menu
    }

    @objc private func saveToDownloads(_ sender: Any?) {
        table?.saveToDownloads(file)
    }

    @objc private func saveAs(_ sender: Any?) {
        table?.saveAs(file, on: window)
    }
}

/// What the player shows when the file does not play here: the core's title and sentence, Open With and Save As…
struct PlayerProblem: View {
    struct App: Identifiable {
        let name: String
        let url: URL
        let icon: NSImage
        var id: URL { url }
    }

    let words: PlayWords
    let apps: [App]
    let openWith: (URL) -> Void
    let saveAs: () -> Void

    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: "play.slash").font(.system(size: 32)).foregroundStyle(.secondary)
            Text(words.title).font(.title3.bold())
            Text(words.text).multilineTextAlignment(.center).foregroundStyle(.secondary).frame(maxWidth: 380)
            HStack {
                Menu(tr("Open With", comment: "The player's toolbar menu, as Finder names it: the apps that open the file.")) {
                    ForEach(apps) { app in
                        Button { openWith(app.url) } label: { Label { Text(app.name) } icon: { Image(nsImage: app.icon) } }
                    }
                    if apps.isEmpty { Button(tr("No Apps", comment: "The dimmed item of Open With when no app opens the file.")) {}.disabled(true) }
                }
                .fixedSize()
                Button(tr("Save As…", comment: "The player's toolbar button, and a File menu item: saves the file where one chooses."), action: saveAs)
            }
            .padding(.top, 4)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
    }
}
