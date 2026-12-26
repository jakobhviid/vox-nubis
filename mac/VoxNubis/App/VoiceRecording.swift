import AVFoundation
import AppKit
import Observation
import VoxCore

/// Recording a voice message from the composer (docs/mac-design.md, "The composer"; ARCHITECTURE.md, "Voice
/// messages"). The rules are the core's (`vox_core::voice_recording`, through the bridge's `VoiceRecorder`): held, the
/// button records until let go; clicked, until Stop; then the recording is played back, sent or deleted; refused during
/// a call. This model does what only the Mac has: the microphone's permission, `AVAudioRecorder` writing the
/// recording into the app's container, its meter, `AVAudioPlayer` for the review, and the file handed to the outbox as
/// the app's own (`own:`), deleted once sent (`OutgoingFiles`).
///
/// **AAC-LC, mono, 44.1 kHz, 64 kbit/s, in an MPEG-4 container,** posted under the core's `.mp3` name, as Talk's own
/// iOS and Android apps post theirs (ARCHITECTURE.md, "Voice messages"): Talk takes a voice message only by an `.mp3`
/// or `.wav` name, and macOS has no MP3 encoder. About 480 KB a minute. The file in the container keeps `.m4a`, by
/// which `AVAudioRecorder` chooses its container and the players read it; only the name it is posted under is `.mp3`.
///
/// `AVAudioRecorder` records from the system's input, which is the microphone chosen in System Settings, Sound, not the
/// one chosen for calls (it has no choice of device). Nothing ticks while nothing records or plays.
@MainActor
@Observable
final class VoiceRecorderModel: NSObject, AVAudioRecorderDelegate, AVAudioPlayerDelegate {
    /// Where the core says it is.
    private(set) var state: RecorderState = .idle
    /// The time beside the waveform: 0:12, what is left near the end, then where the review plays.
    private(set) var time = ""
    /// The last levels heard (0 to 1), newest last, for the waveform while it records.
    private(set) var levels: [Double] = Array(repeating: 0, count: VoiceRecorderModel.bars)
    /// The review plays, and how far (0 to 1).
    private(set) var playing = false
    private(set) var progress: Double = 0
    /// The words of the core, for the buttons and VoiceOver.
    let words = voiceRecorderWords()

    nonisolated static let bars = 40

    @ObservationIgnored weak var composer: ComposerModel?
    @ObservationIgnored private let recorder = VoiceRecorder()
    @ObservationIgnored private let limits = voiceRecordingLimits()
    @ObservationIgnored private var audioRecorder: AVAudioRecorder?
    @ObservationIgnored private var player: AVAudioPlayer?
    @ObservationIgnored private var file: (url: URL, name: String)?
    @ObservationIgnored private var ticking: Timer?
    @ObservationIgnored private let started = Date()
    /// Every level heard while recording, for the recording's waveform in review.
    @ObservationIgnored private var heard: [Double] = []
    /// The press began on Send: its release sends.
    @ObservationIgnored private var sendsOnRelease = false

    /// The composer gives way to the recorder.
    var busy: Bool {
        switch state {
        case .idle, .failed: false
        default: true
        }
    }

    var recording: Bool {
        switch state {
        case .recording, .finishing: true
        default: false
        }
    }

    var reviewing: Bool {
        if case .review = state { true } else { false }
    }

    private var now: UInt64 { UInt64(max(0, Date().timeIntervalSince(started)) * 1000) }
    private var inCall: Bool { CallModel.shared.active }

    // MARK: The button

    /// The record button pressed (the mouse button down). In review it is Send, which goes on its release.
    func press() {
        // A press on Send sends as it is let go; a press on Stop must not, though the review comes before the release.
        sendsOnRelease = reviewing
        guard !reviewing else { return }
        if case .idle = state, askingPermission() { return }
        act(recorder.press(nowMs: now, inCall: inCall))
    }

    func release() {
        if sendsOnRelease {
            sendsOnRelease = false
            act(recorder.send())
            return
        }
        act(recorder.release(nowMs: now))
    }

    /// The keyboard or VoiceOver pressed it: a click.
    func click() {
        if reviewing {
            act(recorder.send())
            return
        }
        if case .idle = state, askingPermission() { return }
        act(recorder.click(nowMs: now, inCall: inCall))
    }

    func stop() {
        act(recorder.stopButton(nowMs: now))
    }

    /// Delete, or Escape: nothing is sent.
    func cancel() {
        act(recorder.cancel())
    }

    /// The first use asks macOS for the microphone; once allowed, recording starts as a click would, and a refusal is
    /// said. Whether it is asking (the press goes no further).
    private func askingPermission() -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return false
        case .notDetermined:
            guard !inCall else { return false }
            Log.app.info("voice message: asking for the microphone")
            AVCaptureDevice.requestAccess(for: .audio) { [weak self] granted in
                Task { @MainActor in
                    guard let self else { return }
                    if granted { self.act(self.recorder.click(nowMs: self.now, inCall: self.inCall)) } else { self.act(self.recorder.failed(failure: .notAllowed)) }
                }
            }
            return true
        default:
            act(recorder.failed(failure: .notAllowed))
            return true
        }
    }

    // MARK: The core's steps

    private func act(_ step: RecorderStep) {
        switch step {
        case .nothing: break
        case .start: start()
        case .stop: finish()
        case .discard: discard()
        case .send: send()
        }
        state = recorder.state()
        showTime()
        if let notice = recorder.takeNotice() {
            if notice.shown { composer?.timeline?.notice = notice.text }
            VoiceOver.say(notice.text, priority: notice.shown ? .high : .medium)
        }
    }

    private func start() {
        let offset = Int64(TimeZone.current.secondsFromGMT())
        let name = voiceMessageName(now: Int64(Date().timeIntervalSince1970), offset: offset)
        let folder = OutgoingFiles.folder.appending(path: UUID().uuidString)
        let url = folder.appending(path: (name as NSString).deletingPathExtension).appendingPathExtension("m4a")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let settings: [String: Any] = [
                AVFormatIDKey: kAudioFormatMPEG4AAC,
                AVSampleRateKey: 44_100.0,
                AVNumberOfChannelsKey: 1,
                AVEncoderBitRateKey: 64_000,
            ]
            let audioRecorder = try AVAudioRecorder(url: url, settings: settings)
            audioRecorder.delegate = self
            audioRecorder.isMeteringEnabled = true
            file = (url, name)
            guard audioRecorder.record() else {
                Log.app.error("voice message: the recorder did not start")
                act(recorder.failed(failure: .notOpened))
                return
            }
            self.audioRecorder = audioRecorder
            levels = Array(repeating: 0, count: Self.bars)
            heard = []
            // Keys go to the recorder, not to the field hidden under it.
            composer?.textView?.window?.makeFirstResponder(nil)
            Log.app.info("voice message: recording")
            VoiceOver.say(words.recording)
            startTicking()
        } catch {
            Log.app.error("voice message: no recorder: \(error.localizedDescription, privacy: .public)")
            file = (url, name)
            act(recorder.failed(failure: .notOpened))
        }
    }

    /// While recording: the meter, the time, the longest, a call.
    private func startTicking() {
        ticking?.invalidate()
        let timer = Timer(timeInterval: Double(limits.tickMs) / 1000, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        timer.tolerance = 0.02
        RunLoop.main.add(timer, forMode: .common)
        ticking = timer
    }

    private func tick() {
        if playing, let player {
            progress = player.duration > 0 ? player.currentTime / player.duration : 0
            showTime()
            return
        }
        guard let audioRecorder else {
            stopTicking()
            return
        }
        audioRecorder.updateMeters()
        let level = voiceRecordingMeter(dbfs: audioRecorder.peakPower(forChannel: 0))
        heard.append(level)
        levels.append(level)
        levels.removeFirst(max(0, levels.count - Self.bars))
        let step = recorder.tick(nowMs: now, inCall: inCall)
        if step != .nothing {
            act(step)
        } else {
            showTime()
        }
    }

    private func stopTicking() {
        ticking?.invalidate()
        ticking = nil
    }

    private func finish() {
        stopTicking()
        guard let audioRecorder else { return }
        self.audioRecorder = nil
        audioRecorder.stop()
        let length = file.flatMap { try? AVAudioPlayer(contentsOf: $0.url).duration }.map { UInt64($0 * 1000) }
        levels = Self.summary(of: heard)
        if length == nil { Log.app.error("voice message: the recording cannot be read back") }
        act(length == nil ? recorder.failed(failure: .notSaved) : recorder.finished(lengthMs: length))
    }

    private func discard() {
        stopTicking()
        audioRecorder?.stop()
        audioRecorder?.deleteRecording()
        audioRecorder = nil
        player?.stop()
        player = nil
        playing = false
        progress = 0
        if let file { OutgoingFiles.discard(file.url) }
        file = nil
    }

    private func send() {
        player?.stop()
        player = nil
        playing = false
        progress = 0
        stopTicking()
        guard let file, let composer, let conversation = composer.timeline?.conversation,
              let reference = OutgoingFiles.reference(for: file.url) else {
            recorder.sent()
            return
        }
        self.file = nil
        let toFoot = conversation.sendVoiceMessage(file: OutgoingFile(reference: reference, name: file.name))
        recorder.sent()
        composer.barChanged(conversation.composerBar())
        if toFoot { composer.timeline?.table?.scrollToBottom() }
        composer.focus()
        Log.app.info("voice message: sent to the outbox")
    }

    // MARK: The review

    func togglePlaying() {
        if playing {
            player?.pause()
            playing = false
            stopTicking()
            showTime()
            return
        }
        if player == nil, let file {
            player = try? AVAudioPlayer(contentsOf: file.url)
            player?.delegate = self
        }
        guard let player, player.play() else {
            composer?.timeline?.notice = tr("Cannot play the voice message.", comment: "A notice when a voice message could not be fetched or played.")
            return
        }
        playing = true
        startTicking()
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.playing = false
            self.progress = 0
            self.stopTicking()
            self.showTime()
        }
    }

    nonisolated func audioRecorderEncodeErrorDidOccur(_ recorder: AVAudioRecorder, error: (any Error)?) {
        Task { @MainActor [weak self] in
            guard let self, self.audioRecorder != nil else { return }
            Log.app.error("voice message: the recording failed: \(error?.localizedDescription ?? "", privacy: .public)")
            self.act(self.recorder.failed(failure: .stopped))
        }
    }

    private func showTime() {
        if playing, let player {
            time = clock(player.currentTime) + " / " + clock(player.duration)
        } else {
            time = recorder.shownTime(nowMs: now)
        }
    }

    private func clock(_ seconds: TimeInterval) -> String {
        let whole = Int(max(0, seconds))
        return String(format: "%d:%02d", whole / 60, whole % 60)
    }

    /// The whole recording's levels in as many bars as the waveform has: each bar the loudest of its part.
    private static func summary(of heard: [Double]) -> [Double] {
        guard !heard.isEmpty else { return Array(repeating: 0, count: bars) }
        return (0..<bars).map { bar in
            let from = bar * heard.count / bars
            let to = max(from + 1, (bar + 1) * heard.count / bars)
            return heard[min(from, heard.count - 1)..<min(to, heard.count)].max() ?? 0
        }
    }

    /// The conversation goes: a recording never sent leaves nothing behind.
    func close() {
        if busy { act(recorder.cancel()) }
    }
}
