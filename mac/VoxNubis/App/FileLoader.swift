import AVFoundation
import Foundation
import UniformTypeIdentifiers
import VoxCore
import os

/// A file's bytes from any offset: the bridge's `FileSource` (ranged reads through the core's client), or another
/// source in the checks.
protocol RangeReading: AnyObject, Sendable {
    func length() -> UInt64
    func read(offset: UInt64, length: UInt64, cancel: Cancel) async throws -> Data
}

extension FileSource: RangeReading {}

/// AVFoundation's resource loader for a streamed file (docs/mac-design.md, "Videos"; ARCHITECTURE.md, "Playing
/// videos"): an `AVURLAsset` on `vox-file://<file id>`, a scheme AVFoundation cannot load itself, so it asks this
/// delegate for each piece, and the delegate answers from the bridge's ranged read. The app password and the trusted
/// certificates stay in the core; AVFoundation never sees an address of the server.
///
/// - **Content information:** the type (a UTI, from the server's type or else the file's name), the length from the
///   server's first answer, and byte ranges supported, so AVFoundation seeks by asking for the bytes where it lands.
/// - **Data requests:** each read off the main thread in pieces of at most `piece` bytes, each handed over as it
///   comes, from the request's offset on, and finished after at most `window` bytes. AVFoundation asks for the rest
///   of the file at once and cancels when its buffer is full, so reading to the end would fetch far more than plays;
///   a request finished early is asked again from where it ended once AVFoundation wants more, which the bridge's
///   open reader answers without a new request. A request AVFoundation cancels stops after the piece in flight (at
///   most `piece` bytes), so the bridge keeps that reader open for the next request; `cancelAll` stops every read at
///   once (the bridge's `Cancel`) as the player closes.
final class FileLoader: NSObject, AVAssetResourceLoaderDelegate, @unchecked Sendable {
    static let scheme = "vox-file"
    /// The most one read asks the bridge for: half a second of a phone's video.
    static let piece: UInt64 = 512 << 10
    /// The most one data request is answered with before it is finished: a second or two of a phone's video. AVFoundation
    /// opens several requests at once ahead of where it plays (and one at each place a drag passes), and drops what it
    /// does not need soon, so a larger window reads more than plays.
    static let window: UInt64 = 2 << 20

    let source: any RangeReading
    let contentType: String
    /// Every delegate call, and the bookkeeping below, happen on this queue.
    let queue = DispatchQueue(label: "dev.hviid.VoxNubis.file-loader")
    /// Each data request AVFoundation asked for: its offset and length (to the end where it asked for all), for the
    /// log and the checks. Called on `queue`.
    var asked: (@Sendable (_ offset: UInt64, _ length: UInt64) -> Void)?

    private var running: [ObjectIdentifier: (task: Task<Void, Never>, cancel: Cancel)] = [:]
    private var failure: (any Error)?
    private var closed = false

    init(source: any RangeReading, contentType: String) {
        self.source = source
        self.contentType = contentType
    }

    /// The address the asset loads: the scheme and the file's id, nothing of the server.
    static func url(fileID: String) -> URL {
        var parts = URLComponents()
        parts.scheme = scheme
        parts.host = fileID.isEmpty ? "file" : fileID
        return parts.url ?? URL(string: "\(scheme)://file")!
    }

    /// The UTI AVFoundation is told: from the server's type, else the file's extension, else a movie.
    static func uti(contentType: String, name: String) -> String {
        if let type = UTType(mimeType: contentType), type.conforms(to: .audiovisualContent) { return type.identifier }
        if let type = UTType(filenameExtension: (name as NSString).pathExtension), type.conforms(to: .audiovisualContent) {
            return type.identifier
        }
        return UTType.movie.identifier
    }

    /// An asset on this loader.
    func asset(fileID: String) -> AVURLAsset {
        let asset = AVURLAsset(url: Self.url(fileID: fileID))
        asset.resourceLoader.setDelegate(self, queue: queue)
        return asset
    }

    /// The last read's failure, if one failed: what the player says when AVFoundation gives up.
    var lastFailure: (any Error)? { queue.sync { failure } }

    /// Stops every read, as the player closes; requests after it are refused.
    func cancelAll() {
        queue.sync {
            closed = true
            for (_, read) in running {
                read.task.cancel()
                read.cancel.cancel()
            }
            running.removeAll()
        }
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader,
                        shouldWaitForLoadingOfRequestedResource loadingRequest: AVAssetResourceLoadingRequest) -> Bool {
        guard loadingRequest.request.url?.scheme == Self.scheme, !closed else { return false }
        let total = source.length()
        if let information = loadingRequest.contentInformationRequest {
            information.contentType = contentType
            information.contentLength = Int64(total)
            information.isByteRangeAccessSupported = true
        }
        guard let data = loadingRequest.dataRequest else {
            loadingRequest.finishLoading()
            return true
        }
        let offset = UInt64(max(0, data.currentOffset > 0 ? data.currentOffset : data.requestedOffset))
        let asked = data.requestsAllDataToEndOfResource ? total : min(total, UInt64(max(0, data.requestedOffset)) + UInt64(max(0, data.requestedLength)))
        self.asked?(offset, asked > offset ? asked - offset : 0)
        let end = min(asked, offset + Self.window)
        let key = ObjectIdentifier(loadingRequest)
        let request = Request(loadingRequest)
        let cancel = Cancel()
        let source = self.source
        // The task holds the loader until it ends, which a cancelled request or `cancelAll` makes it do at once.
        let task = Task.detached(priority: .userInitiated) {
            var at = offset
            do {
                while at < end {
                    try Task.checkCancellation()
                    let bytes = try await source.read(offset: at, length: min(Self.piece, end - at), cancel: cancel)
                    if bytes.isEmpty { break }
                    at += UInt64(bytes.count)
                    self.queue.async { if !request.done { request.value.dataRequest?.respond(with: bytes) } }
                }
                self.queue.async {
                    if !request.done { request.value.finishLoading() }
                    self.running[key] = nil
                }
            } catch {
                let stopped = Task.isCancelled || Self.isCancellation(error)
                let failedAt = at
                self.queue.async {
                    self.running[key] = nil
                    if stopped || request.done { return }
                    self.failure = error
                    Log.player.error("player: a read from byte \(failedAt, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
                    request.value.finishLoading(with: error)
                }
            }
        }
        running[key] = (task, cancel)
        return true
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader, didCancel loadingRequest: AVAssetResourceLoadingRequest) {
        // The piece in flight finishes (uniffi does not hand a task's cancellation to the bridge), so its reader stays
        // open; nothing more is read for this request.
        running.removeValue(forKey: ObjectIdentifier(loadingRequest))?.task.cancel()
    }

    /// Whether a read ended because it was stopped, not because it failed.
    static func isCancellation(_ error: any Error) -> Bool {
        if error is CancellationError { return true }
        if case .Cancelled = error as? BridgeError { return true }
        return false
    }

    /// A loading request, handed between the queue and a read's task: only touched on the queue.
    private final class Request: @unchecked Sendable {
        let value: AVAssetResourceLoadingRequest
        init(_ value: AVAssetResourceLoadingRequest) { self.value = value }
        var done: Bool { value.isCancelled || value.isFinished }
    }
}

extension Log {
    /// The player's own lines: what AVFoundation asked for, and what the bridge read.
    static let player = Logger(subsystem: "dev.hviid.VoxNubis", category: "player")
}
