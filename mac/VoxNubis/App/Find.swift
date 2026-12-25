import AppKit
import Foundation
import Observation
import SwiftUI
import VoxCore

/// Find in Conversation (⌘F; docs/mac-design.md, "Other parts"): the find bar under the toolbar, as Notes' and Mail's
/// are on macOS 27, and what it found. As on Linux (`conversation.rs`, the find bar), the server finds the messages
/// (Talk's message search, in this conversation alone), newest first; Return or ⌘G goes to the next (older) match,
/// Shift-Return or ⇧⌘G to the previous, wrapping round. The Mac goes to a match not loaded too (`TimelineModel.goTo`,
/// which loads around it), where Linux opens it in the browser. The term is marked in the bubbles while the bar shows.
@MainActor
@Observable
final class FindModel {
    private(set) var showing = false
    /// The field's text; each change searches again once typing rests.
    var term = "" {
        didSet { if term != oldValue { search() } }
    }
    private(set) var hits: [MessageHit] = []
    /// The match shown, an index into `hits`.
    private(set) var index: Int?
    private(set) var searching = false
    /// What failed, in place of the count.
    private(set) var failure: String?
    /// Asks the field to take the focus.
    private(set) var focusSerial = 0
    /// Said to VoiceOver as it changes ("3 of 12", "No Matches").
    private(set) var announcement = (text: "", serial: 0)

    @ObservationIgnored weak var timeline: TimelineModel?
    @ObservationIgnored private var cursor: String?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var generation = 0

    /// Two letters at least, as Go To's message mode and Linux's bar ask.
    var searchable: String? {
        let trimmed = term.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.count >= 2 ? trimmed : nil
    }

    /// The message of the match shown.
    var current: Int64? { index.flatMap { hits.indices.contains($0) ? hits[$0].messageId : nil } }

    /// "3 of 12", "No Matches", or nothing while there is nothing to say.
    var position: String {
        if let failure { return failure }
        if searching && hits.isEmpty { return tr("Searching…", comment: "The find bar in a conversation, while the server is searched.") }
        guard searchable != nil else { return "" }
        guard let index, !hits.isEmpty else { return searching ? "" : tr("No Matches", comment: "The find bar in a conversation, and what VoiceOver hears, when nothing matches.") }
        return tr("{position} of {count}", ["position": index + 1, "count": "\(hits.count)\(cursor != nil ? "+" : "")"], comment: "The find bar in a conversation: which match shows, of how many. {count} may end in + when there are more.")
    }

    // MARK: Showing and closing

    /// ⌘F: shows the bar with its field focused, or focuses it again. `term`: Use Selection for Find's.
    func show(term: String? = nil) {
        showing = true
        if let term, !term.isEmpty { self.term = term }
        focusSerial += 1
        Log.app.info("find: shown")
    }

    /// Done, or Escape in the field: the bar goes, and the composer has the focus again, as on Linux.
    func close() {
        guard showing else { return }
        showing = false
        task?.cancel()
        searching = false
        timeline?.composer.focus()
        Log.app.info("find: closed")
    }

    // MARK: Searching

    private func search() {
        task?.cancel()
        generation += 1
        let mine = generation
        hits = []
        index = nil
        cursor = nil
        failure = nil
        guard let term = searchable, let timeline else {
            searching = false
            return
        }
        searching = true
        task = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled, let self, self.generation == mine else { return }
            do {
                let page = try await timeline.accountForSearch.searchMessages(term: term, conversation: timeline.token, person: nil, cursor: nil)
                guard self.generation == mine else { return }
                self.searching = false
                self.hits = page.hits
                self.cursor = page.cursor
                if page.hits.isEmpty {
                    self.announce(tr("No Matches", comment: "The find bar in a conversation, and what VoiceOver hears, when nothing matches."))
                } else {
                    self.index = 0
                    self.go()
                }
            } catch {
                guard self.generation == mine else { return }
                self.searching = false
                self.failure = error.saying(.search)
                self.announce(self.failure ?? "")
            }
        }
    }

    /// The next match (`by` 1, older) or the previous (`-1`, newer), wrapping round; past the last loaded, the
    /// server's next page first.
    func step(_ by: Int) {
        guard let current = index, !hits.isEmpty else { return }
        if by > 0, current == hits.count - 1, let cursor, let term = searchable, let timeline {
            let mine = generation
            searching = true
            Task {
                let page = try? await timeline.accountForSearch.searchMessages(term: term, conversation: timeline.token, person: nil, cursor: cursor)
                guard self.generation == mine else { return }
                self.searching = false
                self.cursor = page?.cursor
                let more = page?.hits.filter { hit in !self.hits.contains { $0.messageId == hit.messageId } } ?? []
                self.hits += more
                self.index = more.isEmpty ? 0 : current + 1
                self.go()
            }
            return
        }
        index = (current + by + hits.count) % hits.count
        go()
    }

    var canStep: Bool { showing && !hits.isEmpty }

    private func go() {
        guard let id = current else { return }
        timeline?.goTo(id)
        announce(position)
    }

    private func announce(_ text: String) {
        announcement = (text, announcement.serial + 1)
    }
}

/// The find term marked in a bubble's text while the find bar shows: the match shown in the system's find highlight
/// (yellow, as Notes marks it), the others fainter.
enum FindMarks {
    static func marked(_ text: NSAttributedString, term: String?, current: Bool) -> NSAttributedString {
        guard let term, !term.isEmpty else { return text }
        let plain = text.string as NSString
        var range = NSRange(location: 0, length: plain.length)
        let marked = NSMutableAttributedString(attributedString: text)
        let colour = current ? NSColor.findHighlightColor : NSColor.findHighlightColor.withAlphaComponent(0.35)
        var found = false
        while range.length > 0 {
            let match = plain.range(of: term, options: [.caseInsensitive, .diacriticInsensitive], range: range)
            guard match.location != NSNotFound else { break }
            marked.addAttribute(.backgroundColor, value: colour, range: match)
            if current { marked.addAttribute(.foregroundColor, value: NSColor.black, range: match) }
            found = true
            range = NSRange(location: match.upperBound, length: plain.length - match.upperBound)
        }
        return found ? marked : text
    }
}

/// The find bar, laid out as Notes' on macOS 27: the search field, where it is among the matches, the previous and
/// next buttons, and Done; in the glass of the bars over the timeline.
struct FindBar: View {
    let find: FindModel

    var body: some View {
        HStack(spacing: 8) {
            FindField(find: find)
                .frame(minWidth: 160, maxWidth: 360)
            Text(find.position)
                .font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                .lineLimit(1)
                .accessibilityHidden(true)
            ControlGroup {
                Button { find.step(-1) } label: { Image(systemName: "chevron.left") }
                    .help(tr("Find Previous (⇧⌘G)", comment: "The tooltip of the find bar's back arrow, with its key."))
                    .accessibilityLabel(tr("Previous Match", comment: "What VoiceOver calls the find bar's back arrow."))
                Button { find.step(1) } label: { Image(systemName: "chevron.right") }
                    .help(tr("Find Next (⌘G)", comment: "The tooltip of the find bar's forward arrow, with its key."))
                    .accessibilityLabel(tr("Next Match", comment: "What VoiceOver calls the find bar's forward arrow."))
            }
            .controlGroupStyle(.navigation)
            .fixedSize()
            .disabled(!find.canStep)
            Spacer(minLength: 0)
            Button(tr("Done", comment: "The button that closes the find bar.")) { find.close() }
                .help(tr("Done (Escape)", comment: "The tooltip of the find bar's Done button, with its key."))
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        .glassEffect(.regular, in: .capsule)
        .onChange(of: find.announcement.serial) { _, _ in
            AccessibilityNotification.Announcement(find.announcement.text).post()
        }
    }
}

/// The find bar's field takes the focus as it comes into the window, as Notes' does on ⌘F.
final class FindSearchField: NSSearchField {
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let window else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, self.window === window else { return }
            window.makeFirstResponder(self)
        }
    }
}

/// The find bar's field: AppKit's search field, with its magnifier and clear button; Return goes to the next match,
/// Shift-Return to the previous, Escape closes the bar.
struct FindField: NSViewRepresentable {
    let find: FindModel

    func makeCoordinator() -> Coordinator { Coordinator(find: find) }

    func makeNSView(context: Context) -> NSSearchField {
        let field = FindSearchField()
        field.placeholderString = tr("Find in Conversation", comment: "The find bar's field, empty, and its name for VoiceOver.")
        field.setAccessibilityLabel(tr("Find in Conversation", comment: "The find bar's field, empty, and its name for VoiceOver."))
        field.sendsSearchStringImmediately = true
        field.delegate = context.coordinator
        field.stringValue = find.term
        context.coordinator.field = field
        return field
    }

    func updateNSView(_ field: NSSearchField, context: Context) {
        if field.stringValue != find.term { field.stringValue = find.term }
        if context.coordinator.focusSerial != find.focusSerial {
            context.coordinator.focusSerial = find.focusSerial
            DispatchQueue.main.async { field.window?.makeFirstResponder(field) }
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSSearchFieldDelegate {
        let find: FindModel
        weak var field: NSSearchField?
        var focusSerial: Int

        init(find: FindModel) {
            self.find = find
            focusSerial = find.focusSerial
        }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSSearchField else { return }
            find.term = field.stringValue
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertNewline(_:)):
                find.step(NSApp.currentEvent?.modifierFlags.contains(.shift) == true ? -1 : 1)
                return true
            case #selector(NSResponder.cancelOperation(_:)):
                find.close()
                return true
            default:
                return false
            }
        }
    }
}
