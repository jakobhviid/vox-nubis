import SwiftUI
import VoxCore

/// Forward… (docs/mac-design.md, "Other parts, briefly"; SPEC.md, "Forwarding"): a sheet choosing one or more
/// conversations, searched as Go To searches them, favourites and the most recent first with nothing typed
/// (`vox_core::forward::targets`), with an optional note, sent first. The message's files go as files, shared from the
/// account's files, and its text quoted under its author, as on Linux. Where it went, and what failed, is said in the
/// conversation in the core's words. A file its owner did not let be shared on is said under the preview as the sheet
/// opens, and Forward stays dim when nothing else would go.
struct ForwardSheet: View {
    let model: TimelineModel
    let message: MessageView
    /// The files that will not go, in the core's words, and whether anything does; read once, as the sheet opens.
    private let leftOut: ForwardPreview

    init(model: TimelineModel, message: MessageView) {
        self.model = model
        self.message = message
        leftOut = model.forwardPreview(message)
    }
    @Environment(\.dismiss) private var dismiss
    @State private var filter = ""
    /// The conversations chosen, by token, in the order chosen.
    @State private var chosen: [String] = []
    @State private var note = ""
    @FocusState private var searchFocused: Bool

    var body: some View {
        let targets = model.forwardTargets(filter)
        VStack(alignment: .leading, spacing: 10) {
            SheetTitle(text: tr("Forward Message", comment: "The title of the sheet that forwards a message to other conversations.")).padding(.top, 16)
            Text(preview)
                .font(.callout)
                .foregroundStyle(.secondary)
                .lineLimit(2)
                .frame(maxWidth: .infinity)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16)
            if let withheld = leftOut.withheld {
                Text(withheld)
                    .font(.callout)
                    .foregroundStyle(.orange)
                    .frame(maxWidth: .infinity)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 16)
            }
            TextField(tr("Search", comment: "The name of a search field for VoiceOver."), text: $filter, prompt: Text(tr("Search conversations", comment: "Forward Message: the field that narrows the conversations shown.")))
                .textFieldStyle(.roundedBorder)
                .focused($searchFocused)
                .onSubmit { if let first = targets.first { toggle(first.token) } }
                .padding(.horizontal, 16)
            List(targets, id: \.token) { row in
                Toggle(isOn: Binding(get: { chosen.contains(row.token) }, set: { _ in toggle(row.token) })) {
                    HStack(spacing: 8) {
                        ConversationPicture(row: row, size: 24)
                        Text(row.name).lineLimit(1)
                    }
                }
                .toggleStyle(.checkbox)
            }
            .listStyle(.inset)
            .accessibilityLabel(tr("Conversations", comment: "What VoiceOver calls the list of conversations to forward to."))
            .overlay {
                if targets.isEmpty {
                    ContentUnavailableView(tr("No Conversations Found", comment: "Forward sheet, when no conversation matches the search."), systemImage: "magnifyingglass")
                }
            }
            TextField(tr("Note", comment: "Forward Message: the name of the field for a note sent with the message."), text: $note, prompt: Text(tr("Add a note (optional)", comment: "Forward Message: the note field's placeholder.")), axis: .vertical)
                .lineLimit(1...4)
                .textFieldStyle(.roundedBorder)
                .padding(.horizontal, 16)
        }
        .padding(.bottom, 12)
        .frame(width: 420, height: 540)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(chosen.count > 1 ? tr(one: "Forward to {count}", other: "Forward to {count}", count: chosen.count, comment: "The Forward button once several conversations are chosen: {count} of them.") : tr("Forward", comment: "The button that forwards the message to the chosen conversation.")) {
                    model.forward(message, to: chosen, note: note)
                    dismiss()
                }
                .disabled(chosen.isEmpty || !leftOut.sends)
            }
        }
        .onAppear { searchFocused = true }
    }

    /// What goes: the text, else the files' names.
    private var preview: String {
        let text = message.plain.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.isEmpty { return text }
        return message.files.map(\.name).joined(separator: ", ")
    }

    private func toggle(_ token: String) {
        if let index = chosen.firstIndex(of: token) {
            chosen.remove(at: index)
        } else {
            chosen.append(token)
        }
    }
}

/// Forward…'s sheet is shown for a message (`TimelineModel.forwarding`), by its id.
extension MessageView: @retroactive Identifiable {}
