import Foundation

/// What a launch of Vox Nubis Dev asks for on its command line (`open -n "Vox Nubis Dev.app" --args -serverAddress
/// ...`), so scripts drive it without typing into its window (the mac-dev skill). Each takes the form `-name value`, as
/// UserDefaults' argument domain reads them. A release takes none.
struct LaunchArguments: Equatable {
    /// A server address to fill in and check, as if typed.
    var serverAddress: String?
    /// The login item to register: `helper` (SMAppService.loginItem), `main` (SMAppService.mainApp), or `off`.
    var loginItem: LoginItemChoice?
    /// An appcast to update from for this run, which turns the updater on in a Dev build.
    var updateFeed: URL?
    /// Look for an update at once, as Check for Updates… does.
    var checkForUpdates = false
    /// Look for an update at once as Sparkle's scheduled check does, downloading it and installing it on its own
    /// (`-checkForUpdates background`): the path where an update restarts the app (`UpdateRestart`).
    var checkInBackground = false
    /// Forget every Keychain item this build kept, and quit: the test VM's reset (`vm.sh reset`).
    var forgetKeychain = false
    /// A folder where each call records its far end, microphone and what it sent, for the echo test plan
    /// (`docs/echo-test-plan.md`); a relative one is in the app's Caches, in its container.
    var audioDump: String?
    /// A sine at this many hertz sent in place of the microphone, for the test VM, whose microphone is silent.
    var testTone: Double?
    /// Colour bars sent in place of the camera, for the test VM, which has none (`-testCamera YES`).
    var testCamera = false
    /// The video codecs a call offers in place of the chosen ones (`-codecs h264,vp8`), as Linux's `VOX_NUBIS_CODECS`.
    var codecs: String?
    /// Tiles to a page of a call's grid, fewer than the core's sixteen (`-callPageSize 4`), for a check of the pages
    /// with few people.
    var callPageSize: Int?
    /// AI agents on, with Allow Using the Window, kept in the settings as their switches keep them (`-aiAgents YES`):
    /// a checking agent's test profile (AGENTS.md, "Checking the apps through MCP"); `-aiAgentsAct YES` turns on Allow
    /// Acting for You too.
    var aiAgents = false
    var aiAgentsAct = false

    /// Reads `arguments`, the process's from the program's path on.
    init(_ arguments: [String]) {
        var values: [String: String] = [:]
        var index = arguments.startIndex
        while index < arguments.endIndex {
            let argument = arguments[index]
            let next = arguments.index(after: index)
            if argument.hasPrefix("-"), argument.count > 1, next < arguments.endIndex {
                values[String(argument.dropFirst())] = arguments[next]
                index = arguments.index(after: next)
            } else {
                index = next
            }
        }
        serverAddress = values["serverAddress"].flatMap { $0.isEmpty ? nil : $0 }
        loginItem = values["loginItem"].flatMap(LoginItemChoice.init(rawValue:))
        updateFeed = values["updateFeed"].flatMap(URL.init(string:)).flatMap { ["http", "https"].contains($0.scheme) ? $0 : nil }
        let yes = { (name: String) in ["yes", "true", "1"].contains(values[name]?.lowercased() ?? "") }
        checkForUpdates = yes("checkForUpdates")
        checkInBackground = values["checkForUpdates"]?.lowercased() == "background"
        forgetKeychain = yes("forgetKeychain")
        audioDump = values["audioDump"].flatMap { $0.isEmpty ? nil : $0 }
        testTone = values["testTone"].flatMap(Double.init).flatMap { $0 > 0 && $0 < 20_000 ? $0 : nil }
        testCamera = yes("testCamera")
        codecs = values["codecs"].flatMap { $0.isEmpty ? nil : $0 }
        callPageSize = values["callPageSize"].flatMap(Int.init).flatMap { $0 > 0 ? $0 : nil }
        aiAgents = yes("aiAgents")
        aiAgentsAct = yes("aiAgentsAct")
    }

    /// This process's: a Debug build's arguments, nothing in a release.
    static let current: LaunchArguments = {
        #if DEBUG
        LaunchArguments(ProcessInfo.processInfo.arguments)
        #else
        LaunchArguments([])
        #endif
    }()
}

/// Which login item a script registers (`-loginItem`).
enum LoginItemChoice: String, Equatable {
    case helper, main, off
}
