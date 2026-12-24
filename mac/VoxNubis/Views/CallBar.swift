import SwiftUI
import VoxCore

/// The call bar in a conversation (docs/mac-design.md, "The call bar in a conversation"): while it has a call this
/// client is not in, a slim glass bar under the toolbar, "Call in progress · 3 people", with the window's one green
/// Join. It follows the call buttons, from the same state (`vox_core::calls::CallControls`): shown exactly while they
/// offer Join. The count is the call's participants (`Account.callCount`), asked when the bar shows and again with
/// the list's changes at most every ten seconds, without a session this client left behind; where that session is
/// all the call holds, the bar hides.
struct CallBar: View {
    let row: ConversationRow
    @State private var words: String?
    @State private var onlyLeftBehind = false
    @State private var counted: Date?
    private var calls: CallModel { CallModel.shared }
    private var generation: Int { AppModel.shared.account.list.generation }

    var body: some View {
        let buttons = AppModel.shared.account.account.callButtons(token: row.token, canStart: row.here.call.usable)
        let _ = calls.stage
        Group {
            if buttons == .join && !onlyLeftBehind {
                HStack(spacing: 10) {
                    Image(systemName: "phone.fill").foregroundStyle(.green)
                    Text(words ?? callBarWords(people: nil)).lineLimit(1)
                    Spacer()
                    Button("Join") { calls.begin(row.token, entry: .start) }
                        .buttonStyle(.borderedProminent)
                        .tint(.green)
                        .help("Join the call")
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .glassEffect(.regular, in: .rect(cornerRadius: 12))
                .padding(.horizontal, 12)
                .padding(.top, 6)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.easeOut(duration: 0.2), value: buttons == .join)
        .task(id: "\(row.token):\(generation):\(buttons == .join)") {
            guard buttons == .join else {
                words = nil
                counted = nil
                onlyLeftBehind = false
                return
            }
            if let counted, Date().timeIntervalSince(counted) < 10 { return }
            counted = Date()
            if let count = try? await AppModel.shared.account.account.callCount(token: row.token) {
                words = count.words
                onlyLeftBehind = count.onlyLeftBehind
            }
        }
    }
}

/// The toolbar's call buttons (docs/mac-design.md, "The call bar in a conversation"): Start Audio Call starts or joins
/// the call; in the call, a green capsule with its length brings its window forward. Video waits for the second half
/// of step 12, so its button stays dimmed.
struct CallButton: View {
    let title: String
    let symbol: String
    let call: Offer
    var token: String?
    var video = false
    private var calls: CallModel { CallModel.shared }

    var body: some View {
        if !video, let token, calls.token == token, calls.active {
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
                .help("Show the Call")
            }
        } else {
            let buttons = token.map { AppModel.shared.account.account.callButtons(token: $0, canStart: call.usable) }
            let usable = !video && (buttons == .join || buttons == .start(enabled: true))
            Button(title, systemImage: symbol) {
                if let token { calls.begin(token, entry: .start) }
            }
            .help(video ? "Video calls are not on the Mac yet" : (call.reason ?? title))
            .accessibilityHint(call.reason ?? "")
            .disabled(!usable)
        }
    }

    private func inCallTitle(_ now: Date) -> String {
        guard let since = calls.connectedAt else {
            switch calls.stage {
            case .beforeJoining: return "Not Joined"
            case .joining: return "Joining"
            default: return "In Call"
            }
        }
        let seconds = Int(now.timeIntervalSince(since))
        return String(format: "%d:%02d", seconds / 60, seconds % 60)
    }
}
