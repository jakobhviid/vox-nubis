import SwiftUI
import VoxCore

/// The call bar in a conversation (docs/mac-design.md, "The call bar in a conversation"): while it has a call this
/// client is not in, a slim glass bar under the toolbar, "Call in progress · 3 people", with the window's one green
/// Join. It follows the call buttons, from the same state (`vox_core::calls::CallControls`): shown exactly while they
/// offer Join. The count is the call's participants (`Account.callCount`), asked when the bar shows and again with
/// the list's changes at most every ten seconds, never counting the account nor a session this client left behind;
/// where that session is all the call holds, the bar hides. Where the account is in the call on another device, the
/// bar says so ("You're in this call on another device") and Join is Join Here, as the core words them. Over the
/// conversation whose call this client holds (`.onHold`, the core's call manager), the bar says so instead, with
/// Resume in Join's place and nothing counted.
struct CallBar: View {
    let row: ConversationRow
    @State private var words: String?
    @State private var join: String?
    @State private var onlyLeftBehind = false
    @State private var counted: Date?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private var calls: CallModel { CallModel.shared }
    private var generation: Int { AppModel.shared.account.list.generation }

    var body: some View {
        let buttons = AppModel.shared.account.account.callButtons(token: row.token, canStart: row.here.call.usable)
        let _ = calls.stage
        Group {
            if buttons == .onHold {
                HStack(spacing: 10) {
                    Image(systemName: "pause.fill").foregroundStyle(.green)
                    Text(callOnHoldBarWords())
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Button(callResumeLabel()) { calls.resume() }
                        .buttonStyle(.borderedProminent)
                        .tint(.green)
                        .help(tr("Take the call back", comment: "The tooltip of the call bar's Resume button, over a conversation whose call is on hold."))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .glassEffect(.regular, in: .rect(cornerRadius: 12))
                .padding(.horizontal, 12)
                .padding(.top, 6)
                .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
            } else if buttons == .join && !onlyLeftBehind {
                HStack(spacing: 10) {
                    Image(systemName: "phone.fill").foregroundStyle(.green)
                    // Two lines in a narrow window rather than cut short: "You're in this call on another device, with
                    // 2 others" is longer than the window's default width leaves.
                    Text(words ?? callBarWords(people: nil))
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    // A menu button takes no tint on macOS, so the green Join is a plain button and joining with
                    // video sits in a small chevron menu beside it.
                    Button(join ?? tr("Join", comment: "The button on the bar over a conversation whose call runs: join it.")) { calls.begin(row.token, entry: .start) }
                        .buttonStyle(.borderedProminent)
                        .tint(.green)
                        .help(tr("Join the call", comment: "The tooltip of the call bar's Join button."))
                    Menu {
                        Button(tr("Join with Video", comment: "The call bar's menu item: join the call with the camera on.")) { calls.begin(row.token, entry: .start, video: true) }
                    } label: {
                        Image(systemName: "chevron.down")
                    }
                    .menuStyle(.button)
                    .buttonStyle(.borderless)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .accessibilityLabel(tr("More Ways to Join", comment: "What VoiceOver calls the small menu beside the call bar's Join button."))
                    .help(tr("Join with Video", comment: "The call bar's menu item: join the call with the camera on."))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .glassEffect(.regular, in: .rect(cornerRadius: 12))
                .padding(.horizontal, 12)
                .padding(.top, 6)
                .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.easeOut(duration: 0.2), value: buttons == .join || buttons == .onHold)
        .task(id: "\(row.token):\(generation):\(buttons == .join)") {
            guard buttons == .join else {
                words = nil
                join = nil
                counted = nil
                onlyLeftBehind = false
                return
            }
            if let counted, Date().timeIntervalSince(counted) < 10 { return }
            counted = Date()
            if let count = try? await AppModel.shared.account.account.callCount(token: row.token) {
                words = count.words
                join = count.join
                onlyLeftBehind = count.onlyLeftBehind
            }
        }
    }
}

/// The toolbar's call buttons (docs/mac-design.md, "The call bar in a conversation"): Start Audio Call and Start Video
/// Call start or join the call, the second with the camera on; in the call, a green capsule with its length brings its
/// window forward, and the video button turns the camera on or off.
struct CallButton: View {
    let title: String
    let symbol: String
    let call: Offer
    var token: String?
    var video = false
    private var calls: CallModel { CallModel.shared }

    var body: some View {
        let _ = calls.stage
        let _ = calls.holdLine
        let held = token.map { AppModel.shared.account.account.callButtons(token: $0, canStart: call.usable) } == .onHold
        if held, let token {
            // This client's call here is on hold (the core's state): joining it is Resume (docs/store.md, D58), so the
            // call button says so, and the camera waits for it.
            if video {
                Button(title, systemImage: symbol) {}
                    .help(title)
                    .disabled(true)
            } else {
                Button {
                    calls.begin(token, entry: .start)
                } label: {
                    Label(callResumeLabel(), systemImage: "play.fill")
                        .labelStyle(.titleAndIcon)
                        .foregroundStyle(.white)
                }
                .tint(.green)
                .buttonStyle(.borderedProminent)
                .help(tr("Resume Call (On Hold)", comment: "The tooltip of the header's call button while one's own call in this conversation is on hold: it takes the call back."))
            }
        } else if video, let token, calls.token == token, calls.active {
            Button(calls.cameraOn ? tr("Turn Camera Off", comment: "The conversation's toolbar button during a call.") : tr("Turn Camera On", comment: "The conversation's toolbar button during a call."), systemImage: calls.cameraOn ? "video.fill" : "video.slash") {
                Task { await calls.setCamera(!calls.cameraOn) }
            }
            .help(calls.cameraOn ? tr("Turn Camera Off (⇧⌘O)", comment: "The tooltip of the toolbar's camera button during a call, with its key.") : tr("Turn Camera On (⇧⌘O)", comment: "The tooltip of the toolbar's camera button during a call, with its key."))
        } else if !video, let token, calls.token == token, calls.active {
            TimelineView(.periodic(from: .now, by: 1)) { context in
                Button {
                    calls.begin(token, entry: .start)
                } label: {
                    Label(inCallTitle(context.date), systemImage: "phone.fill")
                        .labelStyle(.titleAndIcon)
                        .foregroundStyle(.white)
                }
                .tint(.green)
                .buttonStyle(.borderedProminent)
                .help(tr("Show the Call", comment: "The tooltip of the green toolbar button that shows the call window."))
            }
        } else {
            let buttons = token.map { AppModel.shared.account.account.callButtons(token: $0, canStart: call.usable) }
            let usable = buttons == .join || buttons == .start(enabled: true)
            Button(title, systemImage: symbol) {
                if let token { calls.begin(token, entry: .start, video: video) }
            }
            .help(call.reason ?? title)
            .accessibilityHint(call.reason ?? "")
            .disabled(!usable)
        }
    }

    private func inCallTitle(_ now: Date) -> String {
        guard let since = calls.connectedAt else {
            switch calls.stage {
            case .beforeJoining: return tr("Not Joined", comment: "The green toolbar button during a call, before one has joined it.")
            case .joining: return tr("Joining", comment: "The green toolbar button while joining a call.")
            default: return tr("In Call", comment: "The green toolbar button during a call, before it is connected.")
            }
        }
        let seconds = Int(now.timeIntervalSince(since))
        return String(format: "%d:%02d", seconds / 60, seconds % 60)
    }
}

/// The archived bar in a conversation (docs/mac-design.md, "The archived bar"): while the conversation is archived, a
/// quiet glass bar under the toolbar, as Mail's bar over a message in Junk, "This conversation is archived." with
/// Unarchive (Edit > Undo takes it back as for any unarchive's menu item; sending a message unarchives it too).
struct ArchivedBar: View {
    let row: ConversationRow
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let list = AppModel.shared.account.list
        Group {
            if row.archived {
                HStack(spacing: 10) {
                    Image(systemName: "archivebox").foregroundStyle(.secondary)
                    Text(tr("This conversation is archived.", comment: "The bar over an archived conversation's messages.")).lineLimit(1)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button(tr("Unarchive", comment: "An archived conversation's action: brings it back to the list.")) { list.setArchived(row.token, false) }
                        .help(tr("Back to the conversation list", comment: "The tooltip of the archived bar's Unarchive button."))
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .glassEffect(.regular, in: .rect(cornerRadius: 12))
                .padding(.horizontal, 12)
                .padding(.top, 6)
                .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
                .accessibilityElement(children: .contain)
            }
        }
        .animation(.easeOut(duration: 0.2), value: row.archived)
    }
}
