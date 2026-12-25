import SwiftUI
import VoxCore

/// The main window: signing in, or, signed in, the split view (MainWindow), with the certificate sheet and the Open at
/// Login question over it.
struct ContentView: View {
    @Bindable var model: AppModel

    var body: some View {
        @Bindable var account = model.account
        Group {
            switch account.phase {
            case .starting:
                ProgressView().padding(60)
            case .signIn:
                SignInView(model: model)
                    .frame(width: 520)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .signedIn:
                MainWindow(account: account, list: account.list)
            }
        }
        // The main window, which the background follows: closed, the list follows no conversation (Background).
        .background(WindowAccessor { Background.shared.mainWindow = $0 })
        .sheet(isPresented: Binding(get: { account.certificate != nil },
                                    set: { if !$0 { account.declineCertificate() } })) {
            if let certificate = account.certificate {
                CertificateSheet(certificate: certificate, server: account.certificateServer, trust: account.trustCertificate,
                                 cancel: account.declineCertificate)
            }
        }
        // Open at Login, asked once after the first sign-in (docs/mac-design.md, "Other parts, briefly"): a yes or no
        // question, so the system's alert, which carries the app's icon by itself (HIG, "Alerts" and "Sheets").
        .alert(tr("Open {app} at login?", ["app": model.product.name], comment: "The question asked once after the first sign-in. {app} is Vox Nubis."), isPresented: $account.offerOpenAtLogin) {
            Button(tr("Open at Login", comment: "The button of the question after the first sign-in, as Settings, General names the setting.")) { account.answerOpenAtLogin(true) }
                .keyboardShortcut(.defaultAction)
            Button(tr("Not Now", comment: "The button that answers no to a question, for now."), role: .cancel) { account.answerOpenAtLogin(false) }
        } message: {
            Text(tr("Messages and calls reach this Mac only while {app} runs.", ["app": model.product.name], comment: "Below the question asked after the first sign-in, whether to open the app at login. {app} is Vox Nubis."))
        }
    }
}

/// A line the window says once: a sign-out by the server, a credential the Keychain did not keep, a change the server
/// refused. A row of the list or form it is in (the sidebar, Settings, the sign-in form), drawn by that container with
/// no background of its own, as the system's rows are (docs/mac-design.md, "macOS 27's look").
struct NoticeView: View {
    let text: String
    let close: () -> Void

    var body: some View {
        LabeledContent {
            Button(tr("Close", comment: "The button that closes a notice in the window."), systemImage: "xmark", action: close)
                .labelStyle(.iconOnly).buttonStyle(.borderless)
                .help(tr("Close", comment: "The button that closes a notice in the window."))
        } label: {
            Label {
                Text(text).lineLimit(4).fixedSize(horizontal: false, vertical: true)
            } icon: {
                Image(systemName: "info.circle").foregroundStyle(.secondary)
            }
        }
    }
}
