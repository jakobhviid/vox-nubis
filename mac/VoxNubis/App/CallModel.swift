import AppKit
@preconcurrency import AVFoundation
import Observation
import SwiftUI
import UserNotifications
import VoxCore

/// This client's call on the Mac (docs/mac-design.md, "Calls"; ROADMAP.md, M3, step 12, its first half: audio): the
/// core decides (which call this client is in, the sheet before joining, "You are muted", push to talk, the leaves;
/// `crate::calls` in the bridge), `vox-call` runs it, and this joins them with the call's window and its audio
/// (`CallAudio`). One call at a time, as on Linux: starting another hangs this one up (the bridge does).
///
/// Its updates come from the bridge's threads in order through an `AsyncStream`, on the main actor, as the account's
/// do, each tagged with its call's generation so a late one from a call hung up is not applied to the next.
@MainActor
@Observable
final class CallModel {
    static let shared = CallModel()

    enum Stage: Equatable {
        case idle
        /// The sheet before joining shows.
        case beforeJoining
        case joining
        case inCall
        /// Joining failed: the window says why.
        case failed(String)
        /// The call ended without this client leaving: the window says why.
        case ended(String)
    }

    private(set) var stage = Stage.idle
    private(set) var token: String?
    private(set) var generation: UInt64 = 0
    private(set) var plan: CallPlan?
    private(set) var people: [CallPerson] = []
    private(set) var speaking: Set<String> = []
    private(set) var ownSpeaking = false
    private(set) var muted = false
    private(set) var mutedNoticeShown = false
    private(set) var connectedAt: Date?
    private(set) var reconnecting = false
    private(set) var recording = false
    private(set) var forceMuted = false
    /// macOS's voice processing runs: the system cancels the echo.
    private(set) var voiceProcessing = false
    /// The microphone was not allowed: the sheet and the window say so.
    private(set) var microphoneRefused = false
    /// The sheet's choice: join muted.
    var joinMuted = false

    /// The call is on or on its way: the window's state, ⌘Q's question, the menus.
    var active: Bool {
        switch stage {
        case .beforeJoining, .joining, .inCall: true
        default: false
        }
    }

    private var session: CallSession?
    private let audio = CallAudio()
    private var updates: AsyncStream<(UInt64, CallUpdate)>.Continuation?
    private var meterTimer: Timer?
    /// The sheet's meter, 0 to 1.
    private(set) var meter: Double = 0
    private var account: Account { AppModel.shared.account.account }

    private init() {
        let (stream, continuation) = AsyncStream<(UInt64, CallUpdate)>.makeStream()
        updates = continuation
        Task { @MainActor in
            for await (generation, update) in stream { self.handle(update, of: generation) }
        }
        audio.mutedSpeech = { speaking in
            Task { @MainActor in CallModel.shared.session?.mutedSpeech(speaking: speaking) }
        }
        audio.configurationChanged = {
            Task { @MainActor in CallModel.shared.restartAudio(reason: "the devices changed") }
        }
    }

    // MARK: Starting, joining, leaving

    /// Starts or joins the conversation's call (the toolbar, the call bar, Call Back), or answers it (the ring's
    /// Answer): its window opens, with the sheet before joining where the core says.
    func begin(_ token: String, entry: CallEntry) {
        guard let plan = account.beginCall(token: token, entry: entry) else {
            Log.call.info("call: not begun, the conversation is not in the list or not connected")
            return
        }
        if plan.missedGoes {
            UNUserNotificationCenterBridge.withdrawMissed(token)
        }
        showWindow()
        if plan.present { return }
        if self.token != nil { tearDown() }
        self.token = token
        self.plan = plan
        generation = plan.generation
        joinMuted = false
        stage = plan.sheet ? .beforeJoining : .joining
        Log.call.info("call: begun in a conversation, sheet \(plan.sheet, privacy: .public)")
        Task {
            await startAudio()
            if !plan.sheet { join() }
        }
    }

    /// Join, from the sheet or at once: the core says whether the call is still wanted, then the bridge joins it.
    func join() {
        guard let token, let plan else { return }
        if plan.sheet {
            guard account.callReady(generation: generation) else {
                tearDown()
                return
            }
        }
        stage = .joining
        let generation = generation
        let request = JoinRequest(muted: joinMuted, voiceProcessing: audio.voiceProcessing, recordingConsent: plan.consent)
        let listener = Listener(generation: generation, updates: updates)
        Task {
            do {
                let session = try await account.joinCall(generation: generation, token: token, request: request, listener: listener)
                guard generation == self.generation, self.token == token else { return }
                self.session = session
                muted = joinMuted
                audio.setMuted(muted)
                audio.attach(session)
                stage = .inCall
                if let folder = Self.audioDumpFolder(), session.recordAudio(folder: folder.path) {
                    Log.call.info("call: recording its audio for analysis in \(folder.path, privacy: .public)")
                }
                Log.call.info("call: joined")
            } catch {
                guard generation == self.generation else { return }
                if case .Cancelled = error.asBridgeError { return }
                stage = .failed(errorWords(error: error.asBridgeError))
                audio.attach(nil)
                audio.stop()
                Log.call.error("call: joining failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Leave (its button, ⇧⌘H), or the window closed: over here at once, the server told after.
    func hangUp() {
        guard token != nil else { return }
        account.hangUp(generation: generation)
        tearDown()
    }

    /// Quitting during a call: left, the server told directly, for a few seconds at most.
    func hangUpForQuit() async {
        guard token != nil else { return }
        audio.attach(nil)
        audio.stop()
        await account.hangUpForQuit()
        tearDown()
    }

    /// The window closes and the call's state goes.
    private func tearDown() {
        audio.attach(nil)
        audio.stop()
        stopMeter()
        session = nil
        token = nil
        plan = nil
        people = []
        speaking = []
        ownSpeaking = false
        muted = false
        mutedNoticeShown = false
        connectedAt = nil
        reconnecting = false
        recording = false
        forceMuted = false
        stage = .idle
        closeWindow()
    }

    // MARK: The microphone

    func setMuted(_ muted: Bool) {
        self.muted = muted
        forceMuted = false
        audio.setMuted(muted)
        session?.setMuted(muted: muted)
    }

    /// "You are muted"'s Unmute.
    func unmuteFromNotice() {
        session?.dismissMutedNotice()
        setMuted(false)
    }

    /// Push to talk: Space held in the call's window.
    func talk(_ pressed: Bool) {
        guard let session else { return }
        if pressed { session.talkPressed() } else { session.talkReleased() }
    }

    /// A microphone or speakers chosen in the call (kept as Settings' choice, so the next call has it too): the engine
    /// starts again with it, and the call goes on.
    func choose(microphone: String? = nil, speakers: String? = nil) {
        SettingsModel.shared.change { settings in
            if let microphone { settings.microphone = microphone }
            if let speakers { settings.speakers = speakers }
        }
        restartAudio(reason: "a device was chosen")
    }

    private func startAudio() async {
        if AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined {
            _ = await AVCaptureDevice.requestAccess(for: .audio)
        }
        microphoneRefused = AVCaptureDevice.authorizationStatus(for: .audio) != .authorized
        let settings = SettingsModel.shared.app
        audio.start(microphone: settings.microphone, speakers: settings.speakers, voiceProcessing: account.callWantsVoiceProcessing())
        voiceProcessing = audio.voiceProcessing
        startMeter()
    }

    /// The engine again, after a device change: the processing follows where voice processing came or went.
    func restartAudio(reason: String) {
        guard active else { return }
        Log.call.info("call: the audio restarts: \(reason, privacy: .public)")
        let settings = SettingsModel.shared.app
        let before = audio.voiceProcessing
        audio.start(microphone: settings.microphone, speakers: settings.speakers, voiceProcessing: account.callWantsVoiceProcessing())
        voiceProcessing = audio.voiceProcessing
        audio.setMuted(muted)
        if let session {
            // Told every time: the bridge logs which canceller runs after each restart.
            session.voiceProcessingChanged(account: account, voiceProcessing: audio.voiceProcessing)
        }
        if before != audio.voiceProcessing { Log.call.info("call: voice processing \(self.voiceProcessing ? "came back" : "went", privacy: .public)") }
    }

    private func startMeter() {
        meterTimer?.invalidate()
        meterTimer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in
            MainActor.assumeIsolated { CallModel.shared.meter = CallModel.shared.audio.meter }
        }
    }

    private func stopMeter() {
        meterTimer?.invalidate()
        meterTimer = nil
        meter = 0
    }

    // MARK: Updates

    private func handle(_ update: CallUpdate, of generation: UInt64) {
        guard generation == self.generation, token != nil else { return }
        switch update {
        case .joined(let overHpb):
            Log.call.info("call: in the call, through the HPB \(overHpb, privacy: .public)")
        case .people(let people):
            self.people = people
            speaking.formIntersection(people.filter(\.microphoneOn).map(\.sessionId))
        case .connected:
            if connectedAt == nil { connectedAt = Date() }
        case .ownSpeaking(let speaking):
            ownSpeaking = speaking
        case .speaking(let session, let on):
            if on { speaking.insert(session) } else { speaking.remove(session) }
        case .mutedNotice(let shown):
            mutedNoticeShown = shown
        case .muted(let muted):
            self.muted = muted
            audio.setMuted(muted)
        case .forceMuted:
            forceMuted = true
        case .reconnecting:
            reconnecting = true
        case .reconnected:
            reconnecting = false
        case .recording(let on):
            recording = on
        case .ended(let words):
            audio.attach(nil)
            audio.stop()
            session = nil
            stage = words.isEmpty ? .idle : .ended(words)
            if words.isEmpty { tearDown() }
        }
    }

    /// The window's subtitle: one state (docs/mac-design.md, "The call window").
    /// `-audioDump`'s folder: a relative one in the app's Caches (in its container), made if missing.
    private static func audioDumpFolder() -> URL? {
        guard let name = LaunchArguments.current.audioDump else { return nil }
        let folder = name.hasPrefix("/") ? URL(filePath: name) : URL.cachesDirectory.appending(path: name)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    func subtitle(now: Date) -> String {
        switch stage {
        case .idle: return ""
        case .beforeJoining: return "Not Joined Yet"
        case .joining: return "Joining"
        case .failed: return "Could not join"
        case .ended: return "Ended"
        case .inCall:
            if reconnecting { return "Reconnecting" }
            if people.isEmpty { return "Waiting for Others" }
            guard let connectedAt else { return "Connecting" }
            let seconds = Int(now.timeIntervalSince(connectedAt))
            let length = seconds >= 3600 ? String(format: "%d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
                                         : String(format: "%d:%02d", seconds / 60, seconds % 60)
            let count = people.count + 1
            return "\(length) · \(count) \(count == 1 ? "person" : "people")" + (recording ? " · Recording" : "")
        }
    }

    // MARK: The window

    private func showWindow() {
        Background.shared.comeForward()
        Notifier.shared.openWindow?(id: "call")
    }

    private func closeWindow() {
        for window in NSApp.windows where window.identifier?.rawValue.hasPrefix("call") == true && window.isVisible {
            window.close()
        }
    }

    /// The bridge's listener for one call: each update with its generation, in order.
    private final class Listener: CallListener, @unchecked Sendable {
        let generation: UInt64
        let updates: AsyncStream<(UInt64, CallUpdate)>.Continuation?

        init(generation: UInt64, updates: AsyncStream<(UInt64, CallUpdate)>.Continuation?) {
            self.generation = generation
            self.updates = updates
        }

        func event(update: CallUpdate) {
            updates?.yield((generation, update))
        }
    }
}

/// A missed call's notification withdrawn, where a call that rang out is joined after all.
enum UNUserNotificationCenterBridge {
    @MainActor static func withdrawMissed(_ token: String) {
        UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [NotificationContent.identifier(missed: token)])
    }
}
