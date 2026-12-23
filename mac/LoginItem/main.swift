// The login item helper (ARCHITECTURE.md, "The Mac", "Open at Login"): macOS starts it at login once the app has
// registered it (SMAppService.loginItem), and at once when it is registered. It opens the app without bringing it
// forward, with the URL that tells the app it was a login (Launch.swift in the app), and quits. Launch arguments and
// the environment would not reach the app from a sandboxed helper.

import AppKit
import os

let log = Logger(subsystem: "dev.hviid.VoxNubis", category: "loginItem")
// Contents/Library/LoginItems/VoxNubisLoginItem.app, inside the app.
let app = Bundle.main.bundleURL
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
let scheme = Bundle.main.object(forInfoDictionaryKey: "VoxURLScheme") as? String ?? "vox-nubis"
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
