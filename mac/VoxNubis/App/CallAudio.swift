@preconcurrency import AVFoundation
import CoreAudio
import Foundation
import Synchronization
import VoxCore
import os

/// A call's microphone and speakers on the Mac (ARCHITECTURE.md, "Audio on the Mac"): **one AVAudioEngine records and
/// plays,** with macOS's voice processing on its input node where Settings' Noise Suppression wants it, so the echo
/// canceller hears everything the call plays (the remote voices go through the same engine's output, never another
/// player).
///
/// - **The microphone:** a tap on the input node at its own format, channel 0 taken and converted to 48 kHz mono
///   (`AVAudioConverter`), into a lock-free ring.
/// - **The speakers:** an `AVAudioSourceNode` reading 48 kHz mono from a second ring into the main mixer.
/// - **The pump,** a thread of its own, moves 10 ms frames between the rings and the call (`CallSession`) every 5 ms:
///   the render callbacks never wait on the bridge, and the speakers' ring is kept at no more than 30 ms, so the echo's
///   delay stays bounded when the device's clock and the network's differ.
/// - **Mute** with voice processing on is the voice-processing input's own, whose muted speech activity says "You are
///   muted"; without it, the call's own reading of the microphone does.
/// - **A device change** (Settings or the call's device menu, a headset plugged in, the system's default changing)
///   restarts the engine rather than changing it live (macOS 27's notes fix a crash in AudioDSP on a device's change).
final class CallAudio: @unchecked Sendable {
    /// 10 ms at 48 kHz: the call's frame.
    static let frame = 480
    /// The speakers' ring is topped up to this many samples (30 ms), at most.
    static let speakersQueued = 3 * frame

    private let lock = OSAllocatedUnfairLock()
    private var engine: AVAudioEngine?
    private var converter: AVAudioConverter?
    /// The test tone's phase, on the pump's thread alone.
    fileprivate var tonePhase = 0.0
    private var configurationObserver: NSObjectProtocol?
    private let fromMicrophone = SampleRing(capacity: 48_000)
    private let toSpeakers = SampleRing(capacity: 4_800)
    private let call = OSAllocatedUnfairLock<CallSession?>(initialState: nil)
    private let pumping = Atomic<Bool>(false)
    private let format48 = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 1, interleaved: false)!
    /// The microphone's level, in hundredths of a dBFS, for the sheet's meter.
    private let level = Atomic<Int>(-9_600)

    /// Whether macOS's voice processing runs on the engine now.
    private(set) var voiceProcessing = false
    /// The system heard speech start or stop while the voice-processing input was muted.
    var mutedSpeech: (@Sendable (Bool) -> Void)?
    /// The engine's configuration changed (a device came or went, the default changed): restart it.
    var configurationChanged: (@Sendable () -> Void)?

    /// The microphone's level, 0 (-60 dBFS or less) to 1.
    var meter: Double {
        let dbfs = Double(level.load(ordering: .relaxed)) / 100
        return max(0, min(1, (dbfs + 60) / 60))
    }

    /// Starts recording and playing with the devices chosen (by name; empty for the system's), voice processing on
    /// where `voiceProcessing` asks for it. False when the engine would not start at all.
    @discardableResult
    func start(microphone: String, speakers: String, voiceProcessing wanted: Bool) -> Bool {
        stop()
        lock.lock()
        defer { lock.unlock() }
        if open(microphone: microphone, speakers: speakers, voiceProcessing: wanted) { return true }
        guard wanted else { return false }
        // Voice processing fails on some devices only once the engine starts (the test VM's virtual one): AEC3 then.
        Log.call.info("audio: trying again without voice processing")
        return open(microphone: microphone, speakers: speakers, voiceProcessing: false)
    }

    /// One try at `start`, under the lock.
    private func open(microphone: String, speakers: String, voiceProcessing wanted: Bool) -> Bool {
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let output = engine.outputNode
        if let device = Devices.audioDevice(named: microphone, input: true) {
            do { try input.auAudioUnit.setDeviceID(device) } catch { Log.call.error("audio: the microphone \(microphone, privacy: .public) was not set: \(error.localizedDescription, privacy: .public)") }
        }
        if let device = Devices.audioDevice(named: speakers, input: false) {
            do { try output.auAudioUnit.setDeviceID(device) } catch { Log.call.error("audio: the speakers \(speakers, privacy: .public) were not set: \(error.localizedDescription, privacy: .public)") }
        }
        var processing = false
        if wanted {
            do {
                try input.setVoiceProcessingEnabled(true)
                processing = input.isVoiceProcessingEnabled
            } catch {
                // A device with a channel count it does not expect fails it, among others: AEC3 takes over.
                Log.call.error("audio: voice processing would not start: \(error.localizedDescription, privacy: .public)")
            }
        }
        if processing {
            // Others' audio lowered only while someone speaks, and at the least: music in another app is not flattened
            // for the whole call.
            input.voiceProcessingOtherAudioDuckingConfiguration = AVAudioVoiceProcessingOtherAudioDuckingConfiguration(enableAdvancedDucking: true, duckingLevel: .min)
            let report = mutedSpeech
            let listening = input.setMutedSpeechActivityEventListener { event in
                report?(event == .started)
            }
            if !listening { Log.call.info("audio: muted speech activity is not reported") }
        }
        let inputFormat = input.outputFormat(forBus: 0)
        if inputFormat.sampleRate > 0, inputFormat.channelCount > 0,
           let mono = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: inputFormat.sampleRate, channels: 1, interleaved: false) {
            converter = inputFormat.sampleRate == 48_000 ? nil : AVAudioConverter(from: mono, to: format48)
            input.installTap(onBus: 0, bufferSize: 960, format: inputFormat) { [weak self] buffer, _ in
                self?.recorded(buffer, mono: mono)
            }
        } else {
            Log.call.error("audio: no microphone to record from (\(inputFormat.channelCount, privacy: .public) channels at \(inputFormat.sampleRate, privacy: .public) Hz)")
        }
        let ring = toSpeakers
        let source = AVAudioSourceNode(format: format48) { _, _, frames, list -> OSStatus in
            for buffer in UnsafeMutableAudioBufferListPointer(list) {
                guard let samples = buffer.mData?.assumingMemoryBound(to: Float.self) else { continue }
                let wanted = Int(frames)
                let got = ring.read(into: samples, count: wanted)
                if got < wanted { samples.advanced(by: got).update(repeating: 0, count: wanted - got) }
            }
            return noErr
        }
        engine.attach(source)
        engine.connect(source, to: engine.mainMixerNode, format: format48)
        engine.prepare()
        do {
            try engine.start()
        } catch {
            Log.call.error("audio: the engine would not start, voice processing \(processing ? "on" : "off", privacy: .public): \(error.localizedDescription, privacy: .public)")
            input.removeTap(onBus: 0)
            converter = nil
            return false
        }
        let changed = configurationChanged
        configurationObserver = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { _ in
            Log.call.info("audio: the engine's configuration changed")
            changed?()
        }
        self.engine = engine
        voiceProcessing = processing
        Log.call.info("audio: the engine runs, voice processing \(processing ? "on" : "off", privacy: .public), the microphone \(inputFormat.channelCount, privacy: .public) channels at \(inputFormat.sampleRate, privacy: .public) Hz, the speakers \(output.outputFormat(forBus: 0).sampleRate, privacy: .public) Hz")
        startPump()
        return true
    }

    /// Stops recording and playing; the call, if any, stays attached for a restart.
    func stop() {
        lock.lock()
        defer { lock.unlock() }
        if let configurationObserver { NotificationCenter.default.removeObserver(configurationObserver) }
        configurationObserver = nil
        if let engine {
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
            Log.call.info("audio: the engine stopped")
        }
        engine = nil
        converter = nil
        voiceProcessing = false
        level.store(-9_600, ordering: .relaxed)
    }

    /// Frames go to and come from `session` from now on; nil detaches it (hung up).
    func attach(_ session: CallSession?) {
        call.withLock { $0 = session }
        if session == nil {
            pumping.store(false, ordering: .relaxed)
        } else {
            startPump()
        }
    }

    /// Mutes the voice-processing input, which keeps reporting speech while muted; without voice processing the call
    /// itself sends silence.
    func setMuted(_ muted: Bool) {
        lock.lock()
        defer { lock.unlock() }
        guard voiceProcessing, let engine else { return }
        engine.inputNode.isVoiceProcessingInputMuted = muted
    }

    // MARK: The microphone

    /// A buffer from the tap (not the real-time thread): channel 0, at 48 kHz, into the ring.
    private func recorded(_ buffer: AVAudioPCMBuffer, mono: AVAudioFormat) {
        guard let channel = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return }
        let count = Int(buffer.frameLength)
        var sum: Float = 0
        for index in 0..<count { sum += channel[index] * channel[index] }
        let rms = (sum / Float(count)).squareRoot()
        if Self.testTone == nil { level.store(Int(max(-96, 20 * log10(max(rms, 1e-6))) * 100), ordering: .relaxed) }
        guard let converter else {
            fromMicrophone.write(UnsafeBufferPointer(start: channel, count: count))
            return
        }
        guard let single = AVAudioPCMBuffer(pcmFormat: mono, frameCapacity: buffer.frameLength) else { return }
        single.frameLength = buffer.frameLength
        single.floatChannelData?[0].update(from: channel, count: count)
        let capacity = AVAudioFrameCount(Double(count) * 48_000 / mono.sampleRate) + 32
        guard let converted = AVAudioPCMBuffer(pcmFormat: format48, frameCapacity: capacity) else { return }
        nonisolated(unsafe) var given = false
        var error: NSError?
        converter.convert(to: converted, error: &error) { _, status in
            if given {
                status.pointee = .noDataNow
                return nil
            }
            given = true
            status.pointee = .haveData
            return single
        }
        if let samples = converted.floatChannelData?[0], converted.frameLength > 0 {
            fromMicrophone.write(UnsafeBufferPointer(start: samples, count: Int(converted.frameLength)))
        }
    }

    // MARK: The pump

    private func startPump() {
        guard !pumping.exchange(true, ordering: .relaxed) else { return }
        let thread = Thread { [weak self] in
            var frame = [Float](repeating: 0, count: CallAudio.frame)
            while let audio = self, audio.pumping.load(ordering: .relaxed) {
                audio.pumpOnce(&frame)
                usleep(5_000)
            }
        }
        thread.name = "dev.hviid.VoxNubis.call-audio"
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    private func pumpOnce(_ frame: inout [Float]) {
        let session = call.withLock { $0 }
        while fromMicrophone.count >= Self.frame {
            frame.withUnsafeMutableBufferPointer { buffer in
                _ = fromMicrophone.read(into: buffer.baseAddress!, count: Self.frame)
            }
            if let tone = Self.testTone { sine(&frame, hertz: tone) }
            session?.pushMicrophone(frame: frame)
        }
        guard let session else { return }
        while toSpeakers.count < Self.speakersQueued {
            let played = session.pullSpeaker()
            _ = played.withUnsafeBufferPointer { toSpeakers.write($0) }
        }
    }
}

extension CallAudio {
    /// `-testTone`: what goes out in place of the microphone.
    fileprivate static let testTone = LaunchArguments.current.testTone

    /// A frame of the test tone at -23 dBFS, from where the last one ended.
    fileprivate func sine(_ frame: inout [Float], hertz: Double) {
        let step = 2 * Double.pi * hertz / 48_000
        for index in frame.indices {
            frame[index] = Float(0.1 * sin(tonePhase))
            tonePhase = (tonePhase + step).truncatingRemainder(dividingBy: 2 * Double.pi)
        }
        level.store(-2_300, ordering: .relaxed)
    }
}

/// A ring of samples for one writer and one reader on different threads, without a lock: the render callback reads
/// it on Core Audio's real-time thread.
final class SampleRing: @unchecked Sendable {
    private let capacity: Int
    private let storage: UnsafeMutablePointer<Float>
    private let written = Atomic<Int>(0)
    private let taken = Atomic<Int>(0)

    init(capacity: Int) {
        self.capacity = capacity
        storage = .allocate(capacity: capacity)
        storage.initialize(repeating: 0, count: capacity)
    }

    deinit {
        storage.deallocate()
    }

    /// The samples waiting.
    var count: Int { written.load(ordering: .acquiring) - taken.load(ordering: .acquiring) }

    /// Adds what fits; what does not is dropped. The writer's only.
    @discardableResult
    func write(_ samples: UnsafeBufferPointer<Float>) -> Int {
        let end = written.load(ordering: .relaxed)
        let free = capacity - (end - taken.load(ordering: .acquiring))
        let count = min(free, samples.count)
        for index in 0..<count { storage[(end + index) % capacity] = samples[index] }
        written.store(end + count, ordering: .releasing)
        return count
    }

    /// Takes up to `count` samples into `into`; how many it took. The reader's only.
    func read(into destination: UnsafeMutablePointer<Float>, count wanted: Int) -> Int {
        let start = taken.load(ordering: .relaxed)
        let count = min(wanted, written.load(ordering: .acquiring) - start)
        for index in 0..<count { destination[index] = storage[(start + index) % capacity] }
        taken.store(start + count, ordering: .releasing)
        return count
    }
}

extension Log {
    /// A call's lines: its audio engine and what the call does.
    static let call = Logger(subsystem: "dev.hviid.VoxNubis", category: "call")
}
