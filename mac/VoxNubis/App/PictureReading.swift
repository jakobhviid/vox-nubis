import CoreGraphics
import Foundation
import ImageIO
import VoxCore

/// The Mac's picture decoding for the core (`vox_core::pictures::PictureDecoder`, through the bridge's
/// `PictureReader`): a HEIC photo, which the core does not read, decoded by ImageIO, upright, at no more than the edge
/// a picture is sent with, so the core makes it a JPEG to send (Settings, General, Send Pictures Smaller).
final class PictureReading: PictureReader, @unchecked Sendable {
    func decode(bytes: Data, longestEdge: UInt32) -> DecodedPicture? {
        guard let source = CGImageSourceCreateWithData(bytes as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceShouldCacheImmediately: true,
                  kCGImageSourceThumbnailMaxPixelSize: Int(longestEdge),
              ] as CFDictionary) else { return nil }
        let width = image.width, height = image.height
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        // Core Graphics draws premultiplied: undone below where a pixel is not opaque.
        let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(data: buffer.baseAddress, width: width, height: height, bitsPerComponent: 8,
                                          bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard drawn else { return nil }
        for index in stride(from: 0, to: pixels.count, by: 4) where pixels[index + 3] < 255 && pixels[index + 3] > 0 {
            let alpha = Double(pixels[index + 3])
            for channel in 0..<3 {
                pixels[index + channel] = UInt8(min(255, (Double(pixels[index + channel]) * 255 / alpha).rounded()))
            }
        }
        return DecodedPicture(width: UInt32(width), height: UInt32(height), rgba: Data(pixels))
    }
}
