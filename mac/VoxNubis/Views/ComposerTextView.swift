import AppKit
import SwiftUI
import VoxCore

/// The composer's text view (docs/mac-design.md, "The composer"): AppKit's `NSTextView`, for what Mac users expect in
/// any text field (spelling and grammar, substitutions, Writing Tools, dictation, Services, the Character Viewer, Undo,
/// the input methods) and for the keys the composer needs, which SwiftUI's editors keep to themselves:
/// - Return sends; Shift-Return and Option-Return break the line; Up in an empty field edits one's last message;
///   Escape ends the mention list, the shelf, then a reply or an edit; Tab moves on (or picks a mention).
/// - The Format menu (⌘B, ⌘I, ⇧⌘X, Code, Code Block, Quote ⌘', the lists, Link…) writes Talk's Markdown around or before
///   the selection (`format`), as marks the person sees.
/// - A paste of files or a picture goes to the shelf; text pastes as plain text; a drop of files sends them, and text
///   or a link lands where it is dropped (the text view's own).
/// - Mentions are tokens (`MentionAttachment`); a copy keeps them for a paste here, and gives `@Name` elsewhere.
/// - No Genmoji or other image glyphs, as Talk sends text.
final class ComposerTextView: NSTextView {
    weak var composer: ComposerModel?
    var placeholder = "" { didSet { needsDisplay = true } }
    /// The height of the text, for the field to grow with it.
    var heightChanged: ((CGFloat) -> Void)?

    /// The composer's own pasteboard type: its parts, so a copied token pastes back as a token.
    static let partsType = NSPasteboard.PasteboardType("dev.hviid.VoxNubis.composer-parts")

    override var supportsAdaptiveImageGlyph: Bool { false }

    func configure() {
        // Rich, for the tokens' attachments; what comes in is plain text (`readablePasteboardTypes`, `paste`).
        isRichText = true
        importsGraphics = false
        usesFontPanel = false
        usesRuler = false
        allowsUndo = true
        isEditable = true
        isSelectable = true
        drawsBackground = false
        font = ComposerText.font
        typingAttributes = ComposerText.typingAttributes
        textContainerInset = NSSize(width: 0, height: 5)
        textContainer?.lineFragmentPadding = 0
        textContainer?.widthTracksTextView = true
        isVerticallyResizable = true
        isHorizontallyResizable = false
        autoresizingMask = [.width]
        isContinuousSpellCheckingEnabled = true
        allowsCharacterPickerTouchBarItem = true
        setAccessibilityRole(.textArea)
        registerForDraggedTypes([.fileURL, .URL, .string, .png, .tiff])
        NotificationCenter.default.addObserver(self, selector: #selector(textSizeChanged), name: TextSize.changed, object: nil)
    }

    /// View > Make Text Bigger or Smaller: the field's text in the new size.
    @objc private func textSizeChanged() {
        guard let storage = textStorage else { return }
        storage.addAttribute(.font, value: ComposerText.font, range: NSRange(location: 0, length: storage.length))
        font = ComposerText.font
        typingAttributes = ComposerText.typingAttributes
        redrawTokens()
        reportHeight()
    }

    // MARK: Text in and out

    func setParts(_ parts: [ComposerPart]) {
        textStorage?.setAttributedString(ComposerText.attributed(parts))
        typingAttributes = ComposerText.typingAttributes
        setSelectedRange(NSRange(location: (string as NSString).length, length: 0))
        undoManager?.removeAllActions(withTarget: textStorage as Any)
        didChangeText()
    }

    func append(_ text: String) {
        let end = NSRange(location: (string as NSString).length, length: 0)
        insertText(text, replacementRange: end)
    }

    /// `range` replaced with `text` as one change the person can undo.
    func replace(_ range: NSRange, with text: NSAttributedString) {
        guard shouldChangeText(in: range, replacementString: text.string) else { return }
        textStorage?.replaceCharacters(in: range, with: text)
        setSelectedRange(NSRange(location: range.location + text.length, length: 0))
        typingAttributes = ComposerText.typingAttributes
        didChangeText()
    }

    /// The caret's distance from the field's leading edge, for the mention list.
    func caretX() -> CGFloat {
        let rect = firstRect(forCharacterRange: selectedRange(), actualRange: nil)
        guard let window, rect != .zero else { return 0 }
        let inWindow = window.convertFromScreen(rect)
        return max(0, convert(inWindow, from: nil).minX)
    }

    override func didChangeText() {
        super.didChangeText()
        reportHeight()
        needsDisplay = true
        composer?.textChanged()
    }

    override func setSelectedRange(_ charRange: NSRange, affinity: NSSelectionAffinity, stillSelecting stillSelectingFlag: Bool) {
        super.setSelectedRange(charRange, affinity: affinity, stillSelecting: stillSelectingFlag)
        if !stillSelectingFlag, composer?.mentionsOpen == true { composer?.textChanged(saving: false) }
    }

    override func layout() {
        super.layout()
        reportHeight()
    }

    private var lastHeight: CGFloat = 0

    func reportHeight() {
        var height = ComposerText.font.boundingRectForFont.height
        if let manager = textLayoutManager {
            manager.ensureLayout(for: manager.documentRange)
            height = max(height, manager.usageBoundsForTextContainer.height)
        } else if let layout = layoutManager, let container = textContainer {
            layout.ensureLayout(for: container)
            height = max(height, layout.usedRect(for: container).height)
        }
        height = ceil(height + textContainerInset.height * 2)
        if abs(height - lastHeight) > 0.5 {
            lastHeight = height
            heightChanged?(height)
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        redrawTokens()
    }

    /// Tokens drawn again for the appearance (light, dark, the accent).
    func redrawTokens() {
        guard let storage = textStorage else { return }
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        storage.enumerateAttribute(.attachment, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let token = value as? MentionAttachment else { return }
            token.redraw(dark: dark)
            if let manager = textLayoutManager, let start = manager.location(manager.documentRange.location, offsetBy: range.location),
               let end = manager.location(start, offsetBy: range.length), let textRange = NSTextRange(location: start, end: end) {
                manager.invalidateLayout(for: textRange)
            } else {
                layoutManager?.invalidateDisplay(forCharacterRange: range)
            }
        }
        needsDisplay = true
    }

    // MARK: The placeholder

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard string.isEmpty, !placeholder.isEmpty else { return }
        let attributes: [NSAttributedString.Key: Any] = [.font: ComposerText.font, .foregroundColor: NSColor.placeholderTextColor]
        NSAttributedString(string: placeholder, attributes: attributes)
            .draw(in: bounds.insetBy(dx: textContainerInset.width, dy: textContainerInset.height))
    }

    // MARK: Keys

    override func doCommand(by selector: Selector) {
        guard let composer else { return super.doCommand(by: selector) }
        let flags = NSApp.currentEvent?.modifierFlags ?? []
        switch selector {
        case #selector(insertNewline(_:)):
            if flags.contains(.shift) || flags.contains(.option) {
                insertNewlineIgnoringFieldEditor(nil)
            } else {
                composer.submit()
            }
        case #selector(insertNewlineIgnoringFieldEditor(_:)):
            // Option-Return: a line break, as in Messages.
            super.doCommand(by: selector)
        case #selector(insertTab(_:)):
            if composer.mentionsOpen { composer.pickMention(composer.mentionSelection) } else { window?.selectNextKeyView(nil) }
        case #selector(insertBacktab(_:)):
            window?.selectPreviousKeyView(nil)
        case #selector(moveUp(_:)):
            if composer.mentionsOpen {
                composer.moveMention(by: -1)
            } else if !composer.editLast() {
                super.doCommand(by: selector)
            }
        case #selector(moveDown(_:)):
            if composer.mentionsOpen { composer.moveMention(by: 1) } else { super.doCommand(by: selector) }
        case #selector(cancelOperation(_:)):
            if !composer.escape() { super.doCommand(by: selector) }
        default:
            super.doCommand(by: selector)
        }
    }

    // The focus, for the Format menu, which acts on the field's selection while it has it.
    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { composer?.focused = true }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned {
            composer?.focused = false
            paletteAnchor = nil
        }
        return resigned
    }

    // MARK: The emoji palette's place

    /// While set, where the system's emoji palette is placed, in screen coordinates: the emoji button's, as Messages
    /// anchors the palette to its button rather than to the caret. The palette asks the text's first rect; a key or a
    /// click in the field puts it back at the caret.
    var paletteAnchor: NSRect?

    override func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        if let paletteAnchor { return paletteAnchor }
        return super.firstRect(forCharacterRange: range, actualRange: actualRange)
    }

    override func keyDown(with event: NSEvent) {
        paletteAnchor = nil
        super.keyDown(with: event)
    }

    override func mouseDown(with event: NSEvent) {
        paletteAnchor = nil
        super.mouseDown(with: event)
    }

    /// The Format menu's marks, in Talk's Markdown: around the selection (bold, italic, struck, code, a code block),
    /// before each of its lines (a quote, a list), or a link with the address asked for.
    func format(_ mark: FormatMark) {
        switch mark {
        case .bold: wrapSelection(in: "**")
        case .italic: wrapSelection(in: "*")
        case .strikethrough: wrapSelection(in: "~~")
        case .code: wrapSelection(in: "`")
        case .codeBlock: wrapLines(before: "```\n", after: "\n```")
        case .quote: prefixLines { _ in "> " }
        case .bulletedList: prefixLines { _ in "- " }
        case .numberedList: prefixLines { "\($0 + 1). " }
        case .link: askForLink()
        }
    }

    /// The selection's whole lines, with `before` on a line of its own above them and `after` below: a fenced block.
    private func wrapLines(before: String, after: String) {
        let text = string as NSString
        let lines = text.paragraphRange(for: selectedRange())
        var inner = lines
        // The block ends before the last line's break, which stays after it.
        if inner.length > 0, text.substring(with: NSRange(location: inner.upperBound - 1, length: 1)) == "\n" { inner.length -= 1 }
        let block = NSMutableAttributedString(string: before, attributes: ComposerText.typingAttributes)
        block.append(attributedSubstring(forProposedRange: inner, actualRange: nil) ?? NSAttributedString())
        block.append(NSAttributedString(string: after, attributes: ComposerText.typingAttributes))
        replace(inner, with: block)
        let start = inner.location + (before as NSString).length
        setSelectedRange(NSRange(location: start, length: inner.length))
    }

    /// Each of the selection's lines (or the caret's) begun with `prefix(n)`, the n-th line's: a quote or a list.
    private func prefixLines(_ prefix: (Int) -> String) {
        let text = string as NSString
        let lines = text.paragraphRange(for: selectedRange())
        let original = attributedSubstring(forProposedRange: lines, actualRange: nil) ?? NSAttributedString()
        let result = NSMutableAttributedString()
        var number = 0
        var location = 0
        let whole = original.string as NSString
        repeat {
            let line = whole.paragraphRange(for: NSRange(location: location, length: 0))
            result.append(NSAttributedString(string: prefix(number), attributes: ComposerText.typingAttributes))
            result.append(original.attributedSubstring(from: line))
            number += 1
            location = line.upperBound
        } while location < whole.length
        replace(lines, with: result)
        var selected = NSRange(location: lines.location, length: result.length)
        if selected.length > 0, (result.string as NSString).hasSuffix("\n") { selected.length -= 1 }
        setSelectedRange(selected)
    }

    /// Link…: the address asked for in a sheet, then `[text](address)` (the selection, or the address, as its text).
    private func askForLink() {
        guard let window else { return }
        let range = selectedRange()
        let selected = (string as NSString).substring(with: range)
        let alert = NSAlert()
        alert.messageText = tr("Add Link", comment: "The title of the question that asks for a link's address (Format > Link…), and its button.")
        alert.informativeText = selected.isEmpty ? tr("The address to link to.", comment: "Under the title of Add Link, with no text selected.") : tr("The address “{text}” links to.", ["text": selected], comment: "Under the title of Add Link. {text} is the selected text.")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 280, height: 24))
        field.placeholderString = "https://"
        field.setAccessibilityLabel(tr("Address", comment: "What VoiceOver calls the field of Add Link."))
        alert.accessoryView = field
        alert.addButton(withTitle: tr("Add Link", comment: "The title of the question that asks for a link's address (Format > Link…), and its button."))
        alert.addButton(withTitle: tr("Cancel", comment: "The button that closes a question without doing anything."))
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .alertFirstButtonReturn else { return }
            let address = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !address.isEmpty else { return }
            let text = selected.isEmpty ? address : selected
            self.window?.makeFirstResponder(self)
            self.replace(range, with: NSAttributedString(string: "[\(text)](\(address))", attributes: ComposerText.typingAttributes))
        }
    }

    /// Talk's Markdown marks around the selection, or around the caret to type between them.
    func wrapSelection(in mark: String) {
        let range = selectedRange()
        let selected = NSMutableAttributedString(attributedString: attributedSubstring(forProposedRange: range, actualRange: nil) ?? NSAttributedString())
        let marked = NSMutableAttributedString(string: mark, attributes: ComposerText.typingAttributes)
        marked.append(selected)
        marked.append(NSAttributedString(string: mark, attributes: ComposerText.typingAttributes))
        replace(range, with: marked)
        let markLength = (mark as NSString).length
        setSelectedRange(NSRange(location: range.location + markLength, length: range.length))
    }

    // MARK: Paste, copy and drops

    override func paste(_ sender: Any?) {
        let pasteboard = NSPasteboard.general
        if let data = pasteboard.data(forType: Self.partsType), let parts = Self.decode(data) {
            replace(selectedRange(), with: ComposerText.attributed(parts))
            return
        }
        if composer?.paste(from: pasteboard) == true { return }
        pastePlainText(from: pasteboard)
    }

    override func pasteAsPlainText(_ sender: Any?) {
        pastePlainText(from: .general)
    }

    override func pasteAsRichText(_ sender: Any?) {
        paste(sender)
    }

    /// The pasteboard's text at the selection, in the field's own font, as one change the person can undo. The field's
    /// own rather than AppKit's `pasteAsPlainText`, which inserts nothing in this view, from text copied in another app
    /// with or without its styles.
    private func pastePlainText(from pasteboard: NSPasteboard) {
        guard let text = pasteboard.string(forType: .string), !text.isEmpty else { return }
        replace(selectedRange(), with: NSAttributedString(string: text, attributes: ComposerText.typingAttributes))
        scrollRangeToVisible(selectedRange())
    }

    /// Files and pictures too, or Paste is dimmed when the pasteboard holds only those; `paste` shelves them.
    override var readablePasteboardTypes: [NSPasteboard.PasteboardType] { [Self.partsType, .string, .fileURL, .png, .tiff] }

    override var acceptableDragTypes: [NSPasteboard.PasteboardType] { [Self.partsType, .string, .URL, .fileURL, .png, .tiff] }

    override var writablePasteboardTypes: [NSPasteboard.PasteboardType] { [Self.partsType, .string] }

    override func writeSelection(to pboard: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
        let selected = attributedSubstring(forProposedRange: selectedRange(), actualRange: nil) ?? NSAttributedString()
        switch type {
        case Self.partsType:
            return pboard.setData(Self.encode(ComposerText.parts(selected)), forType: type)
        case .string:
            return pboard.setString(ComposerText.readable(selected), forType: .string)
        default:
            return false
        }
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        // A file card dragged from the timeline is not sent again.
        if sender.draggingSource == nil, !ComposerModel.fileURLs(on: sender.draggingPasteboard).isEmpty || Self.imageWithoutFile(sender.draggingPasteboard) {
            composer?.dropTargeted = true
            return .copy
        }
        return super.draggingEntered(sender)
    }

    override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation {
        if composer?.dropTargeted == true { return .copy }
        return super.draggingUpdated(sender)
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        composer?.dropTargeted = false
        super.draggingExited(sender)
    }

    // NSTextView's own preparation turns a file drop down (it takes only what it can insert), so `performDragOperation`
    // never ran and the highlight stayed.
    override func prepareForDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        if composer?.dropTargeted == true { return true }
        return super.prepareForDragOperation(sender)
    }

    override func draggingEnded(_ sender: any NSDraggingInfo) {
        composer?.dropTargeted = false
        super.draggingEnded(sender)
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        if composer?.dropTargeted == true {
            composer?.dropTargeted = false
            return composer?.drop(from: sender.draggingPasteboard) ?? false
        }
        // Text or a link: where it is dropped, the text view's own.
        return super.performDragOperation(sender)
    }

    override func concludeDragOperation(_ sender: (any NSDraggingInfo)?) {
        composer?.dropTargeted = false
        super.concludeDragOperation(sender)
    }

    static func imageWithoutFile(_ pasteboard: NSPasteboard) -> Bool {
        pasteboard.availableType(from: [.png, .tiff]) != nil && pasteboard.string(forType: .string) == nil
    }

    // The parts on the pasteboard: one line each, a kind and its text, so nothing needs a coder.
    static func encode(_ parts: [ComposerPart]) -> Data {
        let lines: [[String]] = parts.map { part in
            switch part {
            case .text(let text): return ["t", text]
            case .mention(let text, let name): return ["m", text, name]
            }
        }
        return (try? JSONSerialization.data(withJSONObject: lines)) ?? Data()
    }

    static func decode(_ data: Data) -> [ComposerPart]? {
        guard let lines = try? JSONSerialization.jsonObject(with: data) as? [[String]] else { return nil }
        return lines.compactMap { line in
            switch line.first {
            case "t" where line.count == 2: return .text(text: line[1])
            case "m" where line.count == 3: return .mention(text: line[1], name: line[2])
            default: return nil
            }
        }
    }
}

/// The text view in the composer's glass, in a scroll view that grows with the text up to six lines and scrolls
/// beyond.
struct ComposerField: NSViewRepresentable {
    let composer: ComposerModel
    @Binding var height: CGFloat

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .noBorder
        let text = ComposerTextView(usingTextLayoutManager: true)
        text.configure()
        text.composer = composer
        text.placeholder = composer.placeholder
        text.setAccessibilityLabel(composer.placeholder)
        text.heightChanged = { value in
            DispatchQueue.main.async { height = value }
        }
        scroll.documentView = text
        composer.textView = text
        DispatchQueue.main.async {
            composer.restoreDraft()
            text.reportHeight()
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let text = scroll.documentView as? ComposerTextView else { return }
        text.placeholder = composer.placeholder
        if composer.textView !== text { composer.textView = text }
    }
}

/// The Format menu's marks (docs/mac-design.md, "The menu bar"), each written as Talk's Markdown.
enum FormatMark: CaseIterable {
    case bold, italic, strikethrough, code, codeBlock, quote, bulletedList, numberedList, link
}
