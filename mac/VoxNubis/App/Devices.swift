import AppKit
@preconcurrency import AVFoundation
import CoreAudio
import Observation
import SwiftUI

/// The Mac's microphones, speakers and cameras for Settings, Audio and Video (docs/mac-design.md, "Settings"), by
/// the names the settings keep (as Linux keeps them), System Default first. The level meter and the preview run only
/// while the tab shows (PRINCIPLES.md, 14).
enum Devices {
    /// The microphones, by name.
    static func microphones() -> [String] {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone], mediaType: .audio, position: .unspecified)
            .devices.map(\.localizedName)
    }

    /// The cameras, by name: built in, external, and an iPhone as Continuity Camera.
    static func cameras() -> [String] {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.builtInWideAngleCamera, .external, .continuityCamera],
                                         mediaType: .video, position: .unspecified)
            .devices.map(\.localizedName)
    }

    /// The device a kept name chooses, or the system's own where the name is empty or the device is gone.
    static func microphone(named name: String) -> AVCaptureDevice? {
        AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone], mediaType: .audio, position: .unspecified)
            .devices.first { $0.localizedName == name } ?? AVCaptureDevice.default(for: .audio)
    }

    /// The camera a kept name chooses; System Default follows the system (`systemPreferredCamera`: an iPhone docked
    /// as Continuity Camera is taken, as Apple advises).
    static func camera(named name: String) -> AVCaptureDevice? {
        let named = AVCaptureDevice.DiscoverySession(deviceTypes: [.builtInWideAngleCamera, .external, .continuityCamera],
                                                     mediaType: .video, position: .unspecified)
            .devices.first { $0.localizedName == name }
        return named ?? AVCaptureDevice.systemPreferredCamera ?? AVCaptureDevice.default(for: .video)
    }

    /// The speakers and other outputs: each one's name and Core Audio's unique id.
    static func speakers() -> [(name: String, id: String)] {
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDevices,
                                                 mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size) == noErr else { return [] }
        var ids = [AudioDeviceID](repeating: 0, count: Int(size) / MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &ids) == noErr else { return [] }
        return ids.compactMap { device in
            guard outputs(device) else { return nil }
            guard let name = text(device, kAudioObjectPropertyName), let id = text(device, kAudioDevicePropertyDeviceUID) else { return nil }
            return (name, id)
        }
    }

    /// The unique id of the speakers a kept name chooses; nil for the system's own.
    static func speakers(named name: String) -> String? {
        name.isEmpty ? nil : speakers().first { $0.name == name }?.id
    }

    /// The Core Audio device a kept name chooses, recording (`input`) or playing; nil for the system's own, where the
    /// name is empty or the device is gone. A call's engine is set to it (`CallAudio`).
    static func audioDevice(named name: String, input: Bool) -> AudioDeviceID? {
        guard !name.isEmpty else { return nil }
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDevices,
                                                 mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size) == noErr else { return nil }
        var ids = [AudioDeviceID](repeating: 0, count: Int(size) / MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &ids) == noErr else { return nil }
        return ids.first { device in
            streams(device, input ? kAudioDevicePropertyScopeInput : kAudioDevicePropertyScopeOutput) && text(device, kAudioObjectPropertyName) == name
        }
    }

    private static func streams(_ device: AudioDeviceID, _ scope: AudioObjectPropertyScope) -> Bool {
        var address = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyStreams, mScope: scope, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        return AudioObjectGetPropertyDataSize(device, &address, 0, nil, &size) == noErr && size > 0
    }

    private static func outputs(_ device: AudioDeviceID) -> Bool {
        var address = AudioObjectPropertyAddress(mSelector: kAudioDevicePropertyStreams, mScope: kAudioObjectPropertyScopeOutput,
                                                 mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        return AudioObjectGetPropertyDataSize(device, &address, 0, nil, &size) == noErr && size > 0
    }

    private static func text(_ device: AudioDeviceID, _ selector: AudioObjectPropertySelector) -> String? {
        var address = AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal,
                                                 mElement: kAudioObjectPropertyElementMain)
        var value: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        guard AudioObjectGetPropertyData(device, &address, 0, nil, &size, &value) == noErr, let value else { return nil }
        return value.takeRetainedValue() as String
    }

    // MARK: Play Test Sound

    /// A short rising chime of two tones, made here (the app plays no sound of Apple's), on the chosen speakers.
    @MainActor static func playTestSound(on speakers: String) {
        guard let sound = NSSound(data: chime) else { return }
        sound.playbackDeviceIdentifier = Self.speakers(named: speakers)
        sound.play()
        testSound = sound
    }

    /// The sound playing, kept until it ends.
    @MainActor private static var testSound: NSSound?

    /// Two tones (660 Hz then 880 Hz, a quarter of a second each, faded in and out) as a 16-bit mono WAV file.
    private static let chime = tones([660, 880], seconds: 0.25)

    /// The ring of the incoming call panel until the maintainer's ringtone is chosen (ROADMAP.md): the app's own, never
    /// Apple's; two tones a third of a second each, then silence, played again while the call rings.
    static let ring = tones([784, 988, 0, 0, 0], seconds: 0.33)

    /// Tones one after another (0 Hz is silence), each `seconds` long and faded in and out, as a 16-bit mono WAV file.
    static func tones(_ frequencies: [Double], seconds: Double) -> Data {
        let rate = 44_100
        var samples: [Int16] = []
        for frequency in frequencies {
            let count = Int(Double(rate) * seconds)
            for index in 0..<count {
                let fade = min(Double(index) / 400, Double(count - index) / 2_000, 1)
                let value = frequency > 0 ? sin(2 * .pi * frequency * Double(index) / Double(rate)) * 0.3 * fade : 0
                samples.append(Int16(value * Double(Int16.max)))
            }
        }
        var data = Data()
        func append<Number: FixedWidthInteger>(_ number: Number) { withUnsafeBytes(of: number.littleEndian) { data.append(contentsOf: $0) } }
        let bytes = samples.count * 2
        data.append(contentsOf: Array("RIFF".utf8)); append(UInt32(36 + bytes))
        data.append(contentsOf: Array("WAVEfmt ".utf8)); append(UInt32(16)); append(UInt16(1)); append(UInt16(1))
        append(UInt32(rate)); append(UInt32(rate * 2)); append(UInt16(2)); append(UInt16(16))
        data.append(contentsOf: Array("data".utf8)); append(UInt32(bytes))
        samples.forEach { append($0) }
        return data
    }
}

/// A capture session of the tab's own, started and stopped off the main thread (`startRunning` waits).
final class CaptureRunner: @unchecked Sendable {
    let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "dev.hviid.VoxNubis.capture")

    /// Uses `device` (replacing the one before) and runs.
    func run(_ device: AVCaptureDevice?, output: AVCaptureOutput? = nil) {
        queue.async { [session] in
            session.beginConfiguration()
            session.inputs.forEach(session.removeInput)
            if let device, let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) {
                session.addInput(input)
                CaptureRunner.preferEffects(device, in: session)
            }
            if let output, !session.outputs.contains(output), session.canAddOutput(output) {
                session.addOutput(output)
            }
            session.commitConfiguration()
            if !session.isRunning { session.startRunning() }
        }
    }

    func stop() {
        queue.async { [session] in
            if session.isRunning { session.stopRunning() }
        }
    }

    /// Whether a camera format takes the system's video effects (Portrait, Studio Light, Reactions, Center Stage).
    static func takesEffects(_ format: AVCaptureDevice.Format) -> Bool {
        format.isPortraitEffectSupported || format.isStudioLightSupported || format.reactionEffectsSupported || format.isCenterStageSupported
    }

    /// The camera on a format that takes the system's video effects, where its preset's format takes none: the
    /// system's Video Effects lists only what the camera's active format supports, so on such a format it showed
    /// nothing for the app. The largest such format, at most 1080 lines, as a call sends far less.
    static func preferEffects(_ device: AVCaptureDevice, in session: AVCaptureSession) {
        guard !takesEffects(device.activeFormat) else { return }
        let lines = { (format: AVCaptureDevice.Format) in CMVideoFormatDescriptionGetDimensions(format.formatDescription).height }
        guard let best = device.formats.filter({ takesEffects($0) && lines($0) <= 1080 }).max(by: { lines($0) < lines($1) }),
              (try? device.lockForConfiguration()) != nil else { return }
        device.activeFormat = best
        device.unlockForConfiguration()
    }
}

/// The microphone's live level (Settings, Audio and Video): its average power, read a few times a second while the
/// tab shows.
@MainActor
@Observable
final class MicrophoneMeter {
    /// From 0 (silence, -60 dB or less) to 1 (full scale).
    private(set) var level: Double = 0
    private let runner = CaptureRunner()
    private let output = AVCaptureAudioDataOutput()
    private let sink = AudioSink()
    private var timer: Timer?

    init() {
        output.setSampleBufferDelegate(sink, queue: DispatchQueue(label: "dev.hviid.VoxNubis.meter"))
    }

    func start(_ name: String) {
        runner.run(Devices.microphone(named: name), output: output)
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.read() }
        }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        runner.stop()
        level = 0
    }

    private func read() {
        let power = output.connections.first?.audioChannels.map { Double($0.averagePowerLevel) }.max() ?? -60
        level = max(0, min(1, (power + 60) / 60))
    }
}

/// The audio output's delegate: the levels are read from its connection, so the samples go nowhere.
private final class AudioSink: NSObject, AVCaptureAudioDataOutputSampleBufferDelegate, @unchecked Sendable {}

/// The camera's live preview (Settings, Audio and Video), running while it shows.
struct CameraPreview: NSViewRepresentable {
    let camera: String

    final class PreviewView: NSView {
        let runner = CaptureRunner()
        var shown = ""

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            let preview = AVCaptureVideoPreviewLayer(session: runner.session)
            preview.videoGravity = .resizeAspectFill
            layer = preview
        }

        required init?(coder: NSCoder) { nil }

        func show(_ camera: String) {
            guard camera != shown || !runner.session.isRunning else { return }
            shown = camera
            runner.run(Devices.camera(named: camera))
        }
    }

    func makeNSView(context: Context) -> PreviewView {
        let view = PreviewView()
        view.show(camera)
        return view
    }

    func updateNSView(_ view: PreviewView, context: Context) {
        view.show(camera)
    }

    static func dismantleNSView(_ view: PreviewView, coordinator: ()) {
        view.runner.stop()
    }
}
