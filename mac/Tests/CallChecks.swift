// Calls (check.py, `calls`): the bridge's calls for them before signing in (no call to begin, none current, the call
// buttons and the call bar's words, voice processing wanted with Settings' default, the count needing a connection,
// the reactions at once and the controls over video by the core's rules, `-callPageSize`),
// and the audio's ring between the microphone, the call and the speakers (`CallAudio`'s `SampleRing`), which must keep
// samples in order across its end and drop what does not fit.

import Foundation
import VoxCore
import os

enum Log {}

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

final class NoKeeper: CredentialKeeper, @unchecked Sendable {
    func save(accountKey: String, credential: Credential) throws {}
    func load(accountKey: String) throws -> Credential? { nil }
    func delete(accountKey: String) throws {}
}

final class NoListener: AccountListener {
    func event(event: AccountEvent) {}
}

@main
struct CallChecks {
    static func main() async {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-call-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: NoListener(), keeper: NoKeeper())

        // Signed out: nothing to begin, nothing current, a call that cannot start.
        expect(account.beginCall(token: "abc", entry: .start) == nil, "no call begins signed out")
        expect(account.currentCall() == nil, "no call is current")
        expect(account.callButtons(token: "abc", canStart: true) == .start(enabled: true), "a conversation with no call offers Start")
        expect(account.callButtons(token: "abc", canStart: false) == .start(enabled: false), "Start is dimmed where the account may not")
        expect(!account.callReady(generation: 1), "a call never begun is not ready")
        account.hangUp(generation: 1)
        do {
            _ = try await account.callCount(token: "abc")
            expect(false, "the call bar's count needs a connection")
        } catch {}
        // Settings' default Noise Suppression is the system's: macOS's voice processing runs.
        expect(account.callWantsVoiceProcessing(), "voice processing is wanted by default")
        expect(callBarWords(people: nil) == "Call in progress", "the call bar before its count: \(callBarWords(people: nil))")
        expect(callBarWords(people: 1) == "Call in progress · 1 person", "one person: \(callBarWords(people: 1))")
        expect(callBarWords(people: 4) == "Call in progress · 4 people", "four people: \(callBarWords(people: 4))")
        // The recording's mark and what VoiceOver hears of it, the core's words.
        expect(recordingMark(recording: .starting) == RecordingMark(label: "Recording Soon", tooltip: "The recording of this call is starting", badge: true), "a recording starting: \(recordingMark(recording: .starting))")
        expect(recordingMark(recording: .failed).badge == false, "no dot once a recording failed")
        expect(recordingAnnouncement(before: .off, now: .on) == "This call is being recorded", "joining a recorded call is said")
        expect(recordingAnnouncement(before: .on, now: .off) == "The recording of this call stopped", "a recording's end is said")
        // Reactions at once, and the controls over video: the core's rules.
        expect(callReactionsAtOnce() == 12, "twelve reactions float at once: \(callReactionsAtOnce())")
        let free = CallControlsHeld(menuOpen: false, keyboardInside: false, screenReader: false, saying: false, pointerOn: false)
        expect(callControlsHide(video: true, held: free), "the controls hide over video")
        expect(!callControlsHide(video: false, held: free), "without video they stay")
        expect(!callControlsHide(video: true, held: CallControlsHeld(menuOpen: true, keyboardInside: false, screenReader: false, saying: false, pointerOn: false)), "a menu open holds them")
        expect(callControlsFloat(video: true, pages: false, stripBelow: false), "over video they float")
        expect(!callControlsFloat(video: true, pages: true, stripBelow: false), "not over the grid's pager")
        expect(!callControlsFloat(video: true, pages: false, stripBelow: true), "not over a strip under the stage")
        // A shared screen's zoom in its window of its own: the core's steps and words.
        expect(shareZoomStep(now: 0.8, fit: 0.8, zoom: nil, inwards: true) == 1.0, "in from the fit goes to 100%")
        expect(shareZoomStep(now: 1.0, fit: 0.8, zoom: 1.0, inwards: false) == nil, "out past the fit fits")
        expect(shareZoomLabel(zoom: nil) == "Fit" && shareZoomLabel(zoom: 1.5) == "150%", "the zoom's words: \(shareZoomLabel(zoom: 1.5))")
        expect(shareZoomMost() == 4, "the largest zoom: \(shareZoomMost())")
        // Signed out, no call moves with breakout rooms.
        expect(account.breakoutCallMove() == nil, "no call to move signed out")
        expect(LaunchArguments(["app", "-callPageSize", "4"]).callPageSize == 4, "-callPageSize reads")
        expect(LaunchArguments(["app", "-callPageSize", "0"]).callPageSize == nil, "a page of none is no page size")

        // The ring: in order across its end, and what does not fit is dropped.
        let ring = SampleRing(capacity: 1_000)
        var out = [Float](repeating: 0, count: 1_000)
        var next: Float = 0
        var expected: Float = 0
        var inOrder = true
        for round in 0..<50 {
            let chunk = (0..<CallAudio.frame).map { _ -> Float in next += 1; return next }
            let wrote = chunk.withUnsafeBufferPointer { ring.write($0) }
            expect(wrote == CallAudio.frame, "a frame fits while the reader keeps up")
            let read = out.withUnsafeMutableBufferPointer { ring.read(into: $0.baseAddress!, count: round.isMultiple(of: 2) ? 400 : 560) }
            for index in 0..<read {
                expected += 1
                if out[index] != expected { inOrder = false }
            }
        }
        expect(inOrder, "samples come out in the order they went in, across the ring's end")
        let full = SampleRing(capacity: 1_000)
        let big = [Float](repeating: 1, count: 1_500)
        expect(big.withUnsafeBufferPointer { full.write($0) } == 1_000 && full.count == 1_000, "what does not fit is dropped")
        expect(out.withUnsafeMutableBufferPointer { full.read(into: $0.baseAddress!, count: 2_000) } == 1_000 && full.count == 0, "a read takes no more than there is")
        expect(CallAudio.speakersQueued == 1_440, "the speakers' queue is kept at 30 ms")

        print(failures == 0 ? "calls: all checks passed" : "calls: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
