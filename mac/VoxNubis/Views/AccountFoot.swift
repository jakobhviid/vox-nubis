import SwiftUI
import VoxCore

/// The account at the sidebar's foot (docs/mac-design.md, "The sidebar"), as Linux and Verso have it: picture, name,
/// status, and a menu: Status (as radio items), Set Status Message…, Settings…. A shortcut to what the app menu has;
/// Sign Out is in Settings, Accounts, only. With more than one account the status is the status for all: the foot
/// speaks for the first account that takes part (its dot and the menu's mark), and its line names the accounts whose
/// status differs ("Online · Work: Away", the core's `ownStatusForAll`); the picture and name stay the first account's.
struct AccountFoot: View {
    let account: AccountModel
    @Environment(\.colorScheme) private var colorScheme
    @State private var picture: Pictures.Drawn?

    var body: some View {
        let shown = forAll.shown
        Menu {
            StatusPicker(account: shown)
            Button(MenuCommand.title("status-message")) { account.editingStatusMessage = true }
                .disabled(!account.canSetStatus)
            Divider()
            SettingsLink { Text(tr("Settings…", comment: "The account menu's item that opens Settings, as the app menu names it.")) }
        } label: {
            HStack(spacing: 8) {
                PictureCircle(drawn: picture, fallback: .initials(account.details?.displayName ?? ""), size: 28)
                    .presence(ownStatusDot(connected: shown.connected, status: shown.status), size: 9)
                VStack(alignment: .leading, spacing: 1) {
                    Text(account.details?.displayName ?? "").lineLimit(1)
                    Text(statusLine).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.up").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    .accessibilityHidden(true)
            }
            .contentShape(Rectangle())
            // One element, so the menu is one stop for Full Keyboard Access and VoiceOver, not one per picture and
            // line.
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .padding(.horizontal, 12).padding(.vertical, 8)
        .help(tr("Account", comment: "The tooltip of one's name and status at the sidebar's foot, a menu."))
        .accessibilityLabel(label)
        .task(id: "\(account.connected):\(colorScheme == .dark)") {
            guard account.connected else { return }
            picture = await Pictures.shared.own(dark: colorScheme == .dark, points: 28, account: account.account)
        }
    }

    private var label: String {
        "\(account.details?.displayName ?? tr("Account", comment: "The tooltip of one's name and status at the sidebar's foot, a menu.")), \(statusLine)"
    }

    /// The core's line: "Connecting…" before the first connection, "No status yet" until the server tells one, never
    /// Online before it is known; with more than one account, the accounts that differ after it, and those the server
    /// signed out ("Online · Home needs signing in again", the primary's name above it too).
    private var statusLine: String { forAll.line }

    /// The account the foot speaks for, and its line (`ownStatusForAll` with more than one account).
    private var forAll: (shown: AccountModel, line: String) {
        let model = AppModel.shared
        let accounts = model.accounts
        guard accounts.count > 1 else {
            return (account, ownStatusLine(connected: account.connected, offered: account.statusesOffered, status: account.status, message: account.statusMessage))
        }
        let parts = accounts.map { each in
            let key = each.details?.key ?? each.keptKey ?? ""
            let keepsItsOwn = !key.isEmpty && model.app.accountSettings(key: key).status != nil
            return StatusPart(label: model.label(forKey: key)?.text ?? each.details?.displayName ?? "", takesPart: each.statusesOffered && !keepsItsOwn && !each.needsSignIn,
                              connected: each.connected, offered: each.statusesOffered, status: each.status, message: each.statusMessage,
                              needsSignIn: each.needsSignIn)
        }
        let found = ownStatusForAll(parts: parts)
        return (accounts[min(Int(found.shown), accounts.count - 1)], found.line)
    }
}

/// Status, as radio items: Online, Away, Busy, Do Not Disturb, Invisible.
struct StatusPicker: View {
    let account: AccountModel

    var body: some View {
        Picker(tr("Status", comment: "The app menu's submenu, and its list, that set one's status (Online, Away and the rest)."), selection: Binding(get: { account.status ?? .offline }, set: { account.setStatus($0) })) {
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
                    .help(tr("Choose an Emoji", comment: "The button before the status message field, its tooltip and its name for VoiceOver."))
                    .accessibilityLabel(icon.map { tr("Emoji: {name}", ["name": EmojiSet.name($0)], comment: "What VoiceOver calls the status message's emoji button with an emoji chosen. {name} is the emoji's name.") }
                                        ?? tr("Choose an Emoji", comment: "The button before the status message field, its tooltip and its name for VoiceOver."))
                    .popover(isPresented: $choosingEmoji, arrowEdge: .bottom) {
                        ReactionPicker(quick: [], pick: { emoji in
                            icon = emoji
                            choosingEmoji = false
                        }, remove: icon == nil ? nil : {
                            icon = nil
                            choosingEmoji = false
                        })
                    }
                    TextField(tr("Status Message", comment: "The name of the status message field."), text: $message, prompt: Text(tr("What's your status?", comment: "The status message field's placeholder.")))
                        .labelsHidden()
                        .onSubmit(set)
                }
                Picker(tr("Clear After", comment: "Set Status Message: when the status message goes away (Don't clear, 30 minutes, ...)."), selection: $clearChoice) {
                    ForEach(Array(choices.enumerated()), id: \.offset) { index, title in
                        Text(title).tag(index)
                    }
                }
            } header: {
                Text(tr("Set Status Message", comment: "The title of the sheet that sets one's status message.")).font(.title3.bold()).foregroundStyle(.primary)
                    .frame(maxWidth: .infinity)
                    .accessibilityAddTraits(.isHeader)
            }
            if !suggestions.isEmpty {
                Section(tr("Suggestions", comment: "Set Status Message: the server's suggested status messages.")) {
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
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything."), action: done) }
            ToolbarItem(placement: .destructiveAction) {
                Button(tr("Clear Message", comment: "Set Status Message: the button that removes one's status message.")) {
                    done()
                    account.clearStatusMessage()
                }
                .disabled(!hasMessage)
            }
            ToolbarItem(placement: .confirmationAction) { Button(tr("Set", comment: "Set Status Message: the button that sets the status message."), action: set) }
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
