import SwiftUI

/// The share extension's sheet, in the system's share sheet: the message (the shared text and link, editable), the
/// files shared, a search over the conversations and their list, Cancel and Send. macOS's own compose sheet
/// (`SLComposeServiceViewController`) has no place for a choice of conversation, so this is a SwiftUI form with the
/// system's controls.
struct ShareSheet: View {
    @Bindable var model: ShareModel
    @Environment(\.colorScheme) private var colorScheme
    static let size = CGSize(width: 440, height: 520)

    private var appName: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Vox Nubis"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tr("Share to {app}", ["app": appName], comment: "The title of the share extension's sheet. {app} is Vox Nubis's name."))
                .font(.headline)
                .frame(maxWidth: .infinity)
            TextEditor(text: $model.text)
                .font(.body)
                .frame(height: 84)
                .scrollContentBackground(.hidden)
                .padding(4)
                .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .textBackgroundColor)))
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.3)))
                .accessibilityLabel(tr("Message", comment: "What VoiceOver calls the share extension's field with the text to send."))
            if !model.files.isEmpty {
                Label(model.files.count == 1 ? model.fileNames[0]
                        : tr(one: "{count} file", other: "{count} files", count: model.files.count, comment: "The share extension: how many files are shared."),
                      systemImage: "paperclip")
                    .lineLimit(1)
                    .foregroundStyle(.secondary)
            }
            if model.targets == nil {
                ContentUnavailableView(tr("Sign in to Vox Nubis", comment: "The share extension, when the app has no account signed in."), systemImage: "person.crop.circle.badge.questionmark",
                                       description: Text(tr("Open Vox Nubis and sign in, then share again.", comment: "Under Sign in to Vox Nubis in the share extension.")))
                    .frame(maxHeight: .infinity)
            } else {
                TextField(tr("Search", comment: "The name of a search field for VoiceOver."), text: $model.filter,
                          prompt: Text(tr("Search conversations", comment: "Forward Message: the field that narrows the conversations shown.")))
                    .textFieldStyle(.roundedBorder)
                List(selection: $model.chosen) {
                    ForEach(model.rows, id: \.ref) { row in
                        HStack(spacing: 8) {
                            ShareKindIcon(kind: row.conversation.kind, name: row.conversation.name,
                                          picture: model.picture(row.ref, version: row.conversation.picture, dark: colorScheme == .dark))
                            Text(row.conversation.name).lineLimit(1)
                            if let account = model.targets?.accountName(row.ref) {
                                Spacer(minLength: 8)
                                Text(account).lineLimit(1).foregroundStyle(.secondary)
                            }
                        }
                        .accessibilityElement(children: .combine)
                        .tag(row.ref)
                    }
                }
                .listStyle(.bordered)
                .accessibilityLabel(tr("Conversations", comment: "What VoiceOver calls the list of conversations to forward to."))
                .overlay {
                    if model.rows.isEmpty {
                        Text(tr("No Conversations Found", comment: "Forward sheet, when no conversation matches the search.")).foregroundStyle(.secondary)
                    }
                }
            }
            if model.failed {
                Text(tr("The share could not be kept for Vox Nubis.", comment: "The share extension, when writing the share for the app failed.")).foregroundStyle(.red)
            }
            HStack {
                if model.reading > 0 { ProgressView().controlSize(.small) }
                Spacer()
                Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { model.cancel() }
                    .keyboardShortcut(.cancelAction)
                Button(tr("Send", comment: "The button that sends a typed message.")) { model.send() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!model.canSend)
            }
        }
        .padding(16)
        .frame(width: Self.size.width, height: Self.size.height)
    }
}

/// A conversation's picture in the sheet, as the app left it beside the list; where there is none, a one-to-one's
/// initial, else its kind's symbol.
private struct ShareKindIcon: View {
    let kind: String
    let name: String
    let picture: NSImage?

    var body: some View {
        if let picture {
            Image(nsImage: picture).resizable().frame(width: 22, height: 22).accessibilityHidden(true)
        } else {
            fallback
        }
    }

    private var fallback: some View {
        ZStack {
            Circle().fill(Color.accentColor.opacity(0.8))
            switch kind {
            case "oneToOne": Text(name.first.map { String($0).uppercased() } ?? "?").font(.caption.bold()).foregroundStyle(.white)
            case "note": Image(systemName: "note.text").font(.caption).foregroundStyle(.white)
            default: Image(systemName: "person.2.fill").font(.caption2).foregroundStyle(.white)
            }
        }
        .frame(width: 22, height: 22)
        .accessibilityHidden(true)
    }
}
