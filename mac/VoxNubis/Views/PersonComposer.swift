import SwiftUI
import VoxCore

/// Writing to someone without a one-to-one, from Go To (docs/palette.md, "Actions on a picked row"; the maintainer's
/// first decision): in the main window's detail, where a conversation would be, their picture and name and a field
/// in the composer's glass. Nothing is made on the server until Return: then the one-to-one is made (or found), opened
/// and the message sent in it (`ConversationList.start(with:text:)`). Linux's `person_composer.rs` is the same page.
struct PersonComposer: View {
    let person: PersonDraft
    let list: ConversationList
    @State private var text = ""
    @State private var sending = false
    @FocusState private var focused: Bool

    /// "Message", or with more than one account "Message Ann as Work": the account it is written as.
    private var placeholder: String {
        guard let label = AppModel.shared.label(forKey: person.account ?? AppModel.shared.account.details?.key)?.text else {
            return tr("Message", comment: "The message field's placeholder, empty.")
        }
        return composerPlaceholder(name: person.name, label: label)
    }

    private var canSend: Bool { !sending && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(spacing: 0) {
            ContentUnavailableView {
                VStack(spacing: 12) {
                    PictureCircle(drawn: nil, fallback: .initials(person.name), size: 64)
                    Text(person.name)
                }
            } description: {
                Text(tr("Your first message starts a conversation with {name}.", ["name": person.name], comment: "Under a person's picture before the first message to them. {name} is the person's name."))
            }
            .frame(maxHeight: .infinity)
            HStack(alignment: .bottom, spacing: 6) {
                TextField(placeholder, text: $text, axis: .vertical)
                    .textFieldStyle(.plain)
                    .lineLimit(1...6)
                    .focused($focused)
                    .onSubmit(send)
                    .disabled(sending)
                    .accessibilityLabel(tr("Message to {name}", ["name": person.name], comment: "What VoiceOver calls the message field before a first message. {name} is the person's name."))
                if canSend {
                    Button(action: send) {
                        Image(systemName: "arrow.up.circle.fill").font(.system(size: 22)).symbolRenderingMode(.palette)
                            .foregroundStyle(.white, Color.accentColor)
                    }
                    .buttonStyle(.plain)
                    .help(tr("Send (Return)", comment: "The tooltip of the send button, with its key."))
                    .accessibilityLabel(tr("Send", comment: "What VoiceOver calls the send button."))
                }
                if sending { ProgressView().controlSize(.small).padding(.bottom, 3) }
            }
            .padding(.horizontal, 14).padding(.vertical, 8)
            .frame(minHeight: 38)
            .glassEffect(.regular, in: .rect(cornerRadius: 19))
            .padding(.horizontal, 12).padding(.bottom, 10).padding(.top, 4)
        }
        .navigationTitle(person.name)
        .onAppear { focused = true }
    }

    private func send() {
        let message = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSend else { return }
        sending = true
        Task {
            if !(await list.start(with: person, text: message)) {
                // The conversation could not be made (the sidebar's notice says why): the text stays.
                sending = false
                focused = true
            }
        }
    }
}
