import AppKit
@preconcurrency import AVFoundation
import CoreMedia
import SwiftUI
import VoxCore

/// A call's pictures on the Mac (docs/mac-design.md, "The call window"; ARCHITECTURE.md, "Video on the Mac"): each
/// tile's latest picture, kept by its key (`OWN_TILE`, a participant's session, `screen:` and theirs), handed to the
/// views that show it. Pictures come from the bridge's threads and the capture queues, so this is locked, and a view
/// is given its picture on the main thread.
final class VideoTiles: @unchecked Sendable {
    static let shared = VideoTiles()
    /// One's own tile's key: the bridge's `OWN_TILE`.
    static let own = "own"
    /// One's own shared screen, previewed (`ScreenShare`).
    static let ownScreen = "own-screen"

    private let lock = NSLock()
    private var latest: [String: CVPixelBuffer] = [:]
    private var when: [String: Date] = [:]
    private var views: [String: [WeakTileView]] = [:]

    private struct WeakTileView {
        weak var view: VideoTileNSView?
    }

    /// A tile's new picture.
    func deliver(_ key: String, _ buffer: CVPixelBuffer) {
        lock.lock()
        let first = latest[key] == nil
        latest[key] = buffer
        when[key] = Date()
        let shown = views[key, default: []].compactMap(\.view)
        lock.unlock()
        // The buffer is not written after it is delivered: each picture is a new one.
        nonisolated(unsafe) let picture = buffer
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                for view in shown { view.show(picture) }
                if first { CallModel.shared.pictureCame(key) }
            }
        }
    }

    /// Whether the tile had a picture within `seconds`.
    func fresh(_ key: String, within seconds: TimeInterval) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return when[key].map { Date().timeIntervalSince($0) <= seconds } ?? false
    }

    /// A tile's picture forgotten (its camera went off, its share ended).
    func forget(_ key: String) {
        lock.lock()
        latest[key] = nil
        when[key] = nil
        lock.unlock()
    }

    func forgetAll() {
        lock.lock()
        latest = [:]
        when = [:]
        lock.unlock()
    }

    @MainActor fileprivate func attach(_ view: VideoTileNSView, to key: String) {
        lock.lock()
        views[key, default: []].removeAll { $0.view == nil || $0.view === view }
        views[key, default: []].append(WeakTileView(view: view))
        let buffer = latest[key]
        lock.unlock()
        if let buffer { view.show(buffer) }
    }

    fileprivate func detach(_ view: VideoTileNSView, from key: String) {
        lock.lock()
        views[key, default: []].removeAll { $0.view == nil || $0.view === view }
        lock.unlock()
    }
}

/// The bridge's sink: each participant's picture as an NV12 pixel buffer, to its tile.
final class PictureSink: CallVideoSink {
    func picture(key: String, picture: VideoPicture) {
        guard let buffer = PixelBuffers.nv12(picture) else { return }
        VideoTiles.shared.deliver(key, buffer)
    }
}

/// A tile's picture: an `AVSampleBufferDisplayLayer` given each picture as it comes, at once (no timing), filled or
/// fitted (a shared screen shows whole), one's own camera mirrored as FaceTime shows it.
final class VideoTileNSView: NSView {
    private let display = AVSampleBufferDisplayLayer()
    private(set) var key = ""
    /// The pictures' size in pixels, told as it changes (a shared screen's window lays its zoom out by it).
    var onSize: ((CGSize) -> Void)?
    private(set) var pictureSize = CGSize.zero

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer = CALayer()
        layer?.addSublayer(display)
        display.videoGravity = .resizeAspectFill
    }

    required init?(coder: NSCoder) { nil }

    /// Clicks go through to the tile around it (its click, its menu, a double click), which takes them.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        display.frame = bounds
        CATransaction.commit()
    }

    func configure(key: String, fit: Bool, mirrored: Bool) {
        display.videoGravity = fit ? .resizeAspect : .resizeAspectFill
        display.setAffineTransform(mirrored ? CGAffineTransform(scaleX: -1, y: 1) : .identity)
        guard key != self.key else { return }
        if !self.key.isEmpty { VideoTiles.shared.detach(self, from: self.key) }
        self.key = key
        display.sampleBufferRenderer.flush()
        VideoTiles.shared.attach(self, to: key)
    }

    func show(_ buffer: CVPixelBuffer) {
        let size = CGSize(width: CVPixelBufferGetWidth(buffer), height: CVPixelBufferGetHeight(buffer))
        if size != pictureSize {
            pictureSize = size
            onSize?(size)
        }
        var format: CMVideoFormatDescription?
        guard CMVideoFormatDescriptionCreateForImageBuffer(allocator: nil, imageBuffer: buffer, formatDescriptionOut: &format) == noErr, let format else { return }
        var timing = CMSampleTimingInfo(duration: .invalid, presentationTimeStamp: .invalid, decodeTimeStamp: .invalid)
        var sample: CMSampleBuffer?
        guard CMSampleBufferCreateReadyWithImageBuffer(allocator: nil, imageBuffer: buffer, formatDescription: format,
                                                       sampleTiming: &timing, sampleBufferOut: &sample) == noErr, let sample else { return }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true), CFArrayGetCount(attachments) > 0 {
            let first = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(first, Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                                 Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        }
        let renderer = display.sampleBufferRenderer
        if renderer.status == .failed { renderer.flush() }
        renderer.enqueue(sample)
    }

    func stop() {
        if !key.isEmpty { VideoTiles.shared.detach(self, from: key) }
        key = ""
    }
}

/// A tile's picture in SwiftUI.
struct VideoTile: NSViewRepresentable {
    let key: String
    var fit = false
    var mirrored = false

    func makeNSView(context: Context) -> VideoTileNSView {
        let view = VideoTileNSView()
        view.configure(key: key, fit: fit, mirrored: mirrored)
        return view
    }

    func updateNSView(_ view: VideoTileNSView, context: Context) {
        view.configure(key: key, fit: fit, mirrored: mirrored)
    }

    static func dismantleNSView(_ view: VideoTileNSView, coordinator: ()) {
        view.stop()
    }
}

/// The camera for a call: the one chosen in Settings (System Default follows the system, Continuity Camera included),
/// through an `AVCaptureSession`, scaled by the capture to 360 lines in its own shape, as NV12. Each picture goes to
/// one's own tile as it is and to the call as I420. It runs only while the camera is on (PRINCIPLES.md, 6), and the
/// system's video effects (Portrait, Studio Light, Reactions, Center Stage) are applied by macOS before it sees them.
///
/// The test VM has no camera: a Dev build's `-testCamera YES` sends the bridge's colour bars at 15 a second instead,
/// as Linux's `VOX_NUBIS_CAMERA` stands a test source in.
final class CameraCapture: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    /// Each picture, from the capture's queue, for the call.
    var onPicture: (@Sendable (VideoPicture) -> Void)?
    /// The camera stopped by itself (unplugged, taken, interrupted), with the system's words for the log.
    var onStopped: (@Sendable (String) -> Void)?
    /// What `onStopped` says when the Mac has no camera at all.
    static let noCamera = "no camera"

    private let queue = DispatchQueue(label: "dev.hviid.VoxNubis.camera", qos: .userInitiated)
    private var session: AVCaptureSession?
    private var test: DispatchSourceTimer?
    private var testIndex: UInt32 = 0
    private var observers: [NSObjectProtocol] = []
    private(set) var running = false

    /// Starts the named camera (or the test source), replacing one that runs.
    func start(camera name: String, testSource: Bool) {
        queue.async { [self] in
            stopNow()
            running = true
            if testSource {
                startTest()
                return
            }
            guard let device = Devices.camera(named: name) else {
                Log.call.error("camera: none to start (\(name.isEmpty ? "the system's default" : name, privacy: .public))")
                running = false
                onStopped?(Self.noCamera)
                return
            }
            guard let input = try? AVCaptureDeviceInput(device: device) else {
                Log.call.error("camera: \(device.localizedName, privacy: .public) cannot be opened")
                running = false
                onStopped?("the camera cannot be opened")
                return
            }
            let session = AVCaptureSession()
            session.beginConfiguration()
            guard session.canAddInput(input) else {
                session.commitConfiguration()
                running = false
                onStopped?("the camera cannot be used")
                return
            }
            session.addInput(input)
            let output = AVCaptureVideoDataOutput()
            let dimensions = CMVideoFormatDescriptionGetDimensions(device.activeFormat.formatDescription)
            let aspect = dimensions.height > 0 ? Double(dimensions.width) / Double(dimensions.height) : 16.0 / 9.0
            let height = min(360, Int(dimensions.height > 0 ? dimensions.height : 360))
            let width = Int((Double(height) * aspect).rounded()) & ~1
            output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                                    kCVPixelBufferWidthKey as String: width, kCVPixelBufferHeightKey as String: height]
            output.alwaysDiscardsLateVideoFrames = true
            output.setSampleBufferDelegate(self, queue: queue)
            if session.canAddOutput(output) { session.addOutput(output) }
            session.commitConfiguration()
            let center = NotificationCenter.default
            for name in [AVCaptureSession.runtimeErrorNotification, AVCaptureSession.wasInterruptedNotification] {
                observers.append(center.addObserver(forName: name, object: session, queue: nil) { [weak self] notification in
                    let error = (notification.userInfo?[AVCaptureSessionErrorKey] as? NSError)?.localizedDescription ?? notification.name.rawValue
                    self?.onStopped?(error)
                })
            }
            session.startRunning()
            self.session = session
            Log.call.info("camera: started \(device.localizedName, privacy: .public) at \(width, privacy: .public)x\(height, privacy: .public)")
        }
    }

    func stop() {
        queue.async { [self] in stopNow() }
    }

    private func stopNow() {
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        session?.stopRunning()
        session = nil
        test?.cancel()
        test = nil
        if running { Log.call.info("camera: stopped") }
        running = false
    }

    private func startTest() {
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(66))
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            testIndex &+= 1
            let picture = testPicture(width: 640, height: 360, index: testIndex)
            if let buffer = PixelBuffers.nv12(picture) { VideoTiles.shared.deliver(VideoTiles.own, buffer) }
            onPicture?(picture)
        }
        timer.resume()
        test = timer
        Log.call.info("camera: the test source runs (colour bars, 640x360, 15 a second)")
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard let buffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        VideoTiles.shared.deliver(VideoTiles.own, buffer)
        if let onPicture, let picture = PixelBuffers.i420(buffer) { onPicture(picture) }
    }
}
