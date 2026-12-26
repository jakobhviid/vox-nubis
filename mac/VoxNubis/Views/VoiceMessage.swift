import AVFoundation
import SwiftUI
import VoxCore

/// A voice message's player inside its bubble, as Messages draws one (docs/mac-design.md, "The timeline"): a play
/// button, the recording's waveform, which fills from the start as it plays and takes a click or a drag to move, and
/// its length, then the time left while it plays. The recording is fetched as its row first shows (it is small), for
/// its length and its waveform, and played from the cache; one plays at a time in the app. A voice message whose kind
/// the Mac does not play (Ogg, WebM) stays a file card, which says so (`FileView.playsHere`).
struct VoiceMessagePlayer: View {
    let file: FileView
    let context: RowContext
    let look: BubbleLook
    @State private var playback = VoicePlayback.shared

    nonisolated static let bars = 36

    var body: some View {
        let recording = playback.recordings[file.id]
        let current = playback.current == file.id
        let playing = current && playback.playing
        let progress = current ? playback.progress : 0
        HStack(spacing: 8) {
            Button { playback.toggle(file, table: context.table) } label: {
                Image(systemName: playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 15, weight: .semibold))
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(recording == nil && playback.failed.contains(file.id))
            .help(playing ? tr("Pause", comment: "The button that pauses a voice message.") : tr("Play", comment: "The button that plays a voice message."))
            .accessibilityLabel(playing ? tr("Pause", comment: "The button that pauses a voice message.") : tr("Play", comment: "The button that plays a voice message."))
            Waveform(levels: recording?.levels ?? Array(repeating: 0.15, count: Self.bars), progress: progress, colour: look.text)
                .frame(width: CGFloat(Self.bars) * 4, height: 24)
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onEnded { drag in
                    seek(to: drag.location.x / (CGFloat(Self.bars) * 4))
                })
                .accessibilityHidden(true)
            Text(clock(recording, current: current))
                .font(.system(size: 12).monospacedDigit())
                .foregroundStyle(look.text.opacity(0.75))
                .frame(minWidth: 32, alignment: .trailing)
                .accessibilityHidden(true)
        }
        .padding(.vertical, 2)
        .onDrag { context.table.dragProvider(file) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityWords(recording))
        .accessibilityAction(named: playing ? tr("Pause", comment: "The button that pauses a voice message.") : tr("Play", comment: "The button that plays a voice message.")) { playback.toggle(file, table: context.table) }
        .task(id: file.id) { await playback.load(file, table: context.table) }
    }

    /// The length, or the time left while it plays or is paused part-way: "0:07", "-0:03".
    private func clock(_ recording: VoicePlayback.Recording?, current: Bool) -> String {
        guard let recording else { return "" }
        if current, playback.position > 0 {
            return "-" + Self.words(max(0, recording.duration - playback.position))
        }
        return Self.words(recording.duration)
    }

    private func accessibilityWords(_ recording: VoicePlayback.Recording?) -> String {
        guard let recording else { return tr("Voice message", comment: "What VoiceOver calls a voice message in the timeline before its length is known.") }
        return tr("Voice message, {length}", ["length": Self.words(recording.duration)], comment: "What VoiceOver calls a voice message in the timeline. {length} is how long it plays, 0:07.")
    }

    /// A click or a drag's end on the waveform: there, while this one is the one playing or paused.
    private func seek(to share: CGFloat) {
        guard playback.current == file.id else { return }
        playback.seek(to: Double(min(max(share, 0), 1)))
    }

    /// "0:07", "1:02:03".
    static func words(_ seconds: TimeInterval) -> String {
        let whole = Int(seconds.rounded())
        return whole >= 3600 ? String(format: "%d:%02d:%02d", whole / 3600, whole / 60 % 60, whole % 60)
            : String(format: "%d:%02d", whole / 60, whole % 60)
    }
}

/// The waveform: bars of the recording's loudness, the part played in the text's colour, the rest fainter.
private struct Waveform: View {
    let levels: [Float]
    let progress: Double
    let colour: Color

    var body: some View {
        Canvas { context, size in
            let count = levels.count
            guard count > 0 else { return }
            let step = size.width / CGFloat(count)
            let width = max(step - 2, 1)
            for (index, level) in levels.enumerated() {
                let height = max(3, CGFloat(level) * size.height)
                let rect = CGRect(x: CGFloat(index) * step, y: (size.height - height) / 2, width: width, height: height)
                let played = (Double(index) + 0.5) / Double(count) <= progress
                context.fill(Path(roundedRect: rect, cornerRadius: width / 2), with: .color(colour.opacity(played ? 1 : 0.35)))
            }
        }
    }
}

/// The voice message playing or paused, one in the app at a time, and what is known of each recording fetched: its
/// length and its waveform. The position is read ten times a second while one plays, and not at all otherwise.
@MainActor
@Observable
final class VoicePlayback: NSObject, AVAudioPlayerDelegate {
    static let shared = VoicePlayback()

    struct Recording {
        let url: URL
        let duration: TimeInterval
        /// Each bar's loudness, 0 to 1.
        let levels: [Float]
    }

    private(set) var recordings: [String: Recording] = [:]
    private(set) var loading: Set<String> = []
    private(set) var failed: Set<String> = []
    /// The file playing or paused.
    private(set) var current: String?
    private(set) var playing = false
    private(set) var position: TimeInterval = 0
    var progress: Double {
        guard let current, let duration = recordings[current]?.duration, duration > 0 else { return 0 }
        return min(position / duration, 1)
    }

    @ObservationIgnored private var player: AVAudioPlayer?
    /// The timeline the one playing is in.
    @ObservationIgnored private weak var owner: TimelineTable?
    @ObservationIgnored private var ticking: Timer?

    /// Fetches the recording (once) and reads its length and waveform off the main thread.
    func load(_ file: FileView, table: TimelineTable) async {
        guard recordings[file.id] == nil, !loading.contains(file.id) else { return }
        loading.insert(file.id)
        defer { loading.remove(file.id) }
        guard let url = await table.download(file) else {
            failed.insert(file.id)
            return
        }
        let read = await Task.detached(priority: .utility) { Self.read(url, bars: VoiceMessagePlayer.bars) }.value
        guard let read else {
            Log.player.error("voice message: \(file.name, privacy: .public) could not be read")
            failed.insert(file.id)
            return
        }
        recordings[file.id] = Recording(url: url, duration: read.duration, levels: read.levels)
        failed.remove(file.id)
    }

    /// Play or Pause: the one playing pauses; another one stops it and plays from its start.
    func toggle(_ file: FileView, table: TimelineTable) {
        if current == file.id, let player {
            if player.isPlaying {
                player.pause()
                playing = false
                stopTicking()
            } else {
                player.play()
                playing = true
                startTicking()
            }
            return
        }
        stop()
        Task {
            if recordings[file.id] == nil { await load(file, table: table) }
            guard let recording = recordings[file.id] else { return }
            do {
                let player = try AVAudioPlayer(contentsOf: Self.readable(recording.url))
                player.delegate = self
                player.prepareToPlay()
                self.player = player
                owner = table
                current = file.id
                position = 0
                player.play()
                playing = true
                startTicking()
                Log.player.info("voice message: playing, \(recording.duration, privacy: .public) s")
            } catch {
                Log.player.error("voice message: would not play: \(error.localizedDescription, privacy: .public)")
                table.model.problem = error.saying(.download, on: file.name)
            }
        }
    }

    /// A share of the recording, from its start: shown at once, also while paused.
    func seek(to share: Double) {
        guard let player else { return }
        player.currentTime = share * player.duration
        position = player.currentTime
    }

    /// A conversation closed: its voice message playing or paused stops.
    func closed(table: TimelineTable?) {
        guard let table, owner === table else { return }
        stop()
    }

    /// The one playing or paused stops, back at its start.
    func stop() {
        player?.stop()
        player = nil
        owner = nil
        current = nil
        playing = false
        position = 0
        stopTicking()
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        MainActor.assumeIsolated { self.stop() }
    }

    private func startTicking() {
        stopTicking()
        let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let player = self.player else { return }
                self.position = player.currentTime
            }
        }
        timer.tolerance = 0.05
        RunLoop.main.add(timer, forMode: .common)
        ticking = timer
    }

    private func stopTicking() {
        ticking?.invalidate()
        ticking = nil
        if let player { position = player.currentTime }
    }

    /// The file AVFoundation reads for the recording at `url`: AAC in MPEG-4 named `.mp3` (the Mac's own voice
    /// messages, and Talk's iOS and Android apps') through a link named `.m4a` beside it, as AVFoundation goes by the
    /// extension and refuses such a file as an MP3. Anything else is read as it is. The link is in the file's own folder
    /// in the cache, so it goes with it.
    nonisolated static func readable(_ url: URL) -> URL {
        guard url.pathExtension.lowercased() == "mp3",
              let handle = try? FileHandle(forReadingFrom: url) else { return url }
        defer { try? handle.close() }
        guard let head = try? handle.read(upToCount: 8), head.count == 8, head.suffix(4) == Data("ftyp".utf8) else { return url }
        let linked = url.deletingPathExtension().appendingPathExtension("m4a")
        if (try? linked.checkResourceIsReachable()) != true {
            try? FileManager.default.createSymbolicLink(at: linked, withDestinationURL: url)
        }
        return (try? linked.checkResourceIsReachable()) == true ? linked : url
    }

    /// The recording's length and loudness in `bars` parts, each the part's root mean square against the loudest.
    nonisolated static func read(_ url: URL, bars: Int) -> (duration: TimeInterval, levels: [Float])? {
        guard let file = try? AVAudioFile(forReading: readable(url)) else { return nil }
        let format = file.processingFormat
        let frames = AVAudioFrameCount(file.length)
        guard frames > 0, format.sampleRate > 0,
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames),
              (try? file.read(into: buffer)) != nil,
              let samples = buffer.floatChannelData?[0] else { return nil }
        let count = Int(buffer.frameLength)
        let per = max(count / bars, 1)
        var levels: [Float] = []
        for bar in 0..<bars {
            let start = bar * per
            guard start < count else {
                levels.append(0)
                continue
            }
            let end = min(start + per, count)
            var sum: Float = 0
            for index in start..<end { sum += samples[index] * samples[index] }
            levels.append((sum / Float(end - start)).squareRoot())
        }
        let loudest = levels.max() ?? 0
        let shaped = levels.map { loudest > 0 ? max(0.12, $0 / loudest) : 0.12 }
        return (Double(file.length) / format.sampleRate, shaped)
    }
}
