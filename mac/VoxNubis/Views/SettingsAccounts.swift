import SwiftUI
import VoxCore

/// Settings, Accounts, as Mail's: the accounts in a list with + and − under it, the chosen one's details beside it:
/// its picture, name, server and login; with more than one account its Label (and colour) and its own lasting status;
/// Status and Status Message; Trusted Certificates with Remove; Open Account Settings in Browser. + signs in one more
/// account (SPEC.md, "More than one account"); − removes the chosen one, asking first every time, or is Sign Out with
/// one account. The tab opens with the focus on the list, never on −.
struct AccountsSettings: View {
    @Bindable var model: AppModel
    @State private var chosen: String?
    @State private var confirmingSignOut = false
    @State private var adding: AccountModel?
    @State private var editingMessage = false
    @State private var picture: Pictures.Drawn?
    @FocusState private var listFocused: Bool
    @Environment(\.openWindow) private var openWindow
    @Environment(\.colorScheme) private var colorScheme
    private let settings = SettingsModel.shared

    /// The account chosen in the list: the primary until another is chosen.
    private var account: AccountModel { model.model(forKey: chosen) ?? model.account }

    var body: some View {
        let account = self.account
        let signedIn = account.phase == .signedIn && account.details != nil
        let several = !model.others.isEmpty
        HStack(alignment: .top, spacing: 0) {
            VStack(spacing: 0) {
                List(selection: $chosen) {
                    ForEach(model.accounts.filter { $0.phase == .signedIn }, id: \.details?.key) { each in
                        if let details = each.details {
                            HStack(spacing: 8) {
                                PictureCircle(drawn: each === account ? picture : nil, fallback: .initials(details.displayName), size: 28)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(details.displayName).lineLimit(1)
                                    Text(host(details.server)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                }
                                Spacer(minLength: 2)
                                if let label = model.label(forKey: details.key) {
                                    if let colour = label.colour {
                                        AccountPill(text: label.text, colour: colour)
                                    } else {
                                        Text(label.text).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                    }
                                }
                            }
                            .tag(details.key)
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
                .listStyle(.bordered)
                // The bordered list sits in its own box, below the tabs: no edge effect under the toolbar.
                .scrollEdgeEffectHidden(true, for: .top)
                .focused($listFocused)
                Divider()
                HStack(spacing: 0) {
                    Button {
                        if model.account.phase == .signedIn { adding = model.beginAdding() } else { openWindow(id: "main") }
                    } label: { Image(systemName: "plus").frame(width: 24, height: 20) }
                        .help(model.account.phase == .signedIn ? tr("Add Account", comment: "What VoiceOver calls the + button under Settings' list of accounts.") : tr("Sign In", comment: "Settings, Accounts: the tooltip of the + button while signed out."))
                        .accessibilityLabel(tr("Add Account", comment: "What VoiceOver calls the + button under Settings' list of accounts."))
                    Divider().frame(height: 16)
                    Button { confirmingSignOut = true } label: { Image(systemName: "minus").frame(width: 24, height: 20) }
                        .disabled(!signedIn)
                        .help(several ? tr("Remove Account…", comment: "the button that removes one of several accounts from this computer, asking first.") : settings.title("sign-out"))
                        .accessibilityLabel(several ? tr("Remove Account…", comment: "the button that removes one of several accounts from this computer, asking first.") : settings.title("sign-out"))
                    Spacer()
                }
                .buttonStyle(.borderless)
                .padding(4)
            }
            .frame(width: 190)
            .frame(minHeight: 260, maxHeight: .infinity)
            .background(Color(nsColor: .controlBackgroundColor))
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(.separator))
            .padding([.leading, .top, .bottom], 20)

            if signedIn, let details = account.details {
                detailForm(details)
            } else {
                ContentUnavailableView {
                    Label(tr("Not Signed In", comment: "Settings, Accounts, while no account is signed in."), systemImage: "person.crop.circle")
                } description: {
                    Text(tr("Sign in to your Nextcloud in the main window.", comment: "Settings, Accounts, under Not Signed In."))
                } actions: {
                    Button(tr("Sign In…", comment: "Settings, Accounts: the button that opens the main window's sign-in page.")) { openWindow(id: "main") }
                }
                .frame(maxWidth: .infinity, minHeight: 300)
            }
        }
        .onAppear {
            chosen = account.details?.key
            listFocused = true
        }
        .task(id: "\(account.details?.key ?? ""):\(account.connected):\(colorScheme == .dark)") {
            picture = nil
            guard account.connected else { return }
            picture = await Pictures.shared.own(dark: colorScheme == .dark, points: 64, account: account.account)
        }
        // No default button: signing out removes what this Mac keeps, so Return does not answer for the person, and
        // Cancel is never the default (HIG, "Alerts"). With more than one account, − removes the chosen one, asked every
        // time: it cannot be undone and is rare (the confirmations' rule, docs/mac-design.md).
        .alert(several ? tr("Remove {name}?", ["name": account.details?.displayName ?? ""], comment: "The question before removing one of several accounts. {name} is its label or name.") : tr("Sign Out?", comment: "The question before signing out, in Settings, Accounts."), isPresented: $confirmingSignOut) {
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
            if several {
                Button(tr("Remove", comment: "The button that removes one of several accounts, in its question."), role: .destructive) {
                    let removed = account
                    chosen = nil
                    model.remove(removed)
                }
            } else {
                Button(tr("Sign Out", comment: "The button that signs out, in Settings, Accounts and its question."), role: .destructive) { account.signOut() }
            }
        } message: {
            if several {
                Text(tr("Its app password is revoked on the server, and its messages, drafts and unsent messages kept on this computer are removed. The other accounts stay. You can add it again at any time.", comment: "the dialog before removing one of several accounts. An app password is the password Nextcloud made for this app alone."))
            } else {
                Text(tr("The app password {app} signed in with is revoked on the server, and the messages, drafts and unsent messages kept on this Mac are removed. You can sign in again at any time.", ["app": model.product.name], comment: "Below the question before signing out. {app} is Vox Nubis."))
            }
        }
        .sheet(item: $adding) { adding in
            AddAccountSheet(account: adding) { self.adding = nil; model.adding = nil }
        }
        .sheet(isPresented: $editingMessage) {
            StatusMessageSheet(account: account) { editingMessage = false }
        }
    }

    private func detailForm(_ details: AccountDetails) -> some View {
        let account = self.account
        return Form {
            SettingsProblem(settings: settings)
            // The connection's banner and a notice, as in the sidebar (docs/mac-design.md, "macOS 27's look").
            if account.banner != nil || account.notice != nil {
                Section {
                    if let banner = account.banner { ConnectionBanner(banner: banner, retry: account.retry) }
                    if let notice = account.notice { NoticeView(text: notice) { account.notice = nil } }
                }
            }
            Section {
                HStack(spacing: 12) {
                    PictureCircle(drawn: picture, fallback: .initials(details.displayName), size: 56)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(details.displayName).font(.title2.bold())
                        Text(account.needsSignIn ? tr("Needs signing in again", comment: "beneath one's name at the sidebar's foot, and under the account's name in the Mac's Settings, Accounts, when the server no longer takes its sign-in.")
                             : account.connected ? tr("Connected", comment: "Settings, Accounts: the account's state, connected to its server.") : tr("Connecting…", comment: "Settings, Accounts: the account's state, while it connects.")).foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 2)
                LabeledContent(tr("Server", comment: "Settings, Accounts: the row with the server's address."), value: host(details.server))
                LabeledContent(tr("Login", comment: "Settings, Accounts: the row with the account's login name."), value: details.loginName)
            }
            if !model.others.isEmpty {
                AccountLabelSection(model: model, key: details.key)
            }
            if account.needsSignIn {
                Section {
                    LabeledContent {
                        Button(tr("Sign In…", comment: "Settings, Accounts: the button that opens the main window's sign-in page.")) { adding = account; Task { await account.signIn(at: details.server) } }
                    } label: {
                        Text(tr("Sign in to {label} again", ["label": model.label(forKey: details.key)?.text ?? details.displayName], comment: "a toast when an account added beside the first needs signing in again. {label} is the account's label (\"Work\")."))
                    }
                }
            }
            Section {
                Picker(tr("Status", comment: "The app menu's submenu, and its list, that set one's status (Online, Away and the rest)."), selection: Binding(get: { account.status ?? .offline }, set: { account.setStatus($0) })) {
                    Text(MenuCommand.title("status-online")).tag(Status.online)
                    Text(MenuCommand.title("status-away")).tag(Status.away)
                    Text(MenuCommand.title("status-busy")).tag(Status.busy)
                    Text(MenuCommand.title("status-dnd")).tag(Status.doNotDisturb)
                    Text(MenuCommand.title("status-invisible")).tag(Status.invisible)
                    if account.status == nil || account.status == .offline || account.status == .other {
                        Text(ownStatusLine(connected: account.connected, offered: account.statusesOffered, status: account.status, message: nil)).tag(account.status ?? .offline)
                    }
                }
                .disabled(!account.canSetStatus)
                LabeledContent {
                    Button(tr("Edit…", comment: "Settings, Accounts: the button that changes one's status message.")) { editingMessage = true }.disabled(!account.canSetStatus)
                } label: {
                    Text(tr("Status Message", comment: "The name of the status message field."))
                    Text(account.statusMessage.flatMap { $0.isEmpty ? nil : [account.statusIcon, $0].compactMap { $0 }.joined(separator: " ") } ?? tr("None", comment: "Settings, Accounts: the status message row while there is none."))
                }
            }
            Section {
                SettingToggle(title: settings.title("in-call-for-all"),
                              line: tr("While you are in a call on one account, your other accounts show In a call too, and get their earlier status back after.", comment: "Settings, Accounts, under In a Call on Every Account."),
                              isOn: Binding(get: { settings.app.inCallForAll }, set: { on in settings.change { $0.inCallForAll = on } }))
            }
            // The chosen account's own: a certificate is trusted for one account's servers.
            let _ = settings.refreshTick
            let certificates = account === model.account ? settings.certificates : account.account.trustedCertificates()
            if !certificates.isEmpty {
                Section {
                    ForEach(certificates, id: \.host) { certificate in
                        LabeledContent {
                            Button(tr("Remove", comment: "Settings, Accounts: the button that removes a trusted certificate.")) { settings.removeCertificate(host: certificate.host, account: account) }
                        } label: {
                            Text(certificate.host)
                            Text(certificateLines(certificate)).textSelection(.enabled).monospacedDigit()
                        }
                    }
                } header: {
                    Text(settings.title("trusted-certificates"))
                } footer: {
                    Text(tr("Certificates this system does not trust, trusted after checking their fingerprint. Once one is removed, {app} asks again the next time it connects.", ["app": model.product.name], comment: "Settings, Accounts: under Trusted Certificates. {app} is Vox Nubis."))
                        .foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            Section {
                HStack {
                    Spacer()
                    Button(tr("Open Account Settings in Browser", comment: "Settings, Accounts: opens one's personal settings on the server in the browser.")) { settings.openAccountSettings() }
                }
            }
        }
    }

    /// Who the certificate names, until when, and its fingerprint in two lines of sixteen pairs, to compare by eye.
    private func certificateLines(_ certificate: TrustedCertificateRow) -> String {
        let pairs = certificate.fingerprint.split(separator: ":")
        let fingerprint = stride(from: 0, to: pairs.count, by: 16).map { pairs[$0..<min($0 + 16, pairs.count)].joined(separator: ":") }.joined(separator: "\n")
        var lines = [certificate.subject]
        if certificate.expires > 0 {
            lines.append(tr("Until {date}", ["date": Date(timeIntervalSince1970: TimeInterval(certificate.expires)).formatted(date: .long, time: .omitted)], comment: "Settings, Accounts: when a trusted certificate runs out. {date} is a date (5 March 2027)."))
        }
        lines.append(fingerprint)
        return lines.filter { !$0.isEmpty }.joined(separator: "\n")
    }

    /// The server as a person names it: its host, and its path where it has one.
    private func host(_ server: String) -> String {
        guard let url = URL(string: server), let host = url.host() else { return server }
        let path = url.path(percentEncoded: false)
        let port = url.port.map { ":\($0)" } ?? ""
        return host + port + (path == "/" ? "" : path)
    }
}

/// With more than one account, the chosen account's Label and its own lasting status (SPEC.md, "More than one
/// account"): the label as a field, its automatic text as the prompt and an empty field going back to it; Colour, a
/// switch that offers the first colour no other account has, and the colour once on; Status, Same as Other Accounts
/// or a status kept whatever is set for all. Kept by the bridge (`VoxApp`), the list following at once.
struct AccountLabelSection: View {
    let model: AppModel
    let key: String
    @State private var view: AccountSettingsView?
    @State private var typed = ""

    var body: some View {
        Section {
            TextField(tr("Label", comment: "the field of an account's label."), text: $typed, prompt: Text(view?.shown ?? ""))
                .onSubmit(applyLabel)
                .onChange(of: typed) { _, _ in applyLabel() }
            Toggle(tr("Colour", comment: "Settings, Accounts: the switch that gives an account's label a colour, which turns it into a tinted pill."), isOn: Binding(
                get: { view?.colour != nil },
                set: { on in
                    model.app.setAccountColour(key: key, colour: on ? model.app.offeredColour(key: key) : nil)
                    refresh()
                }))
            if let colour = view?.colour {
                Picker(tr("Colour", comment: "Settings, Accounts: the switch that gives an account's label a colour, which turns it into a tinted pill."), selection: Binding(
                    get: { colour },
                    set: { model.app.setAccountColour(key: key, colour: $0); refresh() })) {
                    ForEach(labelColours(), id: \.key) { choice in
                        Label { Text(choice.name) } icon: { Image(systemName: "circle.fill").foregroundStyle(AccountPill.color(choice.key)) }
                            .tag(choice.key)
                    }
                }
            }
        } header: {
            Text(tr("Label", comment: "the field of an account's label."))
        } footer: {
            Text(tr("Shown beside its conversations, in notifications and where you write, so you can tell your accounts apart. Leave it empty for the account you use most.", comment: "under an account's label settings."))
                .foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
        }
        Section {
            Picker(tr("Status for This Account", comment: "Settings, Accounts, with more than one account: the account's own lasting status, kept whatever status is set for all."), selection: Binding(
                get: { view?.status },
                set: { model.app.setAccountStatus(key: key, status: $0); refresh() })) {
                Text(tr("Same as Other Accounts", comment: "an account's status choice in its settings: it takes the status set for every account.")).tag(Status?.none)
                Text(MenuCommand.title("status-away")).tag(Status?.some(.away))
                Text(MenuCommand.title("status-busy")).tag(Status?.some(.busy))
                Text(MenuCommand.title("status-dnd")).tag(Status?.some(.doNotDisturb))
                Text(MenuCommand.title("status-invisible")).tag(Status?.some(.invisible))
            }
        } footer: {
            Text(tr("A status set for all your accounts leaves this one alone while it keeps a status of its own.", comment: "under an account's status setting."))
                .foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear(perform: load)
        .onChange(of: key) { _, _ in load() }
    }

    private func load() {
        view = model.app.accountSettings(key: key)
        typed = view?.label ?? ""
    }

    private func refresh() {
        view = model.app.accountSettings(key: key)
        model.relabel()
    }

    /// The label typed: an empty field goes back to the automatic one.
    private func applyLabel() {
        let label: String? = typed.trimmingCharacters(in: .whitespaces).isEmpty ? nil : typed
        guard label != view?.label else { return }
        model.app.setAccountLabel(key: key, label: label)
        refresh()
    }
}

/// Add Account: one more account signs in with Login Flow v2 in the browser, as the first did, the main window as it
/// is (SPEC.md, "More than one account").
struct AddAccountSheet: View {
    let account: AccountModel
    let done: () -> Void
    @State private var typed = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(tr("Add an Account", comment: "the sign-in page's heading while one more account is added beside those signed in.")).font(.title2.bold())
            Text(tr("Sign in to one more Nextcloud account, on another server or the same one.", comment: "under the heading of the sign-in page while one more account is added."))
                .foregroundStyle(.secondary)
            TextField(tr("Server address", comment: "Add Account: the field for the server's address."), text: $typed, prompt: Text(verbatim: "cloud.example.com"))
                .textFieldStyle(.roundedBorder)
                .onSubmit(start)
                .disabled(waiting)
            switch account.signIn {
            case .waiting:
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(tr("Finish signing in in your browser.", comment: "Add Account, while waiting for the browser.")).foregroundStyle(.secondary)
                }
            case .failed(let why):
                Text(why).foregroundStyle(.red).lineLimit(3)
            default:
                EmptyView()
            }
        }
        .padding(20)
        .frame(width: 420)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) {
                    account.cancelSignIn()
                    done()
                }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("Sign In…", comment: "The sign-in page's button, which opens the server's sign-in page in the browser."), action: start)
                    .disabled(typed.trimmingCharacters(in: .whitespaces).isEmpty || waiting)
            }
        }
        .onChange(of: account.phase) { _, phase in if phase == .signedIn { done() } }
        // Signing in again to an account already here (its Sign In…): its phase stays signed in, so the sheet goes as
        // the account no longer needs signing in.
        .onChange(of: account.needsSignIn) { needed, needs in if needed && !needs { done() } }
    }

    private var waiting: Bool {
        if case .waiting = account.signIn { return true }
        return account.signIn == .starting
    }

    private func start() {
        let typed = typed
        Task { await account.signIn(at: typed) }
    }
}

extension AccountModel: Identifiable {}
