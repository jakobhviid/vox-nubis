import SwiftUI
import VoxCore

/// Settings, Accounts, until Settings' own tabs come (ROADMAP.md, M3, step 9): who, on which server, the status the
/// heartbeat keeps, the connection's banner with Try Again, and Sign Out…, which asks first.
struct AccountView: View {
    @Bindable var model: AppModel
    @State private var confirmingSignOut = false

    var body: some View {
        let account = model.account
        Form {
            // The connection's banner and a notice are the form's first rows, with no fill of their own, as in the
            // sidebar (docs/mac-design.md, "macOS 27's look").
            if account.banner != nil || account.notice != nil {
                Section {
                    if let banner = account.banner {
                        ConnectionBanner(banner: banner, retry: account.retry)
                    }
                    if let notice = account.notice {
                        NoticeView(text: notice) { account.notice = nil }
                    }
                }
            }
            Section {
                HStack(spacing: 12) {
                    Initials(name: account.details?.displayName ?? "")
                    VStack(alignment: .leading, spacing: 2) {
                        Text(account.details?.displayName ?? "").font(.title2.bold())
                        StatusLine(status: account.status, message: account.statusMessage)
                    }
                }
                .padding(.vertical, 4)
            }
            Section {
                LabeledContent("Server", value: account.details?.server ?? "")
                LabeledContent("Login", value: account.details?.loginName ?? "")
                LabeledContent("Connection") {
                    if account.connected {
                        Text("Connected")
                    } else {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.mini)
                            Text("Connecting…")
                        }
                    }
                }
                LabeledContent("Conversations", value: account.connected ? "\(account.list.allRows.count)" : "–")
                LabeledContent("Open at Login", value: model.opensAtLogin ? "On" : "Off")
            }
            Section {
                HStack {
                    Spacer()
                    Button("Sign Out…") { confirmingSignOut = true }
                }
            }
        }
        .formStyle(.grouped)
        .scrollDisabled(true)
        // No default button: signing out removes what this Mac keeps, so Return does not answer for the person, and
        // Cancel is never the default (HIG, "Alerts").
        .alert("Sign Out?", isPresented: $confirmingSignOut) {
            Button("Cancel", role: .cancel) {}
            Button("Sign Out", role: .destructive) { account.signOut() }
        } message: {
            Text("The app password \(model.product.name) signed in with is revoked on the server, and the messages, drafts and unsent messages kept on this Mac are removed. You can sign in again at any time.")
        }
        .onAppear { model.refreshLoginItems() }
    }
}

/// The connection's banner (docs/mac-design.md, "The sidebar": offline, the server unreachable or in maintenance),
/// with Try Again: a row of the list or form it is in, the symbol saying what is wrong, with no tinted fill, as the
/// system's sidebars and forms draw a status (HIG, "Toolbars": reduce custom backgrounds; "Materials": no Liquid Glass
/// in the content layer).
struct ConnectionBanner: View {
    let banner: Banner
    let retry: () -> Void

    var body: some View {
        LabeledContent {
            Button("Try Again", action: retry)
                .controlSize(.small)
        } label: {
            Label {
                Text(title).fontWeight(.medium)
            } icon: {
                Image(systemName: symbol).foregroundStyle(.orange)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var title: String {
        switch banner {
        case .offline: "Offline"
        case .unreachable: "Cannot reach the server"
        case .maintenance: "The server is in maintenance"
        }
    }

    private var symbol: String {
        switch banner {
        case .offline: "wifi.slash"
        case .unreachable: "exclamationmark.icloud"
        case .maintenance: "wrench.and.screwdriver"
        }
    }
}

/// The account's status as the server has it, with its message.
struct StatusLine: View {
    let status: Status?
    let message: String?

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(colour).frame(width: 9, height: 9).accessibilityHidden(true)
            Text(words).foregroundStyle(.secondary)
            if let message, !message.isEmpty {
                Text("– \(message)").foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }

    private var words: String {
        switch status {
        case nil: "No status yet"
        case .online?: "Online"
        case .away?: "Away"
        case .busy?: "Busy"
        case .doNotDisturb?: "Do Not Disturb"
        case .invisible?: "Invisible"
        case .offline?: "Offline"
        case .other?: "Another status"
        }
    }

    private var colour: Color {
        switch status {
        case .online?: .green
        case .away?: .yellow
        case .busy?, .doNotDisturb?: .red
        default: .secondary
        }
    }
}

/// The account's initials in a circle, until pictures come with the sidebar's foot (step 4).
struct Initials: View {
    let name: String

    var body: some View {
        let letters = name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined()
        Text(letters.isEmpty ? "?" : letters.uppercased())
            .font(.title3.bold()).foregroundStyle(.white)
            .frame(width: 44, height: 44)
            .background(Color.accentColor, in: Circle())
            .accessibilityHidden(true)
    }
}
