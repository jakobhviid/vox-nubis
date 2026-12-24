// Settings as the app shows them (check.py, `settings`): every row the Settings window names is in the core's catalog
// for the Mac, and every Mac row of the catalog is named in the window (held both ways, as Linux's Preferences are by
// its own test), the tabs in the Mac's order and names, the app's settings kept through the core and read back, and
// the mornings' titles in the core's words with the system's clock.

import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

final class NoKeeper: CredentialKeeper, @unchecked Sendable {
    func save(accountKey: String, credential: Credential) throws {}
    func load(accountKey: String) throws -> Credential? { nil }
    func delete(accountKey: String) throws {}
}

final class NoListener: AccountListener {
    func event(event: AccountEvent) {}
}

/// Rows the catalog has for the Mac that the window does not show yet, each with its reason.
let notShownYet = [
    // The Mac's app icons are the maintainer's to draw (ROADMAP.md, M3, step 9): no drawings, no choice.
    "app-icon",
]

@main
struct SettingsChecks {
    static func main() {
        // The rows the window names: `settings.title("key")` in the Settings views.
        let views = (try? FileManager.default.contentsOfDirectory(atPath: "VoxNubis/Views")) ?? []
        var named = Set<String>()
        let pattern = try! NSRegularExpression(pattern: #"settings\.title\("([a-z-]+)"\)"#)
        for file in views where file.hasPrefix("Settings") && file.hasSuffix(".swift") {
            let source = (try? String(contentsOfFile: "VoxNubis/Views/" + file, encoding: .utf8)) ?? ""
            for match in pattern.matches(in: source, range: NSRange(source.startIndex..., in: source)) {
                if let range = Range(match.range(at: 1), in: source) { named.insert(String(source[range])) }
            }
        }
        let catalog = Set(settingsRows().map(\.key)).subtracting(notShownYet)
        expect(!named.isEmpty, "the Settings views name their rows")
        expect(named.subtracting(catalog).isEmpty, "rows named in Settings but not the catalog's for the Mac: \(named.subtracting(catalog).sorted())")
        expect(catalog.subtracting(named).isEmpty, "the catalog's Mac rows Settings does not name: \(catalog.subtracting(named).sorted())")

        // The tabs, in the Mac's order, by its names; the window tags them by the same keys.
        let tabs = settingsTabs()
        expect(tabs.map(\.title) == ["General", "Accounts", "Notifications", "Audio and Video", "Appearance", "Privacy"], "the tabs: \(tabs.map(\.title))")
        let window = (try? String(contentsOfFile: "VoxNubis/Views/SettingsWindow.swift", encoding: .utf8)) ?? ""
        for tab in tabs {
            expect(window.contains(".tag(\"\(tab.key)\")"), "the window has the \(tab.title) tab as \(tab.key)")
        }
        let rows = Dictionary(settingsRows().map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        expect(rows["start-at-login"]?.title == "Open at Login" && rows["start-at-login"]?.tab == .general, "Open at Login is General's")
        expect(rows["top-bar-icon-colour"]?.title == "Show in Color" && rows["top-bar-icon-colour"]?.group == "Menu Bar Icon", "Show in Color is the menu bar icon's")
        expect(rows["call-sound"]?.title == "Ring" && rows["call-sound"]?.group == nil, "Ring stands alone")

        // The app's settings, kept by the core and read back by a new account, as at the next launch.
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-settings-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: NoListener(), keeper: NoKeeper())
        var settings = account.settings()
        expect(!settings.showInMenuBar && settings.stayInDock && settings.sendSmallerPictures, "the Mac's defaults: \(settings)")
        expect(settings.noiseSuppression == .system && settings.ring == .unlessFocus, "the system's noise suppression, the ring unless a Focus")
        settings.sendSmallerPictures = false
        settings.ring = .never
        settings.speakers = "External Headphones"
        expect(account.saveSettings(settings: settings), "the settings are kept")
        let again = Account(paths: paths, listener: NoListener(), keeper: NoKeeper())
        expect(again.settings() == settings, "read back at the next launch: \(again.settings())")
        expect(again.talkSettings() == nil && again.trustedCertificates().isEmpty && again.accountSettingsPage() == nil, "nothing of an account before signing in")
        expect(again.removeTrustedCertificate(host: "cloud.example.org").isEmpty, "no certificate to remove")

        // The mornings' titles: the core's words, the time as the system writes it.
        let words = laterWords(tomorrow: "9:00 AM", nextMonday: "9.00")
        expect(words.tomorrow == "Tomorrow at 9:00 AM" && words.nextMonday == "Next Monday at 9.00", "the mornings' titles: \(words)")
        let clock = Later.clock(Later.times.tomorrowMorning)
        expect(Later.words.tomorrow.hasSuffix(clock) && !clock.isEmpty, "tomorrow's title has the system's clock: \(Later.words.tomorrow)")

        print(failures == 0 ? "settings: all checks passed" : "settings: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
