import SwiftUI
import VoxCore

/// The account at the sidebar's foot (docs/mac-design.md, "The sidebar"), as Linux and Verso have it: picture, name,
/// status, and a menu: Status (as radio items), Set Status Message…, Settings…. A shortcut to what the app menu has;
/// Sign Out is in Settings, Accounts, only.
struct AccountFoot: View {
    let account: AccountModel
    @Environment(\.colorScheme) private var colorScheme
    @State private var picture: Pictures.Drawn?

    var body: some View {
        Menu {
            StatusPicker(account: account)
            Button(MenuCommand.title("status-message")) { account.editingStatusMessage = true }
                .disabled(!account.canSetStatus)
            Divider()
            SettingsLink { Text("Settings…") }
        } label: {
            HStack(spacing: 8) {
                PictureCircle(drawn: picture, fallback: .initials(account.details?.displayName ?? ""), size: 28)
                    .overlay(alignment: .bottomTrailing) {
                        if let colour = ownStatusDot(connected: account.connected, status: account.status) {
                            StatusDot(colour: colour, size: 9)
                        }
                    }
                VStack(alignment: .leading, spacing: 1) {
                    Text(account.details?.displayName ?? "").lineLimit(1)
                    Text(statusLine).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.up").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    .accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .padding(.horizontal, 12).padding(.vertical, 8)
        .help("Account")
        .accessibilityLabel("\(account.details?.displayName ?? "Account"), \(statusLine)")
        .task(id: "\(account.connected):\(colorScheme == .dark)") {
            guard account.connected else { return }
            picture = await Pictures.shared.own(dark: colorScheme == .dark, points: 28, account: account.account)
        }
    }

    /// The core's line: "Connecting…" before the first connection, "No status yet" until the server tells one, never
    /// Online before it is known.
    private var statusLine: String {
        ownStatusLine(connected: account.connected, offered: account.statusesOffered, status: account.status, message: account.statusMessage)
    }
}

/// Status, as radio items: Online, Away, Busy, Do Not Disturb, Invisible.
struct StatusPicker: View {
    let account: AccountModel

    var body: some View {
        Picker("Status", selection: Binding(get: { account.status ?? .offline }, set: { account.setStatus($0) })) {
            // The titles are Go To's commands' (status-online and the rest), so the menu and Go To say the same.
            Text(MenuCommand.title("status-online")).tag(Status.online)
            Text(MenuCommand.title("status-away")).tag(Status.away)
            Text(MenuCommand.title("status-busy")).tag(Status.busy)
            Text(MenuCommand.title("status-dnd")).tag(Status.doNotDisturb)
            Text(MenuCommand.title("status-invisible")).tag(Status.invisible)
        }
        .pickerStyle(.inline)
        .disabled(!account.canSetStatus)
    }
}

/// Set Status Message…: the message others see beside the status, or none.
struct StatusMessageSheet: View {
    @State var message: String
    let done: (String?) -> Void

    var body: some View {
        Form {
            // The sheet's title over its form, as the system's sheets have one (Mail's Add Account).
            Section {
                TextField("Status Message", text: $message, prompt: Text("What are you up to?"))
                    .onSubmit { done(message) }
            } header: {
                Text("Set Status Message").font(.title3.bold()).foregroundStyle(.primary)
                    .frame(maxWidth: .infinity)
                    .accessibilityAddTraits(.isHeader)
            }
        }
        .formStyle(.grouped)
        .frame(width: 380)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { done(nil) } }
            ToolbarItem(placement: .destructiveAction) { Button("Clear Message") { done("") }.disabled(message.isEmpty) }
            ToolbarItem(placement: .confirmationAction) { Button("Set") { done(message) } }
        }
    }
}
