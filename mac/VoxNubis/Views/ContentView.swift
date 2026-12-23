import SwiftUI
import VoxCore

/// The first window: the core's own data through the bridge, and this build's sandbox, login item and updates, so
/// each can be checked at a glance (ROADMAP.md, M3, step 1). The main window of the design comes in step 4.
struct ContentView: View {
    @Bindable var model: AppModel

    var body: some View {
        Form {
            Section {
                LabeledContent("Version", value: "\(model.product.version) (\(model.buildNumber))")
                LabeledContent("User Agent", value: model.product.userAgent)
            } header: {
                Text(model.product.fullName).font(.title2.bold())
            }

            Section("Server") {
                TextField("Server Address", text: $model.typedAddress, prompt: Text("cloud.example.com"))
                    .onSubmit { Task { await model.check() } }
                switch model.address {
                case nil:
                    Text("Type your Nextcloud's address.").foregroundStyle(.secondary)
                case .success(let address)?:
                    LabeledContent("Reads As", value: address)
                case .failure(let error)?:
                    Text(error.localizedDescription).foregroundStyle(.red)
                }
                HStack {
                    statusText
                    Spacer()
                    Button("Check Server") { Task { await model.check() } }
                        .disabled((try? model.address?.get()) == nil || model.status == .checking)
                }
            }

            Section("This Build") {
                LabeledContent("Identifier", value: model.bundleIdentifier)
                LabeledContent("Sandbox", value: model.sandboxContainer ?? "not sandboxed")
                LabeledContent("Login Item", value: model.loginItems)
                LabeledContent("Launched at Login", value: model.launchedAtLogin ? "yes" : "no")
                LabeledContent("Updates", value: model.updatesOn ? "on" : "off")
            }

            Section {
                Text(model.product.notice).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .frame(width: 520)
        .fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var statusText: some View {
        switch model.status {
        case .idle:
            Text("Not checked yet.").foregroundStyle(.secondary)
        case .checking:
            ProgressView().controlSize(.small)
        case .found(let status):
            Text("\(status.productName) \(status.version)\(status.isReady ? ", ready to sign in" : ", not ready")")
        case .failed(let reason):
            Text(reason).foregroundStyle(.red)
        }
    }
}
