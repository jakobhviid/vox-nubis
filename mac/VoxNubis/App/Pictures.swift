import AppKit
import ImageIO
import SwiftUI
import VoxCore

/// Conversations' and the account's pictures (ARCHITECTURE.md, "The Mac's sidebar"): the server's bytes through the
/// bridge, decoded here by the platform. ImageIO decodes a photo straight to the size it is drawn at (its thumbnail
/// at the screen's pixels), so a 512-pixel picture never sits whole in memory for a 36-point row; AppKit draws Talk's
/// SVG pictures, which ImageIO does not read; an emoji picture is drawn as its emoji on its colour. Kept in memory
/// by the picture's version, the appearance and the size, for as long as the system leaves them.
@MainActor
final class Pictures {
    static let shared = Pictures()

    enum Drawn: @unchecked Sendable {
        case image(NSImage)
        case emoji(String, Color)
    }

    private let cache = NSCache<NSString, Box>()
    private var loading: [String: Task<Drawn?, Never>] = [:]

    private final class Box {
        let drawn: Drawn
        init(_ drawn: Drawn) { self.drawn = drawn }
    }

    func cached(_ key: String) -> Drawn? {
        cache.object(forKey: key as NSString)?.drawn
    }

    /// A conversation's picture at `points`, fetched once per version and appearance.
    func conversation(_ row: ConversationRow, dark: Bool, points: CGFloat, account: Account) async -> Drawn? {
        let key = "\(row.token):\(row.avatarVersion):\(dark):\(Int(points))"
        return await load(key, points: points) { try await account.picture(token: row.token, dark: dark) }
    }

    /// A conversation's picture by its token and picture version, where there is no row for it (an open conversation
    /// not joined yet).
    func conversation(token: String, version: String, dark: Bool, points: CGFloat, account: Account) async -> Drawn? {
        let key = "\(token):\(version):\(dark):\(Int(points))"
        return await load(key, points: points) { try await account.picture(token: token, dark: dark) }
    }

    /// The account's own picture.
    func own(dark: Bool, points: CGFloat, account: Account) async -> Drawn? {
        let key = "own:\(dark):\(Int(points))"
        return await load(key, points: points) { try await account.ownPicture(size: points > 32 ? 256 : 128, dark: dark) }
    }

    /// A person's picture in the timeline, by their user id.
    func person(_ userId: String, dark: Bool, points: CGFloat, conversation: Conversation) async -> Drawn? {
        let key = "user:\(userId):\(dark):\(Int(points))"
        return await load(key, points: points) { try await conversation.userPicture(userId: userId, size: points > 32 ? 128 : 64, dark: dark) }
    }

    /// A person's picture by their user id, where no timeline is at hand (the details' participants); kept with the
    /// timeline's.
    func user(_ userId: String, dark: Bool, points: CGFloat, account: Account) async -> Drawn? {
        let key = "user:\(userId):\(dark):\(Int(points))"
        return await load(key, points: points) { try await account.userPicture(userId: userId, size: points > 32 ? 128 : 64, dark: dark) }
    }

    /// A file's preview from the server (a picture in a bubble), or a link card's picture, at `points` wide.
    func preview(_ key: String, points: CGFloat, fetch: @escaping @MainActor () async throws -> Data) async -> NSImage? {
        let drawn = await load("preview:\(key):\(Int(points))", points: points) { .raster(bytes: try await fetch()) }
        if case .image(let image)? = drawn { return image }
        return nil
    }

    /// Forgets the account's own picture (signed out, or another account).
    func forgetAll() {
        cache.removeAllObjects()
    }

    private func load(_ key: String, points: CGFloat, fetch: @escaping @MainActor () async throws -> PictureData) async -> Drawn? {
        if let drawn = cached(key) { return drawn }
        if let task = loading[key] { return await task.value }
        let scale = NSScreen.main?.backingScaleFactor ?? 2
        let task = Task<Drawn?, Never> {
            guard let picture = try? await fetch() else { return nil }
            return Self.draw(picture, pixels: Int(points * scale))
        }
        loading[key] = task
        let drawn = await task.value
        loading[key] = nil
        if let drawn { cache.setObject(Box(drawn), forKey: key as NSString) }
        return drawn
    }

    nonisolated static func draw(_ picture: PictureData, pixels: Int) -> Drawn? {
        switch picture {
        case .raster(let bytes):
            // ImageIO's thumbnail: decoded at the size drawn, turned as the picture says.
            guard let source = CGImageSourceCreateWithData(bytes as CFData, nil) else { return nil }
            let options: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: max(pixels, 16),
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceShouldCacheImmediately: true,
            ]
            guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
            return .image(NSImage(cgImage: image, size: .zero))
        case .vector(let bytes):
            return NSImage(data: bytes).map(Drawn.image)
        case .emoji(let emoji, let colour):
            return .emoji(emoji, Color(hex: colour))
        }
    }
}

extension Color {
    /// A colour from six hex digits (`9141ac`).
    init(hex: String) {
        let value = UInt32(hex, radix: 16) ?? 0x808080
        self.init(red: Double((value >> 16) & 0xff) / 255, green: Double((value >> 8) & 0xff) / 255,
                  blue: Double(value & 0xff) / 255)
    }
}

/// A conversation's picture in a circle, with a one-to-one's status dot; the conversation's initials or kind until it
/// comes, or where it does not.
struct ConversationPicture: View {
    let row: ConversationRow
    var size: CGFloat = 36
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let dark = colorScheme == .dark
        PictureCircle(drawn: drawn, fallback: fallback, size: size)
            .overlay(alignment: .bottomTrailing) {
                if let status = row.otherStatus, let colour = statusDot(status: status) {
                    StatusDot(colour: colour, size: size * 0.3)
                }
            }
            .task(id: "\(row.token):\(row.avatarVersion):\(dark)") {
                drawn = Pictures.shared.cached("\(row.token):\(row.avatarVersion):\(dark):\(Int(size))")
                guard drawn == nil else { return }
                drawn = await Pictures.shared.conversation(row, dark: dark, points: size, account: AppModel.shared.account.account)
            }
            .accessibilityHidden(true)
    }

    private var fallback: PictureCircle.Fallback {
        switch row.kind {
        case .oneToOne, .formerOneToOne: .initials(row.name)
        case .noteToSelf: .symbol("note.text")
        case .changelog: .symbol("sparkles")
        default: .symbol("person.2.fill")
        }
    }
}

/// A picture drawn in a circle, or its fallback.
struct PictureCircle: View {
    enum Fallback {
        case initials(String)
        case symbol(String)
    }

    let drawn: Pictures.Drawn?
    let fallback: Fallback
    let size: CGFloat

    var body: some View {
        Group {
            switch drawn {
            case .image(let image)?:
                Image(nsImage: image).resizable().interpolation(.high).aspectRatio(contentMode: .fill)
            case .emoji(let emoji, let colour)?:
                colour.overlay { Text(emoji).font(.system(size: size * 0.5)) }
            case nil:
                Color.secondary.opacity(0.35).overlay {
                    switch fallback {
                    case .initials(let name):
                        Text(Self.initials(name)).font(.system(size: size * 0.38, weight: .semibold)).foregroundStyle(.white)
                    case .symbol(let symbol):
                        Image(systemName: symbol).font(.system(size: size * 0.4)).foregroundStyle(.white)
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
    }

    static func initials(_ name: String) -> String {
        let letters = name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined()
        return letters.isEmpty ? "?" : letters.uppercased()
    }
}

/// A status as a dot, in the core's colour role (`vox_core::statuses`, through `statusDot` and `ownStatusDot`): green
/// online, yellow away, orange busy, red do not disturb, grey for one's own invisible status, in the system's colours.
struct StatusDot: View {
    let colour: StatusColour
    let size: CGFloat

    var body: some View {
        Circle().fill(fill)
            .frame(width: size, height: size)
            .overlay(Circle().stroke(Color(nsColor: .windowBackgroundColor), lineWidth: max(size * 0.18, 1.5)))
    }

    private var fill: Color {
        switch colour {
        case .online: Color(nsColor: .systemGreen)
        case .away: Color(nsColor: .systemYellow)
        case .busy: Color(nsColor: .systemOrange)
        case .doNotDisturb: Color(nsColor: .systemRed)
        case .invisible: Color(nsColor: .systemGray)
        }
    }
}

extension Status {
    /// The status in words, the core's (`statusWords`), as the header, the account's foot and VoiceOver say it.
    var words: String { statusWords(status: self) }
}
