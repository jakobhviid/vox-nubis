import SwiftUI
import VoxCore

/// Forward… (docs/mac-design.md, "Other parts, briefly"; SPEC.md, "Forwarding"): a sheet choosing one or more
/// conversations, searched as Go To searches them, favourites and the most recent first with nothing typed
/// (`vox_core::forward::targets`), with an optional note, sent first. The message's files go as files, shared from the
/// account's files, and its text quoted under its author, as on Linux. Where it went, and what failed, is said in the
/// conversation in the core's words.
struct ForwardSheet: View {
    let model: TimelineModel
    let message: MessageView
    @Environment(\.dismiss) private var dismiss
    @State private var filter = ""
    /// The conversations chosen, by token, in the order chosen.
    @State private var chosen: [String] = []
    @State private var note = ""
    @FocusState private var searchFocused: Bool

    var body: some View {
        let targets = model.forwardTargets(filter)
        VStack(alignment: .leading, spacing: 10) {
            SheetTitle(text: "Forward Message").padding(.top, 16)
            Text(preview)
                .font(.callout)
                .foregroundStyle(.secondary)
                .lineLimit(2)
                .frame(maxWidth: .infinity)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16)
            TextField("Search", text: $filter, prompt: Text("Search conversations"))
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
            .accessibilityLabel("Conversations")
            .overlay {
                if targets.isEmpty {
                    ContentUnavailableView("No Conversations Found", systemImage: "magnifyingglass")
                }
            }
            TextField("Note", text: $note, prompt: Text("Add a note (optional)"), axis: .vertical)
                .lineLimit(1...4)
                .textFieldStyle(.roundedBorder)
                .padding(.horizontal, 16)
        }
        .padding(.bottom, 12)
        .frame(width: 420, height: 540)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(chosen.count > 1 ? "Forward to \(chosen.count)" : "Forward") {
                    model.forward(message, to: chosen, note: note)
                    dismiss()
                }
                .disabled(chosen.isEmpty)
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
