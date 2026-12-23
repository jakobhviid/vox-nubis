import AppKit

/// Whether this launch is a login's (ARCHITECTURE.md, "The Mac", "Open at Login"): the login item helper opens the app
/// with `vox-nubis://launched-at-login` (`vox-nubis-dev:` in Vox Nubis Dev), which AppKit hands over before
/// `applicationDidFinishLaunching`. A sandboxed helper's launch arguments and environment never reach the app, and a
/// launch through `SMAppService.mainApp` looks like a click, so the URL is how the app tells.
@MainActor
enum Launch {
    /// The host of the URL the helper opens the app with.
    static let loginHost = "launched-at-login"

    /// URLs the app is opened with: the helper's, at login.
    static func opened(_ urls: [URL]) {
        for url in urls where url.host == loginHost {
            AppModel.shared.launchedAtLogin = true
            Log.app.info("opened by the login item helper")
        }
    }

    /// `applicationDidFinishLaunching`'s notification: whether AppKit calls it a default launch (not one to open a URL
    /// or a document, as the helper's is).
    static func finished(_ notification: Notification) {
        let isDefault = notification.userInfo?[NSApplication.launchIsDefaultUserInfoKey] as? Bool
        Log.app.info("launched: at login \(AppModel.shared.launchedAtLogin, privacy: .public), default launch \(isDefault.map(String.init(describing:)) ?? "unknown", privacy: .public), arguments [\(ProcessInfo.processInfo.arguments.dropFirst().joined(separator: " "), privacy: .public)]")
    }
}
