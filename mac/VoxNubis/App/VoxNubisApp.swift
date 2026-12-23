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
        Window(model.product.name, id: "main") {
            ContentView(model: model)
                .task { await model.followLaunchArguments() }
        }
        .windowResizability(.contentSize)
        .commands { UpdateCommands() }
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
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        Launch.opened(urls)
    }
}
