import SwiftUI
import VoxCore

/// How the sidebar shows that a conversation has unread messages (docs/mac-design.md, "The sidebar"; DESIGN.md,
/// "Presence and unread"), kept in this one file so the row and the favourites grid draw it alike. As Messages and
/// Mail mark it: a dot in the row's leading gutter, or at a favourite's picture's upper leading edge, cut into the
/// picture as the presence dot is. Filled in the accent colour (blue by default) while the messages alert the person
/// (the core's `sidebar::Capsule` rule), a hollow grey ring otherwise, so the two differ by shape and not by colour
/// alone; "@" in its place when one was mentioned. No count in rows, as Messages shows none: the row's tooltip says it,
/// VoiceOver hears it in the row's words (`row_label`, so the mark is hidden to it), and the Dock's badge counts the
/// conversations that need the person. Presence is the dot at a picture's lower trailing edge; this one never is.
struct UnreadMark: View {
    enum Place {
        /// In the row's leading gutter, beside the picture.
        case gutter
        /// At a favourite's picture's upper leading edge.
        case picture
    }

    let row: ConversationRow
    let place: Place
    /// A favourite's picture's size over the smallest's, which the mark grows with.
    var scale: CGFloat = 1
    var selected = false

    @Environment(\.backgroundProminence) private var prominence

    /// The gutter's width, kept on every row so the pictures line up whether a row is unread or not.
    static let gutterWidth: CGFloat = 14
    /// The mark's size on a favourite's picture, and the ring cut around it.
    static let pictureMark: CGFloat = 14
    static let pictureRing: CGFloat = 2

    static func isUnread(_ row: ConversationRow) -> Bool { !row.capsule.isEmpty }

    /// The row's tooltip while unread: the count the row does not show.
    static func help(_ row: ConversationRow) -> String {
        guard isUnread(row) else { return "" }
        let count = tr(one: "{count} unread message", other: "{count} unread messages", count: Int(row.unread),
                       comment: "A conversation's tooltip in the sidebar while it has unread messages.")
        return row.mentioned ? tr("{words}, mentioned", ["words": count], comment: "A conversation's tooltip in the sidebar when one was mentioned. {words} is 4 unread messages.") : count
    }

    /// White only on a highlighted selection; an inactive selection is drawn light, where white would vanish.
    private var onHighlight: Bool { selected && prominence == .increased }
    private var alertColour: Color { onHighlight ? .white : .accentColor }
    private var quietColour: Color { onHighlight ? .white : Color(nsColor: .systemGray) }

    var body: some View {
        if Self.isUnread(row) {
            switch place {
            case .gutter:
                if row.mentioned {
                    Text("@").font(.system(size: 12, weight: .bold))
                        .foregroundStyle(row.badgeAccent ? alertColour : quietColour)
                } else if row.badgeAccent {
                    Circle().fill(alertColour).frame(width: 9, height: 9)
                } else {
                    Circle().strokeBorder(quietColour, lineWidth: 1.5).frame(width: 9, height: 9)
                }
            case .picture:
                // On the chosen tile's accent fill the mark turns white, the "@" taking the fill's colour, as an
                // accent mark there would vanish into it.
                let size = Self.pictureMark * scale
                let alert = selected ? Color.white : .accentColor, quiet = selected ? Color.white : Color(nsColor: .systemGray)
                if row.mentioned {
                    Text("@").font(.system(size: 10 * scale, weight: .bold)).foregroundStyle(selected ? Color.accentColor : .white)
                        .frame(width: size, height: size)
                        .background(Circle().fill(row.badgeAccent ? alert : quiet))
                } else if row.badgeAccent {
                    Circle().fill(alert).frame(width: size, height: size)
                } else {
                    Circle().strokeBorder(quiet, lineWidth: 2 * scale).frame(width: size, height: size)
                }
            }
        }
    }
}

/// A favourite's unread mark at its picture's upper leading edge, cut into the picture as `PresenceDot` cuts its ring,
/// so it reads on the sidebar's material in both appearances.
struct UnreadOnPicture: ViewModifier {
    let row: ConversationRow
    /// The picture's size over the smallest favourite's.
    var scale: CGFloat = 1
    /// The tile is the open one, on the accent fill.
    var selected = false

    @ViewBuilder func body(content: Content) -> some View {
        if UnreadMark.isUnread(row) {
            let size = UnreadMark.pictureMark * scale, ring = UnreadMark.pictureRing * scale
            content
                .mask {
                    ZStack(alignment: .topLeading) {
                        Rectangle()
                        Circle().frame(width: size + ring * 2, height: size + ring * 2)
                            .offset(x: -ring, y: -ring)
                            .blendMode(.destinationOut)
                    }
                    .compositingGroup()
                }
                .overlay(alignment: .topLeading) { UnreadMark(row: row, place: .picture, scale: scale, selected: selected) }
        } else {
            content
        }
    }
}

/// The unread capsule's drawing: its text in the accent colour's capsule while its messages alert the person, grey
/// otherwise; never red, which reads as Do Not Disturb. The archived section's header uses it for its own count.
struct Badge: View {
    let text: String
    let accent: Bool
    var selected = false

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold)).monospacedDigit()
            .padding(.horizontal, 6).padding(.vertical, 1.5)
            .foregroundStyle(selected ? (accent ? Color.accentColor : Color.secondary) : Color.white)
            .background(Capsule().fill(selected ? Color.white : (accent ? Color.accentColor : Color.secondary.opacity(0.55))))
            .accessibilityHidden(true)
    }
}
