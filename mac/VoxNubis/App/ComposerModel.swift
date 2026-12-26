import AppKit
import Foundation
import Observation
import UniformTypeIdentifiers
import VoxCore

/// The open conversation's composer (ROADMAP.md, M3, step 6; docs/mac-design.md, "The composer"; ARCHITECTURE.md, "The
/// composer on the Mac"): what the text view (`ComposerTextView`) and its glass (`Composer`) show and do. The rules are
/// the core's, through the bridge's `Conversation` (what a reply or an edit is and its bar, Return, Escape, the draft,
/// the mention list's word, a message's text to edit, Up's message); this model holds what only the Mac has: the
/// text view, the shelf of pasted files, the mention list's choices, Send Later's times.
@MainActor
@Observable
final class ComposerModel {
    /// A file waiting on the shelf above the field until Return sends it or Escape drops it.
    struct ShelfItem: Identifiable, Equatable {
        let id = UUID()
        let url: URL
        let reference: String
        /// The app wrote it (a pasted picture): deleted if dropped.
        let own: Bool
        var name: String { url.lastPathComponent }
    }

    /// What the bar above the field says (`Replying to ...`, `Editing message`); none for a new message.
    private(set) var bar: String?
    private(set) var shelf: [ShelfItem] = []
    /// The field holds text (not only spaces).
    private(set) var hasText = false
    /// The mention list's matches for the word after `@`, and the one chosen.
    private(set) var mentions: [MentionChoice] = []
    var mentionSelection = 0
    /// Where the mention list opens: the caret's place in the field, from its leading edge.
    private(set) var mentionX: CGFloat = 0
    /// Files are dragged over the conversation: the drop highlight names it.
    var dropTargeted = false
    /// Send Later's Custom… sheet.
    var choosingTime = false
    /// The field has the keyboard's focus: the Format menu acts on its selection.
    var focused = false
    var photosPicking = false

    @ObservationIgnored weak var timeline: TimelineModel?
    @ObservationIgnored weak var textView: ComposerTextView?
    @ObservationIgnored private var draftTask: Task<Void, Never>?
    @ObservationIgnored private var mentionTask: Task<Void, Never>?
    /// The word the mention list was asked for, and where its `@` starts in the field.
    @ObservationIgnored private var mentionWord: (query: String, start: Int)?
    @ObservationIgnored private var restored = false

    let name: String
    /// The voice message recorder in the field's place (`VoiceRecorderModel`).
    let voice = VoiceRecorderModel()

    init(name: String) {
        self.name = name
        voice.composer = self
    }

    private var conversation: Conversation? { timeline?.conversation }

    /// "Message Design review", with more than one account "Message Design review as Work" (the core's words).
    var placeholder: String {
        let label = timeline.map { AppModel.shared.label(ofNamed: $0.token)?.text ?? "" } ?? ""
        return composerPlaceholder(name: name, label: label)
    }
    /// The field is there with its draft back: a reply started now is not replaced by the draft's.
    var ready: Bool { restored }
    var mentionsOpen: Bool { !mentions.isEmpty }
    var isEditing: Bool { conversation?.isEditing() ?? false }
    /// Send Later needs text, not an edit, and writing allowed here.
    var canSendLater: Bool { hasText && !isEditing && mayWrite }
    var canSend: Bool { (hasText || !shelf.isEmpty) && mayWrite }
    /// The person may write here, and send files (the core's `allowed`, with the conversation's row).
    var mayWrite: Bool { timeline?.here?.write.usable ?? true }
    var mayAttach: Bool { timeline?.here?.attach ?? true }

    // MARK: The field's text

    private var parts: [ComposerPart] { textView.map { ComposerText.parts($0.attributedString()) } ?? [] }

    func setText(_ parts: [ComposerPart]) {
        textView?.setParts(parts)
        textChanged(saving: false)
    }

    /// The draft back in the field, once the conversation is open and the text view is there.
    func restoreDraft() {
        guard !restored, let conversation, textView != nil else { return }
        restored = true
        if let parts = conversation.restoreDraft() {
            textView?.setParts(parts)
            Log.app.info("composer: draft restored")
        }
        bar = conversation.composerBar()
        textChanged(saving: false)
    }

    /// The text changed: the send button, typing, the draft (once typing rests a moment) and the mention list follow.
    func textChanged(saving: Bool = true) {
        let text = textView.map { ComposerText.sentText($0.attributedString()) } ?? ""
        hasText = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        conversation?.typed(hasText: hasText)
        if saving { scheduleDraft() }
        updateMentions()
    }

    private func scheduleDraft() {
        draftTask?.cancel()
        draftTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled else { return }
            self?.saveDraft()
        }
    }

    /// The composer gives way to the line that says why the person cannot write here: nothing typed is lost, as the
    /// draft keeps it and the field brings it back when writing is allowed again.
    func silenced() {
        closeMentions()
        saveDraft()
        restored = false
        focused = false
    }

    /// Keeps the draft now: when the conversation closes, or the reply changes.
    func saveDraft() {
        draftTask?.cancel()
        draftTask = nil
        // Without the field (it gave way to the line in its place), there is nothing newer than the draft kept.
        guard restored, let conversation, textView != nil else { return }
        conversation.saveDraft(parts: parts)
    }

    // MARK: Replies and edits

    func startReply(_ message: Int64) {
        conversation?.startReply(id: message)
        bar = conversation?.composerBar()
        saveDraft()
        focus()
        sayBar()
    }

    /// Reply Privately, in this one-to-one: a reply to the group's message `start` names, its bar "Replying privately
    /// to Ben: ..." (`vox_core::private_reply`); sending carries the group's message, so the quote names the group.
    func startPrivateReply(_ start: PrivateReplyStart) {
        conversation?.startPrivateReply(messageId: start.messageId, from: start.from, label: start.label)
        bar = conversation?.composerBar()
        saveDraft()
        focus()
        sayBar()
    }

    func startEdit(_ message: Int64) {
        guard let conversation else { return }
        // What was typed for a new message stays in its draft, as Linux keeps it, and comes back after the edit.
        saveDraft()
        let parts = conversation.startEdit(id: message)
        bar = conversation.composerBar()
        if let parts { setText(parts) }
        focus()
        sayBar()
    }

    /// The bar's cross: the reply or the edit ends; an edit's text leaves the field, and the draft comes back.
    func endContext() {
        guard let conversation else { return }
        let wasEditing = conversation.endContext()
        bar = nil
        if wasEditing {
            setText(conversation.restoreDraft() ?? [])
            bar = conversation.composerBar()
        } else {
            saveDraft()
        }
        focus()
    }

    /// Up in an empty field edits one's own last message. Whether it did.
    func editLast() -> Bool {
        guard !hasText, shelf.isEmpty, let id = conversation?.lastOwnMessage() else { return false }
        startEdit(id)
        return true
    }

    /// Escape: the mention list, then the shelf, then the reply or the edit (the core's order). Whether it took it.
    func escape() -> Bool {
        guard let conversation else { return false }
        switch conversation.escape(mentionsOpen: mentionsOpen, shelfWaiting: !shelf.isEmpty) {
        case .mentions:
            closeMentions()
        case .shelf:
            dropShelf()
        case .context(let editTextGoes):
            bar = nil
            if editTextGoes {
                setText(conversation.restoreDraft() ?? [])
                bar = conversation.composerBar()
            } else {
                saveDraft()
            }
        case .nothing:
            return false
        }
        return true
    }

    /// A pending message taken back with Edit: into the field to change and send again, replying to what it replied
    /// to; a private reply (`replyFrom`, its group) as a private reply again, its bar naming the message without its
    /// text, as Linux's. Where something is typed already, it goes on after it, so nothing is lost (as on Linux).
    func takenBack(_ text: String, replyTo: Int64?, replyFrom: String?) {
        guard let textView else { return }
        if hasText || !shelf.isEmpty || isEditing {
            textView.append("\n" + text)
        } else {
            if let replyTo, let replyFrom {
                conversation?.startPrivateReply(messageId: replyTo, from: replyFrom, label: "")
            } else if let replyTo {
                conversation?.startReply(id: replyTo)
            }
            bar = conversation?.composerBar()
            setText([.text(text: text)])
        }
        saveDraft()
        focus()
    }

    /// An edit the server refused: back in the field to try again where it is free; else the reason says so and the
    /// text is kept on the pasteboard's reach through the problem bar.
    func editFailed(_ id: Int64, text: String, reason: String) {
        if !hasText && shelf.isEmpty && !isEditing {
            _ = conversation?.startEdit(id: id)
            bar = conversation?.composerBar()
            setText([.text(text: text)])
            timeline?.problem = failureBecause(attempt: .edit, why: reason)
        } else {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            timeline?.problem = tr("{failure} Its text is on the clipboard.", ["failure": failureBecause(attempt: .edit, why: reason)], comment: "When an edit was refused and its text was copied. {failure} is the sentence that says why.")
        }
    }

    /// The conversation's other view changed the draft (the call window's Chat inspector, or the main window): this
    /// field follows with its text and the reply being written, not kept again, as the other view kept it
    /// (ARCHITECTURE.md, "One conversation in two places"). The bridge tells none while an edit is written here.
    func followDraft(_ parts: [ComposerPart], bar: String?) {
        guard restored, let textView else { return }
        if ComposerText.parts(textView.attributedString()) != parts {
            textView.setParts(parts)
        }
        // The text view's change would keep it again in a moment: it is kept already.
        draftTask?.cancel()
        draftTask = nil
        self.bar = bar
        textChanged(saving: false)
        Log.app.info("composer: followed the other view's draft")
    }

    /// A reply kept in the draft was named once its message came.
    func barChanged(_ bar: String?) {
        self.bar = bar
    }

    // MARK: Sending

    /// Return: the shelf's files first, then the text, or the edit.
    func submit() {
        guard let conversation, let textView else { return }
        if mentionsOpen {
            pickMention(mentionSelection)
            return
        }
        let files = shelf.map { OutgoingFile(reference: $0.reference, name: $0.name) }
        let outcome = conversation.submit(parts: ComposerText.parts(textView.attributedString()), files: files)
        switch outcome {
        case .nothing:
            return
        case .sent(let intoOpenThread):
            shelf = []
            textView.setParts([])
            if !intoOpenThread { timeline?.table?.scrollToBottom() }
        case .edited:
            textView.setParts([])
            // What was typed before the edit comes back.
            textView.setParts(conversation.restoreDraft() ?? [])
        }
        bar = conversation.composerBar()
        textChanged(saving: false)
        Log.app.info("composer: sent \(files.count, privacy: .public) files and text")
    }

    /// Files chosen with Files… or dropped: sent at once, the first replying where a reply is being written.
    func send(urls: [URL]) {
        guard let conversation, mayAttach else { return }
        let files = urls.compactMap { url in OutgoingFiles.reference(for: url).map { OutgoingFile(reference: $0, name: url.lastPathComponent) } }
        guard !files.isEmpty else {
            if !urls.isEmpty { timeline?.problem = failureFound(.sendFile, .local) }
            return
        }
        let toFoot = conversation.sendFiles(files: files)
        bar = conversation.composerBar()
        saveDraft()
        if toFoot { timeline?.table?.scrollToBottom() }
        Log.app.info("composer: sent \(files.count, privacy: .public) files")
    }

    /// Files… (⇧⌘A): the open panel, its choice sent at once.
    func chooseFiles() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.prompt = tr("Send", comment: "The button of the panel that chooses files to send.")
        panel.message = tr("Choose files to send to {name}.", ["name": name], comment: "The line at the top of the panel that chooses files to send. {name} is the conversation's name.")
        let window = textView?.window ?? NSApp.keyWindow
        let handle: (NSApplication.ModalResponse) -> Void = { [weak self] response in
            // Back to typing either way, as after any sheet.
            self?.focus()
            guard response == .OK else { return }
            self?.send(urls: panel.urls)
        }
        if let window { panel.beginSheetModal(for: window, completionHandler: handle) } else { handle(panel.runModal()) }
    }

    /// Send Later at `date`: scheduled on the server; the field empties once the server has it. A time already gone
    /// (a menu or sheet left open past it) is refused in the core's words (`vox_core::send_later`).
    func sendLater(at date: Date) {
        guard let conversation, let textView, canSendLater else { return }
        if let why = Later.refusal(date) {
            timeline?.problem = why
            return
        }
        let parts = ComposerText.parts(textView.attributedString())
        let when = Later.seconds(date)
        Task {
            do {
                try await conversation.sendLater(parts: parts, sendAt: when)
                textView.setParts([])
                bar = conversation.composerBar()
                textChanged(saving: false)
                timeline?.notice = tr("Scheduled for {when}", ["when": date.formatted(date: .abbreviated, time: .shortened)], comment: "Said once a message is scheduled. {when} is the date and time it will be sent.")
                Log.app.info("composer: scheduled a message")
            } catch {
                // The text stays in the field, so nothing typed is lost.
                timeline?.problem = error.saying(.schedule)
            }
        }
    }

    // MARK: The shelf

    /// Pasted files and pictures wait on the shelf; text and links are the field's.
    func shelve(_ urls: [URL], own: Bool) {
        let before = shelf.count
        for url in urls {
            guard let reference = OutgoingFiles.reference(for: url) else { continue }
            shelf.append(ShelfItem(url: url, reference: reference, own: own))
        }
        focus()
        // The shelf grows above the field, out of VoiceOver's way: it is said.
        if shelf.count > before, let window = textView?.window {
            let words = shelfLabel
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { VoiceOver.say(words, from: window) }
        }
    }

    /// What VoiceOver calls the shelf, and says as files join it.
    var shelfLabel: String {
        tr(one: "{count} file to send. Return sends it, Escape removes it.", other: "{count} files to send. Return sends them, Escape removes them.", count: shelf.count, comment: "What VoiceOver calls the files waiting in the composer.")
    }

    func remove(_ item: ShelfItem) {
        shelf.removeAll { $0.id == item.id }
        if item.own { OutgoingFiles.discard(item.url) }
    }

    func dropShelf() {
        for item in shelf where item.own { OutgoingFiles.discard(item.url) }
        shelf = []
    }

    /// A paste: files copied in Finder, or a picture with no text beside it (a screenshot, an image copied in Safari),
    /// wait on the shelf. Whether it took the paste; text is the field's.
    func paste(from pasteboard: NSPasteboard) -> Bool {
        let files = Self.fileURLs(on: pasteboard)
        let picture = pasteboard.string(forType: .string) == nil ? NSImage(pasteboard: pasteboard) : nil
        if (!files.isEmpty || picture != nil) && !mayAttach {
            // Files may not be sent here (`Here.attach`): nothing is shelved.
            NSSound.beep()
            return true
        }
        if !files.isEmpty {
            shelve(files, own: false)
            return true
        }
        if let image = picture {
            if let url = OutgoingFiles.write(image: image) { shelve([url], own: true) } else { timeline?.problem = failureFound(.sendFile, .local) }
            return true
        }
        return false
    }

    /// The + menu's Paste from Clipboard: the image on the pasteboard waits on the shelf, as a paste of it does, even
    /// with text beside it (a paste would take the text then).
    func pasteImage() {
        let board = NSPasteboard.general
        let files = ClipboardImage.imageFiles(on: board)
        if !files.isEmpty {
            shelve(files, own: false)
        } else if let image = NSImage(pasteboard: board), let url = OutgoingFiles.write(image: image) {
            shelve([url], own: true)
        } else {
            timeline?.problem = failureFound(.sendFile, .local)
        }
    }

    /// A drop on the conversation or the field: files and pictures are sent; links and text go into the field.
    /// Whether it took the drop.
    func drop(from pasteboard: NSPasteboard) -> Bool {
        let files = Self.fileURLs(on: pasteboard)
        if !files.isEmpty {
            guard mayAttach else { return false }
            send(urls: files)
            return true
        }
        guard mayWrite else { return false }
        if let image = NSImage(pasteboard: pasteboard), pasteboard.availableType(from: [.png, .tiff]) != nil,
           pasteboard.string(forType: .string) == nil {
            guard mayAttach else { return false }
            if let url = OutgoingFiles.write(image: image) { send(urls: [url]) } else { timeline?.problem = failureFound(.sendFile, .local) }
            return true
        }
        if let link = (pasteboard.readObjects(forClasses: [NSURL.self], options: nil) as? [URL])?.first(where: { !$0.isFileURL }) {
            insert(link.absoluteString)
            return true
        }
        if let text = pasteboard.string(forType: .string)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty {
            insert(text)
            return true
        }
        return false
    }

    /// Text put in at the caret, with a space before it where it would run on from a word.
    func insert(_ text: String) {
        guard let textView else { return }
        let string = textView.string as NSString
        let caret = textView.selectedRange().location
        let before = caret > 0 && caret <= string.length ? string.substring(with: NSRange(location: caret - 1, length: 1)) : nil
        textView.insertText(spacedText(before: before, text: text), replacementRange: textView.selectedRange())
        focus()
    }

    static func fileURLs(on pasteboard: NSPasteboard) -> [URL] {
        (pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
    }

    // MARK: Mentions

    /// The word after `@` at the caret (the core's rule) asks the server who matches, once typing rests.
    private func updateMentions() {
        guard let textView, textView.selectedRange().length == 0 else { return closeMentions() }
        let caret = textView.selectedRange().location
        let before = (textView.string as NSString).substring(to: min(caret, (textView.string as NSString).length))
        guard let query = mentionQuery(beforeCaret: before) else { return closeMentions() }
        mentionWord = (query, caret - (query as NSString).length - 1)
        mentionX = textView.caretX()
        mentionTask?.cancel()
        mentionTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled, let conversation = self?.conversation else { return }
            let found = (try? await conversation.mentionChoices(query: query)) ?? []
            guard !Task.isCancelled, let self, self.mentionWord?.query == query else { return }
            self.mentions = found
            self.mentionSelection = 0
        }
    }

    func closeMentions() {
        mentionTask?.cancel()
        mentionWord = nil
        mentions = []
    }

    func moveMention(by step: Int) {
        guard !mentions.isEmpty else { return }
        mentionSelection = max(0, min(mentions.count - 1, mentionSelection + step))
    }

    /// The chosen person replaces `@` and the word as a token, with a space after it.
    func pickMention(_ index: Int) {
        guard let textView, let word = mentionWord, index < mentions.count else { return closeMentions() }
        let choice = mentions[index]
        let caret = textView.selectedRange().location
        let range = NSRange(location: word.start, length: max(0, caret - word.start))
        let token = NSMutableAttributedString(attributedString: ComposerText.token(text: choice.text, name: choice.name))
        token.append(NSAttributedString(string: " ", attributes: ComposerText.typingAttributes))
        textView.replace(range, with: token)
        closeMentions()
        Log.app.info("composer: a mention token put in")
    }

    /// The field takes the focus; false while it is not drawn (or not in a window).
    @discardableResult func focus() -> Bool {
        guard let textView, let window = textView.window else { return false }
        return window.makeFirstResponder(textView)
    }

    /// A reply or an edit started: VoiceOver says the bar over the field ("Replying to Ben: ..."), after the field
    /// it moved to, as the bar is drawn but not focused.
    private func sayBar() {
        guard let bar, let window = textView?.window else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { VoiceOver.say(bar, from: window) }
    }

    /// The Format menu: Talk's Markdown on the field's selection (`ComposerTextView.format`).
    func format(_ mark: FormatMark) {
        guard let textView, focused else { return }
        textView.format(mark)
    }

    /// The emoji button: the system's Character Viewer, into the field, as Messages' button opens it.
    /// The composer's emoji button, where the palette is placed (`ComposerTextView.paletteAnchor`).
    @ObservationIgnored weak var emojiButton: NSView?

    /// The system's emoji palette (the Character Viewer, with its Describe an Emoji search), placed at the emoji
    /// button, as Messages places it; what is chosen goes into the field.
    func showCharacterViewer() {
        focus()
        if let button = emojiButton, let window = button.window {
            textView?.paletteAnchor = window.convertToScreen(button.convert(button.bounds, to: nil))
        }
        NSApp.orderFrontCharacterPalette(textView)
    }
}
