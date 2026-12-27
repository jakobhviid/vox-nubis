import AppKit
import SwiftUI
import VoxCore

/// A conversation's row (docs/mac-design.md, "The sidebar"), as Messages draws its own, with Talk's presence: the
/// unread mark in a leading gutter (`UnreadMark`: a dot, or "@" for a mention), the picture at 40 points with a
/// one-to-one's presence dot, the name in bold, the time at the trailing edge in the secondary colour with a small
/// green handset while a call is on and a clock while a change made here waits for the server (the waiting look, the
/// clock a pending message has), the last message or the draft in two lines; a crossed-out
/// bell when its notifications are off; a separator under the text, inset to it. VoiceOver reads it as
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
        HStack(alignment: .center, spacing: 0) {
            UnreadMark(row: row, place: .gutter, selected: selected)
                .frame(width: UnreadMark.gutterWidth, alignment: .leading)
            ConversationPicture(row: row, size: Self.pictureSize)
                .padding(.trailing, 10)
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    Text(row.name)
                        .font(.system(size: Self.nameSize, weight: .bold))
                        .lineLimit(1)
                        // Before the account's label: a long label is cut before the name is.
                        .layoutPriority(1)
                    if row.notifications == .off {
                        // As Messages marks a conversation whose alerts are hidden.
                        Image(systemName: "bell.slash.fill").font(.caption2).foregroundStyle(.secondary)
                    }
                    if showArchived {
                        Image(systemName: "archivebox").font(.caption2).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 4)
                    if row.callOnHold {
                        // This client's call there is on hold (the core's call manager).
                        Image(systemName: "pause.fill").font(.caption2).foregroundStyle(selected ? Color.primary : Color.green)
                    } else if row.hasCall {
                        Image(systemName: "phone.fill").font(.caption2).foregroundStyle(selected ? Color.primary : Color.green)
                    }
                    if row.waiting {
                        Image(systemName: "clock").font(.caption2).foregroundStyle(.secondary)
                            .help(Self.waitingWords)
                    }
                    // With more than one account, its label before the time: plain text ("Work · 12:57"), or a pill
                    // in its colour (SPEC.md, "More than one account").
                    if !row.accountLabel.isEmpty, let colour = row.accountColour {
                        AccountPill(text: row.accountLabel, colour: colour, selected: selected)
                        Text(time).font(.system(size: Self.timeSize)).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                    } else if !row.accountLabel.isEmpty {
                        // The time and the dot stay whole; the label takes the room the name leaves before the
                        // spacer takes any, cut at its end (a label is told apart by its start).
                        HStack(spacing: 0) {
                            ForEach(Array(Self.labelPieces(label: row.accountLabel, time: time).enumerated()), id: \.offset) { _, piece in
                                if piece.isLabel {
                                    // Never narrower than its first letter and "…": a Text squeezed below its ellipsis
                                    // shows a sliver of a letter.
                                    Text(piece.text).lineLimit(1).truncationMode(.tail)
                                        .frame(minWidth: Self.labelMinimum(piece.text), alignment: .trailing)
                                } else {
                                    Text(piece.text).lineLimit(1).fixedSize()
                                }
                            }
                        }
                        .font(.system(size: Self.timeSize)).foregroundStyle(.secondary)
                        .layoutPriority(0.5)
                    } else {
                        Text(time).font(.system(size: Self.timeSize)).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                    }
                }
                preview
                    .font(.system(size: Self.previewSize))
                    .foregroundStyle(.secondary)
                    .lineLimit(2, reservesSpace: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.vertical, 8)
            .overlay(alignment: .bottom) {
                // Messages' separators start at the text, not the picture, and none shows under the chosen row.
                Rectangle().fill(.separator).frame(height: 0.5).opacity(selected ? 0 : 1).offset(y: 4)
            }
        }
        .help(UnreadMark.help(row))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(rowLabel(row: row, time: row.accountLabel.isEmpty ? time : accountSpokenTime(label: row.accountLabel, time: time))
            + (row.notifications == .off ? ". " + tr("Notifications off", comment: "What VoiceOver says at the end of a conversation's row when its notifications are off.") : "")
            + (showArchived ? ". " + tr("Archived", comment: "What VoiceOver says at the end of an archived conversation's row.") : "")
            + (row.waiting ? ". " + Self.waitingWords : ""))
    }

    /// The label and the time as the row shows them, in pieces: the translated "{label} · {time}" cut around the label,
    /// so the label alone can be cut and the time and the dot stay whole, in the translation's order.
    static func labelPieces(label: String, time: String) -> [(text: String, isLabel: Bool)] {
        let whole = accountLabelAnd(label: label, line: time)
        guard let range = whole.range(of: label) else { return [(whole, false)] }
        return [(String(whole[..<range.lowerBound]), false), (label, true), (String(whole[range.upperBound...]), false)]
            .filter { !$0.0.isEmpty }
    }

    /// The narrowest a row's label goes: whole where it is that short, else its first letter and "…".
    static func labelMinimum(_ label: String) -> CGFloat {
        let font = NSFont.systemFont(ofSize: timeSize)
        func width(_ text: String) -> CGFloat { ceil((text as NSString).size(withAttributes: [.font: font]).width) + 1 }
        return min(width(label), width(String(label.prefix(1)) + "…"))
    }

    /// The waiting look's tooltip and what VoiceOver says of it, Linux's words (`vox_core::conversations::waiting_words`).
    static let waitingWords = tr("Waiting for the server", comment: "The tooltip of the clock on a conversation's row, and what VoiceOver says at the end of the row, while a change made to it (a favourite, archived, read) waits for the server to be reached again.")

    @ViewBuilder private var preview: some View {
        if row.draft {
            Text("\(Text(tr("Draft:", comment: "The mark before a conversation's typed and unsent message, in the list.")).foregroundStyle(selected ? Color.primary : Color.accentColor)) \(row.preview)")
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
        if calendar.isDateInYesterday(date) { return tr("Yesterday", comment: "A conversation's time in the list, for yesterday.") }
        if let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: .now)).day,
           days < 7 {
            return date.formatted(.dateTime.weekday(.wide))
        }
        return date.formatted(date: .numeric, time: .omitted)
    }
}

/// An account's label with a colour (SPEC.md, "More than one account"): a small pill tinted in the system colour of
/// the same name as GNOME's accent (`vox_core::accounts::LabelColour`), its text in that colour. On a chosen row, the
/// text in the row's own colour.
struct AccountPill: View {
    let text: String
    let colour: String
    var selected = false

    var body: some View {
        let tint = AccountPill.color(colour)
        Text(text)
            .font(.system(size: 11, weight: .semibold))
            .lineLimit(1)
            .foregroundStyle(selected ? Color.primary : tint)
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .background(tint.opacity(selected ? 0.3 : 0.16), in: Capsule())
            .fixedSize()
    }

    /// The system colour of a label colour's key.
    static func color(_ key: String) -> Color {
        switch key {
        case "blue": .blue
        case "orange": .orange
        case "green": .green
        case "purple": .purple
        case "red": .red
        case "teal": .teal
        case "yellow": .yellow
        case "pink": .pink
        default: .gray
        }
    }
}
