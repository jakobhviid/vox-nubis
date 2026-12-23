import SwiftUI
import VoxCore

/// A conversation's row (docs/mac-design.md, "The sidebar"): its picture with a one-to-one's status dot, its name (bold
/// while unread), the time with a small green handset while a call is on, and the last message or the draft in up to
/// two lines, as Messages shows them; the unread count in a capsule at the trailing edge, in the accent colour for a
/// mention or a one-to-one; a crossed-out bell when its notifications are off. VoiceOver reads it as one line, in
/// Linux's words (`row_label`).
struct ConversationRowView: View {
    let row: ConversationRow
    /// Found by a search among the archived: a small archive box after the name.
    var showArchived = false
    var selected = false

    var body: some View {
        let time = Self.time(row.lastActivity)
        HStack(alignment: .center, spacing: 9) {
            ConversationPicture(row: row)
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    Text(row.name)
                        .fontWeight(row.unread > 0 ? .semibold : .regular)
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
                    Text(time).font(.caption).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                }
                HStack(alignment: .top, spacing: 4) {
                    preview
                        .font(.callout).foregroundStyle(.secondary)
                        .lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if row.unread > 0 {
                        Badge(count: row.unread, accent: row.badgeAccent, selected: selected)
                    }
                }
            }
        }
        .padding(.vertical, 3)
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

/// The unread count in a capsule: the accent colour for a mention or a one-to-one, grey otherwise.
struct Badge: View {
    let count: UInt32
    let accent: Bool
    var selected = false

    var body: some View {
        Text(count > 999 ? "999+" : "\(count)")
            .font(.caption2.weight(.semibold)).monospacedDigit()
            .padding(.horizontal, 6).padding(.vertical, 1.5)
            .foregroundStyle(selected ? (accent ? Color.accentColor : Color.secondary) : Color.white)
            .background(Capsule().fill(selected ? Color.white : (accent ? Color.accentColor : Color.secondary.opacity(0.55))))
            .accessibilityHidden(true)
    }
}
