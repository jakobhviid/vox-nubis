import SwiftUI
import VoxCore

/// Forward… (docs/mac-design.md, "Other parts, briefly"; SPEC.md, "Forwarding"): a sheet choosing one or more
/// conversations in a To: field of tokens, as New Conversation chooses people (docs/palette.md, rule 6). The
/// conversations are searched as Go To searches them, favourites and the most recent first with nothing typed
/// (`vox_core::forward::targets`), those chosen left out; what is typed highlights the first, Return adds the
/// highlighted one as a token and empties the field, and a token's cross, or Delete in the empty field, takes it back.
/// With nothing typed none is highlighted (until ↓), and Return is Forward. An optional note goes first. The message's files go as files, shared from the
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
    /// The conversations chosen, by token and name, in the order chosen.
    @State private var chosen: [FieldToken] = []
    @State private var note = ""
    /// The row Return adds, by its place in the list; none with nothing typed, until ↓.
    @State private var highlighted: Int?
    @FocusState private var focus: Field?

    enum Field: Hashable { case conversations, note }

    /// The conversations that match, those chosen left out.
    private var targets: [ConversationRow] {
        model.forwardTargets(filter).filter { row in !chosen.contains { $0.key == row.token } }
    }

    var body: some View {
        let targets = self.targets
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
            TokenField(label: tr("To:", comment: "Forward Message: the label before the conversations chosen, as Mail's To: field."),
                       placeholder: tr("Search conversations", comment: "Forward Message: the field that narrows the conversations shown."),
                       tokens: chosen, term: $filter, focus: $focus, field: .conversations, returnPicks: highlighted != nil,
                       remove: { key in chosen.removeAll { $0.key == key }; focus = .conversations },
                       removeLast: { if !chosen.isEmpty { chosen.removeLast() } },
                       move: moveHighlight, submit: submitField)
                .padding(.horizontal, 16)
            List {
                ForEach(Array(targets.enumerated()), id: \.element.token) { index, row in
                    Button { add(row) } label: {
                        HStack(spacing: 8) {
                            ConversationPicture(row: row, size: 24)
                            Text(row.name).lineLimit(1)
                            Spacer()
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .listRowBackground(index == highlighted ? RoundedRectangle(cornerRadius: 6).fill(Color.accentColor.opacity(0.2)) : nil)
                    .accessibilityAddTraits(index == highlighted ? .isSelected : [])
                }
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
                .focused($focus, equals: .note)
                .padding(.horizontal, 16)
        }
        .padding(.bottom, 12)
        .frame(width: 420, height: 540)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(chosen.count > 1 ? tr(one: "Forward to {count}", other: "Forward to {count}", count: chosen.count, comment: "The Forward button once several conversations are chosen: {count} of them.") : tr("Forward", comment: "The button that forwards the message to the chosen conversation.")) {
                    model.forward(message, to: chosen.map(\.key), note: note)
                    dismiss()
                }
                .disabled(chosen.isEmpty || !leftOut.sends)
            }
        }
        .onAppear { focus = .conversations }
        .onChange(of: filter) { highlightFirst() }
        .onChange(of: chosen) { highlightFirst() }
    }

    /// What goes: the text, else the files' names.
    private var preview: String {
        let text = message.plain.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.isEmpty { return text }
        return message.files.map(\.name).joined(separator: ", ")
    }

    /// What is typed highlights the first row, which Return adds; with nothing typed none is.
    private func highlightFirst() {
        highlighted = filter.trimmingCharacters(in: .whitespaces).isEmpty || targets.isEmpty ? nil : 0
    }

    private func add(_ row: ConversationRow) {
        chosen.append(FieldToken(key: row.token, name: row.name))
        filter = ""
        highlighted = nil
        focus = .conversations
    }

    /// ↑ and ↓ in the field: ↓ highlights the first row where none is; ↑ from the first takes the highlight away while
    /// nothing is typed, Return being Forward again.
    private func moveHighlight(_ step: Int) {
        let count = targets.count
        guard count > 0 else { return }
        guard let current = highlighted else {
            if step > 0 { highlighted = 0 }
            return
        }
        if current == 0, step < 0, filter.trimmingCharacters(in: .whitespaces).isEmpty {
            highlighted = nil
        } else {
            highlighted = min(max(current + step, 0), count - 1)
        }
    }

    /// Return in the To: field: the highlighted conversation added, or, with none highlighted, Forward.
    private func submitField() {
        let targets = self.targets
        if let highlighted, targets.indices.contains(highlighted) {
            add(targets[highlighted])
        } else if !chosen.isEmpty, leftOut.sends, filter.trimmingCharacters(in: .whitespaces).isEmpty {
            model.forward(message, to: chosen.map(\.key), note: note)
            dismiss()
        }
    }
}

/// Forward…'s sheet is shown for a message (`TimelineModel.forwarding`), by its id.
extension MessageView: @retroactive Identifiable {}
