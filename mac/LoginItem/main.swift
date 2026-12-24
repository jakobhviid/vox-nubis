// The login item helper (ARCHITECTURE.md, "The Mac", "Open at Login"): macOS starts it at login once the app has
// registered it (SMAppService.loginItem), and at once when it is registered. It opens the app without bringing it
// forward, with the URL that tells the app it was a login (Launch.swift in the app), and quits. Launch arguments and
// the environment would not reach the app from a sandboxed helper. When the app runs already (it has just registered
// the helper), the helper quits without opening it: SwiftUI brings the main window forward for a URL, over Settings.

import AppKit
import os

let log = Logger(subsystem: "dev.hviid.VoxNubis", category: "loginItem")
// Contents/Library/LoginItems/VoxNubisLoginItem.app, inside the app.
let app = Bundle.main.bundleURL
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
let scheme = Bundle.main.object(forInfoDictionaryKey: "VoxURLScheme") as? String ?? "vox-nubis"
let appIdentifier = (Bundle.main.bundleIdentifier ?? "dev.hviid.VoxNubis.LoginItem").replacingOccurrences(of: ".LoginItem", with: "")
if !NSRunningApplication.runningApplications(withBundleIdentifier: appIdentifier).isEmpty {
    log.info("the app runs already: nothing to open")
    exit(0)
}
let configuration = NSWorkspace.OpenConfiguration()
configuration.activates = false
configuration.addsToRecentItems = false
log.info("opening \(app.path, privacy: .public)")
NSWorkspace.shared.open([URL(string: "\(scheme)://launched-at-login")!], withApplicationAt: app,
                        configuration: configuration) { running, error in
    if let error {
        log.error("could not open the app: \(error.localizedDescription, privacy: .public)")
    } else {
        log.info("opened the app, pid \(running?.processIdentifier ?? 0, privacy: .public)")
    }
    exit(error == nil ? 0 : 1)
}
dispatchMain()
