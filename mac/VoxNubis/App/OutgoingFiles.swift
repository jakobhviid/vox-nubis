import AppKit
import Foundation
import UniformTypeIdentifiers
import VoxCore

/// The outbox's files on the Mac (ARCHITECTURE.md, "The composer on the Mac"; `session::FileReferences` in the core):
/// a file waits in the outbox as a reference that lasts through a restart, and is read when its turn comes. In the
/// sandbox a path alone is not readable after a restart, so a file the person chose, dropped or pasted is kept as a
/// security-scoped bookmark (`bookmark:` and its data), resolved and its access started while it is read. A picture
/// pasted or dropped as image data, with no file of its own, is written into the app's container first and kept by
/// its path there (`own:`), and deleted once sent.
final class OutgoingFiles: FileKeeper, @unchecked Sendable {
    static let shared = OutgoingFiles()

    private let lock = NSLock()
    /// The bookmarks opened now, with their URL, so `releaseFile` stops what `openFile` started.
    private var opened: [String: URL] = [:]

    /// The folder pictures without a file of their own are written into: `Application Support/outgoing`.
    static var folder: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appending(path: "outgoing")
    }

    /// The reference to keep for a file the person gave (chosen, dropped or pasted): a security-scoped bookmark, or
    /// its path when it is already the app's own.
    static func reference(for url: URL) -> String? {
        if url.path(percentEncoded: false).hasPrefix(folder.path(percentEncoded: false)) {
            return "own:" + url.path(percentEncoded: false)
        }
        let accessing = url.startAccessingSecurityScopedResource()
        defer { if accessing { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try url.bookmarkData(options: [.withSecurityScope, .securityScopeAllowOnlyReadAccess],
                                            includingResourceValuesForKeys: nil, relativeTo: nil)
            return "bookmark:" + data.base64EncodedString()
        } catch {
            Log.app.error("composer: no bookmark for a file: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }

    /// A picture given as image data (a screenshot on the clipboard, an image dragged from a browser), written as a
    /// PNG named `name` in a folder of its own in the container. Its URL, or none when it could not be written.
    static func write(image: NSImage, name: String = "Picture.png") -> URL? {
        guard let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else { return nil }
        return write(data: png, name: name)
    }

    /// Data written as a file of the app's own, in a folder of its own, so its name stays as given.
    static func write(data: Data, name: String) -> URL? {
        let own = folder.appending(path: UUID().uuidString)
        do {
            try FileManager.default.createDirectory(at: own, withIntermediateDirectories: true)
            let url = own.appending(path: name)
            try data.write(to: url, options: .atomic)
            return url
        } catch {
            Log.app.error("composer: a picture could not be written: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }

    /// A file of the app's own that will not be sent (the shelf dropped): deleted with its folder.
    static func discard(_ url: URL) {
        guard url.path(percentEncoded: false).hasPrefix(folder.path(percentEncoded: false)) else { return }
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }

    // MARK: FileKeeper, called by the bridge on a thread that may wait

    func openFile(reference: String) throws -> String {
        if reference.hasPrefix("own:") {
            return String(reference.dropFirst(4))
        }
        guard reference.hasPrefix("bookmark:"), let data = Data(base64Encoded: String(reference.dropFirst(9))) else {
            // An older or a plain reference: a path.
            return reference
        }
        var stale = false
        do {
            let url = try URL(resolvingBookmarkData: data, options: [.withSecurityScope, .withoutUI], relativeTo: nil, bookmarkDataIsStale: &stale)
            _ = url.startAccessingSecurityScopedResource()
            lock.withLock { opened[reference] = url }
            return url.path(percentEncoded: false)
        } catch {
            // The system's words to the log; the core words the failure by its kind.
            Log.app.error("outgoing: a file could not be opened: \(error.localizedDescription, privacy: .public)")
            throw BridgeError.Failed(reason: "", kind: FailureKind.of(error))
        }
    }

    func releaseFile(reference: String) {
        let url = lock.withLock { opened.removeValue(forKey: reference) }
        url?.stopAccessingSecurityScopedResource()
    }

    func fileSent(reference: String) {
        if reference.hasPrefix("own:") {
            OutgoingFiles.discard(URL(fileURLWithPath: String(reference.dropFirst(4))))
        }
    }
}
