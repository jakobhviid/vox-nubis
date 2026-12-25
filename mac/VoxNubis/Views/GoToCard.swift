import AppKit
import SwiftUI
import VoxCore

/// Go To's card (docs/palette.md, "Mac"; ⌘K, ⇧⌘K): a glass card over the top centre of the window, as Spotlight's on
/// macOS 27 (a field at its top, the results under it in the same glass, the chosen row on a quiet rounded fill),
/// not a sheet and not a panel. The focus stays in the field; the arrows, Page Up and Page Down move the chosen row;
/// Return does its one thing; → at the end of the text or Tab shows its actions; Escape goes back, then closes.
/// VoiceOver hears the chosen row as one line, and the card is modal for it while it shows.
struct GoToCard: View {
    @Bindable var model: GoToModel
    @FocusState private var fieldFocused: Bool
    @State private var selection: TextSelection?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// About nine rows show without scrolling.
    private let listHeight: CGFloat = 396

    var body: some View {
        ZStack(alignment: .top) {
            // A click outside closes it, as Spotlight does.
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { model.close(givingFocusBack: true) }
                .accessibilityHidden(true)
            card
                .padding(.top, 52)
                .padding(.horizontal, 24)
                .transition(reduceMotion ? .identity : .opacity.combined(with: .scale(scale: 0.98, anchor: .top)))
        }
    }

    private var card: some View {
        VStack(spacing: 0) {
            field
            if !model.rows.isEmpty {
                Divider().padding(.horizontal, 14)
                rowList
            }
        }
        .frame(maxWidth: 600)
        .glassEffect(.regular, in: .rect(cornerRadius: 22))
        .shadow(color: .black.opacity(0.18), radius: 24, y: 10)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(tr("Go To", comment: "What VoiceOver calls Go To's card, the search for conversations, people and commands."))
        .onChange(of: model.selected) { _, _ in
            if let row = model.selectedRow { AccessibilityNotification.Announcement(row.spoken).post() }
        }
        .onChange(of: model.announcement.serial) { _, _ in
            var said = AttributedString(model.announcement.text)
            said.accessibilitySpeechAnnouncementPriority = .low
            AccessibilityNotification.Announcement(said).post()
        }
    }

    private var field: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.title3).foregroundStyle(.secondary)
                .accessibilityHidden(true)
            if model.mode == .messages {
                Chip(text: tr("Messages", comment: "The chip before Go To's field in message mode, where it searches messages."))
                if let chip = model.chip { Chip(text: chip) }
            }
            TextField(palettePlaceholder(messages: model.mode == .messages), text: $model.text, selection: $selection,
                      prompt: Text(palettePlaceholder(messages: model.mode == .messages)))
                .textFieldStyle(.plain)
                .font(.title2)
                .focused($fieldFocused)
                .onSubmit { model.activate() }
                .onKeyPress(keys: [.upArrow, .downArrow, .pageUp, .pageDown, .tab, .rightArrow, .leftArrow, .return, .escape],
                            phases: [.down, .repeat]) { press in key(press) }
                .modifier(DeleteKeys(forgetArmed: fieldFocused && model.text.isEmpty && model.mode == .main && model.aside == nil
                                         && model.selectedRow.map { !$0.id.isEmpty } == true,
                                     atStartArmed: fieldFocused && caretAtStart && model.mode == .messages,
                                     forget: { model.forgetSelected() },
                                     backspace: { model.backspaceAtStart() }))
                .accessibilityLabel(palettePlaceholder(messages: model.mode == .messages))
        }
        .padding(.horizontal, 16)
        .frame(height: 52)
        // The focus goes to the field the moment the card shows, every time (first open, reopen, the menu, the key):
        // SwiftUI's focus alone was dropped while an AppKit view (the composer, the timeline) held it.
        .background(KeyField(serial: model.focusSerial))
        .onAppear { fieldFocused = true }
        .onChange(of: model.focusSerial) { _, _ in fieldFocused = true }
    }

    /// The caret at the end of the text with nothing selected: → shows the actions only then.
    private var caretAtEnd: Bool {
        guard let selection else { return true }
        switch selection.indices {
        case .selection(let range): return range.isEmpty && range.lowerBound == model.text.endIndex
        default: return false
        }
    }

    private func key(_ press: KeyPress) -> KeyPress.Result {
        switch press.key {
        case .upArrow: model.move(by: -1)
        case .downArrow: model.move(by: 1)
        case .pageUp: model.move(by: -8)
        case .pageDown: model.move(by: 8)
        case .tab:
            if press.modifiers.contains(.shift) { return model.leaveAside() ? .handled : .ignored }
            _ = model.showActions()
        case .rightArrow:
            guard caretAtEnd, model.showActions() else { return .ignored }
        case .leftArrow:
            guard model.aside != nil, model.leaveAside() else { return .ignored }
        case .return:
            guard press.modifiers.contains(.command) else { return .ignored }
            model.activate(inNewWindow: true)
        case .escape:
            if !model.leaveAside() { model.close(givingFocusBack: true) }
        default:
            return .ignored
        }
        return .handled
    }

    private var caretAtStart: Bool {
        guard let selection else { return model.text.isEmpty }
        switch selection.indices {
        case .selection(let range): return range.isEmpty && range.lowerBound == model.text.startIndex
        default: return false
        }
    }

    private var rowList: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 2) {
                    ForEach(Array(model.rows.enumerated()), id: \.offset) { index, row in
                        GoToRowView(row: row, chosen: index == model.selected)
                            .id(index)
                            .contentShape(Rectangle())
                            .onTapGesture {
                                guard row.selectable else { return }
                                model.selected = index
                                model.activate()
                            }
                            // VoiceOver's default action chooses the row; a place's or a person's actions (→ and Tab)
                            // are a custom action.
                            .accessibilityAction {
                                guard row.selectable else { return }
                                model.selected = index
                                model.activate()
                            }
                            .accessibilityAction(named: tr("Show Actions", comment: "Go To, a VoiceOver action on a conversation or person: show what can be done with it.")) {
                                guard row.kind == .conversation || row.kind == .person else { return }
                                model.selected = index
                                _ = model.showActions()
                            }
                    }
                }
                .padding(8)
            }
            .frame(maxHeight: listHeight)
            .fixedSize(horizontal: false, vertical: true)
            .scrollIndicators(.automatic)
            .onChange(of: model.selected) { _, index in
                if let index { scroll.scrollTo(index) }
            }
        }
    }
}

/// Delete (backspace) in Go To's field, which never reaches `onKeyPress` (the field's editor takes it first, as New
/// Conversation's To: field found), watched for in the app's events while the card shows: ⌘⌫ on a row of the empty list
/// forgets it (docs/palette.md, "Forgetting one row"), and Delete at the start of message mode's text takes its filter
/// off, then leaves message mode. Anywhere else, Delete and ⌘⌫ edit the text as they always do.
private struct DeleteKeys: ViewModifier {
    let forgetArmed: Bool
    let atStartArmed: Bool
    let forget: () -> Void
    let backspace: () -> Bool
    @State private var watch = Watch()

    /// The monitor's view of the field, kept current from the view.
    final class Watch {
        var forgetArmed = false
        var atStartArmed = false
        var forget: () -> Void = {}
        var backspace: () -> Bool = { false }
        var monitor: Any?
    }

    func body(content: Content) -> some View {
        content
            .onChange(of: [forgetArmed, atStartArmed], initial: true) {
                watch.forgetArmed = forgetArmed
                watch.atStartArmed = atStartArmed
                watch.forget = forget
                watch.backspace = backspace
            }
            .onAppear {
                let watch = watch
                watch.monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                    guard event.keyCode == 51 else { return event } // Delete (backspace)
                    let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
                    if modifiers == .command && watch.forgetArmed {
                        watch.forget()
                        return nil
                    }
                    if modifiers.isEmpty && watch.atStartArmed && watch.backspace() { return nil }
                    return event
                }
            }
            .onDisappear {
                if let monitor = watch.monitor { NSEvent.removeMonitor(monitor) }
                watch.monitor = nil
            }
    }
}

/// Makes the text field it sits behind the window's first responder, the window key, whenever `serial` changes and
/// when it first shows: AppKit's own focus, which SwiftUI's `FocusState` does not take from an AppKit view that holds
/// it. Tried again on the next turns of the run loop while the card is still being put in place.
struct KeyField: NSViewRepresentable {
    let serial: Int

    func makeNSView(context: Context) -> KeyFieldView { KeyFieldView() }

    func updateNSView(_ view: KeyFieldView, context: Context) {
        if view.serial != serial {
            view.serial = serial
            view.focusSoon()
        }
    }

    final class KeyFieldView: NSView {
        var serial = -1

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window != nil { focusSoon() }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        func focusSoon() {
            Task { @MainActor [weak self] in
                for pause in [0, 50, 150] {
                    try? await Task.sleep(for: .milliseconds(pause))
                    self?.focus()
                }
            }
        }

        private func focus() {
            guard let window, let field = field(in: window) else { return }
            if let editor = window.firstResponder as? NSTextView, editor.delegate === field { return }
            if !window.isKeyWindow { window.makeKeyAndOrderFront(nil) }
            window.makeFirstResponder(field)
        }

        /// The card's field: of the window's editable text fields (the sidebar's search field aside), the one that
        /// lies most within the field row this view backs.
        private func field(in window: NSWindow) -> NSTextField? {
            guard let content = window.contentView else { return nil }
            let row = convert(bounds, to: nil)
            var best: (field: NSTextField, area: CGFloat)?
            func search(_ view: NSView) {
                if let field = view as? NSTextField, !(field is NSSearchField), field.isEditable, !field.isHiddenOrHasHiddenAncestor {
                    let overlap = field.convert(field.bounds, to: nil).intersection(row)
                    let area = overlap.isNull ? 0 : overlap.width * overlap.height
                    if area > 0, area > (best?.area ?? 0) { best = (field, area) }
                }
                view.subviews.forEach(search)
            }
            search(content)
            return best?.field
        }
    }
}

/// The small capsule before the field: "Messages", and a filter ("In: Design review").
private struct Chip: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.callout.weight(.medium))
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(Capsule().fill(.quaternary))
            .accessibilityHidden(true)
    }
}

/// A row: a picture or a symbol for its kind, the title with the letters that matched in bold, the second line dim,
/// then the kind in a word and the key, always, as the menus draw keys.
struct GoToRowView: View {
    let row: PaletteRow
    let chosen: Bool

    var body: some View {
        HStack(spacing: 10) {
            icon.frame(width: 28, height: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).lineLimit(1)
                    .foregroundStyle(row.selectable || row.kind == .heading ? .primary : .secondary)
                if let line = secondLine {
                    Text(line).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                if let excerpt = row.excerpt {
                    Text(Self.marked(excerpt, row.excerptMarks)).font(.callout).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 8)
            if let conversation = row.conversation, row.kind == .conversation {
                if conversation.archived {
                    Image(systemName: "archivebox").font(.caption).foregroundStyle(.secondary)
                        .help(tr("Archived", comment: "The tooltip of the box on an archived conversation's row in Go To."))
                }
                if !conversation.capsule.isEmpty { Badge(text: conversation.capsule, accent: conversation.badgeAccent) }
            }
            if !row.kindLabel.isEmpty {
                Text(row.kindLabel).font(.caption).foregroundStyle(.secondary)
            }
            if let key = row.shortcut {
                Text(key).font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                    .frame(minWidth: 34, alignment: .trailing)
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, row.kind == .message ? 6 : 4)
        .frame(minHeight: 40)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(chosen ? Color.primary.opacity(0.1) : .clear))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.spoken)
        .accessibilityAddTraits(chosen ? [.isSelected, .isButton] : (row.selectable ? .isButton : []))
    }

    private var title: AttributedString {
        var text = Self.marked(row.title, row.marks)
        if row.kind == .heading { text.font = .body.bold() }
        return text
    }

    private var secondLine: String? {
        if row.kind == .message {
            let parts = [row.detail, ConversationRowView.time(row.timestamp), row.thread].compactMap { $0 }.filter { !$0.isEmpty }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }
        return row.detail
    }

    /// `text` with the UTF-16 ranges in bold.
    static func marked(_ text: String, _ marks: [MarkRange]) -> AttributedString {
        let source = NSMutableAttributedString(string: text)
        let length = (text as NSString).length
        for mark in marks where Int(mark.start) + Int(mark.length) <= length {
            source.addAttribute(.inlinePresentationIntent, value: InlinePresentationIntent.stronglyEmphasized.rawValue,
                                range: NSRange(location: Int(mark.start), length: Int(mark.length)))
        }
        return (try? AttributedString(source, including: \.foundation)) ?? AttributedString(text)
    }

    @ViewBuilder private var icon: some View {
        switch row.kind {
        case .conversation, .heading, .message:
            if let conversation = row.conversation {
                ConversationPicture(row: conversation, size: 26)
            } else if row.kind == .heading && row.id.isEmpty {
                // Conversations with someone: a heading over several.
                symbol("person.2")
            } else if row.kind == .heading, row.messageId != nil {
                // A message found's actions: its author's picture, by name, not the line's.
                PictureCircle(drawn: nil, fallback: .initials(row.detail ?? row.title), size: 26)
            } else {
                PictureCircle(drawn: nil, fallback: .initials(row.title), size: 26)
                    .presence(row.presence, size: 8)
            }
        case .person:
            PictureCircle(drawn: nil, fallback: .initials(row.title), size: 26)
                .presence(row.presence, size: 8)
        case .command:
            symbol(row.destructive ? "exclamationmark.triangle" : "command")
        case .setting:
            symbol("gearshape")
        case .searchMessages, .note:
            symbol("text.magnifyingglass")
        case .searching:
            ProgressView().controlSize(.small)
        case .action:
            symbol(Self.symbol(row.action))
        }
    }

    private func symbol(_ name: String) -> some View {
        Image(systemName: name).font(.body).foregroundStyle(.secondary)
    }

    private static func symbol(_ action: PaletteAction?) -> String {
        switch action {
        case .open, .chat: "bubble.left"
        case .call: "phone"
        case .videoCall: "video"
        case .details: "info.circle"
        case .searchHere, .messagesFrom: "text.magnifyingglass"
        case .conversationsWith: "person.2"
        case .showInConversation: "arrow.right.circle"
        case .replyPrivately: "person.crop.circle"
        case nil: "circle"
        }
    }
}
