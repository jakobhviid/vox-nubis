import SwiftUI
import VoxCore

/// Send To's card (docs/mac-design.md, "What the Mac adds"): files dropped on the Dock icon wait here for a
/// conversation, chosen as in Go To's card, whose look it has (a glass card over the top centre of the main window, a
/// field at its top, the conversations under it, the chosen one on a quiet rounded fill). The arrows move, Return
/// picks, Escape or a click outside lets the files go.
struct SendToCard: View {
    @Bindable var model: SendTo
    @FocusState private var fieldFocused: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack(alignment: .top) {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { model.close() }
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
            Divider().padding(.horizontal, 14)
            if model.rows.isEmpty {
                Text(tr("No Conversations Found", comment: "Forward sheet, when no conversation matches the search."))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 18)
            } else {
                rowList
            }
        }
        .frame(maxWidth: 600)
        .glassEffect(.regular, in: .rect(cornerRadius: 22))
        .shadow(color: .black.opacity(0.18), radius: 24, y: 10)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityLabel(tr("Send To", comment: "What VoiceOver calls the card that chooses a conversation for files dropped on the Dock icon."))
        .onChange(of: model.selected) { _, _ in
            if let index = model.selected, model.rows.indices.contains(index) {
                AccessibilityNotification.Announcement(model.rows[index].name).post()
            }
        }
    }

    private var field: some View {
        HStack(spacing: 8) {
            Image(systemName: "paperclip")
                .font(.title3).foregroundStyle(.secondary)
                .accessibilityHidden(true)
            TextField(SendTo.title(model.files), text: $model.text, prompt: Text(SendTo.title(model.files)))
                .textFieldStyle(.plain)
                .font(.title2)
                .focused($fieldFocused)
                .onSubmit { model.pick() }
                .onKeyPress(keys: [.upArrow, .downArrow, .pageUp, .pageDown, .escape], phases: [.down, .repeat]) { press in
                    switch press.key {
                    case .upArrow: model.move(by: -1)
                    case .downArrow: model.move(by: 1)
                    case .pageUp: model.move(by: -8)
                    case .pageDown: model.move(by: 8)
                    default: model.close()
                    }
                    return .handled
                }
                .accessibilityLabel(SendTo.title(model.files))
        }
        .padding(.horizontal, 16)
        .frame(height: 52)
        .background(KeyField(serial: model.focusSerial))
        .onAppear { fieldFocused = true }
        .onChange(of: model.focusSerial) { _, _ in fieldFocused = true }
    }

    private var rowList: some View {
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(spacing: 2) {
                    ForEach(Array(model.rows.enumerated()), id: \.offset) { index, row in
                        SendToRow(row: row, chosen: index == model.selected)
                            .id(index)
                            .contentShape(Rectangle())
                            .onTapGesture { model.pick(index) }
                            .accessibilityAction { model.pick(index) }
                    }
                }
                .padding(8)
            }
            .frame(maxHeight: 396)
            .fixedSize(horizontal: false, vertical: true)
            .onChange(of: model.selected) { _, index in
                if let index { scroll.scrollTo(index) }
            }
        }
    }
}

/// A conversation in Send To's list: its picture and name, the chosen one on a quiet rounded fill.
private struct SendToRow: View {
    let row: ConversationRow
    let chosen: Bool

    var body: some View {
        HStack(spacing: 10) {
            ConversationPicture(row: row, size: 28)
            Text(row.name).lineLimit(1)
            Spacer(minLength: 8)
            if row.archived {
                Image(systemName: "archivebox").font(.caption).foregroundStyle(.secondary)
                    .help(tr("Archived", comment: "The tooltip of the box on an archived conversation's row in Go To."))
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .frame(minHeight: 40)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(chosen ? Color.primary.opacity(0.1) : .clear))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.name)
        .accessibilityAddTraits(chosen ? [.isSelected, .isButton] : .isButton)
    }
}
