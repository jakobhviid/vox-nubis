// Video (check.py, `video`): the bridge's test picture; pictures between I420 and NV12 and back unchanged; H.264
// through VideoToolbox, a few test pictures encoded and decoded again at their size, with the parameter sets on the
// keyframe; the probe run through `setPlatformVideo`, its lines naming H.264; the sharing title.

import CoreVideo
import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct VideoChecks {
    static func main() async {
        let picture = testPicture(width: 320, height: 240, index: 3)
        expect(picture.width == 320 && picture.height == 240, "the test picture has the size asked: \(picture.width)x\(picture.height)")
        expect(picture.data.count == 320 * 240 * 3 / 2, "the test picture is I420: \(picture.data.count) bytes")

        // I420 to NV12 and back: the same picture.
        if let buffer = PixelBuffers.nv12(picture), let back = PixelBuffers.i420(buffer) {
            expect(CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, "the pixel buffer is 420v")
            expect(back.width == 320 && back.height == 240, "the picture keeps its size: \(back.width)x\(back.height)")
            let largest = zip(picture.data, back.data).map { abs(Int($0) - Int($1)) }.max() ?? 255
            expect(back.data.count == picture.data.count && largest <= 1, "the picture comes back unchanged (largest difference \(largest))")
        } else {
            expect(false, "the picture goes to NV12 and back")
        }

        // H.264 through VideoToolbox, each rung said: software, and the media engine where the Mac has one.
        let video = MacVideo()
        for hardware in [false, true] {
            let encoder = video.makeEncoder(codec: .h264, width: 320, height: 240, bitrateKbps: 400, fps: 15, hardware: hardware)
            let decoder = video.makeDecoder(codec: .h264, hardware: hardware)
            print("video: H.264 \(hardware ? "on the media engine" : "in software"): encoder \(encoder != nil), decoder \(decoder != nil)")
        }
        let encoder = video.makeEncoder(codec: .h264, width: 320, height: 240, bitrateKbps: 400, fps: 15, hardware: false)
            ?? video.makeEncoder(codec: .h264, width: 320, height: 240, bitrateKbps: 400, fps: 15, hardware: true)
        let decoder = video.makeDecoder(codec: .h264, hardware: false) ?? video.makeDecoder(codec: .h264, hardware: true)
        if let encoder, let decoder {
            var decoded: [VideoPicture] = []
            var sets: [Data] = []
            do {
                for index in 0..<10 {
                    let samples = try encoder.encode(picture: testPicture(width: 320, height: 240, index: UInt32(index)), keyframe: index == 0)
                    for sample in samples {
                        if sample.keyframe { sets = sample.parameterSets }
                        decoded += try decoder.decode(sample: sample.data, parameterSets: sample.parameterSets)
                    }
                }
            } catch {
                expect(false, "H.264 encodes and decodes: \(error)")
            }
            expect(sets.count >= 2, "the keyframe carries its SPS and PPS: \(sets.count)")
            expect(decoded.count >= 8, "most pictures come back: \(decoded.count) of 10")
            expect(decoded.allSatisfy { $0.width == 320 && $0.height == 240 }, "the decoded pictures have the encoded size")
            print("video: H.264 through \(encoder.name()), hardware \(encoder.hardware()); decoded \(decoded.count)")
        } else {
            expect(false, "VideoToolbox makes an H.264 encoder and decoder")
        }
        expect(video.makeEncoder(codec: .vp8, width: 320, height: 240, bitrateKbps: 400, fps: 15, hardware: false) == nil, "VP8 is libvpx's, not VideoToolbox's")

        // The probe, once, on the bridge's thread.
        setPlatformVideo(video: video)
        var lines: [String] = []
        for _ in 0..<300 where lines.isEmpty {
            try? await Task.sleep(for: .milliseconds(100))
            lines = videoProbeLines()
        }
        for line in lines { print(line) }
        expect(lines.contains { $0.contains("H.264") }, "the probe's lines name H.264")

        expect(sharingTitle(wholeScreen: true, app: nil) == "Sharing Your Screen", "a whole screen: \(sharingTitle(wholeScreen: true, app: nil))")
        expect(sharingTitle(wholeScreen: false, app: "Keynote") == "Sharing Keynote", "an app's window: \(sharingTitle(wholeScreen: false, app: "Keynote"))")
        expect(sharingTitle(wholeScreen: false, app: nil) == "Sharing a Window", "a window: \(sharingTitle(wholeScreen: false, app: nil))")

        print(failures == 0 ? "video: all checks passed" : "video: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
