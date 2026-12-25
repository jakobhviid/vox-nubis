import SwiftUI
import VoxCore

/// Settings, Accounts, as Mail's: the accounts in a list with + and − under it, the chosen one's details beside it:
/// its picture, name, server and login; Status and Status Message; Trusted Certificates with Remove; Open Account
/// Settings in Browser. − is Sign Out, which asks first. + signs in another account once more than one is decided
/// (docs/mac-design.md, open question 1); until then it is dimmed while signed in. The tab opens with the focus on the
/// list, never on −.
struct AccountsSettings: View {
    @Bindable var model: AppModel
    @State private var chosen: String?
    @State private var confirmingSignOut = false
    @State private var editingMessage = false
    @State private var picture: Pictures.Drawn?
    @FocusState private var listFocused: Bool
    @Environment(\.openWindow) private var openWindow
    @Environment(\.colorScheme) private var colorScheme
    private let settings = SettingsModel.shared

    var body: some View {
        let account = model.account
        let signedIn = account.phase == .signedIn && account.details != nil
        HStack(alignment: .top, spacing: 0) {
            VStack(spacing: 0) {
                List(selection: $chosen) {
                    if signedIn, let details = account.details {
                        HStack(spacing: 8) {
                            PictureCircle(drawn: picture, fallback: .initials(details.displayName), size: 28)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(details.displayName).lineLimit(1)
                                Text(host(details.server)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                        .tag(details.key)
                        .accessibilityElement(children: .combine)
                    }
                }
                .listStyle(.bordered)
                // The bordered list sits in its own box, below the tabs: no edge effect under the toolbar.
                .scrollEdgeEffectHidden(true, for: .top)
                .focused($listFocused)
                Divider()
                HStack(spacing: 0) {
                    Button { openWindow(id: "main") } label: { Image(systemName: "plus").frame(width: 24, height: 20) }
                        .disabled(signedIn)
                        .help(signedIn ? tr("One account at a time for now", comment: "Settings, Accounts: the tooltip of the dimmed + button while signed in.") : tr("Sign In", comment: "Settings, Accounts: the tooltip of the + button while signed out."))
                        .accessibilityLabel(tr("Add Account", comment: "What VoiceOver calls the + button under Settings' list of accounts."))
                    Divider().frame(height: 16)
                    Button { confirmingSignOut = true } label: { Image(systemName: "minus").frame(width: 24, height: 20) }
                        .disabled(!signedIn)
                        .help(settings.title("sign-out"))
                        .accessibilityLabel(settings.title("sign-out"))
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
        .task(id: "\(account.connected):\(colorScheme == .dark)") {
            guard account.connected else { return }
            picture = await Pictures.shared.own(dark: colorScheme == .dark, points: 64, account: account.account)
        }
        // No default button: signing out removes what this Mac keeps, so Return does not answer for the person, and
        // Cancel is never the default (HIG, "Alerts").
        .alert(tr("Sign Out?", comment: "The question before signing out, in Settings, Accounts."), isPresented: $confirmingSignOut) {
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
            Button(tr("Sign Out", comment: "The button that signs out, in Settings, Accounts and its question."), role: .destructive) { account.signOut() }
        } message: {
            Text(tr("The app password {app} signed in with is revoked on the server, and the messages, drafts and unsent messages kept on this Mac are removed. You can sign in again at any time.", ["app": model.product.name], comment: "Below the question before signing out. {app} is Vox Nubis."))
        }
        .sheet(isPresented: $editingMessage) {
            StatusMessageSheet(account: account) { editingMessage = false }
        }
    }

    private func detailForm(_ details: AccountDetails) -> some View {
        let account = model.account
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
                        Text(account.connected ? tr("Connected", comment: "Settings, Accounts: the account's state, connected to its server.") : tr("Connecting…", comment: "Settings, Accounts: the account's state, while it connects.")).foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 2)
                LabeledContent(tr("Server", comment: "Settings, Accounts: the row with the server's address."), value: host(details.server))
                LabeledContent(tr("Login", comment: "Settings, Accounts: the row with the account's login name."), value: details.loginName)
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
            if !settings.certificates.isEmpty {
                Section {
                    ForEach(settings.certificates, id: \.host) { certificate in
                        LabeledContent {
                            Button(tr("Remove", comment: "Settings, Accounts: the button that removes a trusted certificate.")) { settings.removeCertificate(host: certificate.host) }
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
