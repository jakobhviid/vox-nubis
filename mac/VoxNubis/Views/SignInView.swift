import AppKit
import SwiftUI
import VoxCore

/// Signing in (docs/mac-design.md, "Other parts, briefly"): the server's address, its status read as it is typed, and
/// Sign In…, which opens the default browser at Nextcloud's own page (Login Flow v2) and waits with Cancel. The
/// password is typed only there, never in the app: the browser has the person's passwords, passkeys and single
/// sign-on. The address field has the keyboard's focus as the page shows, so the first Tab goes on to Sign In… (with
/// none, the first Tab only went into the field, where VoiceOver's cursor already was, and seemed to stay there).
struct SignInView: View {
    @Bindable var model: AppModel
    @FocusState private var addressFocused: Bool

    var body: some View {
        let account = model.account
        VStack(spacing: 16) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable().frame(width: 80, height: 80)
                .accessibilityHidden(true)
            Text(tr("Welcome to {app}", ["app": model.product.name], comment: "The sign-in page's heading. {app} is Vox Nubis.")).font(.title.bold())
                .accessibilityAddTraits(.isHeader)
            Text(tr("Sign in to your Nextcloud to talk.", comment: "Under the sign-in page's heading.")).foregroundStyle(.secondary)
            Form {
                // A sign-out by the server: the form's first row.
                if let notice = account.notice {
                    Section {
                        NoticeView(text: notice) { account.notice = nil }
                    }
                }
                Section {
                    TextField(tr("Server Address", comment: "The sign-in page: the field for the Nextcloud server's address."), text: $model.typedAddress, prompt: Text(verbatim: "cloud.example.com"))
                        .focused($addressFocused)
                        .onSubmit(start)
                        .disabled(account.signIn != .idle && !isFailed)
                    addressLine
                }
            }
            .formStyle(.grouped)
            .scrollDisabled(true)
            signInControls
            Text(model.product.notice)
                .font(.footnote).foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(24)
        // After the window is up, or the focus would stay at the window.
        .onAppear { DispatchQueue.main.async { addressFocused = true } }
        // The server's status, read once typing rests (the status check of step 1).
        .task(id: model.typedAddress) {
            guard (try? model.address?.get()) != nil else { return }
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled else { return }
            await model.check()
        }
    }

    private var isFailed: Bool {
        if case .failed = model.account.signIn { true } else { false }
    }

    private var canSignIn: Bool {
        (try? model.address?.get()) != nil
    }

    private func start() {
        guard canSignIn else { return }
        let typed = model.typedAddress
        Task { await model.account.signIn(at: typed) }
    }

    @ViewBuilder private var addressLine: some View {
        switch model.address {
        case nil:
            Text(tr("Type your Nextcloud's address.", comment: "The sign-in page, under the address field while it is empty.")).foregroundStyle(.secondary)
        case .failure(let error)?:
            Text(error.localizedDescription).foregroundStyle(.red)
        case .success?:
            switch model.status {
            case .idle:
                Text(" ").accessibilityHidden(true)
            case .checking:
                HStack(spacing: 6) {
                    ProgressView().controlSize(.small)
                    Text(tr("Checking the server…", comment: "The sign-in page, while the typed server is asked whether it is a Nextcloud.")).foregroundStyle(.secondary)
                }
            case .found(let status):
                if status.isReady {
                    Label(tr("{product} {version} at {address}", ["product": status.productName, "version": status.version, "address": status.address], comment: "The sign-in page, once the typed server answered: Nextcloud 31.0.0 at https://cloud.example.com/."), systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.secondary)
                } else {
                    Label(status.maintenance
                          ? tr("{product} {version} is not ready: it is in maintenance.", ["product": status.productName, "version": status.version], comment: "The sign-in page, when the typed server is in maintenance. {product} {version} is Nextcloud 31.0.0.")
                          : tr("{product} {version} is not ready: it is not set up yet.", ["product": status.productName, "version": status.version], comment: "The sign-in page, when the typed server is not set up yet. {product} {version} is Nextcloud 31.0.0."),
                          systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                }
            case .failed(let reason):
                Text(reason).foregroundStyle(.red)
            }
        }
    }

    @ViewBuilder private var signInControls: some View {
        let account = model.account
        switch account.signIn {
        case .idle, .failed:
            VStack(spacing: 8) {
                if case .failed(let reason) = account.signIn {
                    Text(reason).foregroundStyle(.red).multilineTextAlignment(.center)
                }
                Button(tr("Sign In…", comment: "The sign-in page's button, which opens the server's sign-in page in the browser."), action: start)
                    .buttonStyle(.borderedProminent).controlSize(.large)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!canSignIn)
            }
        case .starting:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(tr("Connecting to the server…", comment: "The sign-in page, while the sign-in starts.")).foregroundStyle(.secondary)
            }
        case .waiting(let page):
            VStack(spacing: 10) {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(tr("Finish signing in in your browser.", comment: "The sign-in page, while the server's page is open in the browser."))
                }
                HStack {
                    Button(tr("Open the Page Again", comment: "The sign-in page: opens the server's sign-in page in the browser again.")) { NSWorkspace.shared.open(page) }
                    Button(tr("Cancel", comment: "The button that stops signing in."), action: account.cancelSignIn)
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
    }
}
