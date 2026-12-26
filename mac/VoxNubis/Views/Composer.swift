import AppKit
import PhotosUI
import QuickLookThumbnailing
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// The composer at the conversation's foot (docs/mac-design.md, "The composer"), laid out and sized as Messages'
/// compose field is on macOS 27: the + button in a 30-point glass circle at the leading side, the field in a glass
/// capsule as tall as a one-line bubble, writing at the bubbles' size, the emoji button in a 30-point glass circle at
/// the trailing side, which opens the system's emoji palette at itself. The reply or edit line and the shelf of pasted files sit
/// inside the field's glass, one shape, as Messages has it; the send arrow shows in the field once there is something
/// to send (Return sends; Messages shows none, a mouse needs one). Liquid Glass for these controls over the content,
/// and nothing else (HIG, "Materials"). It shows only where the person may write (`Here.silence` is none); the + menu
/// offers files and polls where the core's `Here` does, as Linux's Add menu.
struct Composer: View {
    @Bindable var composer: ComposerModel
    let here: Here
    @State private var height: CGFloat = 30
    @State private var photos: [PhotosPickerItem] = []
    @State private var laterDate = Later.tomorrowMorning()

    /// The round buttons beside the field, as Messages' (measured against macOS 27's, docs/mac-design.md).
    static let button: CGFloat = 30
    /// The field's height on one line: a one-line bubble's.
    static let field: CGFloat = 36

    /// Up to six lines, then the field scrolls.
    private var fieldHeight: CGFloat {
        let line = ComposerText.font.boundingRectForFont.height
        return min(max(height, 30), ceil(line * 6) + 10)
    }

    var body: some View {
        HStack(alignment: .bottom, spacing: 10) {
            plusMenu
            field
            Button { composer.showCharacterViewer() } label: {
                Image(systemName: "face.smiling").font(.system(size: 16)).frame(width: Self.button, height: Self.button)
            }
            .buttonStyle(.glass)
            .buttonBorderShape(.circle)
            .background(ViewGrabber { composer.emojiButton = $0 })
            .padding(.bottom, 3)
            .help(tr("Emoji & Symbols (⌃⌘Space)", comment: "The tooltip of the composer's emoji button, as macOS names its character viewer, with its key."))
            .accessibilityLabel(tr("Emoji & Symbols", comment: "What VoiceOver calls the composer's emoji button, as macOS names its character viewer."))
        }
        .padding(.horizontal, 12).padding(.bottom, 10).padding(.top, 4)
        .overlay(alignment: .topLeading) { mentionList }
        .photosPicker(isPresented: $composer.photosPicking, selection: $photos, matching: .any(of: [.images, .videos]))
        .onChange(of: photos) { _, items in
            guard !items.isEmpty else { return }
            photos = []
            Task { await sendPhotos(items) }
        }
        .sheet(isPresented: $composer.choosingTime) { laterSheet }
        // Back to typing once a sheet or the menu's picker closes: focus otherwise stays nowhere.
        // Custom… from the + menu or Message > Send Later: the sheet starts at tomorrow morning (9:00).
        .onChange(of: composer.choosingTime) { _, open in if open { laterDate = Later.tomorrowMorning() } else { composer.focus() } }
        .onChange(of: composer.photosPicking) { _, open in if !open { composer.focus() } }
        // Another conversation, or none: a recording never sent goes.
        .onDisappear { composer.voice.close() }
    }

    // MARK: The + menu

    private var plusMenu: some View {
        Menu {
            // With their symbols, as Messages' + menu has them; macOS leaves a menu's symbols out unless asked.
            Group {
                // Where the server takes files from the person here (`Here.attach`); else not offered.
                if here.attach {
                    Button(tr("Photos…", comment: "The composer's + menu: sends pictures from the Photos library."), systemImage: "photo.on.rectangle") { composer.photosPicking = true }
                    // ⇧⌘A is File > Attach Files…, Mail's key (`ComposerCommands`).
                    Button(tr("Files…", comment: "The composer's + menu: sends files chosen in a panel."), systemImage: "doc") { composer.chooseFiles() }
                    // Only while the pasteboard holds an image; it waits on the shelf, as ⌘V puts it.
                    if ClipboardImage.shared.available {
                        Button(tr("Paste from Clipboard", comment: "The composer's + menu: sends the picture on the clipboard."), systemImage: "doc.on.clipboard") { composer.pasteImage() }
                    }
                }
                // Where polls may be made (not in a one-to-one, `Here.polls`), as Linux's Add menu.
                if here.polls {
                    Button(tr("Poll…", comment: "The composer's + menu: makes a poll."), systemImage: "chart.bar.xaxis") { composer.timeline?.creatingPoll = true }
                }
                // A thread started with a title, where Talk allows it (`Here.startThread`).
                if here.startThread {
                    Button(tr("New Thread…", comment: "The composer's + menu: starts a thread."), systemImage: "bubble.left.and.text.bubble.right") { composer.timeline?.startingThread = true }
                }
                if here.attach || here.polls || here.startThread { Divider() }
                Menu(tr("Send Later", comment: "A Message menu submenu: the composer's message sent at a later time."), systemImage: "clock") {
                    Button(tr("In an Hour", comment: "An item of Remind Me and Send Later: an hour from now.")) { composer.sendLater(at: Later.inAnHour()) }
                    Button(Later.words.tomorrow) { composer.sendLater(at: Later.tomorrowMorning()) }
                    Divider()
                    Button(tr("Custom…", comment: "An item of Send Later: choose the date and time.")) { composer.choosingTime = true }
                }
                .disabled(!composer.canSendLater)
            }
            .labelStyle(.titleAndIcon)
        } label: {
            Image(systemName: "plus").font(.system(size: 15, weight: .medium)).frame(width: Self.button, height: Self.button)
        }
        .menuStyle(.button)
        .menuIndicator(.hidden)
        .buttonStyle(.glass)
        .buttonBorderShape(.circle)
        .fixedSize()
        .padding(.bottom, 3)
        .onHover { if $0 { ClipboardImage.shared.check() } }
        .help(here.attach ? tr("Attach or Send Later", comment: "The tooltip of the composer's + menu.") : tr("Send Later", comment: "A Message menu submenu: the composer's message sent at a later time."))
        .accessibilityLabel(here.attach ? tr("Attach", comment: "What VoiceOver calls the composer's + menu.") : tr("Send Later", comment: "A Message menu submenu: the composer's message sent at a later time."))
    }

    // MARK: The field

    private var field: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let bar = composer.bar {
                HStack(spacing: 6) {
                    Image(systemName: composer.isEditing ? "pencil" : "arrowshape.turn.up.left").foregroundStyle(.secondary)
                    Text(bar).lineLimit(1).truncationMode(.tail)
                    Spacer(minLength: 0)
                    Button { composer.endContext() } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary) }
                        .buttonStyle(.plain)
                        .help(composer.isEditing ? tr("Cancel the Edit (Escape)", comment: "The tooltip of the cross over the composer while a message is edited, with its key.") : tr("Cancel the Reply (Escape)", comment: "The tooltip of the cross over the composer while replying, with its key."))
                        .accessibilityLabel(composer.isEditing ? tr("Cancel the Edit", comment: "What VoiceOver calls the cross over the composer while a message is edited.") : tr("Cancel the Reply", comment: "What VoiceOver calls the cross over the composer while replying."))
                }
                .font(.callout)
                .padding(.top, 4)
            }
            if !composer.shelf.isEmpty { Shelf(composer: composer) }
            HStack(alignment: .bottom, spacing: 6) {
                // The recorder takes the field's place while busy; the field stays underneath, as it is.
                ComposerField(composer: composer, height: $height)
                    .frame(height: composer.voice.busy ? 30 : fieldHeight)
                    .opacity(composer.voice.busy ? 0 : 1)
                    .allowsHitTesting(!composer.voice.busy)
                    .accessibilityHidden(composer.voice.busy)
                    .overlay {
                        if composer.voice.busy { RecorderBar(voice: composer.voice) }
                    }
                if composer.canSend && !composer.voice.busy {
                    Button { composer.submit() } label: {
                        Image(systemName: "arrow.up.circle.fill").font(.system(size: 22)).symbolRenderingMode(.palette)
                            .foregroundStyle(.white, Color.accentColor)
                    }
                    .buttonStyle(.plain)
                    .padding(.bottom, 4)
                    .help(composer.isEditing ? tr("Save the Edit (Return)", comment: "The tooltip of the send button while a message is edited, with its key.") : tr("Send (Return)", comment: "The tooltip of the send button, with its key."))
                    .accessibilityLabel(composer.isEditing ? tr("Save the Edit", comment: "What VoiceOver calls the send button while a message is edited.") : tr("Send", comment: "What VoiceOver calls the send button."))
                } else if composer.voice.busy || (composer.mayAttach && !composer.isEditing) {
                    // A voice message, where files may be sent (`Here.attach`), as the + menu offers them.
                    RecordButton(voice: composer.voice)
                }
            }
        }
        .padding(.leading, 14).padding(.trailing, 6).padding(.vertical, 3)
        .frame(minHeight: Self.field)
        .glassEffect(.regular, in: fieldShape)
    }

    private var fieldShape: AnyShape {
        composer.bar == nil && composer.shelf.isEmpty && fieldHeight <= 32 ? AnyShape(Capsule()) : AnyShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    // MARK: Mentions

    @ViewBuilder private var mentionList: some View {
        if composer.mentionsOpen {
            MentionList(composer: composer)
                // Above the field, from the caret's place: the field is at the window's foot, so the list opens
                // upwards. A frame with no height, the list at its foot, puts the list's foot at the composer's top.
                .fixedSize(horizontal: false, vertical: true)
                .frame(height: 0, alignment: .bottomLeading)
                .offset(x: 58 + min(composer.mentionX, 400), y: -2)
                .transition(.opacity)
        }
    }

    // MARK: Send Later's Custom…

    private var laterSheet: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(tr("Send Later", comment: "A Message menu submenu: the composer's message sent at a later time.")).font(.headline).frame(maxWidth: .infinity)
            DatePicker(tr("Send at", comment: "What VoiceOver calls the date picker of a scheduled message."), selection: $laterDate, in: Date()..., displayedComponents: [.date, .hourAndMinute])
                .datePickerStyle(.graphical)
                .labelsHidden()
            // The same time as fields, to be typed: the clock alone is hard to set to the minute.
            DatePicker(tr("Send at", comment: "What VoiceOver calls the date picker of a scheduled message."), selection: $laterDate, in: Date()..., displayedComponents: [.date, .hourAndMinute])
                .datePickerStyle(.stepperField)
                .labelsHidden()
                .frame(maxWidth: .infinity)
            // The time chosen in words, or why it cannot be (the core's), as Linux's sheet says it under its picker.
            let refusal = Later.refusal(laterDate)
            Text(refusal ?? laterDate.formatted(date: .complete, time: .shortened))
                .font(.callout)
                .foregroundStyle(refusal == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
            HStack {
                Spacer()
                Button(tr("Cancel", comment: "The button that closes a sheet without doing anything."), role: .cancel) { composer.choosingTime = false }
                    .keyboardShortcut(.cancelAction)
                Button(tr("Send Later", context: "button", comment: "The button of Send Later's sheet that schedules the message.")) {
                    composer.choosingTime = false
                    composer.sendLater(at: laterDate)
                }
                .keyboardShortcut(.defaultAction)
                .disabled(refusal != nil)
                .accessibilityHint(refusal ?? "")
            }
        }
        .padding(20)
        .frame(width: 320)
    }

    /// Photos chosen in the system's picker: each copied into the app's container, then sent, as choosing is the act
    /// of sending.
    private func sendPhotos(_ items: [PhotosPickerItem]) async {
        var urls: [URL] = []
        for item in items {
            if let picked = try? await item.loadTransferable(type: PickedFile.self) { urls.append(picked.url) }
        }
        if urls.count < items.count { composer.timeline?.problem = failureFound(.sendFile, .local) }
        composer.send(urls: urls)
    }
}

/// A photo from the picker as a file of the app's own, keeping its name.
struct PickedFile: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { received in
            let data = try Data(contentsOf: received.file)
            guard let url = OutgoingFiles.write(data: data, name: received.file.lastPathComponent) else { throw CocoaError(.fileWriteUnknown) }
            return PickedFile(url: url)
        }
    }
}

/// The files pasted, waiting above the field: a thumbnail each with its name and a button to take it off. Return sends
/// them, Escape drops them all.
struct Shelf: View {
    let composer: ComposerModel

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(composer.shelf) { item in
                    VStack(spacing: 3) {
                        ShelfThumbnail(url: item.url)
                            .overlay(alignment: .topTrailing) {
                                Button { composer.remove(item) } label: {
                                    Image(systemName: "xmark.circle.fill").symbolRenderingMode(.palette)
                                        .foregroundStyle(.white, Color.black.opacity(0.55))
                                }
                                .buttonStyle(.plain)
                                .offset(x: 5, y: -5)
                                .help(tr("Remove “{name}”", ["name": item.name], comment: "The tooltip of the cross on a file waiting in the composer. {name} is the file's name."))
                                .accessibilityLabel(tr("Remove {name}", ["name": item.name], comment: "What VoiceOver calls the cross on a file waiting in the composer. {name} is the file's name."))
                            }
                        Text(item.name).font(.caption2).lineLimit(1).truncationMode(.middle).frame(maxWidth: 64)
                            .foregroundStyle(.secondary)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(item.name)
                }
            }
            .padding(.top, 8).padding(.trailing, 6)
        }
        .accessibilityLabel(composer.shelfLabel)
    }
}

/// A file's thumbnail as Finder and Quick Look draw it: a picture or a film fills its square; a document's page is
/// shown whole with a hairline round it, as Finder draws one, since a white page is lost on the light field.
struct ShelfThumbnail: View {
    let url: URL
    @State private var image: NSImage?

    private var isPicture: Bool {
        guard let type = UTType(filenameExtension: url.pathExtension) else { return false }
        return type.conforms(to: .image) || type.conforms(to: .movie)
    }

    var body: some View {
        Group {
            if let image, isPicture {
                Image(nsImage: image).resizable().aspectRatio(contentMode: .fill)
                    .frame(width: 52, height: 52)
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            } else if let image {
                Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
                    .overlay(Rectangle().strokeBorder(Color(nsColor: .separatorColor), lineWidth: 0.5))
                    .frame(width: 52, height: 52)
            } else {
                Image(nsImage: NSWorkspace.shared.icon(forFile: url.path(percentEncoded: false))).resizable()
                    .frame(width: 52, height: 52)
            }
        }
        .task(id: url) {
            let request = QLThumbnailGenerator.Request(fileAt: url, size: CGSize(width: 104, height: 104), scale: 2, representationTypes: .thumbnail)
            image = try? await QLThumbnailGenerator.shared.generateBestRepresentation(for: request).nsImage
        }
    }
}

/// The mention list: the people the word after `@` matches, with their pictures; the arrow keys move the choice,
/// Return or Tab picks it, a click too, Escape closes it. The chosen row is drawn as a selected row, as Go to
/// Conversation's is.
struct MentionList: View {
    let composer: ComposerModel

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(composer.mentions.enumerated()), id: \.offset) { index, choice in
                let chosen = index == composer.mentionSelection
                Button { composer.pickMention(index) } label: {
                    HStack(spacing: 8) {
                        MentionPicture(choice: choice, conversation: composer.timeline?.conversation)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(choice.name).lineLimit(1)
                            if let details = choice.details, !details.isEmpty {
                                Text(details).font(.caption).lineLimit(1).foregroundStyle(chosen ? Color.white.opacity(0.85) : .secondary)
                            }
                        }
                        Spacer(minLength: 0)
                    }
                    .foregroundStyle(chosen ? Color.white : Color.primary)
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(chosen ? Color(nsColor: .selectedContentBackgroundColor) : .clear))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(choice.name)
                .accessibilityAddTraits(chosen ? .isSelected : [])
            }
        }
        .padding(5)
        .frame(width: 260)
        .glassEffect(.regular, in: .rect(cornerRadius: 12))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("People to mention", comment: "What VoiceOver calls the list of people that shows after @ in the composer."))
    }
}

/// A mention choice's picture: a user's own, else initials, or a symbol for a group or everyone.
struct MentionPicture: View {
    let choice: MentionChoice
    let conversation: Conversation?
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let fallback: PictureCircle.Fallback = choice.source == "calls" ? .symbol("person.3.fill")
            : choice.source.hasPrefix("group") || choice.source == "teams" ? .symbol("person.2.fill") : .initials(choice.name)
        PictureCircle(drawn: drawn, fallback: fallback, size: 24)
            .task(id: "\(choice.id):\(colorScheme == .dark)") {
                guard choice.source == "users", let conversation else { return }
                drawn = await Pictures.shared.person(choice.id, dark: colorScheme == .dark, points: 24, conversation: conversation)
            }
            .accessibilityHidden(true)
    }
}
