import AppKit
import Observation
import UniformTypeIdentifiers

/// Whether the pasteboard holds an image, for "Paste from Clipboard" in the menus that choose a picture (the
/// conversation's picture, the composer's + menu): a picture itself (a screenshot, an image copied in Safari or
/// Preview) or an image file copied in Finder. Read again as the app becomes active and as the pointer reaches a
/// button with such a menu, and its change count every half second while the app is active (the pasteboard posts no
/// notification, and a SwiftUI menu says nothing as it opens; Apple's advice for NSPasteboard is to compare
/// `changeCount`), so the item is there exactly when an image is as the menu opens. Inactive, nothing is read.
@MainActor
@Observable
final class ClipboardImage {
    static let shared = ClipboardImage()

    private(set) var available = false
    @ObservationIgnored private var seen = -1
    @ObservationIgnored private var timer: Timer?

    /// The kinds of picture data taken as they are; the conversation's picture makes any other a PNG first.
    nonisolated static let pictureTypes: [NSPasteboard.PasteboardType] = [.png, .tiff, .init(UTType.jpeg.identifier), .init(UTType.heic.identifier)]

    private init() {
        NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { ClipboardImage.shared.watch(true) }
        }
        NotificationCenter.default.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { ClipboardImage.shared.watch(false) }
        }
        watch(NSApp?.isActive ?? true)
    }

    /// Reads the change count every half second while the app is active; a comparison of one number.
    private func watch(_ active: Bool) {
        timer?.invalidate()
        timer = nil
        check()
        guard active else { return }
        let timer = Timer(timeInterval: 0.5, repeats: true) { _ in
            MainActor.assumeIsolated { ClipboardImage.shared.check() }
        }
        timer.tolerance = 0.2
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    /// Reads the pasteboard again where it changed since.
    func check() {
        let board = NSPasteboard.general
        guard board.changeCount != seen else { return }
        seen = board.changeCount
        available = Self.holdsImage(board)
    }

    nonisolated static func holdsImage(_ board: NSPasteboard) -> Bool {
        !imageFiles(on: board).isEmpty || board.availableType(from: pictureTypes) != nil
    }

    /// Image files copied in Finder.
    nonisolated static func imageFiles(on board: NSPasteboard) -> [URL] {
        let urls = (board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
        return urls.filter { url in UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) ?? false }
    }

    /// The image's bytes: the first image file copied, else the picture's own data.
    nonisolated static func data(on board: NSPasteboard = .general) -> Data? {
        if let file = imageFiles(on: board).first { return try? Data(contentsOf: file) }
        for type in pictureTypes {
            if let data = board.data(forType: type) { return data }
        }
        return nil
    }
}
