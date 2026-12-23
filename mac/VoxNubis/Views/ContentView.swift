import SwiftUI
import VoxCore

/// The main window until the split view comes (ROADMAP.md, M3, step 4): signing in, or the account signed in to, with
/// the certificate sheet and the Open at Login sheet over it.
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
            case .signedIn:
                AccountView(model: model)
            }
        }
        .frame(width: 520)
        .fixedSize(horizontal: false, vertical: true)
        .sheet(isPresented: Binding(get: { account.certificate != nil },
                                    set: { if !$0 { account.declineCertificate() } })) {
            if let certificate = account.certificate {
                CertificateSheet(certificate: certificate, trust: account.trustCertificate,
                                 cancel: account.declineCertificate)
            }
        }
        .sheet(isPresented: $account.offerOpenAtLogin) {
            OpenAtLoginSheet(name: model.product.name, answer: account.answerOpenAtLogin)
        }
    }
}

/// A line the window says once: a sign-out by the server, a credential the Keychain did not keep.
struct NoticeView: View {
    let text: String
    let close: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Image(systemName: "info.circle.fill").foregroundStyle(.secondary)
            Text(text).fixedSize(horizontal: false, vertical: true)
            Spacer()
            Button("Close", systemImage: "xmark", action: close)
                .labelStyle(.iconOnly).buttonStyle(.borderless)
        }
        .padding(10)
        .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))
        .padding(.horizontal, 20)
    }
}
