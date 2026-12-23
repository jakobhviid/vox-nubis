import AppKit
import SwiftUI
import VoxCore

/// The open conversation (docs/mac-design.md, "The conversation"): the pin bar under the toolbar, the timeline, the
/// jump button at its lower trailing corner, and a minimal send field until the composer (ROADMAP.md, M3, step 6).
/// The timeline runs on under the toolbar, as Messages' and Mail's content does, so the toolbar's glass and its scroll
/// edge effect lie over the messages (HIG, "Materials", Liquid Glass; "Toolbars"); the table keeps the toolbar's
/// height as its inset, so nothing rests under it. The pin bar, the problem bar and the jump button are the system's
/// glass (`glassEffect`, the glass button style), floating controls over the content, as the design has them.
struct ConversationPane: View {
    @State private var model: TimelineModel
    /// The toolbar's height over the timeline, which runs on under it.
    @State private var underToolbar: CGFloat = 0
    @Environment(\.controlActiveState) private var activeState
    @Environment(\.scenePhase) private var scenePhase

    init(row: ConversationRow, account: Account) {
        _model = State(initialValue: TimelineModel(token: row.token, isGroup: row.kind != .oneToOne && row.kind != .formerOneToOne && row.kind != .noteToSelf, account: account))
    }

    var body: some View {
        VStack(spacing: 0) {
            ZStack {
                TimelineTableRepresentable(model: model, underToolbar: underToolbar)
                    .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { underToolbar = $0 }
                    .ignoresSafeArea(.container, edges: .top)
            }
            .overlay(alignment: .top) {
                GlassEffectContainer(spacing: 6) {
                    VStack(spacing: 6) {
                        if let pin = model.pin { PinBar(pin: pin, model: model) }
                        if let problem = model.problem { ProblemBar(text: problem) { model.problem = nil } }
                    }
                }
                .padding(.horizontal, 12).padding(.top, 6)
            }
            .overlay(alignment: .bottomTrailing) {
                if !model.atFoot { JumpButton(model: model).padding(14) }
            }
            SendField(model: model)
        }
        .onAppear { model.open(shown: true) }
        .onDisappear { model.close() }
        .onChange(of: activeState) { _, state in
            model.setShown(state != .inactive)
            if state == .key { model.table?.scheduleRead() }
        }
    }
}

/// The newest pinned message, a slim glass bar: a click goes to the message, the cross hides it for this account.
struct PinBar: View {
    let pin: PinView
    let model: TimelineModel

    var body: some View {
        HStack(spacing: 8) {
            Button { model.goTo(pin.id) } label: {
                HStack(spacing: 6) {
                    Image(systemName: "pin.fill").foregroundStyle(.secondary)
                    Text(pin.author).bold()
                    Text(pin.text).lineLimit(1).truncationMode(.tail)
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Go to the pinned message")
            Button { model.hidePin(pin.id) } label: { Image(systemName: "xmark") }
                .buttonStyle(.borderless)
                .help("Hide the Pinned Message")
                .accessibilityLabel("Hide the Pinned Message")
        }
        .padding(.horizontal, 12).padding(.vertical, 7)
        .glassEffect(.regular, in: .capsule)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Pinned message from \(pin.author): \(pin.text)")
    }
}

/// What failed, until closed.
struct ProblemBar: View {
    let text: String
    let close: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.yellow)
            Text(text).lineLimit(2)
            Spacer(minLength: 0)
            Button(action: close) { Image(systemName: "xmark") }.buttonStyle(.borderless).accessibilityLabel("Close")
        }
        .padding(.horizontal, 12).padding(.vertical, 7)
        .glassEffect(.regular, in: .rect(cornerRadius: 12))
    }
}

/// Scrolled up: a round glass button with a down arrow, with the count of unseen messages from others in an accent
/// badge.
struct JumpButton: View {
    let model: TimelineModel

    var body: some View {
        Button { model.table?.scrollToBottom() } label: {
            Image(systemName: "arrow.down").font(.system(size: 15, weight: .semibold)).frame(width: 34, height: 34)
        }
        .buttonStyle(.glass)
        .buttonBorderShape(.circle)
        .overlay(alignment: .topTrailing) {
            if model.unreadBelow > 0 {
                Text("\(model.unreadBelow)").font(.caption2.bold()).foregroundStyle(.white)
                    .padding(.horizontal, 5).padding(.vertical, 1)
                    .background(Capsule().fill(Color.accentColor))
                    .offset(x: 6, y: -6)
            }
        }
        .help("Jump to Newest")
        .accessibilityLabel(model.unreadBelow > 0 ? "Jump to Newest, \(model.unreadBelow) unread" : "Jump to Newest")
        .keyboardShortcut("j", modifiers: .command)
    }
}

/// A minimal send field until the composer (step 6): a line of text, Return sends. A reply or an edit shows inside the
/// field's glass, above the text, as one control, as Messages' compose field is (HIG, "Materials": use Liquid Glass
/// effects sparingly).
struct SendField: View {
    @Bindable var model: TimelineModel
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let reply = model.replyingTo {
                HStack {
                    Image(systemName: "arrowshape.turn.up.left").foregroundStyle(.secondary)
                    Text("Replying to \(reply.author)").bold()
                    Text(reply.plain).lineLimit(1).foregroundStyle(.secondary)
                    Spacer()
                    Button { model.replyingTo = nil } label: { Image(systemName: "xmark") }.buttonStyle(.borderless)
                        .help("Cancel the Reply")
                        .accessibilityLabel("Cancel the Reply")
                }
                .font(.callout)
            }
            if model.editing != nil {
                HStack {
                    Image(systemName: "pencil").foregroundStyle(.secondary)
                    Text("Editing message").bold()
                    Spacer()
                    Button { model.editing = nil; model.draft = "" } label: { Image(systemName: "xmark") }.buttonStyle(.borderless)
                        .help("Cancel the Edit")
                        .accessibilityLabel("Cancel the Edit")
                }
                .font(.callout)
            }
            HStack(spacing: 8) {
                TextField("Message", text: $model.draft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .lineLimit(1...6)
                    .focused($focused)
                    .onSubmit { model.send() }
                    .onChange(of: model.draft) { model.typed() }
                Button { model.send() } label: { Image(systemName: "arrow.up") }
                    .buttonStyle(.glassProminent)
                    .buttonBorderShape(.circle)
                    .disabled(model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .help("Send")
                    .accessibilityLabel("Send")
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .glassEffect(.regular, in: .rect(cornerRadius: 18))
        .padding(.horizontal, 12).padding(.bottom, 10).padding(.top, 4)
        .onChange(of: model.replyingTo?.id) { if model.replyingTo != nil { focused = true } }
        .onChange(of: model.editing?.id) { if model.editing != nil { focused = true } }
    }
}
