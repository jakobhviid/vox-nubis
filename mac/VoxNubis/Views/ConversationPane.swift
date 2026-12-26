import AppKit
import SwiftUI
import VoxCore

/// The open conversation (docs/mac-design.md, "The conversation"): the pin bar under the toolbar, the timeline, the
/// jump button at its lower trailing corner, and the composer at the foot (`Composer`), or in its place a dim line
/// that says why the person cannot write here (`SilenceLine`; DESIGN.md, "What cannot be done"). What the person may
/// do is the store's (`TimelineModel.here`, the core's `allowed`, told by the bridge as it changes, in the main window
/// and the call's chat alike), so the composer, the menus and the rows follow it. Files dragged over the
/// conversation light it up with the conversation's name ("Send to Design review"), as the drop sends them.
/// The timeline runs on under the toolbar, as Messages' and Mail's content does, so the toolbar's glass and its scroll
/// edge effect lie over the messages (HIG, "Materials", Liquid Glass; "Toolbars"); the table keeps the toolbar's
/// height as its inset, so nothing rests under it. The pin bar, the problem bar and the jump button are the system's
/// glass (`glassEffect`, the glass button style), floating controls over the content, as the design has them.
struct ConversationPane: View {
    @Bindable var model: TimelineModel
    /// The toolbar's height over the timeline, which runs on under it.
    @State private var underToolbar: CGFloat = 0
    @Environment(\.controlActiveState) private var activeState
    @Environment(\.scenePhase) private var scenePhase

    /// What the person may do here: the store's, through the timeline once it is open (`TimelineModel.here`, the same
    /// in the call's chat), the list's row before.
    private let rowHere: Here
    private var here: Here { model.here ?? rowHere }

    init(model: TimelineModel, here: Here) {
        self.model = model
        rowHere = here
    }

    var body: some View {
        VStack(spacing: 0) {
            ZStack {
                TimelineTableRepresentable(model: model, underToolbar: underToolbar)
                    .ignoresSafeArea(.container, edges: .top)
                    .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { underToolbar = $0 }
            }
            .background { BreakoutBannerLoader(model: model) }
            .overlay(alignment: .top) {
                GlassEffectContainer(spacing: 6) {
                    VStack(spacing: 6) {
                        // A breakout room's bar, or a main room's whose rooms are open (step 8).
                        BreakoutBar(model: model)
                        if model.finding.showing { FindBar(find: model.finding) }
                        if let pin = model.pin { PinBar(pin: pin, model: model) }
                        if let problem = model.problem { ProblemBar(text: problem) { model.problem = nil } }
                        if let notice = model.notice { NoticeBar(text: notice) { model.notice = nil } }
                    }
                }
                .padding(.horizontal, 12).padding(.top, 6)
            }
            .overlay(alignment: .bottomTrailing) {
                if !model.atFoot { JumpButton(model: model).padding(14) }
            }
            .overlay(alignment: .bottom) {
                if let line = model.threadAttention { ThreadPill(text: line) { model.goToUnreadThread() }.padding(.bottom, 14) }
            }
            if let line = here.silence {
                SilenceLine(text: line)
            } else {
                Composer(composer: model.composer, here: here)
            }
        }
        .overlay { if model.composer.dropTargeted { DropHighlight(name: model.composer.name) } }
        // Forward… and Scheduled Messages, from the menus, the hover bar and Go To (step 8).
        .sheet(item: $model.forwarding) { message in ForwardSheet(model: model, message: message) }
        .sheet(isPresented: $model.showingScheduled) { ScheduledMessagesSheet(model: model) }
        // Polls, threads and breakout rooms (step 8).
        .sheet(item: $model.openingPoll) { poll in PollSheet(model: model, poll: poll) }
        .sheet(isPresented: $model.creatingPoll) { NewPollSheet(model: model) }
        .sheet(isPresented: $model.startingThread) { NewThreadSheet(model: model) }
        .sheet(isPresented: $model.showingBreakoutRooms) { BreakoutRoomsSheet(model: model) }
        .focusedSceneValue(\.composer, model.composer)
        .focusedSceneValue(\.timeline, model)
        .onChange(of: model.finding.showing) { _, _ in model.table?.pinChanged() }
        // Picked from the cached list before the account connected (a start, with the server or without it): opened
        // once it has, as a conversation's driver needs the session.
        .onAppear { if AppModel.shared.account.connected { model.open(shown: true) } }
        .onChange(of: AppModel.shared.account.connected) { _, connected in
            if connected { model.openIfNotOpened() }
        }
        .onDisappear { model.close() }
        // The session's state (`vox_core::attention`): the focus is the window's, key or main in the active app; whether
        // it shows on screen is the timeline's to say (`TimelineTable`, its occlusion).
        .onChange(of: activeState, initial: true) { _, state in
            model.setFocused(state != .inactive)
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
            .help(tr("Go to the pinned message", comment: "The tooltip of the pinned message's bar over the timeline."))
            Button { model.hidePin(pin.id) } label: { Image(systemName: "xmark") }
                .buttonStyle(.borderless)
                .help(tr("Hide the Pinned Message", comment: "The pinned message bar's close button, its tooltip and its name for VoiceOver."))
                .accessibilityLabel(tr("Hide the Pinned Message", comment: "The pinned message bar's close button, its tooltip and its name for VoiceOver."))
        }
        .padding(.horizontal, 12).padding(.vertical, 7)
        .glassEffect(.regular, in: .capsule)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("Pinned message from {author}: {text}", ["author": pin.author, "text": pin.text], comment: "What VoiceOver calls the pinned message bar. {author} wrote {text}."))
    }
}

/// In the composer's place while the person cannot write here: a dim line that says why ("This conversation is
/// read-only.", "You cannot write in this conversation.", the lobby's words), never an empty space, as Linux has it.
/// It takes the composer's room at the window's foot, so the timeline does not jump as it comes and goes.
struct SilenceLine: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity, minHeight: 34)
            .padding(.horizontal, 16).padding(.bottom, 10).padding(.top, 4)
            .accessibilityAddTraits(.isStaticText)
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
            Button(action: close) { Image(systemName: "xmark") }.buttonStyle(.borderless).accessibilityLabel(tr("Close", comment: "What VoiceOver calls the button that closes a line over the timeline."))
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
        .help(tr("Jump to Newest (⌘J)", comment: "The tooltip of the button over the timeline that scrolls to the newest message, with its key."))
        .accessibilityLabel(model.unreadBelow > 0
            ? tr(one: "Jump to Newest, {count} unread", other: "Jump to Newest, {count} unread", count: Int(model.unreadBelow), comment: "What VoiceOver calls the button that scrolls to the newest message, with the unread messages below.")
            : tr("Jump to Newest", comment: "A View menu item: scrolls to the newest message."))
    }
}

/// While a thread's summary off screen has new replies: a glass capsule at the timeline's foot, in the jump button's
/// family, with an accent dot and "New reply in Release date"; a click goes to the summary and opens it there.
struct ThreadPill: View {
    let text: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                Circle().fill(Color.accentColor).frame(width: 7, height: 7)
                Text(text).lineLimit(1)
            }
            .font(.callout.weight(.medium))
            .padding(.horizontal, 14).padding(.vertical, 8)
        }
        .buttonStyle(.glass)
        .buttonBorderShape(.capsule)
        .frame(maxWidth: 360)
        .help(tr("Go to the Thread", comment: "The tooltip of the pill over the timeline's foot while a thread has new replies, and of the line over a reply in a thread."))
        .accessibilityLabel(text)
        .accessibilityHint(tr("Go to the Thread", comment: "The tooltip of the pill over the timeline's foot while a thread has new replies, and of the line over a reply in a thread."))
    }
}

/// An outcome said in passing, until closed or for a few seconds.
struct NoticeBar: View {
    let text: String
    let close: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "clock").foregroundStyle(.secondary)
            Text(text).lineLimit(2)
            Spacer(minLength: 0)
            Button(action: close) { Image(systemName: "xmark") }.buttonStyle(.borderless).accessibilityLabel(tr("Close", comment: "What VoiceOver calls the button that closes a line over the timeline."))
        }
        .padding(.horizontal, 12).padding(.vertical, 7)
        .glassEffect(.regular, in: .rect(cornerRadius: 12))
        .accessibilityElement(children: .combine)
    }
}

/// Files dragged over the conversation: the whole of it lights up in the accent, naming where the drop sends them, so
/// a drop on the wrong conversation is seen before it is made (HIG, "Drag and drop": show whether a destination can
/// accept the content, only while it is over it).
struct DropHighlight: View {
    let name: String

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(Color.accentColor.opacity(0.08))
                .strokeBorder(Color.accentColor, lineWidth: 2.5)
            Label(tr("Send to {name}", ["name": name], comment: "Over a conversation while files are dragged onto it. {name} is the conversation's name."), systemImage: "arrow.up.doc")
                .font(.title3.weight(.semibold))
                .padding(.horizontal, 16).padding(.vertical, 10)
                .glassEffect(.regular.tint(.accentColor), in: .capsule)
                .foregroundStyle(.white)
        }
        .padding(6)
        .allowsHitTesting(false)
        .accessibilityLabel(tr("Drop to send to {name}", ["name": name], comment: "What VoiceOver says while files are dragged over a conversation. {name} is the conversation's name."))
    }
}
