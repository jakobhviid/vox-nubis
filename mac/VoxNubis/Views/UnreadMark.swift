import SwiftUI
import VoxCore

/// How the sidebar shows that a conversation has unread messages (DESIGN.md, "Presence and unread"), kept in this one
/// file so the row and the favourites grid draw it alike: the core's capsule (`vox_core::sidebar::Capsule`: the count,
/// "99+", "@" for a mention; the accent while it alerts, grey otherwise) under the row's time or at the grid picture's
/// upper trailing edge, and the row's last message bold and in the primary colour while unread. No unread dot: a dot
/// on the sidebar is presence. VoiceOver hears the count in the row's words (`row_label`), so the mark is hidden to it.
struct UnreadMark: View {
    enum Place {
        /// At the row's trailing edge, under the time.
        case row
        /// At a favourite's picture's upper trailing edge, as an app's badge on the Dock.
        case picture
    }

    let row: ConversationRow
    let place: Place
    var selected = false

    static func isUnread(_ row: ConversationRow) -> Bool { !row.capsule.isEmpty }

    /// The row's last message: semibold and primary while unread, regular and secondary once read.
    static func previewWeight(_ row: ConversationRow) -> Font.Weight { isUnread(row) ? .semibold : .regular }
    static func previewColour(_ row: ConversationRow) -> Color { isUnread(row) ? .primary : .secondary }

    var body: some View {
        if Self.isUnread(row) {
            switch place {
            case .row: Badge(text: row.capsule, accent: row.badgeAccent, selected: selected).padding(.top, 1)
            case .picture: Badge(text: row.capsule, accent: row.badgeAccent).offset(x: 6, y: -2)
            }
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
