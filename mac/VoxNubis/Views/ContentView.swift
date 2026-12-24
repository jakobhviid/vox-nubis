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
                CertificateSheet(certificate: certificate, trust: account.trustCertificate,
                                 cancel: account.declineCertificate)
            }
        }
        // Open at Login, asked once after the first sign-in (docs/mac-design.md, "Other parts, briefly"): a yes or no
        // question, so the system's alert, which carries the app's icon by itself (HIG, "Alerts" and "Sheets").
        .alert("Open \(model.product.name) at login?", isPresented: $account.offerOpenAtLogin) {
            Button("Open at Login") { account.answerOpenAtLogin(true) }
                .keyboardShortcut(.defaultAction)
            Button("Not Now", role: .cancel) { account.answerOpenAtLogin(false) }
        } message: {
            Text("Messages and calls reach this Mac only while \(model.product.name) runs.")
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
            Button("Close", systemImage: "xmark", action: close)
                .labelStyle(.iconOnly).buttonStyle(.borderless)
                .help("Close")
        } label: {
            Label {
                Text(text).lineLimit(4).fixedSize(horizontal: false, vertical: true)
            } icon: {
                Image(systemName: "info.circle").foregroundStyle(.secondary)
            }
        }
    }
}
