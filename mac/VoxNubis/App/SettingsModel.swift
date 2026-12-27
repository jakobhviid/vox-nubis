import AppKit
import Foundation
import Observation
import ServiceManagement
import UserNotifications
import VoxCore

/// What the Settings window shows (docs/mac-design.md, "Settings"; ROADMAP.md, M3, step 9): the app's settings as the
/// core keeps them (`vox_core::settings`, the same file and fields as Linux's Preferences), the account's own
/// settings in Talk, the certificates trusted by hand, and the rows' titles from the core's catalog
/// (`vox_core::settings_rows`), so Settings and Go To name a setting alike.
@MainActor
@Observable
final class SettingsModel {
    static let shared = SettingsModel()

    /// The app's settings, as kept; changed through `change`.
    private(set) var app: AppSettings
    /// The account's settings in Talk while connected; each field nil where the server has no such setting.
    private(set) var talk: TalkSettings?
    private(set) var certificates: [TrustedCertificateRow] = []
    /// A failure in the core's words, shown in the tab until the next change.
    var problem: String?
    /// Whether macOS lets the app notify (System Settings decides on the Mac).
    private(set) var notifications = UNAuthorizationStatus.notDetermined
    /// The login item helper's state (Open at Login).
    private(set) var loginItem = SMAppService.Status.notRegistered

    /// The rows' titles and groups, by the catalog's key, and the tabs' names.
    private let rows: [String: SettingsRowTitle]
    let tabs: [SettingsTabTitle]

    private var account: Account { AppModel.shared.account.account }

    private init() {
        rows = Dictionary(settingsRows().map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        tabs = settingsTabs()
        app = AppModel.shared.account.account.settings()
    }

    /// A row's title, as the catalog has it for the Mac.
    func title(_ key: String) -> String { rows[key]?.title ?? key }

    /// A row's group's title, where the Mac names one.
    func group(_ key: String) -> String? { rows[key]?.group }

    /// A tab's name.
    func tab(_ tab: SettingsTab) -> String { tabs.first { $0.tab == tab }?.title ?? "" }

    /// Changes the app's settings and keeps them.
    func change(_ edit: (inout AppSettings) -> Void) {
        var changed = app
        edit(&changed)
        guard changed != app else { return }
        app = changed
        if !account.saveSettings(settings: changed) {
            problem = failureFound(.changeSetting, .local)
        }
        Log.app.info("settings: kept")
        // Stay in the Dock and the menu bar item take effect at once, and so do AI Agents' switches.
        Background.shared.windowsChanged()
        AgentServer.shared.update()
    }

    /// Reads what may have changed elsewhere: the account's Talk settings and certificates, the login item, whether
    /// macOS allows notifications. As a tab shows.
    func refresh() {
        app = account.settings()
        talk = account.talkSettings()
        certificates = account.trustedCertificates()
        // A value changed elsewhere is not in the capabilities last fetched: every account's, fetched again.
        let account = account
        Task { if let now = await account.talkSettingsNow() { talk = now } }
        loginItem = LoginItem.helper.status
        Task {
            let settings = await UNUserNotificationCenter.current().notificationSettings()
            notifications = settings.authorizationStatus
        }
    }

    // MARK: Open at Login

    /// Open at Login: the login item helper as the system has it (System Settings, Login Items, may turn it off).
    var opensAtLogin: Bool { loginItem == .enabled || loginItem == .requiresApproval }

    /// Turns Open at Login on or off: the helper registered or not, and the choice kept with the settings.
    func setOpenAtLogin(_ open: Bool) {
        LoginItem.choose(open ? .helper : .off)
        loginItem = LoginItem.helper.status
        AppModel.shared.refreshLoginItems()
        change { $0.openAtLogin = open }
    }

    // MARK: The account's settings in Talk

    func setUnarchive(_ choice: UnarchiveChoice) {
        changeTalk { try await $0.setUnarchive(choice: choice) }
    }

    func setShareReadStatus(_ share: Bool) {
        changeTalk { try await $0.setShareReadStatus(share: share) }
    }

    func setShareTyping(_ share: Bool) {
        changeTalk { try await $0.setShareTyping(share: share) }
    }

    /// A change of the account's Talk settings: shown at once, then as the server has it; put back where it failed.
    private func changeTalk(_ change: @escaping @Sendable (Account) async throws -> TalkSettings) {
        let before = talk
        let account = account
        problem = nil
        Task {
            do {
                talk = try await change(account)
                Log.app.info("settings: a Talk setting changed")
            } catch {
                talk = before
                // The accounts it failed for are named, with more than one.
                problem = error.sayingAsGiven(.changeSetting)
                Log.app.error("settings: a Talk setting failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Shows a Talk setting changed before the server answers.
    func showTalk(_ edit: (inout TalkSettings) -> Void) {
        guard var shown = talk else { return }
        edit(&shown)
        talk = shown
    }

    // MARK: Certificates and the rest

    /// Removes a certificate trusted for `model`'s servers (the primary's by default); the list shown follows.
    func removeCertificate(host: String, account model: AccountModel? = nil) {
        let left = (model?.account ?? account).removeTrustedCertificate(host: host)
        if model == nil || model === AppModel.shared.account { certificates = left } else { refreshTick += 1 }
        Log.app.info("settings: removed the certificate trusted for \(host, privacy: .public)")
    }

    /// Ticks as another account's certificates change, so Settings, Accounts reads them again.
    private(set) var refreshTick = 0

    func openAccountSettings() {
        guard let page = account.accountSettingsPage(), let url = URL(string: page) else { return }
        NSWorkspace.shared.open(url)
    }

    func forgetGoTo() {
        account.forgetGoTo()
    }

    /// System Settings, Notifications, at the app's own page.
    func openNotificationSettings() {
        let identifier = Bundle.main.bundleIdentifier ?? ""
        if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(identifier)") {
            NSWorkspace.shared.open(url)
        }
    }
}
