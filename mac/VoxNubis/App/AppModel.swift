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

    /// What every account shares (the bridge's `VoxApp`): the core's app store, the settings, the files.
    let app: VoxApp

    /// The app's primary account (the first kept, the one the sidebar's foot shows), signing in and the account. The
    /// conversations of every account come through its list (the bridge's `crate::app`).
    private(set) var account: AccountModel

    /// The accounts kept after the first, each with its own connection (SPEC.md, "More than one account").
    private(set) var others: [AccountModel] = []

    /// One more account signing in (Settings, Accounts, +), until it has or the sheet is cancelled.
    var adding: AccountModel?

    /// Every account's label as it shows: all empty with one account.
    private(set) var labels: [AccountLabel] = []

    /// Every account, the primary first.
    var accounts: [AccountModel] { [account] + others }

    private init() {
        app = VoxApp(paths: AccountModel.paths())
        account = AccountModel(app: app)
    }

    /// The accounts kept after the first, started as the app starts.
    func startOthers() {
        for details in app.keptAccounts().dropFirst() where !others.contains(where: { $0.keptKey == details.key }) {
            let other = AccountModel(app: app, kept: details.key)
            others.append(other)
            other.start()
        }
        relabel()
    }

    /// The labels again: an account added, removed or connected, or its label changed.
    func relabel() {
        labels = app.labels()
    }

    /// The label of the account `key`; empty with one account.
    func label(forKey key: String?) -> AccountLabel? {
        labels.first { $0.key == key }.flatMap { $0.text.isEmpty ? nil : $0 }
    }

    /// The label of conversation `named`'s account, as the bridge names conversations (`crate::app`): a token alone is
    /// the primary's, a token with a key after it that account's.
    func label(ofNamed named: String) -> AccountLabel? {
        label(forKey: accountKey(ofNamed: named))
    }

    /// The account of conversation `named`.
    func accountKey(ofNamed named: String) -> String? {
        if let space = named.firstIndex(of: " ") { return String(named[named.index(after: space)...]) }
        return account.details?.key
    }

    func model(forKey key: String?) -> AccountModel? {
        accounts.first { $0.details?.key == key || $0.keptKey == key }
    }

    /// How the bridge names conversation `token` of account `key`.
    func named(token: String, account key: String) -> String {
        key == account.details?.key ? token : "\(token) \(key)"
    }

    /// Add Account (Settings, Accounts, +): one more account signs in beside the others.
    func beginAdding() -> AccountModel {
        let model = AccountModel(app: app)
        adding = model
        return model
    }

    /// The account added has signed in: beside the others, its conversations in the list.
    func added(_ model: AccountModel) {
        if adding === model { adding = nil }
        // An account already here, signed in again: its own model took the credential in the bridge, and this one goes.
        if let key = model.details?.key, accounts.contains(where: { $0 !== model && ($0.details?.key == key || $0.keptKey == key) }) {
            Log.app.info("accounts: signed in again to an account already here")
            return
        }
        if !others.contains(where: { $0 === model }) { others.append(model) }
        relabel()
        account.list.reload()
        // As it connects, it takes the app's values of Talk's settings (`giveAppValues`).
        model.justAdded = true
        if model.connected { giveAppValues(to: model) }
    }

    /// The note after an account added took the app's values of Talk's settings: what changed, with Undo, in the
    /// sidebar (the Mac has no toasts), until answered or closed (SPEC.md, "More than one account").
    struct AddedNote: Equatable {
        let key: String
        let text: String
    }

    var givenNote: AddedNote?

    /// An account just added has connected: it takes the app's values where its own differ (the core's `unified`).
    func giveAppValues(to model: AccountModel) {
        guard model.justAdded, let key = model.details?.key else { return }
        model.justAdded = false
        Task {
            guard let text = await app.giveAppValues(key: key) else { return }
            givenNote = AddedNote(key: key, text: text)
            SettingsModel.shared.refresh()
            Log.app.info("accounts: an added account took the app's Talk settings")
        }
    }

    /// Undo on the note: the account gets its own values back.
    func undoGiven() {
        guard let note = givenNote else { return }
        givenNote = nil
        Task {
            if let failure = await app.undoGiven(key: note.key) { account.list.failure = failure }
            SettingsModel.shared.refresh()
        }
    }

    /// Removes an account, one of several (Settings, Accounts, −), after the person confirmed: its app password
    /// revoked, its files gone. The primary removed, the next account becomes the primary. The last is signed out.
    func remove(_ model: AccountModel) {
        guard !others.isEmpty else {
            model.signOut()
            return
        }
        let toldServer = model.account.remove()
        Log.app.info("account removed, the server told: \(toldServer, privacy: .public)")
        if model === account {
            let next = others.removeFirst()
            account.list.clear()
            account = next
            if let key = next.details?.key { next.list.signedIn(key: key) }
        } else {
            others.removeAll { $0 === model }
        }
        relabel()
        account.list.reload()
        Background.shared.refresh()
    }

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
