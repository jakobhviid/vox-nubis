import AppKit
import CoreMedia
@preconcurrency import ScreenCaptureKit
import VoxCore

/// Sharing the screen in a call (docs/mac-design.md, "Sharing the screen"): the system's picker
/// (`SCContentSharingPicker`), which lists displays, apps and windows as the system draws them and counts as the
/// person's consent, then a ScreenCaptureKit stream of what was chosen, at most 720 lines in its own shape and 15
/// pictures a second, as NV12, sent to the call as I420 (a stream of its own, at up to 1500 kbit/s, ARCHITECTURE.md,
/// "Calls"). macOS shows its own sharing item in the menu bar while it runs; its Stop ends the share as the call's
/// button does.
///
/// ScreenCaptureKit sends a picture only when something changed; the last one is sent again every half second while
/// nothing does, so a newcomer, or one who lost a packet, gets a keyframe soon (the encoder makes one at least every
/// two seconds of pictures).
///
/// One's own share is previewed (the mini window, the call window's stage; `vox_core::mini_call::own_share_size`) from a copy of
/// the picture sent, a few a second (`miniOwnShareEveryMs`), so the preview holds none of the stream's own buffers.
final class ScreenShare: NSObject, SCContentSharingPickerObserver, SCStreamDelegate, SCStreamOutput, @unchecked Sendable {
    /// Each picture, from the share's queue, for the call.
    var onPicture: (@Sendable (VideoPicture) -> Void)?
    /// The share started: a whole display, or an app's windows (with its name).
    var onStarted: (@Sendable (_ wholeScreen: Bool, _ app: String?) -> Void)?
    /// The share ended other than by `stop()`: the picker cancelled, the system's Stop, an error (words for the log).
    var onEnded: (@Sendable (String) -> Void)?

    private let queue = DispatchQueue(label: "dev.hviid.VoxNubis.screen", qos: .userInitiated)
    private let lock = NSLock()
    private var stream: SCStream?
    private var last: VideoPicture?
    private var lastSent = Date.distantPast
    private var repeater: DispatchSourceTimer?
    private var previewed = Date.distantPast
    private let previewEvery = Double(miniOwnShareEveryMs()) / 1000

    /// Opens the system's picker; the share starts once something is chosen.
    @MainActor func pick() {
        let picker = SCContentSharingPicker.shared
        var configuration = SCContentSharingPickerConfiguration()
        configuration.allowedPickerModes = [.singleDisplay, .singleWindow, .singleApplication]
        // Vox Nubis's own windows are not offered: the others would see their own call back.
        if let own = Bundle.main.bundleIdentifier { configuration.excludedBundleIDs = [own] }
        picker.defaultConfiguration = configuration
        picker.maximumStreamCount = 1
        picker.add(self)
        picker.isActive = true
        picker.present()
        Log.call.info("screen: the system's picker is shown")
    }

    /// Ends the share (the call's Stop, leaving the call).
    func stop() {
        lock.lock()
        let stream = stream
        self.stream = nil
        repeater?.cancel()
        repeater = nil
        last = nil
        lock.unlock()
        stream?.stopCapture { _ in }
        DispatchQueue.main.async {
            let picker = SCContentSharingPicker.shared
            picker.remove(self)
            picker.isActive = false
        }
        if stream != nil { Log.call.info("screen: the share stopped") }
    }

    // MARK: The picker

    func contentSharingPicker(_ picker: SCContentSharingPicker, didUpdateWith filter: SCContentFilter, for stream: SCStream?) {
        if let stream {
            stream.updateContentFilter(filter) { _ in }
            stream.updateConfiguration(Self.configuration(for: filter)) { _ in }
            return
        }
        start(filter)
    }

    func contentSharingPicker(_ picker: SCContentSharingPicker, didCancelFor stream: SCStream?) {
        lock.lock()
        let sharing = self.stream != nil
        lock.unlock()
        if !sharing { onEnded?("the picker was cancelled") }
    }

    func contentSharingPickerStartDidFailWithError(_ error: any Error) {
        onEnded?("the picker failed: \(error.localizedDescription)")
    }

    // MARK: The stream

    private static func configuration(for filter: SCContentFilter) -> SCStreamConfiguration {
        let configuration = SCStreamConfiguration()
        let scale = CGFloat(filter.pointPixelScale)
        let pixels = CGSize(width: filter.contentRect.width * scale, height: filter.contentRect.height * scale)
        let height = min(720, max(2, Int(pixels.height)))
        let width = pixels.height > 0 ? Int((CGFloat(height) * pixels.width / pixels.height).rounded()) : 1280
        configuration.width = max(2, width & ~1)
        configuration.height = height & ~1
        configuration.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        configuration.colorMatrix = CGDisplayStream.yCbCrMatrix_ITU_R_601_4
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 15)
        configuration.showsCursor = true
        configuration.queueDepth = 4
        return configuration
    }

    private func start(_ filter: SCContentFilter) {
        let configuration = Self.configuration(for: filter)
        let stream = SCStream(filter: filter, configuration: configuration, delegate: self)
        do {
            try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        } catch {
            onEnded?("the stream took no output: \(error.localizedDescription)")
            return
        }
        lock.lock()
        self.stream = stream
        lock.unlock()
        let wholeScreen = filter.style == .display
        let app = filter.includedApplications.first?.applicationName ?? filter.includedWindows.first?.owningApplication?.applicationName
        stream.startCapture { [weak self] error in
            guard let self else { return }
            if let error {
                onEnded?("the stream did not start: \(error.localizedDescription)")
                return
            }
            Log.call.info("screen: sharing \(wholeScreen ? "a display" : "an app's window", privacy: .public) at \(configuration.width, privacy: .public)x\(configuration.height, privacy: .public)")
            onStarted?(wholeScreen, app)
            startRepeating()
        }
    }

    private func startRepeating() {
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + .milliseconds(500), repeating: .milliseconds(500))
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            lock.lock()
            let picture = Date().timeIntervalSince(lastSent) >= 0.5 ? last : nil
            if picture != nil { lastSent = Date() }
            lock.unlock()
            if let picture {
                onPicture?(picture)
                preview(picture)
            }
        }
        timer.resume()
        lock.lock()
        repeater = timer
        lock.unlock()
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, sampleBuffer.isValid, let buffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        // Only complete pictures: an idle or blank one carries nothing new.
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
           let raw = attachments.first?[.status] as? Int, let status = SCFrameStatus(rawValue: raw), status != .complete {
            return
        }
        guard let picture = PixelBuffers.i420(buffer) else { return }
        lock.lock()
        last = picture
        lastSent = Date()
        lock.unlock()
        onPicture?(picture)
        preview(picture)
    }

    /// One's own share's preview, a few pictures a second, as a copy of its own.
    private func preview(_ picture: VideoPicture) {
        lock.lock()
        let due = Date().timeIntervalSince(previewed) >= previewEvery && stream != nil
        if due { previewed = Date() }
        lock.unlock()
        guard due, let copy = PixelBuffers.nv12(picture) else { return }
        VideoTiles.shared.deliver(VideoTiles.ownScreen, copy)
    }

    func stream(_ stream: SCStream, didStopWithError error: any Error) {
        lock.lock()
        let ours = self.stream === stream
        if ours {
            self.stream = nil
            repeater?.cancel()
            repeater = nil
        }
        lock.unlock()
        if ours { onEnded?("the system stopped it: \(error.localizedDescription)") }
    }
}
