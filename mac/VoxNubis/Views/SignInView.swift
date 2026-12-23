import AppKit
import SwiftUI
import VoxCore

/// Signing in (docs/mac-design.md, "Other parts, briefly"): the server's address, its status read as it is typed, and
/// Sign In…, which opens the default browser at Nextcloud's own page (Login Flow v2) and waits with Cancel. The
/// password is typed only there, never in the app: the browser has the person's passwords, passkeys and single
/// sign-on.
struct SignInView: View {
    @Bindable var model: AppModel

    var body: some View {
        let account = model.account
        VStack(spacing: 16) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable().frame(width: 80, height: 80)
                .accessibilityHidden(true)
            Text("Welcome to \(model.product.name)").font(.title.bold())
            Text("Sign in to your Nextcloud to talk.").foregroundStyle(.secondary)
            Form {
                // A sign-out by the server: the form's first row.
                if let notice = account.notice {
                    Section {
                        NoticeView(text: notice) { account.notice = nil }
                    }
                }
                Section {
                    TextField("Server Address", text: $model.typedAddress, prompt: Text("cloud.example.com"))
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
            Text("Type your Nextcloud's address.").foregroundStyle(.secondary)
        case .failure(let error)?:
            Text(error.localizedDescription).foregroundStyle(.red)
        case .success?:
            switch model.status {
            case .idle:
                Text(" ").accessibilityHidden(true)
            case .checking:
                HStack(spacing: 6) {
                    ProgressView().controlSize(.small)
                    Text("Checking the server…").foregroundStyle(.secondary)
                }
            case .found(let status):
                if status.isReady {
                    Label("\(status.productName) \(status.version) at \(status.address)", systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.secondary)
                } else {
                    Label("\(status.productName) \(status.version) is not ready: \(status.maintenance ? "it is in maintenance" : "it is not set up yet").",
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
                Button("Sign In…", action: start)
                    .buttonStyle(.borderedProminent).controlSize(.large)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!canSignIn)
            }
        case .starting:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Connecting to the server…").foregroundStyle(.secondary)
            }
        case .waiting(let page):
            VStack(spacing: 10) {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Finish signing in in your browser.")
                }
                HStack {
                    Button("Open the Page Again") { NSWorkspace.shared.open(page) }
                    Button("Cancel", action: account.cancelSignIn)
                        .keyboardShortcut(.cancelAction)
                }
            }
        }
    }
}
