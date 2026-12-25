import AppKit
import VoxCore

/// VoiceOver's rotors in the timeline (docs/mac-design.md, "Accessibility"): Messages, Unread, Mentions, Links and
/// Files, each going from message to message of its kind (VO-U, then the arrows). AppKit's custom rotors, not SwiftUI's
/// `accessibilityRotor`, as each row is a SwiftUI view of its own in an `NSTableView` cell, which SwiftUI's rotors cannot
/// reach across. Each item is a loading token, its row's identity: the table makes only the cells it shows, so a row is
/// scrolled into view when VoiceOver goes to it, not while VoiceOver lists the items.
extension TimelineTable: @preconcurrency NSAccessibilityCustomRotorItemSearchDelegate {
    enum RotorKind: CaseIterable {
        case messages, unread, mentions, links, files

        var label: String {
            switch self {
            case .messages: tr("Messages", context: "rotor", comment: "A VoiceOver rotor in the timeline: goes from message to message.")
            case .unread: tr("Unread", context: "rotor", comment: "A VoiceOver rotor in the timeline: goes through the messages below the New Messages line.")
            case .mentions: tr("Mentions", context: "rotor", comment: "A VoiceOver rotor in the timeline: goes through the messages that mention you.")
            case .links: tr("Links", context: "rotor", comment: "A VoiceOver rotor in the timeline: goes through the messages with a link.")
            case .files: tr("Files", context: "rotor", comment: "A VoiceOver rotor in the timeline: goes through the messages with a file or picture.")
            }
        }
    }

    func rotor(_ rotor: NSAccessibilityCustomRotor, resultFor searchParameters: NSAccessibilityCustomRotor.SearchParameters) -> NSAccessibilityCustomRotor.ItemResult? {
        guard let at = table.rotors.firstIndex(where: { $0 === rotor }) else { return nil }
        let kind = RotorKind.allCases[at]
        let rows = model.rows
        let forward = searchParameters.searchDirection == .next
        let filter = searchParameters.filterString.lowercased()
        // From the row VoiceOver is on (the item gone to last, or the element its cursor is on), else from the first
        // or the last, so the rotor's list holds every message loaded.
        let start: Int
        if let current = searchParameters.currentItem.flatMap(row(of:)) {
            start = forward ? current + 1 : current - 1
        } else {
            start = forward ? 0 : rows.count - 1
        }
        let line = rows.firstIndex { if case .newMessages = $0.content { true } else { false } }
        var index = start
        while index >= 0 && index < rows.count {
            let row = rows[index]
            if Self.matches(row.content, kind: kind, belowLine: line.map { index > $0 } ?? false),
               let label = Self.spoken(row.content), filter.isEmpty || label.lowercased().contains(filter) {
                // A token, not the element: VoiceOver lists the items without the table scrolling to each, and asks
                // for the element (`accessibilityElement(withToken:)`) when it goes to one.
                return NSAccessibilityCustomRotor.ItemResult(itemLoadingToken: NSNumber(value: row.id), customLabel: label)
            }
            index += forward ? 1 : -1
        }
        return nil
    }

    /// The row of a rotor's item: its token's, or the row whose cell holds the element VoiceOver's cursor is on.
    private func row(of item: NSAccessibilityCustomRotor.ItemResult) -> Int? {
        if let id = (item.itemLoadingToken as? NSNumber)?.uint64Value {
            return model.rows.firstIndex { $0.id == id }
        }
        guard let element = item.targetElement as AnyObject? else { return nil }
        if let view = element as? NSView {
            let row = table.row(for: view)
            return row >= 0 ? row : nil
        }
        let visible = table.rows(in: scrollView.contentView.bounds)
        for index in visible.location..<(visible.location + visible.length) {
            let children = table.view(atColumn: 0, row: index, makeIfNecessary: false)?.accessibilityChildren() ?? []
            if children.contains(where: { ($0 as AnyObject) === element }) { return index }
        }
        return nil
    }

    /// The element of a rotor's item as VoiceOver goes to it: its row scrolled into view, and the SwiftUI element the
    /// row is read as.
    func rotorElement(token: Any) -> NSAccessibilityElementProtocol? {
        guard let id = (token as? NSNumber)?.uint64Value, let index = model.rows.firstIndex(where: { $0.id == id }) else { return nil }
        table.scrollRowToVisible(index)
        scrollView.layoutSubtreeIfNeeded()
        guard let cell = table.view(atColumn: 0, row: index, makeIfNecessary: true) else { return nil }
        return cell.accessibilityChildren()?.first as? NSAccessibilityElementProtocol ?? cell
    }

    /// Whether a row is one the rotor stops at.
    static func matches(_ content: RowContent, kind: RotorKind, belowLine: Bool) -> Bool {
        let messages: [MessageView]
        switch content {
        case .message(let message), .threadReply(let message): messages = [message]
        case .pictures(let run): messages = run
        default: return false
        }
        switch kind {
        case .messages: return true
        case .unread: return belowLine && messages.contains { !$0.own }
        case .mentions: return messages.contains { !$0.own && $0.parts.contains { if case .mention(_, true) = $0 { true } else { false } } }
        case .links: return messages.contains { $0.link != nil || $0.parts.contains { if case .object(_, let link) = $0 { link != nil } else { false } } }
        case .files: return messages.contains { !$0.files.isEmpty }
        }
    }

    /// What VoiceOver says for a row in the rotor's list: the row's own words.
    static func spoken(_ content: RowContent) -> String? {
        switch content {
        case .message(let message), .threadReply(let message): message.label
        case .pictures(let run): run.map(\.label).joined(separator: ". ")
        default: nil
        }
    }
}
