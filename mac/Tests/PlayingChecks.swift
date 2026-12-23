// The player's resource loader (check.py, `playing`): an MP4 container written here (AAC in an .m4a) is opened by
// AVFoundation through `FileLoader` on its `vox-file:` scheme from a source in memory, each piece asked by offset and
// length, as the bridge's ranged reads answer it in the app; a read AVFoundation no longer needs stops; and the core's
// words for a file that does not play.

import AVFoundation
import Foundation
import VoxCore

/// The app's log enum, which FileLoader extends (VoxNubisApp.swift is not part of this check).
enum Log {}

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

/// A file in memory, read by offset and length, every read noted.
final class MemorySource: RangeReading, @unchecked Sendable {
    let bytes: Data
    private let lock = NSLock()
    private var reads: [(UInt64, Int)] = []
    init(_ bytes: Data) { self.bytes = bytes }
    func length() -> UInt64 { UInt64(bytes.count) }
    func read(offset: UInt64, length: UInt64, cancel: Cancel) async throws -> Data {
        let start = Int(min(offset, UInt64(bytes.count)))
        let end = Int(min(offset + length, UInt64(bytes.count)))
        let piece = bytes.subdata(in: start..<end)
        lock.withLock { reads.append((offset, piece.count)) }
        return piece
    }
    var noted: [(UInt64, Int)] { lock.withLock { reads } }
}

/// A source whose reads wait until they are stopped.
final class StallingSource: RangeReading, @unchecked Sendable {
    private let lock = NSLock()
    private var started = 0
    private var stopped = 0
    func length() -> UInt64 { 10_000_000 }
    func read(offset: UInt64, length: UInt64, cancel: Cancel) async throws -> Data {
        lock.withLock { started += 1 }
        do {
            try await Task.sleep(for: .seconds(60))
        } catch {
            lock.withLock { stopped += 1 }
            throw error
        }
        return Data()
    }
    var counts: (started: Int, stopped: Int) { lock.withLock { (started, stopped) } }
}

/// One second of a tone as AAC in an MP4 container (an .m4a), as AVFoundation writes it.
func writeSound(to url: URL) throws {
    try? FileManager.default.removeItem(at: url)
    let settings: [String: Any] = [AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 44_100, AVNumberOfChannelsKey: 1]
    let file = try AVAudioFile(forWriting: url, settings: settings, commonFormat: .pcmFormatFloat32, interleaved: false)
    guard let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 44_100), let samples = buffer.floatChannelData?[0] else {
        throw CocoaError(.fileWriteUnknown)
    }
    buffer.frameLength = 44_100
    for index in 0..<44_100 { samples[index] = 0.3 * sinf(Float(index) * 2 * .pi * 440 / 44_100) }
    try file.write(from: buffer)
}

@main
struct PlayingChecks {
    static func main() async {
        // The address carries the file's id and nothing of the server.
        let url = FileLoader.url(fileID: "4711")
        expect(url.absoluteString == "vox-file://4711", "the asset's address is the scheme and the id: \(url)")
        expect(FileLoader.uti(contentType: "video/mp4", name: "a.mp4") == "public.mpeg-4", "an MP4's type")
        expect(FileLoader.uti(contentType: "application/octet-stream", name: "Clip.MOV") == "com.apple.quicktime-movie",
               "bytes alone: the type from the name")
        expect(FileLoader.uti(contentType: "audio/mpeg", name: "song.mp3") == "public.mp3", "an MP3's type")

        // The core's words, as the player shows them.
        let webm = playWords(problem: .unsupportedContainer)
        expect(webm.title == "Cannot Play" && webm.text.contains("another app"), "WebM's words: \(webm)")
        expect(playsElsewhereWords() == "Opens in another app", "the card's words: \(playsElsewhereWords())")

        // An MP4 container (an .m4a) opened through the loader, piece by piece.
        let sound = FileManager.default.temporaryDirectory.appending(path: "vox-playing-check.m4a")
        do {
            try writeSound(to: sound)
            let source = MemorySource(try Data(contentsOf: sound))
            let type = FileLoader.uti(contentType: "audio/mp4", name: "check.m4a")
            expect(type == "public.mpeg-4-audio", "an M4A's type: \(type)")
            let loader = FileLoader(source: source, contentType: type)
            let asset = loader.asset(fileID: "1")
            let (duration, tracks, playable) = try await asset.load(.duration, .tracks, .isPlayable)
            expect(abs(duration.seconds - 1) < 0.1, "the sound's length through the loader: \(duration.seconds) s")
            expect(tracks.count == 1 && playable, "its one track, playable: \(tracks.count), \(playable)")
            let reads = source.noted
            expect(!reads.isEmpty, "AVFoundation read through the loader")
            expect(reads.allSatisfy { $0.0 + UInt64($0.1) <= source.length() && $0.1 <= Int(FileLoader.piece) },
                   "each read within the file and at most a piece: \(reads)")
        } catch {
            expect(false, "the sound opens through the loader: \(error)")
        }
        try? FileManager.default.removeItem(at: sound)

        // A read AVFoundation still waits on stops when the player closes.
        let stalling = StallingSource()
        let stalled = FileLoader(source: stalling, contentType: "public.mpeg-4")
        let waiting = stalled.asset(fileID: "2")
        let loading = Task { _ = try? await waiting.load(.duration) }
        for _ in 0..<200 where stalling.counts.started == 0 { try? await Task.sleep(for: .milliseconds(10)) }
        expect(stalling.counts.started > 0, "a read started")
        stalled.cancelAll()
        for _ in 0..<200 where stalling.counts.stopped < stalling.counts.started { try? await Task.sleep(for: .milliseconds(10)) }
        expect(stalling.counts.stopped == stalling.counts.started, "every read stopped as the player closed: \(stalling.counts)")
        loading.cancel()

        if failures > 0 {
            print("\(failures) failed")
            exit(1)
        }
        print("playing: all passed")
    }
}
