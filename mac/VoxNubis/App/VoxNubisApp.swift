import AppKit
import SwiftUI
import VoxCore
import os

/// Vox Nubis's log lines in the unified log: `log show --predicate 'subsystem == "dev.hviid.VoxNubis"'`, the same
/// subsystem in a Dev build, by category (`app`; the bridge's own lines are `vox_bridge`).
enum Log {
    static let app = Logger(subsystem: "dev.hviid.VoxNubis", category: "app")
}

@main
struct VoxNubisApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var model = AppModel.shared

    var body: some Scene {
        // The one main window, as Messages has one (docs/mac-design.md, "The main window"); ⌘0 brings it back.
        Window(model.product.name, id: "main") {
            ContentView(model: model)
                .task { await model.followLaunchArguments() }
        }
        .defaultSize(width: 980, height: 680)
        .windowResizability(.contentMinSize)
        .keyboardShortcut("0")
        .commands {
            UpdateCommands()
            ListCommands(model: model)
        }

        // Conversation windows, by token, restored at the next launch with the system's windows.
        WindowGroup("Conversation", id: "conversation", for: String.self) { $token in
            if let token {
                ConversationWindow(token: token, model: model)
            }
        }
        .defaultSize(width: 520, height: 640)
        .windowResizability(.contentMinSize)

        // Help > Keyboard Shortcuts: the menu bar's keys, read from the menus.
        Window("Keyboard Shortcuts", id: "shortcuts") {
            KeyboardShortcutsView()
        }
        .defaultSize(width: 640, height: 640)
        .windowResizability(.contentMinSize)

        // Settings, Accounts until Settings' tabs come (step 9): the account and Sign Out.
        Settings {
            if model.account.phase == .signedIn {
                AccountView(model: model)
                    .frame(width: 520)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                ContentUnavailableView("Not Signed In", systemImage: "person.crop.circle",
                                       description: Text("Sign in to your Nextcloud in the main window."))
                    .frame(width: 520, height: 240)
            }
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        startLogging()
        if LaunchArguments.current.forgetKeychain {
            let status = Keychain.forgetAll()
            Log.app.info("keychain: forgot every item, status \(status, privacy: .public)")
            exit(0)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        Launch.finished(notification)
        Updates.start(feed: LaunchArguments.current.updateFeed)
        AppModel.shared.updatesOn = Updates.enabled
        AppModel.shared.account.start()
        TextSize.followCommandEquals()
        // Files fetched to open elsewhere (Open With of a large video fetches it whole) kept to the core's limits.
        let files = TimelineTable.filesFolder
        Task.detached(priority: .background) {
            let freed = trimFetchedFiles(folder: files)
            if freed > 0 { Log.app.info("cache: \(freed, privacy: .public) bytes of fetched files trimmed") }
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        Launch.opened(urls)
    }
}
