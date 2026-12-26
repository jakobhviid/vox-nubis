import AppKit

/// Whether this launch is a login's (ARCHITECTURE.md, "The Mac", "Open at Login"): the login item helper opens the app
/// with `vox-nubis://launched-at-login` (`vox-nubis-dev:` in Vox Nubis Dev). A sandboxed helper's launch arguments and
/// environment never reach the app, and a launch through `SMAppService.mainApp` looks like a click, so the URL is how
/// the app tells. A login's launch starts with no window (`Background.startQuietly`). The URL counts only early in the
/// run, before a window was seen: registering the helper starts it at once, with the app running.
@MainActor
enum Launch {
    /// The host of the URL the helper opens the app with.
    static let loginHost = "launched-at-login"

    /// URLs the app is opened with: the helper's, at login, and the share extension's once a share waits in the
    /// App Group's inbox (`ShareInbox`), which starts the app with no window when it was not running.
    static func opened(_ urls: [URL]) {
        for url in urls {
            guard let id = ShareFiles.id(in: url) else { continue }
            if Background.shared.launching {
                Log.app.info("opened by the share extension: started with no window")
                Background.shared.startQuietly()
            } else {
                Log.app.info("opened by the share extension")
            }
            ShareInbox.shared.take(id)
        }
        for url in urls where url.host == loginHost {
            guard Background.shared.launching else {
                Log.app.info("opened by the login item helper while running: not a launch")
                continue
            }
            AppModel.shared.launchedAtLogin = true
            Log.app.info("opened by the login item helper")
            Background.shared.startQuietly()
        }
    }

    /// `applicationDidFinishLaunching`'s notification: whether AppKit calls it a default launch (not one to open a URL
    /// or a document, as the helper's is).
    static func finished(_ notification: Notification) {
        let isDefault = notification.userInfo?[NSApplication.launchIsDefaultUserInfoKey] as? Bool
        let windows = NSApp.windows.filter { Background.counts($0) && $0.isVisible }.count
        Log.app.info("launched: at login \(AppModel.shared.launchedAtLogin, privacy: .public), default launch \(isDefault.map(String.init(describing:)) ?? "unknown", privacy: .public), windows shown \(windows, privacy: .public), arguments [\(ProcessInfo.processInfo.arguments.dropFirst().joined(separator: " "), privacy: .public)]")
    }
}
