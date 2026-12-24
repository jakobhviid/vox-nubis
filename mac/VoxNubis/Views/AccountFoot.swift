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
                    .presence(ownStatusDot(connected: account.connected, status: account.status), size: 9)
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

/// Set Status Message…: the message others see beside the status, with an emoji, until when it clears; or one of the
/// server's suggestions; or none (docs/mac-design.md, "Settings"). As Linux's dialog: the message as the server has
/// it now, Clear After's choices and what is sent are the core's (`statusMessageForm`, `changeStatusMessage`). A
/// suggestion fills the emoji, the text and its own Clear After, and goes as itself while they are left as it gave
/// them.
struct StatusMessageSheet: View {
    let account: AccountModel
    let done: () -> Void
    @State private var message: String
    @State private var icon: String?
    @State private var picked: StatusSuggestion?
    @State private var clearChoice = 0
    @State private var suggestions: [StatusSuggestion] = []
    @State private var choices = statusClearChoices()
    @State private var choosingEmoji = false
    /// Whether a message is set now: Clear Message has something to clear.
    @State private var hasMessage: Bool

    init(account: AccountModel, done: @escaping () -> Void) {
        self.account = account
        self.done = done
        _message = State(initialValue: account.statusMessage ?? "")
        _icon = State(initialValue: account.statusIcon)
        _hasMessage = State(initialValue: !(account.statusMessage ?? "").isEmpty)
    }

    var body: some View {
        Form {
            // The sheet's title over its form, as the system's sheets have one (Mail's Add Account).
            Section {
                HStack(spacing: 8) {
                    Button { choosingEmoji = true } label: {
                        Group {
                            if let icon {
                                Text(icon).font(.system(size: 20))
                            } else {
                                Image(systemName: "face.smiling").font(.system(size: 17)).foregroundStyle(.secondary)
                            }
                        }
                        .frame(width: 30, height: 26)
                    }
                    .buttonStyle(.borderless)
                    .help("Choose an Emoji")
                    .accessibilityLabel(icon.map { "Emoji: \(EmojiSet.name($0))" } ?? "Choose an Emoji")
                    .popover(isPresented: $choosingEmoji, arrowEdge: .bottom) {
                        ReactionPicker(quick: [], pick: { emoji in
                            icon = emoji
                            choosingEmoji = false
                        }, remove: icon == nil ? nil : {
                            icon = nil
                            choosingEmoji = false
                        })
                    }
                    TextField("Status Message", text: $message, prompt: Text("What's your status?"))
                        .labelsHidden()
                        .onSubmit(set)
                }
                Picker("Clear After", selection: $clearChoice) {
                    ForEach(Array(choices.enumerated()), id: \.offset) { index, title in
                        Text(title).tag(index)
                    }
                }
            } header: {
                Text("Set Status Message").font(.title3.bold()).foregroundStyle(.primary)
                    .frame(maxWidth: .infinity)
                    .accessibilityAddTraits(.isHeader)
            }
            if !suggestions.isEmpty {
                Section("Suggestions") {
                    ForEach(suggestions, id: \.id) { suggestion in
                        Button { pick(suggestion) } label: {
                            HStack(spacing: 10) {
                                Text(suggestion.icon).font(.system(size: 18)).frame(width: 26)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(suggestion.message)
                                    Text(title(suggestion.clearChoice)).font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer(minLength: 0)
                                if picked?.id == suggestion.id {
                                    Image(systemName: "checkmark").foregroundStyle(Color.accentColor)
                                        .accessibilityHidden(true)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("\(suggestion.message), \(title(suggestion.clearChoice))")
                        .accessibilityAddTraits(picked?.id == suggestion.id ? .isSelected : [])
                    }
                }
            }
        }
        .formStyle(.grouped)
        .frame(width: 400)
        .fixedSize(horizontal: false, vertical: true)
        // A suggestion holds while its text and emoji are left as it gave them (the core's rule, which decides).
        .onChange(of: message) { _, typed in
            if let chosen = picked, chosen.message != typed { picked = nil }
        }
        .onChange(of: icon) { _, chosen in
            if let suggestion = picked, suggestion.icon != chosen { picked = nil }
        }
        .task { await load() }
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: done) }
            ToolbarItem(placement: .destructiveAction) {
                Button("Clear Message") {
                    done()
                    account.clearStatusMessage()
                }
                .disabled(!hasMessage)
            }
            ToolbarItem(placement: .confirmationAction) { Button("Set", action: set) }
        }
    }

    /// The message as the server has it now, its suggestions and Clear After's choices; what was typed meanwhile stays.
    private func load() async {
        let form: StatusMessageForm
        do {
            form = try await account.account.statusMessageForm()
        } catch {
            Log.app.error("account: the status message's form was not read: \(error.localizedDescription, privacy: .public)")
            return
        }
        Log.app.info("account: the status message's form, \(form.suggestions.count, privacy: .public) suggestions")
        choices = form.clearChoices
        suggestions = form.suggestions
        hasMessage = !form.message.isEmpty
        if message == (account.statusMessage ?? "") && icon == account.statusIcon {
            message = form.message
            icon = form.icon
        }
    }

    private func pick(_ suggestion: StatusSuggestion) {
        picked = suggestion
        icon = suggestion.icon
        message = suggestion.message
        clearChoice = Int(suggestion.clearChoice)
    }

    private func title(_ choice: UInt32) -> String {
        Int(choice) < choices.count ? choices[Int(choice)] : ""
    }

    private func set() {
        done()
        account.changeStatusMessage(message: message, icon: icon, picked: picked, clearChoice: clearChoice)
    }
}
