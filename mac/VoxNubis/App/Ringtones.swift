import AppKit
@preconcurrency import AVFoundation
import Observation
import UniformTypeIdentifiers
import VoxCore

/// The ringtones (docs/mac-design.md, "Settings", Notifications; SPEC.md, "Sounds"): the system's own, found at run
/// time where macOS keeps them and played from there (never copied or bundled), Vox Nubis's own tones in the bundle,
/// and one sound file the person imported, copied into the app's container by the core
/// (`vox_core::ringtones::keep_imported`). The default is FaceTime's (Opening) where the system has it; a chosen tone
/// that is gone or will not play rings with the first own tone, logged, so a call never rings silently by accident.
@MainActor
enum Ringtones {
    /// Where macOS keeps its ringtones: not public API, so a folder that is missing or moved lists none.
    static let systemFolder = URL(filePath: "/System/Library/PrivateFrameworks/ToneLibrary.framework/Versions/A/Resources/Ringtones")

    /// The system's ringtones found now, named and ordered by the core.
    static func system() -> [RingtoneChoice] {
        let files = (try? FileManager.default.contentsOfDirectory(at: systemFolder, includingPropertiesForKeys: nil)) ?? []
        let readable = files.filter { $0.pathExtension == "m4r" && FileManager.default.isReadableFile(atPath: $0.path(percentEncoded: false)) }
        return systemRingtones(files: readable.map { $0.deletingPathExtension().lastPathComponent })
    }

    /// Vox Nubis's own tones, in their order; the first is the fallback.
    static func own() -> [RingtoneChoice] { ownRingtones() }

    static var imported: ImportedRingtone? { AppModel.shared.account.account.importedRingtone() }

    /// The file a ringtone's key plays from, where it is there.
    static func file(_ key: String) -> URL? {
        let url: URL?
        if key.hasPrefix("system:") {
            url = systemFolder.appending(path: String(key.dropFirst("system:".count)) + ".m4r")
        } else if key.hasPrefix("own:") {
            url = Bundle.main.url(forResource: String(key.dropFirst("own:".count)), withExtension: "m4a")
        } else if key == "imported" {
            url = imported.map { URL(filePath: $0.path) }
        } else {
            url = nil
        }
        guard let url, FileManager.default.isReadableFile(atPath: url.path(percentEncoded: false)) else { return nil }
        return url
    }

    /// The key the chosen ringtone plays as: itself, the default's tone, or the fallback where it is gone.
    static func resolved(_ chosen: String) -> String {
        var playable = own().map(\.key) + system().map(\.key)
        if imported != nil { playable.append("imported") }
        let resolved = resolveRingtone(key: chosen, playable: playable)
        if resolved.fellBack {
            Log.app.error("ringtone: \(chosen, privacy: .public) is not there, ringing with \(resolved.key, privacy: .public)")
        }
        return resolved.key
    }

    /// The default's key, as the menu shows it (Opening where the system has it).
    static var defaultKey: String { resolveRingtone(key: "", playable: own().map(\.key) + system().map(\.key)).key }

    /// The first own tone's key: what a ringtone that will not play falls back to.
    static var fallbackKey: String { own().first?.key ?? "" }

    /// The chosen ringtone playing on the chosen speakers (looping, for a ring), and the key it plays as: the first
    /// own tone in its place where it will not open or play (a damaged file), logged; nil where nothing plays.
    static func play(_ chosen: String, speakers: String, loops: Bool, delegate: NSSoundDelegate? = nil) -> PlayingTone? {
        let key = resolved(chosen)
        for candidate in key == fallbackKey ? [key] : [key, fallbackKey] {
            guard let url = file(candidate), let sound = NSSound(contentsOf: url, byReference: true) else {
                Log.app.error("ringtone: \(candidate, privacy: .public) will not open")
                continue
            }
            sound.playbackDeviceIdentifier = Devices.speakers(named: speakers)
            sound.loops = loops
            sound.delegate = delegate
            guard sound.play() else {
                Log.app.error("ringtone: \(candidate, privacy: .public) will not play")
                continue
            }
            return PlayingTone(sound: sound, key: candidate)
        }
        return nil
    }

    // MARK: Importing

    /// The kinds of sound file Choose a Sound… offers.
    static let importTypes: [UTType] = [.mpeg4Audio, .mp3, .wav, .aiff, UTType("com.apple.coreaudio-format"),
                                        UTType(filenameExtension: "m4r")].compactMap { $0 }

    /// Choose a Sound…: an open panel; the file is checked (AVFoundation plays sound from it, for at most 30 seconds),
    /// copied into the container in place of the one before, and chosen. A file refused says why in an alert.
    static func choose(then done: @escaping @MainActor () -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = importTypes
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.message = tr("A sound file of at most 30 seconds.", comment: "The line at the top of the panel that chooses a ringtone of one's own.")
        panel.prompt = tr("Choose", comment: "The button of a panel that chooses a file.")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task {
            let name = url.lastPathComponent
            let seconds = await soundSeconds(url)
            if let refusal = ringtoneRefusal(name: name, seconds: seconds) {
                Log.app.info("ringtone: refused \(name, privacy: .public), \(seconds ?? -1, privacy: .public) s")
                let alert = NSAlert()
                alert.messageText = tr("Cannot Use This Sound", comment: "The title of the alert when a chosen ringtone is refused.")
                alert.informativeText = refusal
                alert.runModal()
                return
            }
            guard AppModel.shared.account.account.keepImportedRingtone(source: url.path(percentEncoded: false)) != nil else {
                let alert = NSAlert()
                alert.messageText = tr("Cannot Use This Sound", comment: "The title of the alert when a chosen ringtone is refused.")
                alert.informativeText = tr("“{name}” could not be copied.", ["name": name], comment: "Why a chosen ringtone is refused. {name} is the file's name.")
                alert.runModal()
                return
            }
            Log.app.info("ringtone: imported \(name, privacy: .public), \(seconds ?? 0, privacy: .public) s")
            SettingsModel.shared.change { $0.ringtone = "imported" }
            done()
        }
    }

    /// How long the sound in a file plays; nil where it has no sound AVFoundation can play.
    nonisolated static func soundSeconds(_ url: URL) async -> Double? {
        let asset = AVURLAsset(url: url)
        guard let loaded = try? await asset.load(.isPlayable, .duration), loaded.0,
              let tracks = try? await asset.loadTracks(withMediaType: .audio), !tracks.isEmpty else { return nil }
        let seconds = loaded.1.seconds
        return seconds.isFinite ? seconds : nil
    }

    static func removeImported() {
        AppModel.shared.account.account.removeImportedRingtone()
        SettingsModel.shared.refresh()
    }
}

/// A ringtone playing, and the key it plays as.
struct PlayingTone {
    let sound: NSSound
    let key: String
}

/// The ring of an incoming call: the chosen ringtone, looping on the chosen speakers while the call rings, at most for
/// the core's 45 seconds, never during a call. The panel starts it as it shows, or the notification where Ring in a
/// Panel is off; it stops as the call stops ringing, is answered or declined (`IncomingCallPanel.hide`).
@MainActor
final class Ringer {
    static let shared = Ringer()

    private var sound: NSSound?
    private(set) var token: String?
    private var limit: Timer?

    func start(_ token: String) {
        stop()
        guard !CallModel.shared.active else { return }
        let settings = SettingsModel.shared.app
        guard let playing = Ringtones.play(settings.ringtone, speakers: settings.speakers, loops: true) else {
            Log.app.error("ringtone: nothing to ring with")
            return
        }
        Log.app.info("ringtone: ringing with \(playing.key, privacy: .public)")
        sound = playing.sound
        self.token = token
        limit = Timer.scheduledTimer(withTimeInterval: 45, repeats: false) { _ in
            MainActor.assumeIsolated { Ringer.shared.stop() }
        }
    }

    /// Stops the ring (of `token`'s call, or any).
    func stop(_ token: String? = nil) {
        guard token == nil || token == self.token else { return }
        limit?.invalidate()
        limit = nil
        if sound != nil { Log.app.info("ringtone: stopped") }
        sound?.stop()
        sound = nil
        self.token = nil
    }
}

/// The Ringtone row's Play button (Settings, Notifications): the chosen ringtone once, until it ends or Stop.
@MainActor
@Observable
final class RingtonePreview: NSObject, NSSoundDelegate {
    static let shared = RingtonePreview()
    private(set) var playing = false
    @ObservationIgnored private var sound: NSSound?

    func toggle(_ key: String) {
        if playing { return stop() }
        guard let tone = Ringtones.play(key, speakers: SettingsModel.shared.app.speakers, loops: false, delegate: self) else { return }
        sound = tone.sound
        playing = true
        Log.app.info("ringtone: preview of \(tone.key, privacy: .public)")
    }

    func stop() {
        sound?.stop()
        sound = nil
        playing = false
    }

    nonisolated func sound(_ sound: NSSound, didFinishPlaying finished: Bool) {
        let ended = ObjectIdentifier(sound)
        Task { @MainActor in
            if let playing = self.sound, ObjectIdentifier(playing) == ended {
                self.sound = nil
                self.playing = false
            }
        }
    }
}
