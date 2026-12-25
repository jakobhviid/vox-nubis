import Foundation
import Observation
import VoxCore

/// What the window shows, from the core through the bridge: the product, a server address as the core reads it and
/// that server's status, and the account (AccountModel). The conversations come in the next steps (ROADMAP.md, M3).
@MainActor
@Observable
final class AppModel {
    /// The one model, made first thing as the app starts: the core's texts are looked up in the app's tables from
    /// before it is made (Translation).
    static let shared: AppModel = {
        Translation.install()
        return AppModel()
    }()

    let product = VoxCore.product()

    /// Signing in and the account.
    let account = AccountModel()

    /// The login item helper started this process (Launch).
    var launchedAtLogin = false

    /// Sparkle's updater runs (Updates).
    var updatesOn = false

    /// Settings, General, Get Beta Versions (`UpdateChannel`): nil until the feed has been read once.
    var getBetaVersions: Bool?

    /// The login items' states (LoginItem).
    private(set) var loginItems = LoginItem.summary

    /// Whether Open at Login is on: the helper registered.
    var opensAtLogin: Bool { loginItems.hasPrefix("helper enabled") }

    func refreshLoginItems() {
        loginItems = LoginItem.summary
    }

    var typedAddress = "" {
        didSet { if typedAddress != oldValue { status = .idle } }
    }

    enum Status: Equatable {
        case idle
        case checking
        case found(ServerStatus)
        case failed(String)
    }

    private(set) var status = Status.idle

    /// The address as the core reads it, or why it is not one; nil while nothing is typed.
    var address: Result<String, BridgeError>? {
        guard !typedAddress.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        return Result { try serverAddress(typed: typedAddress) }.mapError { $0.asBridgeError }
    }

    /// Reads the server's status.php through the core.
    func check() async {
        let typed = typedAddress
        status = .checking
        do {
            let found = try await account.serverStatus(typed)
            guard typed == typedAddress else { return }
            status = .found(found)
            Log.app.info("server status: \(found.productName, privacy: .public) \(found.version, privacy: .public) at \(found.address, privacy: .public), ready \(found.isReady, privacy: .public)")
        } catch {
            guard typed == typedAddress else { return }
            status = .failed(error.localizedDescription)
            Log.app.error("server status failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// A Dev build's launch arguments, once the window is up (LaunchArguments).
    func followLaunchArguments() async {
        let arguments = LaunchArguments.current
        if let choice = arguments.loginItem {
            LoginItem.choose(choice)
            refreshLoginItems()
        }
        if let typed = arguments.serverAddress {
            typedAddress = typed
            await check()
        }
    }

    /// This build's identity and its sandbox, as the system sees them.
    var bundleIdentifier: String { Bundle.main.bundleIdentifier ?? "?" }
    var buildNumber: String { Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?" }
    var sandboxContainer: String? {
        ProcessInfo.processInfo.environment["APP_SANDBOX_CONTAINER_ID"] == nil ? nil : NSHomeDirectory()
    }
}
