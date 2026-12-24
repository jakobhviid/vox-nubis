import SwiftUI
import VoxCore

/// A conversation's row (docs/mac-design.md, "The sidebar"), as Messages draws its own but with Talk's presence and
/// counts: the picture at 40 points with a one-to-one's presence dot, the name in bold, the time at the trailing edge
/// in the secondary colour with a small green handset while a call is on, the last message or the draft in two lines,
/// in bold and the primary colour while unread, and the unread capsule under the time (the core's: the count, "99+",
/// "@" for a mention; the accent while it alerts, grey otherwise); a crossed-out bell when its notifications are off;
/// a separator under the text, inset to it. No unread dot: a dot on this sidebar is presence. VoiceOver reads it as
/// one line, in Linux's words (`row_label`), the status and the unread count with it.
struct ConversationRowView: View {
    let row: ConversationRow
    /// Found by a search among the archived: a small archive box after the name.
    var showArchived = false
    var selected = false

    /// The sizes, in points, measured against Messages on macOS 27 (docs/mac-design.md, "The sidebar").
    static let pictureSize: CGFloat = 40
    static let nameSize: CGFloat = 14
    static let previewSize: CGFloat = 13
    static let timeSize: CGFloat = 12

    var body: some View {
        let time = Self.time(row.lastActivity)
        let unread = !row.capsule.isEmpty
        HStack(alignment: .center, spacing: 0) {
            ConversationPicture(row: row, size: Self.pictureSize)
                .padding(.trailing, 10)
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    Text(row.name)
                        .font(.system(size: Self.nameSize, weight: .bold))
                        .lineLimit(1)
                    if row.notifications == .off {
                        // As Messages marks a conversation whose alerts are hidden.
                        Image(systemName: "bell.slash.fill").font(.caption2).foregroundStyle(.secondary)
                    }
                    if showArchived {
                        Image(systemName: "archivebox").font(.caption2).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 4)
                    if row.hasCall {
                        Image(systemName: "phone.fill").font(.caption2).foregroundStyle(selected ? Color.primary : Color.green)
                    }
                    Text(time).font(.system(size: Self.timeSize)).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                }
                HStack(alignment: .top, spacing: 6) {
                    preview
                        .font(.system(size: Self.previewSize, weight: unread ? .semibold : .regular))
                        .foregroundStyle(unread ? Color.primary : Color.secondary)
                        .lineLimit(2, reservesSpace: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if unread {
                        Badge(text: row.capsule, accent: row.badgeAccent, selected: selected).padding(.top, 1)
                    }
                }
            }
            .padding(.vertical, 8)
            .overlay(alignment: .bottom) {
                // Messages' separators start at the text, not the picture, and none shows under the chosen row.
                Rectangle().fill(.separator).frame(height: 0.5).opacity(selected ? 0 : 1).offset(y: 4)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(rowLabel(row: row, time: time) + (row.notifications == .off ? ". Notifications off" : "") + (showArchived ? ". Archived" : ""))
    }

    @ViewBuilder private var preview: some View {
        if row.draft {
            Text("\(Text("Draft:").foregroundStyle(selected ? Color.primary : Color.accentColor)) \(row.preview)")
        } else if row.lastIsCall {
            Text("\(Image(systemName: "phone")) \(row.preview)")
        } else if row.preview.isEmpty {
            Text(" ")
        } else {
            Text(row.preview)
        }
    }

    /// The row's time, as Messages words it: the time of day today, Yesterday, the weekday this week, the date
    /// before, in the Mac's own formats (System Settings' 24-hour choice).
    static func time(_ seconds: Int64) -> String {
        guard seconds > 0 else { return "" }
        let date = Date(timeIntervalSince1970: TimeInterval(seconds))
        let calendar = Calendar.current
        if calendar.isDateInToday(date) { return date.formatted(date: .omitted, time: .shortened) }
        if calendar.isDateInYesterday(date) { return "Yesterday" }
        if let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: .now)).day,
           days < 7 {
            return date.formatted(.dateTime.weekday(.wide))
        }
        return date.formatted(date: .numeric, time: .omitted)
    }
}

/// The unread capsule, the core's (`vox_core::sidebar::Capsule`): its text ("7", "99+", "@" for a mention), in the
/// accent colour while its messages alert the person, grey otherwise. Never red, which reads as Do Not Disturb.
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
