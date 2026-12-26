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

    /// The conversation's picture in its circle, as the sidebar draws it in light mode (or `dark`; its initials or kind
    /// where it has none), as PNG at twice `points`: for what macOS or the share extension shows (Spotlight,
    /// ShareInbox).
    func png(_ row: ConversationRow, points: CGFloat, dark: Bool = false) async -> Data? {
        let drawn = await conversation(row, dark: dark, points: points, account: AppModel.shared.account.account)
        let renderer = ImageRenderer(content: PictureCircle(drawn: drawn, fallback: ConversationPicture.fallback(row), size: points))
        renderer.scale = 2
        guard let image = renderer.cgImage else { return nil }
        return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    }

    /// Forgets every picture drawn, on a sign-out: the next account's conversations and own picture are its own.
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

/// A conversation's picture in a circle, with a one-to-one's presence dot (none on a group's); the conversation's
/// initials or kind until it comes, or where it does not.
struct ConversationPicture: View {
    let row: ConversationRow
    var size: CGFloat = 36
    /// The dot's share of the picture: larger on the favourites, where it carries its mark.
    var dotShare: CGFloat = 0.3
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let dark = colorScheme == .dark
        PictureCircle(drawn: drawn, fallback: fallback, size: size)
            .presence(row.presence, size: size * dotShare)
            .task(id: "\(row.token):\(row.avatarVersion):\(dark):\(Int(size))") {
                drawn = Pictures.shared.cached("\(row.token):\(row.avatarVersion):\(dark):\(Int(size))")
                guard drawn == nil else { return }
                drawn = await Pictures.shared.conversation(row, dark: dark, points: size, account: AppModel.shared.account.account)
            }
            .accessibilityHidden(true)
    }

    private var fallback: PictureCircle.Fallback { Self.fallback(row) }

    /// What a conversation without a picture shows: a one-to-one's initials, else its kind's symbol.
    static func fallback(_ row: ConversationRow) -> PictureCircle.Fallback {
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

/// Presence as a dot, in the core's palette and marks (`vox_core::statuses`, through `statusLook`), the same as
/// Linux's: green online, yellow away, red busy (Talk's status in a call too), red with a white bar do not disturb,
/// grey one's own invisible. From 14 points it carries a mark for those who do not tell the colours apart (a check, a
/// clock, a handset, the bar); smaller, only the bar.
struct StatusDot: View {
    let colour: StatusColour
    let size: CGFloat
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let look = statusLook(colour: colour, dark: colorScheme == .dark, size: Double(size))
        let glyph = Color(hex: look.glyph)
        Circle().fill(Color(hex: look.fill))
            .frame(width: size, height: size)
            .overlay {
                switch look.mark {
                case .bar?:
                    Capsule().fill(glyph).frame(width: size * 0.58, height: max(size * 0.17, 1.5))
                case .check?:
                    Image(systemName: "checkmark").font(.system(size: size * 0.52, weight: .heavy)).foregroundStyle(glyph)
                case .clock?:
                    Image(systemName: "clock").font(.system(size: size * 0.6, weight: .bold)).foregroundStyle(glyph)
                case .handset?:
                    Image(systemName: "phone.fill").font(.system(size: size * 0.5, weight: .bold)).foregroundStyle(glyph)
                case nil:
                    EmptyView()
                }
            }
            .accessibilityHidden(true)
    }
}

/// A presence dot at a picture's lower trailing corner, ringed by cutting the picture away around it, so the ring is
/// whatever lies behind (the sidebar's material, a chosen row's fill), as Linux rings it in the background's colour.
struct PresenceDot: ViewModifier {
    let colour: StatusColour?
    let size: CGFloat

    @ViewBuilder func body(content: Content) -> some View {
        if let colour {
            let ring = max(size * 0.18, 1.5)
            content
                .mask {
                    ZStack(alignment: .bottomTrailing) {
                        Rectangle()
                        Circle().frame(width: size + ring * 2, height: size + ring * 2)
                            .offset(x: ring, y: ring)
                            .blendMode(.destinationOut)
                    }
                    .compositingGroup()
                }
                .overlay(alignment: .bottomTrailing) { StatusDot(colour: colour, size: size) }
        } else {
            content
        }
    }
}

extension View {
    /// The presence dot (`PresenceDot`); none for `nil`.
    func presence(_ colour: StatusColour?, size: CGFloat) -> some View {
        modifier(PresenceDot(colour: colour, size: size))
    }
}

extension Status {
    /// The status in words, the core's (`statusWords`), as the header, the account's foot and VoiceOver say it.
    var words: String { statusWords(status: self) }
}
