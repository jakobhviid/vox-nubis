import ServiceManagement

/// Open at Login through `SMAppService` (docs/mac-design.md, "Running in the background"): the login item helper in
/// the bundle (`Contents/Library/LoginItems/VoxNubisLoginItem.app`), which opens the app with a URL that says it was a
/// login (Launch), or the app itself. Settings offers it after the first sign-in (ROADMAP.md, M3, steps 3 and 10); a Dev build's
/// `-loginItem` registers either for a measurement.
enum LoginItem {
    static var helper: SMAppService {
        SMAppService.loginItem(identifier: (Bundle.main.bundleIdentifier ?? "dev.hviid.VoxNubis") + ".LoginItem")
    }

    static var mainApp: SMAppService { SMAppService.mainApp }

    /// Registers the one chosen and unregisters the other; `off` unregisters both.
    static func choose(_ choice: LoginItemChoice) {
        for (name, service, wanted) in [("helper", helper, choice == .helper), ("app", mainApp, choice == .main)] {
            do {
                if wanted {
                    try service.register()
                } else if service.status != .notRegistered && service.status != .notFound {
                    try service.unregister()
                }
            } catch {
                Log.app.error("login item \(name, privacy: .public): \(wanted ? "register" : "unregister", privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
            }
        }
        Log.app.info("login item: \(summary, privacy: .public)")
    }

    /// Both services' states, as the window and the log show them.
    static var summary: String {
        "helper \(describe(helper.status)), app \(describe(mainApp.status))"
    }

    static func describe(_ status: SMAppService.Status) -> String {
        switch status {
        case .notRegistered: "not registered"
        case .enabled: "enabled"
        case .requiresApproval: "requires approval"
        case .notFound: "not found"
        @unknown default: "unknown (\(status.rawValue))"
        }
    }
}
