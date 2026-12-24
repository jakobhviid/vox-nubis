import CoreMedia
import CoreVideo
import Foundation
import VideoToolbox
import VoxCore

/// The Mac's video encoders and decoders for the bridge (ARCHITECTURE.md, "Video on the Mac"): VideoToolbox's H.264,
/// on the media engine where the Mac has one, else in software. The bridge probes them once at launch, as Linux's probe
/// tries GStreamer's elements, and a call sends H.264 only where it is encoded in hardware (`CodecPlan`); VP8 and VP9
/// are libvpx's, in the bridge. Pictures cross as I420 both ways (`PixelBuffers`).
final class MacVideo: PlatformVideo {
    func encoders() -> [VideoKind] { [.h264] }
    func decoders() -> [VideoKind] { [.h264] }

    func makeEncoder(codec: VideoKind, width: UInt32, height: UInt32, bitrateKbps: UInt32, fps: UInt32, hardware: Bool) -> (any PlatformEncoder)? {
        guard codec == .h264 else { return nil }
        return ToolboxEncoder(width: Int32(width), height: Int32(height), kbps: Int(bitrateKbps), fps: Int32(max(1, fps)), hardware: hardware)
    }

    func makeDecoder(codec: VideoKind, hardware: Bool) -> (any PlatformDecoder)? {
        guard codec == .h264 else { return nil }
        // Asked for on the media engine where the Mac has none: no such rung.
        if hardware && !VTIsHardwareDecodeSupported(kCMVideoCodecType_H264) { return nil }
        return ToolboxDecoder(hardware: hardware)
    }
}

/// What a VideoToolbox callback gives, gathered while the call that asked waits for it.
private final class Gathered<Value>: @unchecked Sendable {
    var values: [Value] = []
    var status: OSStatus = noErr
}

/// An H.264 encoder for calls: real time, constant bit rate, the constrained baseline profile, no frames reordered or
/// held back, a keyframe at least every two seconds. Each picture is encoded and waited for (`CompleteFrames`), so a
/// frame comes out of the call that put it in.
final class ToolboxEncoder: PlatformEncoder, @unchecked Sendable {
    private let session: VTCompressionSession
    private let width: Int32
    private let height: Int32
    private let fps: Int32
    private let onEngine: Bool
    private let lock = NSLock()
    private var index: Int64 = 0

    init?(width: Int32, height: Int32, kbps: Int, fps: Int32, hardware: Bool) {
        var specification: [CFString: Any] = [kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: hardware]
        if hardware { specification[kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder] = true }
        let source: [CFString: Any] = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                                       kCVPixelBufferWidthKey: width, kCVPixelBufferHeightKey: height,
                                       kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary]
        var made: VTCompressionSession?
        let status = VTCompressionSessionCreate(allocator: nil, width: width, height: height, codecType: kCMVideoCodecType_H264,
                                                encoderSpecification: specification as CFDictionary,
                                                imageBufferAttributes: source as CFDictionary, compressedDataAllocator: nil,
                                                outputCallback: nil, refcon: nil, compressionSessionOut: &made)
        guard status == noErr, let made else { return nil }
        let properties: [CFString: Any] = [
            kVTCompressionPropertyKey_RealTime: true,
            kVTCompressionPropertyKey_ProfileLevel: kVTProfileLevel_H264_ConstrainedBaseline_AutoLevel,
            kVTCompressionPropertyKey_AllowFrameReordering: false,
            kVTCompressionPropertyKey_AverageBitRate: kbps * 1000,
            kVTCompressionPropertyKey_ExpectedFrameRate: fps,
            kVTCompressionPropertyKey_MaxKeyFrameInterval: fps * 2,
            kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration: 2,
        ]
        for (key, value) in properties where VTSessionSetProperty(made, key: key, value: value as CFTypeRef) != noErr {
            // The constrained baseline profile is a must (Talk's clients ask for it); the rest are wishes.
            if key == kVTCompressionPropertyKey_ProfileLevel {
                VTCompressionSessionInvalidate(made)
                return nil
            }
        }
        VTCompressionSessionPrepareToEncodeFrames(made)
        session = made
        self.width = width
        self.height = height
        self.fps = fps
        onEngine = sessionFlag(made, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder) ?? false
    }

    deinit {
        VTCompressionSessionInvalidate(session)
    }

    func name() -> String { "VideoToolbox" }
    func hardware() -> Bool { onEngine }

    func encode(picture: VideoPicture, keyframe: Bool) throws -> [EncodedSample] {
        lock.lock()
        defer { lock.unlock() }
        guard picture.width == UInt32(width), picture.height == UInt32(height) else {
            throw VideoFailure.Failed(reason: "a picture of \(picture.width)x\(picture.height) for an encoder of \(width)x\(height)")
        }
        guard let buffer = PixelBuffers.nv12(picture, pool: VTCompressionSessionGetPixelBufferPool(session)) else {
            throw VideoFailure.Failed(reason: "no pixel buffer")
        }
        let time = CMTime(value: index, timescale: fps)
        index += 1
        let gathered = Gathered<EncodedSample>()
        let options = keyframe ? [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary : nil
        let status = VTCompressionSessionEncodeFrame(session, imageBuffer: buffer, presentationTimeStamp: time,
                                                     duration: CMTime(value: 1, timescale: fps), frameProperties: options,
                                                     infoFlagsOut: nil) { status, _, sample in
            guard status == noErr else {
                gathered.status = status
                return
            }
            if let sample, let encoded = Self.encoded(sample) { gathered.values.append(encoded) }
        }
        guard status == noErr else { throw VideoFailure.Failed(reason: "VTCompressionSessionEncodeFrame \(status)") }
        VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: time)
        guard gathered.status == noErr else { throw VideoFailure.Failed(reason: "the encoder answered \(gathered.status)") }
        return gathered.values
    }

    func setBitrate(kbps: UInt32) -> Bool {
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: NSNumber(value: Int(kbps) * 1000)) == noErr
    }

    /// An encoded sample as the bridge takes it: AVCC, a keyframe's parameter sets beside it.
    private static func encoded(_ sample: CMSampleBuffer) -> EncodedSample? {
        guard let block = CMSampleBufferGetDataBuffer(sample) else { return nil }
        let length = CMBlockBufferGetDataLength(block)
        var data = Data(count: length)
        let copied = data.withUnsafeMutableBytes { bytes in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: bytes.baseAddress!)
        }
        guard copied == noErr else { return nil }
        var keyframe = true
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[CFString: Any]],
           let first = attachments.first {
            keyframe = !((first[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false)
        }
        var sets: [Data] = []
        if keyframe, let format = CMSampleBufferGetFormatDescription(sample) {
            var count = 0
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format, parameterSetIndex: 0, parameterSetPointerOut: nil,
                                                               parameterSetSizeOut: nil, parameterSetCountOut: &count,
                                                               nalUnitHeaderLengthOut: nil)
            for index in 0..<count {
                var pointer: UnsafePointer<UInt8>?
                var size = 0
                if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format, parameterSetIndex: index, parameterSetPointerOut: &pointer,
                                                                      parameterSetSizeOut: &size, parameterSetCountOut: nil,
                                                                      nalUnitHeaderLengthOut: nil) == noErr, let pointer {
                    sets.append(Data(bytes: pointer, count: size))
                }
            }
        }
        return EncodedSample(data: data, keyframe: keyframe, parameterSets: sets)
    }
}

/// An H.264 decoder: the stream's format from its parameter sets (made again when they change), each frame decoded
/// synchronously to NV12 and handed back as I420.
final class ToolboxDecoder: PlatformDecoder, @unchecked Sendable {
    private let wantsEngine: Bool
    private let lock = NSLock()
    private var session: VTDecompressionSession?
    private var format: CMVideoFormatDescription?
    private var sets: [Data] = []
    private var onEngine: Bool

    init(hardware: Bool) {
        wantsEngine = hardware
        onEngine = hardware
    }

    deinit {
        if let session { VTDecompressionSessionInvalidate(session) }
    }

    func name() -> String { "VideoToolbox" }
    func hardware() -> Bool { onEngine }

    func decode(sample: Data, parameterSets: [Data]) throws -> [VideoPicture] {
        lock.lock()
        defer { lock.unlock() }
        if !parameterSets.isEmpty && parameterSets != sets { try remake(parameterSets) }
        guard let session, let format else { throw VideoFailure.Failed(reason: "no parameter sets yet") }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: sample.count, blockAllocator: nil,
                                                 customBlockSource: nil, offsetToData: 0, dataLength: sample.count, flags: 0,
                                                 blockBufferOut: &block) == noErr, let block else {
            throw VideoFailure.Failed(reason: "no block buffer")
        }
        _ = sample.withUnsafeBytes { bytes in
            CMBlockBufferReplaceDataBytes(with: bytes.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: sample.count)
        }
        var buffer: CMSampleBuffer?
        var size = sample.count
        guard CMSampleBufferCreateReady(allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: 1,
                                        sampleTimingEntryCount: 0, sampleTimingArray: nil, sampleSizeEntryCount: 1,
                                        sampleSizeArray: &size, sampleBufferOut: &buffer) == noErr, let buffer else {
            throw VideoFailure.Failed(reason: "no sample buffer")
        }
        let gathered = Gathered<VideoPicture>()
        let status = VTDecompressionSessionDecodeFrame(session, sampleBuffer: buffer, flags: [], infoFlagsOut: nil) { status, _, image, _, _ in
            guard status == noErr else {
                gathered.status = status
                return
            }
            if let image, let picture = PixelBuffers.i420(image) { gathered.values.append(picture) }
        }
        VTDecompressionSessionWaitForAsynchronousFrames(session)
        guard status == noErr, gathered.status == noErr else {
            throw VideoFailure.Failed(reason: "the decoder answered \(status == noErr ? gathered.status : status)")
        }
        return gathered.values
    }

    private func remake(_ parameterSets: [Data]) throws {
        if let session { VTDecompressionSessionInvalidate(session) }
        session = nil
        format = nil
        let pointers = parameterSets.map { set in
            let pointer = UnsafeMutablePointer<UInt8>.allocate(capacity: set.count)
            set.copyBytes(to: pointer, count: set.count)
            return UnsafePointer(pointer)
        }
        defer { pointers.forEach { UnsafeMutablePointer(mutating: $0).deallocate() } }
        var made: CMFormatDescription?
        let sizes = parameterSets.map(\.count)
        guard CMVideoFormatDescriptionCreateFromH264ParameterSets(allocator: nil, parameterSetCount: pointers.count,
                                                                  parameterSetPointers: pointers, parameterSetSizes: sizes,
                                                                  nalUnitHeaderLength: 4, formatDescriptionOut: &made) == noErr, let made else {
            throw VideoFailure.Failed(reason: "parameter sets VideoToolbox does not take")
        }
        let specification: [CFString: Any] = wantsEngine
            ? [kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: true]
            : [kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: false]
        let destination: [CFString: Any] = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange]
        var decompression: VTDecompressionSession?
        let status = VTDecompressionSessionCreate(allocator: nil, formatDescription: made, decoderSpecification: specification as CFDictionary,
                                                  imageBufferAttributes: destination as CFDictionary, outputCallback: nil,
                                                  decompressionSessionOut: &decompression)
        guard status == noErr, let decompression else { throw VideoFailure.Failed(reason: "VTDecompressionSessionCreate \(status)") }
        onEngine = sessionFlag(decompression, kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder) ?? wantsEngine
        session = decompression
        format = made
        sets = parameterSets
    }
}

/// A session's Boolean property: VideoToolbox copies it out retained, and the variable owns it.
private func sessionFlag(_ session: VTSession, _ key: CFString) -> Bool? {
    var value: CFBoolean?
    let status = withUnsafeMutablePointer(to: &value) { VTSessionCopyProperty(session, key: key, allocator: nil, valueOut: $0) }
    guard status == noErr, let value else { return nil }
    return CFBooleanGetValue(value)
}

/// Pictures between the bridge's I420 and Core Video's NV12 (`420v`, BT.601 limited range, as VP8's colours are).
enum PixelBuffers {
    /// An I420 picture as an NV12 pixel buffer, from `pool` where given, tagged BT.601 so it is drawn in its colours.
    static func nv12(_ picture: VideoPicture, pool: CVPixelBufferPool? = nil) -> CVPixelBuffer? {
        let width = Int(picture.width)
        let height = Int(picture.height)
        guard width > 0, height > 0, picture.data.count >= width * height * 3 / 2 else { return nil }
        var made: CVPixelBuffer?
        if let pool {
            CVPixelBufferPoolCreatePixelBuffer(nil, pool, &made)
        } else {
            let attributes: [CFString: Any] = [kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary]
            CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, attributes as CFDictionary, &made)
        }
        guard let buffer = made, CVPixelBufferGetWidth(buffer) == width, CVPixelBufferGetHeight(buffer) == height else { return nil }
        CVPixelBufferLockBaseAddress(buffer, [])
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        guard let luma = CVPixelBufferGetBaseAddressOfPlane(buffer, 0)?.assumingMemoryBound(to: UInt8.self),
              let chroma = CVPixelBufferGetBaseAddressOfPlane(buffer, 1)?.assumingMemoryBound(to: UInt8.self) else { return nil }
        let lumaStride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
        let chromaStride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        picture.data.withUnsafeBytes { raw in
            let source = raw.bindMemory(to: UInt8.self).baseAddress!
            for row in 0..<height {
                (luma + row * lumaStride).update(from: source + row * width, count: width)
            }
            let half = width / 2
            let u = source + width * height
            let v = u + half * (height / 2)
            for row in 0..<height / 2 {
                let line = chroma + row * chromaStride
                let uRow = u + row * half
                let vRow = v + row * half
                for column in 0..<half {
                    line[column * 2] = uRow[column]
                    line[column * 2 + 1] = vRow[column]
                }
            }
        }
        tagBT601(buffer)
        return buffer
    }

    /// A pixel buffer (NV12, video or full range) as I420, its size made even; nil for another format.
    static func i420(_ buffer: CVPixelBuffer) -> VideoPicture? {
        let format = CVPixelBufferGetPixelFormatType(buffer)
        guard format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange || format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange else { return nil }
        let width = CVPixelBufferGetWidth(buffer) & ~1
        let height = CVPixelBufferGetHeight(buffer) & ~1
        guard width > 0, height > 0 else { return nil }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let luma = CVPixelBufferGetBaseAddressOfPlane(buffer, 0)?.assumingMemoryBound(to: UInt8.self),
              let chroma = CVPixelBufferGetBaseAddressOfPlane(buffer, 1)?.assumingMemoryBound(to: UInt8.self) else { return nil }
        let lumaStride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
        let chromaStride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        let half = width / 2
        var data = Data(count: width * height * 3 / 2)
        data.withUnsafeMutableBytes { raw in
            let out = raw.bindMemory(to: UInt8.self).baseAddress!
            for row in 0..<height {
                (out + row * width).update(from: luma + row * lumaStride, count: width)
            }
            let u = out + width * height
            let v = u + half * (height / 2)
            for row in 0..<height / 2 {
                let line = chroma + row * chromaStride
                for column in 0..<half {
                    u[row * half + column] = line[column * 2]
                    v[row * half + column] = line[column * 2 + 1]
                }
            }
            // Full range (a camera's `420f`) to the video range the call's codecs carry.
            if format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange {
                for index in 0..<width * height { out[index] = UInt8(16 + (Int(out[index]) * 219 + 127) / 255) }
                for index in width * height..<width * height * 3 / 2 { out[index] = UInt8(16 + (Int(out[index]) * 224 + 127) / 255) }
            }
        }
        return VideoPicture(width: UInt32(width), height: UInt32(height), data: data)
    }

    /// BT.601's matrix with BT.709's primaries and transfer, the colours the call's pictures are in (VP8's, RFC 6386),
    /// as Linux's window tags them.
    static func tagBT601(_ buffer: CVPixelBuffer) {
        CVBufferSetAttachment(buffer, kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_601_4, .shouldPropagate)
        CVBufferSetAttachment(buffer, kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2, .shouldPropagate)
        CVBufferSetAttachment(buffer, kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2, .shouldPropagate)
    }
}
