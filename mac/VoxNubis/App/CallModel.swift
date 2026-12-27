import AppKit
@preconcurrency import AVFoundation
import Observation
import SwiftUI
import VoxCore

/// This client's call on the Mac (docs/mac-design.md, "Calls"; ROADMAP.md, M3, step 12): the core decides (which call
/// this client is in, the sheet before joining, "You are muted", push to talk, the leaves, where the tiles go and the
/// raised hands' order; `crate::calls` in the bridge), `vox-call` runs it, and this joins them with the call's window,
/// its mini window, its audio (`CallAudio`), the camera (`CameraCapture`) and the shared screen (`ScreenShare`). One
/// call at a time, as on Linux: starting another hangs this one up (the bridge does).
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

    private(set) var stage = Stage.idle {
        // A restart for an update may wait for the call to end (`UpdateRestart`); the menu bar item's badge and rows
        // follow the call.
        didSet {
            if stage != oldValue {
                UpdateRestart.callChanged()
                Background.shared.refresh()
            }
        }
    }
    private(set) var token: String?
    private(set) var generation: UInt64 = 0
    /// Another call, on hold (call waiting's Hold & Answer): still connected and muted for the others in the bridge,
    /// its state kept here until Resume brings it back (`resume()`).
    @ObservationIgnored private var parked: Parked?
    /// This model's call is on hold, shown while no other call is current: the window says On Hold, with Resume.
    private(set) var onHold = false
    /// The call window's bar for the call on hold: "On hold: Design review" (another call parked) or "On Hold" (this
    /// one), with Resume; none while nothing is held.
    private(set) var holdLine: String?
    private(set) var plan: CallPlan?
    private(set) var people: [CallPerson] = []
    private(set) var speaking: Set<String> = []
    private(set) var ownSpeaking = false
    private(set) var muted = false
    private(set) var mutedNoticeShown = false
    private(set) var connectedAt: Date?
    private(set) var reconnecting = false
    /// The server's recording of the call (`vox_core::call_basics::Recording`): the title bar's mark, the mini
    /// window's dot, and what VoiceOver hears as it changes.
    private(set) var recording = CallRecording.off
    private(set) var forceMuted = false
    /// macOS's voice processing runs: the system cancels the echo.
    private(set) var voiceProcessing = false
    /// The microphone was not allowed: the sheet and the window say so.
    private(set) var microphoneRefused = false
    /// The sheet's choice: join muted.
    var joinMuted = false
    /// The camera is on: before joining (the sheet's switch, its preview) and in the call.
    private(set) var cameraOn = false
    /// The camera as a call that ended without this client leaving had it, for its way back to the breakout rooms'
    /// parent once its window has gone (`move(to:)`).
    @ObservationIgnored private var endedWithCamera = false
    /// Why the camera is off when it was asked for (not allowed, none, stopped), for the window's line.
    private(set) var cameraProblem: String?
    /// The tiles that have a picture now, by key (`VideoTiles.own`, a session, `screen:` and theirs).
    private(set) var pictured: Set<String> = []
    /// The participants' shared screens shown: their keys and names ("Bob's screen").
    private(set) var screens: [String: String] = [:]
    /// What this client shares, in the window's words ("Sharing Your Screen"), while it shares.
    private(set) var sharing: String?
    /// The mini window's picture: a shared screen, the pinned tile, whoever speaks, else the first other
    /// (`LayoutState::mini_stage`).
    private(set) var miniKey: String?
    /// How the call ended, while the mini window says so for a moment before it goes.
    private(set) var miniEnding: MiniPhase?
    /// This client's raised hand's place in the order (0 lowered) and its words.
    private(set) var ownHand: UInt32 = 0
    private(set) var ownHandWords = ""
    /// Others' hands just raised, as the core says them ("Bob raised a hand"; `call_basics::HandToast`): a notice over
    /// the controls for a few seconds after the last hand it names, gone sooner once those hands are down.
    private(set) var handNotice: String?
    @ObservationIgnored private var handNoticesShown = 0
    /// Reactions floating up over the stage, the newest last: sent here ("You") or by others, each for a few seconds
    /// (`call_basics::REACTIONS_AT_ONCE` at most, so a burst cannot bury the stage).
    private(set) var floating: [FloatingReaction] = []
    @ObservationIgnored private var reactionsFloated = 0
    /// Where the tiles go (`vox_core::call_layout`, through the bridge).
    private(set) var arrangement = CallArrangement.waiting(own: VideoTiles.own)
    private(set) var layout = CallLayout.grid
    /// The tile pinned for oneself (Pin for Me), for the pin in its name's pill.
    private(set) var pinned: String?
    /// Each shown tile's menu, as the core offers it now (`CallSession.tileMenu`), made with each arrangement.
    private(set) var tileMenus: [String: [CallTileItem]] = [:]
    /// Hide My Video and Hide People Without Video (the More menu; one's own tile's menu hides one's own too).
    private(set) var hidesOwn = false
    private(set) var hidesWithoutVideo = false
    /// Live transcription is on for this client (its switch, where the server offers it: `CallPlan.liveTranscription`),
    /// and its latest line while it is on, in the core's words ("Bob: Good morning").
    private(set) var transcriptionOn = false
    private(set) var caption: String?
    /// A moderator's: End Call for Everyone.
    private(set) var canEndForEveryone = false
    /// End Call for Everyone… being asked about in the call's window.
    var askingEnd = false
    /// The call window's Chat inspector is open (docs/mac-design.md, "The call window"): kept for the length of the
    /// call, so the window closed into the mini window comes back with it.
    var chatShown = false {
        didSet { if chatShown != oldValue { followChatShown() } }
    }
    /// The account's driver was told the conversation shows beside the call (`Account.setBeside`).
    @ObservationIgnored private var besideTold = false
    /// Counts the times the chat stopped showing beside the call: the inspector's content is made again with each, so
    /// the window back from the mini window opens the conversation afresh, not on the rows its timeline had before.
    private(set) var chatHidings = 0
    /// The stage's size in the window, for the layout (the strip at the side or below, the grid's lines).
    var stageSize = CGSize(width: 760, height: 420) {
        didSet { if stageSize != oldValue { rearrange() } }
    }

    /// The call is on or on its way: the window's state, ⌘Q's question, the menus.
    var active: Bool {
        switch stage {
        case .beforeJoining, .joining, .inCall: true
        default: false
        }
    }

    /// A call is on, on its way, or on hold: what a restart for an update waits for (`UpdateRestart`), so a call on
    /// hold is never cut by one (SPEC.md, "A new version installed").
    var anyCall: Bool {
        active || parked != nil || onHold
    }

    /// The conversation of the call on hold beside the current one, for Quit's question; none while nothing is held.
    var heldName: String? { parked?.plan.name }

    private var session: CallSession? {
        didSet { holder.set(session) }
    }
    /// The session for the capture queues, which push pictures off the main actor.
    private let holder = SessionHolder()
    private let camera = CameraCapture()
    private let screen = ScreenShare()
    private let sink = PictureSink()
    private var staleTimer: Timer?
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
        let holder = holder
        camera.onPicture = { picture in holder.get()?.pushCamera(picture: picture) }
        camera.onStopped = { why in
            Task { @MainActor in CallModel.shared.cameraStopped(why) }
        }
        screen.onPicture = { picture in holder.get()?.pushScreen(picture: picture) }
        screen.onStarted = { wholeScreen, app in
            Task { @MainActor in CallModel.shared.sharingStarted(wholeScreen: wholeScreen, app: app) }
        }
        screen.onEnded = { why in
            Task { @MainActor in CallModel.shared.sharingEnded(why) }
        }
    }

    /// A call on hold, as this model had it: what Resume puts back. What came for it while held (its people, screens,
    /// hands) the bridge tells again as it is resumed.
    private struct Parked {
        let token: String
        let generation: UInt64
        let plan: CallPlan
        let session: CallSession?
        let people: [CallPerson]
        let recording: CallRecording
        let connectedAt: Date?
        let layout: CallLayout
        let hidesWithoutVideo: Bool
        let canEndForEveryone: Bool
        let muted: Bool
        let cameraOn: Bool
    }

    // MARK: Starting, joining, leaving

    /// Starts or joins the conversation's call (the toolbar, the call bar, Call Back), or answers it (the ring's
    /// Answer): its window opens, with the sheet before joining where the core says. `video`: with the camera on
    /// (Start Video Call, Join with Video, Answer with Video).
    func begin(_ token: String, entry: CallEntry, video: Bool = false) {
        // The call on hold's own conversation: joining it is Resume.
        if parked?.token == token || (onHold && self.token == token) {
            resume()
            return
        }
        guard let plan = account.beginCall(token: token, entry: entry) else {
            Log.call.info("call: not begun, the conversation is not in the list or not connected")
            return
        }
        start(token, plan: plan, video: video)
    }

    /// Hold & Answer, from a waiting ring's panel or notification: the call this client is in, where it is up, goes on
    /// hold (the bridge keeps it connected and muted; here its devices are let go and its state kept), and the call in
    /// `token` starts in the same window, which shows "On hold: …" with Resume.
    func holdAndAnswer(_ token: String) {
        guard let plan = account.holdAndAnswer(token: token, entry: .answer) else {
            Log.call.info("call: not answered, the conversation is not in the list or not connected")
            return
        }
        if let held = account.heldCall(), held.generation == generation, self.token != nil, !onHold {
            parkCurrent()
        }
        start(token, plan: plan, video: false)
    }

    /// Resume (the bar's button, or joining the held call's conversation): the call on hold is current again, its
    /// microphone and camera as the person had them, and the current one, where up, goes on hold in its place.
    func resume() {
        guard let resumed = account.resumeCall() else {
            Log.call.info("call: not resumed, nothing is held or the current call is on its way in")
            return
        }
        if onHold, resumed.generation == generation {
            // This model's own call, shown on hold: it is current again in place.
            onHold = false
            attachMedia(camera: cameraWantedOnHold)
            refreshHoldLine()
            return
        }
        let other = parked
        parked = nil
        if resumed.held == generation, token != nil { parkCurrent() } else if token != nil { tearDown(keepingWindow: true) }
        if let other, other.generation == resumed.generation { unpark(other, onHold: false) }
        showWindow()
    }

    /// The camera this model's held call had, for its Resume in place.
    @ObservationIgnored private var cameraWantedOnHold = false

    private func parkCurrent() {
        guard let token, let plan else { return }
        parked = Parked(token: token, generation: generation, plan: plan, session: session, people: people, recording: recording,
                        connectedAt: connectedAt, layout: layout, hidesWithoutVideo: hidesWithoutVideo,
                        canEndForEveryone: canEndForEveryone, muted: muted, cameraOn: cameraOn)
        Log.call.info("call: generation \(self.generation, privacy: .public) on hold")
        tearDown(keepingWindow: true)
    }

    /// A parked call is this model's again: current (its devices opened again), or shown on hold (none opened).
    private func unpark(_ call: Parked, onHold: Bool) {
        token = call.token
        plan = call.plan
        generation = call.generation
        session = call.session
        people = call.people
        recording = call.recording
        connectedAt = call.connectedAt
        layout = call.layout
        hidesWithoutVideo = call.hidesWithoutVideo
        canEndForEveryone = call.canEndForEveryone
        muted = call.muted
        stage = .inCall
        self.onHold = onHold
        cameraWantedOnHold = call.cameraOn
        if !onHold { attachMedia(camera: call.cameraOn) }
        refreshHoldLine()
        rearrange()
    }

    private func attachMedia(camera: Bool) {
        Task {
            await startAudio()
            audio.setMuted(muted)
            audio.attach(session)
            if camera { await setCamera(true) }
        }
    }

    private func refreshHoldLine() {
        if let parked { holdLine = account.heldCall().map(\.line) ?? parked.plan.name } else if onHold { holdLine = account.heldCall()?.subtitle } else { holdLine = nil }
    }

    /// The current call is gone (hung up, ended, replaced) while another is on hold: the held one comes back to the
    /// window, still on hold, saying so with Resume, rather than resuming by itself (docs/store.md, D56).
    private func showParked() {
        guard let call = parked, token == nil else { return }
        parked = nil
        unpark(call, onHold: true)
        showWindow()
    }

    private func start(_ token: String, plan: CallPlan, video: Bool) {
        // Its ring, and a missed call that went on, are done with: what shows them goes at the store's next take
        // (`Notifier.draw`).
        if plan.present {
            showWindow()
            return
        }
        // Another conversation's call replaces this client's (End & Answer from a ring, or a call started there): the
        // call window stays open for the new one and is watched again, or the mini window would take its place with
        // the main window in front.
        let replacing = self.token != nil
        if replacing { tearDown(keepingWindow: true) } else { showWindow() }
        self.token = token
        self.plan = plan
        generation = plan.generation
        joinMuted = false
        canEndForEveryone = account.callCanEndForEveryone(token: token)
        stage = plan.sheet ? .beforeJoining : .joining
        if replacing {
            if NSApp.windows.contains(where: { $0.identifier?.rawValue.hasPrefix("call") == true && $0.isVisible }) {
                CallWindowWatch.shared.windowOpen = true
            }
            showWindow()
        }
        refreshHoldLine()
        Log.call.info("call: begun in a conversation, sheet \(plan.sheet, privacy: .public), video \(video, privacy: .public)")
        startStaleCheck()
        Task {
            await startAudio()
            if video { await setCamera(true) }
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
        let request = JoinRequest(muted: joinMuted, voiceProcessing: audio.voiceProcessing, recordingConsent: plan.consent,
                                  cameraOn: cameraOn, codecs: LaunchArguments.current.codecs ?? "",
                                  pageSize: UInt32(LaunchArguments.current.callPageSize ?? 0))
        let listener = Listener(generation: generation, updates: updates)
        Task {
            do {
                let session = try await account.joinCall(generation: generation, token: token, request: request, listener: listener, videoSink: sink)
                guard generation == self.generation, self.token == token else { return }
                self.session = session
                muted = joinMuted
                audio.setMuted(muted)
                audio.attach(session)
                stage = .inCall
                layout = session.layout()
                hidesWithoutVideo = session.hidesWithoutVideo()
                rearrange()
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
        onHold = false
        tearDown(keepingWindow: parked != nil)
        showParked()
    }

    /// Quitting during a call: left, the server told directly, for a few seconds at most.
    func hangUpForQuit() async {
        // The call on hold is left by the bridge in the same few seconds, its leave waited for too.
        guard token != nil || parked != nil else { return }
        audio.attach(nil)
        audio.stop()
        await account.hangUpForQuit()
        tearDown()
    }

    /// Quitting, or an update's restart: the other accounts' statuses that In a Call on Every Account is putting back
    /// after a call just left, waited for a few seconds at most, so they do not stay "In a call".
    func statusesSettled() async {
        await account.statusesSettledForQuit()
    }

    /// End Call for Everyone…, asked about first: a moderator ends it for all (the bridge asks Talk), and is out of it here
    /// at once.
    /// End Call for Everyone… from the Call menu or the Leave button's menu: the call's window asks first.
    func askEndForEveryone() {
        guard token != nil, canEndForEveryone else { return }
        if MiniWindow.shared.isShown { showWindow() }
        askingEnd = true
    }

    func endForEveryone() {
        guard token != nil, canEndForEveryone else { return }
        account.endCallForEveryone(generation: generation)
        tearDown()
    }

    /// The window closes (unless it is kept for the call that replaces this one) and the call's state goes.
    private func tearDown(keepingWindow: Bool = false) {
        audio.attach(nil)
        audio.stop()
        stopMeter()
        camera.stop()
        screen.stop()
        staleTimer?.invalidate()
        staleTimer = nil
        session = nil
        cameraOn = false
        cameraProblem = nil
        pictured = []
        screens = [:]
        sharing = nil
        askingEnd = false
        ownHand = 0
        ownHandWords = ""
        handNotice = nil
        floating = []
        arrangement = .waiting(own: VideoTiles.own)
        pinned = nil
        tileMenus = [:]
        hidesOwn = false
        hidesWithoutVideo = false
        transcriptionOn = false
        caption = nil
        ShareWindowController.closeAll()
        VideoTiles.shared.forgetAll()
        miniKey = nil
        miniEnding = nil
        // The window kept for another call (a swap with the call on hold, or the held one back) stays watched, or the
        // mini window would show beside it.
        CallWindowWatch.shared.reset(keepingWindow: keepingWindow && NSApp.windows.contains { $0.identifier?.rawValue.hasPrefix("call") == true && $0.isVisible })
        chatShown = false
        followChatShown()
        token = nil
        plan = nil
        people = []
        speaking = []
        ownSpeaking = false
        muted = false
        mutedNoticeShown = false
        connectedAt = nil
        reconnecting = false
        recording = .off
        forceMuted = false
        onHold = false
        holdLine = nil
        stage = .idle
        if !keepingWindow { closeWindow() }
    }

    // MARK: The microphone

    func setMuted(_ muted: Bool) {
        // Said, as the key and the menu change it with the focus elsewhere; the button's own name follows too.
        if muted != self.muted {
            VoiceOver.say(muted ? miniMutedLabel() : tr("Unmuted", comment: "What VoiceOver says when one's own microphone is turned on in a call."))
        }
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
        // The call on hold: only its end matters here; the rest is told again at Resume.
        if let parked, generation == parked.generation {
            if case .ended = update {
                self.parked = nil
                refreshHoldLine()
            }
            return
        }
        guard generation == self.generation, token != nil else { return }
        switch update {
        case .joined(let overHpb):
            Log.call.info("call: in the call, through the HPB \(overHpb, privacy: .public)")
        case .people(let people):
            self.people = people
            speaking.formIntersection(people.filter(\.microphoneOn).map(\.sessionId))
            for person in people where !person.cameraOn { forgetPicture(person.sessionId) }
            rearrange()
        case .connected:
            if connectedAt == nil { connectedAt = Date() }
        case .ownSpeaking(let speaking):
            ownSpeaking = speaking
            rearrange()
        case .speaking(let session, let on):
            if on { speaking.insert(session) } else { speaking.remove(session) }
            rearrange()
        case .ownHand(let position, let words):
            ownHand = position
            ownHandWords = words
        case .screen(let key, let name, let shown):
            if shown {
                screens[key] = name
                ShareWindowController.retitle(key, name)
            } else {
                screens[key] = nil
                forgetPicture(key)
                // The share ended: its window of its own closes with it.
                ShareWindowController.close(key)
                session?.popOut(key: key, out: false)
            }
            rearrange()
        case .handToast(let words):
            showHandNotice(words)
        case .reaction(let name, let emoji, let spoken):
            float(emoji, from: name)
            VoiceOver.say(spoken, priority: .low)
        case .switchTo(let target):
            move(to: target)
        case .liveTranscription(let on):
            transcriptionOn = on
            if !on { caption = nil }
        case .caption(let text):
            if transcriptionOn { caption = text }
        case .mutedNotice(let shown):
            if shown && !mutedNoticeShown {
                VoiceOver.say(tr("You are muted", comment: "The notice in the call window when one speaks while muted."))
            }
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
        case .recording(let recording):
            // Being recorded is a privacy matter: VoiceOver hears each change, wherever its cursor is, at high
            // priority, so the sheet closing and the focus moving as one joins a recorded call do not talk over it.
            if let said = recordingAnnouncement(before: self.recording, now: recording) { VoiceOver.say(said, priority: .high) }
            self.recording = recording
        case .ended(let words, let ending):
            // Another call is on hold: it comes back to the window, on hold (D56).
            if parked != nil {
                session = nil
                tearDown(keepingWindow: true)
                showParked()
                return
            }
            endedWithCamera = cameraOn
            audio.attach(nil)
            audio.stop()
            camera.stop()
            screen.stop()
            // The mini window says how it ended ("Bob ended the call") for a moment, then goes.
            if MiniWindow.shared.isShown, ending != .replaced {
                miniEnding = .ended(ending: ending, ender: token.flatMap { account.callEnder(token: $0) })
                session = nil
                let ended = self.generation
                Task {
                    try? await Task.sleep(for: .milliseconds(Int(miniTimings().endedShownMs)))
                    if self.generation == ended, self.miniEnding != nil { self.tearDown() }
                }
            } else if words.isEmpty || MiniWindow.shared.isShown {
                session = nil
                tearDown()
            } else {
                session = nil
                stage = .ended(words)
            }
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
        case .beforeJoining: return tr("Not Joined Yet", comment: "The call window's subtitle before one has joined the call.")
        case .joining: return tr("Joining", comment: "The green toolbar button while joining a call.")
        case .failed: return tr("Could not join", comment: "The call window's subtitle when the call could not be joined.")
        case .ended: return tr("Ended", comment: "The call window's subtitle once the call ended.")
        case .inCall:
            if reconnecting { return tr("Reconnecting", comment: "The call window's subtitle while the call connects again.") }
            if people.isEmpty { return tr("Waiting for Others", comment: "The call window's subtitle while nobody else is in the call.") }
            guard let connectedAt else { return tr("Connecting", comment: "The call window's subtitle while the call connects.") }
            let seconds = Int(now.timeIntervalSince(connectedAt))
            let length = seconds >= 3600 ? String(format: "%d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
                                         : String(format: "%d:%02d", seconds / 60, seconds % 60)
            let count = people.count + 1
            let line = tr(one: "{length} · {count} person", other: "{length} · {count} people", count: count, ["length": length],
                          comment: "The call window's subtitle: how long the call has run (12:34) and how many are in it, oneself included.")
            // The recording has its own mark in the title bar (`RecordingBadge`), so the subtitle stays one state.
            return line
        }
    }

    // MARK: The camera

    /// Turns the camera on or off: its button, the sheet's switch, the Call menu (⇧⌘O). Asked for permission the first
    /// time; the test VM's `-testCamera` needs none.
    func setCamera(_ on: Bool) async {
        let test = LaunchArguments.current.testCamera
        cameraProblem = nil
        if on && !test {
            if AVCaptureDevice.authorizationStatus(for: .video) == .notDetermined {
                _ = await AVCaptureDevice.requestAccess(for: .video)
            }
            guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized else {
                cameraProblem = tr("The camera is not allowed: System Settings, Privacy & Security, Camera", comment: "In the call window, when the camera is not allowed: where macOS allows it, as its System Settings names the places.")
                cameraOn = false
                return
            }
        }
        cameraOn = on
        if on {
            camera.start(camera: SettingsModel.shared.app.camera, testSource: test)
        } else {
            camera.stop()
            forgetPicture(VideoTiles.own)
        }
        session?.setCamera(on: on)
        rearrange()
    }

    /// Another camera chosen in the call (kept as Settings' choice): it starts in place of the one running.
    func choose(camera name: String) {
        SettingsModel.shared.change { $0.camera = name }
        if cameraOn { camera.start(camera: name, testSource: LaunchArguments.current.testCamera) }
    }

    /// The camera stopped by itself, or there is none: off, with words the person can act on.
    private func cameraStopped(_ why: String) {
        guard cameraOn else { return }
        Log.call.error("camera: stopped: \(why, privacy: .public)")
        cameraProblem = why == CameraCapture.noCamera
            ? tr("No camera connected", comment: "In the call window, when the camera was asked for and the Mac has none.")
            : tr("The camera stopped: it may have been unplugged or taken by another app", comment: "In the call window, when the camera stopped by itself.")
        cameraOn = false
        camera.stop()
        forgetPicture(VideoTiles.own)
        session?.setCamera(on: false)
        rearrange()
    }

    /// A tile's first picture came.
    func pictureCame(_ key: String) {
        guard token != nil else { return }
        if key == VideoTiles.own && !cameraOn { return }
        if key == VideoTiles.ownScreen && sharing == nil { return }
        pictured.insert(key)
    }

    private func forgetPicture(_ key: String) {
        VideoTiles.shared.forget(key)
        pictured.remove(key)
    }

    /// A tile whose pictures stopped (a camera gone, a connection lost) shows its picture again after three seconds.
    private func startStaleCheck() {
        staleTimer?.invalidate()
        staleTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
            MainActor.assumeIsolated {
                let model = CallModel.shared
                for key in model.pictured where !VideoTiles.shared.fresh(key, within: 3) { model.forgetPicture(key) }
            }
        }
    }

    // MARK: Sharing the screen

    /// Share Screen: the system's picker; the share starts once something is chosen.
    func startSharing() {
        guard stage == .inCall, sharing == nil else { return }
        screen.pick()
    }

    /// Stop sharing (the call's button, the mini window's Stop).
    func stopSharing() {
        guard sharing != nil else { return }
        screen.stop()
        sharingEnded("stopped here")
    }

    private func sharingStarted(wholeScreen: Bool, app: String?) {
        guard let session else {
            screen.stop()
            return
        }
        session.setScreenShare(on: true)
        session.setCompact(compact: true)
        sharing = sharingTitle(wholeScreen: wholeScreen, app: app)
        // Its preview's first picture may have come before the share was said to start.
        if VideoTiles.shared.fresh(VideoTiles.ownScreen, within: 3) { pictured.insert(VideoTiles.ownScreen) }
        rearrange()
        CallWindowWatch.shared.update()
        // The window gets out of the way: the mini window says what is shared, with Stop (docs/mac-design.md).
        closeWindow()
    }

    private func sharingEnded(_ why: String) {
        Log.call.info("screen: ended: \(why, privacy: .public)")
        guard sharing != nil else { return }
        sharing = nil
        forgetPicture(VideoTiles.ownScreen)
        session?.setScreenShare(on: false)
        session?.setCompact(compact: false)
        rearrange()
        CallWindowWatch.shared.update()
    }

    // MARK: Reactions

    /// The emoji the server takes as reactions in a call, in its order (the call window's Reactions popover, the Call
    /// menu's Reactions).
    var reactions: [String] { plan?.reactions ?? [] }

    /// A reaction sent from the popover or the Call menu: to everyone, and floating up here as "You" at once.
    func react(_ emoji: String) {
        guard stage == .inCall, let session else { return }
        session.sendReaction(emoji: emoji)
        float(emoji, from: tr("You", comment: "Oneself, beside an emoji one sent as a reaction in a call."))
    }

    /// A reaction floats up over the stage for `FloatingReaction.seconds`, unless as many float already as the core
    /// allows at once.
    private func float(_ emoji: String, from name: String) {
        guard floating.count < Int(callReactionsAtOnce()) else { return }
        reactionsFloated += 1
        let reaction = FloatingReaction(id: reactionsFloated, emoji: emoji, name: name)
        floating.append(reaction)
        let generation = generation
        Task {
            try? await Task.sleep(for: .seconds(FloatingReaction.seconds))
            guard self.generation == generation else { return }
            self.floating.removeAll { $0.id == reaction.id }
        }
    }

    // MARK: Hands and the layout

    func raiseHand(_ raised: Bool) {
        session?.raiseHand(raised: raised)
    }

    /// How long the hands' notice stays after the last hand it names, as Linux's toast.
    static let handNoticeSeconds = 4.0

    /// The hands' notice shows, grows ("Bob and Carol raised their hands") or goes; VoiceOver hears each change.
    private func showHandNotice(_ words: String?) {
        guard let words else {
            handNotice = nil
            return
        }
        if words != handNotice { VoiceOver.say(words) }
        handNotice = words
        handNoticesShown += 1
        let shown = handNoticesShown
        Task {
            try? await Task.sleep(for: .seconds(Self.handNoticeSeconds))
            if self.handNoticesShown == shown { self.handNotice = nil }
        }
    }

    func setLayout(_ layout: CallLayout) {
        self.layout = layout
        session?.setLayout(layout: layout)
        rearrange()
    }

    /// The grid's next or previous page (the pager's buttons, Page Down and Page Up); VoiceOver hears where it is.
    func turnPage(_ forward: Bool) {
        guard let session, session.turnPage(forward: forward) else { return }
        rearrange()
        if case .grid(_, _, let page, let pages, _) = arrangement { VoiceOver.say(Self.pageWords(page: page, pages: pages)) }
    }

    /// "2 of 3": the grid's page, as the pager says it.
    static func pageWords(page: UInt32, pages: UInt32) -> String {
        tr("{position} of {count}", ["position": page + 1, "count": pages], comment: "The pager under a call's grid of tiles: which page shows, of how many.")
    }

    /// Someone's video or a shared screen shows on the stage, one's own tile aside: the controls float over it.
    var videoOnStage: Bool {
        let shown: [String]
        switch arrangement {
        case .waiting: shown = []
        case .solo(let other, _): shown = [other]
        case .grid(let tiles, _, _, _, _): shown = tiles
        case .stage(let stage, let strip, _): shown = [stage] + strip
        }
        return shown.contains { $0 != VideoTiles.own && pictured.contains($0) }
    }

    /// The grid has more than one page.
    var paged: Bool {
        if case .grid(_, _, _, let pages, _) = arrangement { return pages > 1 }
        return false
    }

    /// A tile clicked: onto the stage, or back.
    func click(_ key: String) {
        session?.clickTile(key: key)
        rearrange()
    }

    /// An item of a tile's menu (its context menu, its menu button, VoiceOver's actions on it).
    func perform(_ action: CallTileAction, on key: String) {
        guard let session else { return }
        switch action {
        case .putOnStage, .backToLayout:
            session.clickTile(key: key)
        case .hideMyVideo:
            setHidesOwn(true)
            return
        case .openInNewWindow:
            openShare(key)
            return
        case .pinForMe, .unpin:
            session.togglePin(key: key)
            Log.call.info("call: a tile \(action == .pinForMe ? "pinned" : "unpinned", privacy: .public)")
        }
        rearrange()
    }

    /// Hide My Video (the More menu, one's own tile's menu): one's own tile is not shown, to oneself.
    func setHidesOwn(_ hidden: Bool) {
        session?.setHideOwn(hidden: hidden)
        hidesOwn = hidden
        rearrange()
    }

    /// Hide People Without Video (the More menu), kept for the conversation's next call.
    func setHidesWithoutVideo(_ hidden: Bool) {
        session?.setHideWithoutVideo(hidden: hidden)
        hidesWithoutVideo = hidden
        rearrange()
    }

    /// A shared screen in a window of its own (its tile's Open in New Window, a double click on it): off the stage
    /// while that window is open, back when it closes; the window closes as the share ends.
    func openShare(_ key: String) {
        guard let session, key.hasPrefix("screen:") else { return }
        ShareWindowController.show(key: key, title: name(of: key)) { [weak self] in
            guard let self, self.session === session else { return }
            session.popOut(key: key, out: false)
            self.rearrange()
        }
        session.popOut(key: key, out: true)
        rearrange()
    }

    private func rearrange() {
        guard let session else {
            arrangement = .waiting(own: VideoTiles.own)
            return
        }
        let narrow = stageSize.width < 420
        let next = session.arrange(width: stageSize.width, height: stageSize.height, narrow: narrow, ownCameraOn: cameraOn)
        if next != arrangement { arrangement = next }
        let pin = session.pinned()
        if pin != pinned { pinned = pin }
        let shown: [String]
        switch next {
        case .waiting(let own): shown = own.map { [$0] } ?? []
        case .solo(let other, let own): shown = [other] + (own.map { [$0] } ?? [])
        case .grid(let tiles, _, _, _, _): shown = tiles
        case .stage(let stage, let strip, _): shown = [stage] + strip
        }
        var menus: [String: [CallTileItem]] = [:]
        for key in shown { menus[key] = session.tileMenu(key: key) }
        if menus != tileMenus { tileMenus = menus }
    }

    // MARK: Live transcription

    /// The server offers live transcription: the switch among the controls shows, as Linux's.
    var transcriptionOffered: Bool { plan?.liveTranscription ?? false }

    /// Live transcription's switch: asked of the server, which says when it took (`CallUpdate.liveTranscription`).
    /// Off, its line goes at once.
    func setTranscription(_ on: Bool) {
        guard stage == .inCall, let session else { return }
        session.setLiveTranscription(on: on)
        if !on {
            transcriptionOn = false
            caption = nil
        }
    }

    // MARK: Breakout rooms

    /// After each update of the list: the call follows breakout rooms opening or closing, as the core reads them off
    /// the list (on the internal signaling; through the HPB, Talk's `switchto` says it first).
    func listUpdated() {
        guard let target = account.breakoutCallMove() else { return }
        move(to: target)
    }

    /// The call moves to `target`'s (breakout rooms opened or closed, or the breakout bar's Back to Main Room, Go to
    /// Your Room or a room chosen, during the call): this one is left, the conversation opened in the main window
    /// (fetched where the list does not have it yet) and its call joined with the camera as it was, without the sheet
    /// unless the server asks for the recording's consent (`CallEntry.move`). A call the rooms closing ended (the
    /// room's lobby takes everyone out first) goes back too, with the camera as it was.
    func move(to target: String) {
        let from = token
        guard target != from else { return }
        let video = from != nil ? cameraOn : endedWithCamera
        Log.call.info("call: moves to another conversation's call (breakout rooms), video \(video, privacy: .public)")
        Task {
            try? await account.holdConversation(token: target)
            guard self.token == from else { return }
            AppModel.shared.account.list.open(target)
            begin(target, entry: .move, video: video)
        }
    }

    /// A tile's name: "You", a participant's, a screen's.
    func name(of key: String) -> String {
        if key == VideoTiles.own { return tr("You", comment: "One's own tile's name in a call.") }
        if let screen = screens[key] { return screen }
        // A screen whose name has not come yet: its sharer's, else "Shared Screen", never "'s screen".
        if key.hasPrefix("screen:") {
            let owner = String(key.dropFirst("screen:".count))
            return screenName(owner: people.first { $0.sessionId == owner }?.name ?? "")
        }
        return people.first { $0.sessionId == key }?.name ?? ""
    }

    // MARK: The mini window

    /// The mini window's picture again: the active speaker changes with time, not only with events.
    func refreshMiniStage() {
        guard let session else { return }
        let key = session.miniStage(ownCameraOn: cameraOn)
        if key != miniKey { miniKey = key }
    }

    /// The call's state for the mini window's line.
    private var miniPhase: MiniPhase {
        if let miniEnding { return miniEnding }
        if reconnecting { return .reconnecting }
        switch stage {
        case .beforeJoining, .joining: return .joining
        case .inCall: return connectedAt == nil ? .connecting : .inCall
        default: return .inCall
        }
    }

    /// The line over the picture where it says a state ("Sharing Your Screen", "Reconnecting…", the end); the
    /// picture's name is on its own pill.
    func miniLine(explaining: Bool) -> MiniLine {
        VoxCore.miniLine(phase: miniPhase, shared: sharing, stage: "", conversation: "", explaining: explaining)
    }

    /// Raised hands, one's own among them.
    var miniHands: UInt32 {
        UInt32(people.filter { $0.hand > 0 }.count) + (ownHand > 0 ? 1 : 0)
    }

    /// The call's conversation's unread messages, as the sidebar counts them.
    var miniUnread: UInt32 {
        guard let token else { return 0 }
        return AppModel.shared.account.list.allRows.first { $0.token == token }?.unread ?? 0
    }

    /// What VoiceOver should hear as it changes.
    var miniHeard: MiniHeard {
        let ended = miniEnding.map { _ in miniLine(explaining: false).text }
        return MiniHeard(muted: muted, sharing: sharing, ended: ended, reconnecting: reconnecting)
    }

    /// The unread badge: the call window comes back with its Chat inspector open.
    func openCallChat() {
        setChatShown(true)
    }

    /// The call as Go To's commands see it, while in it.
    var paletteCall: PaletteCall? {
        guard stage == .inCall else { return nil }
        return PaletteCall(muted: muted, cameraOn: cameraOn, handRaised: ownHand > 0, canShareScreen: sharing == nil,
                           speakerView: layout == .speaker, moderator: canEndForEveryone, chatShown: chatShown)
    }

    // MARK: The Chat inspector

    /// Show Chat or Hide Chat (the title bar's Chat button, ⇧⌘C, Go To, the mini window's unread badge): showing it
    /// brings the call window forward where it is not in view (closed into the mini window, minimised, hidden).
    func setChatShown(_ shown: Bool) {
        guard token != nil else { return }
        chatShown = shown
        if shown && !CallWindowWatch.shared.callWindowInView { showWindow() }
        Log.call.info("call: the chat \(shown ? "shows" : "hides", privacy: .public)")
    }

    /// The call's conversation's unread messages, for the Chat button's badge while the inspector is closed.
    var chatUnread: UInt32 { chatShown ? 0 : miniUnread }

    /// No notification alerts about the call's conversation while the inspector shows it in a call window in view (not
    /// closed, minimised, hidden, or covered long enough for the mini window), and showing it takes its notifications
    /// off the screen (`Account.setBeside`; ARCHITECTURE.md, "One conversation in two places").
    func followChatShown() {
        let shows = chatShown && token != nil && CallWindowWatch.shared.callWindowInView
        guard shows != besideTold else { return }
        besideTold = shows
        if !shows { chatHidings += 1 }
        account.setBeside(token: shows ? token : nil)
        Log.call.info("call: the chat \(shows ? "shows beside the call" : "no longer shows beside the call", privacy: .public)")
    }

    // MARK: The window

    private func showWindow() {
        Background.shared.comeForward()
        Notifier.shared.openWindow?(id: "call")
        // The mini window goes by its rule, once the call window shows.
        CallWindowWatch.shared.update()
    }

    /// The call's window closed (⌘W, its red button, sharing): before joining that is Cancel; in the call, the call goes
    /// on in the mini window, so a call is never on unseen (docs/mac-design.md, "The mini window").
    func windowClosed() {
        switch stage {
        case .beforeJoining:
            hangUp()
        case .joining, .inCall:
            CallWindowWatch.shared.windowOpen = false
        case .failed, .ended:
            tearDown()
        case .idle:
            break
        }
    }

    /// Back to the call from the mini window.
    func showCall() {
        guard let token else { return }
        begin(token, entry: .start)
    }

    private func closeWindow() {
        for window in NSApp.windows where window.identifier?.rawValue.hasPrefix("call") == true && window.isVisible {
            window.close()
        }
    }

    /// The session, for the capture queues.
    private final class SessionHolder: @unchecked Sendable {
        private let lock = NSLock()
        private var session: CallSession?
        func set(_ session: CallSession?) {
            lock.lock()
            self.session = session
            lock.unlock()
        }
        func get() -> CallSession? {
            lock.lock()
            defer { lock.unlock() }
            return session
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

/// A reaction floating up over the call's stage: its emoji and who sent it.
struct FloatingReaction: Identifiable, Equatable {
    /// How long one floats: it rises and fades out in this time, as Linux's does.
    static let seconds = 4.0
    let id: Int
    let emoji: String
    let name: String
}
