import AppKit
import Sparkle
import SwiftUI
import VoxCore

/// Updates on the Mac (ARCHITECTURE.md, "The Mac"): Sparkle reads Vox Nubis's appcast and replaces the app in place,
/// checking the update against Vox Nubis's own key (`SUPublicEDKey`), through its installer service, which works from
/// inside the sandbox (`SUEnableInstallerLauncherService`). A release run from Applications updates itself from the
/// feed on Vox Nubis's page (`SUFeedURL`, made by site/build.py after each release); a Dev build only from a feed
/// given on its command line (`-updateFeed`), for a measurement, so no release replaces it.
@MainActor
enum Updates {
    private(set) static var controller: SPUStandardUpdaterController?
    /// Kept here: the controller holds its delegates weakly.
    private static var delegate: UpdateDelegate?
    private static let userDriverDelegate = UserDriverDelegate()

    static var enabled: Bool { controller != nil }

    /// Starts the updater, which then checks on Sparkle's schedule once the person has agreed to.
    static func start(feed: URL?) {
        guard controller == nil, let feed = feed ?? releaseFeed else { return }
        let delegate = UpdateDelegate(feed: feed)
        self.delegate = delegate
        controller = SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: delegate, userDriverDelegate: userDriverDelegate)
        Log.app.info("updates: from \(feed.absoluteString, privacy: .public)")
        if LaunchArguments.current.checkForUpdates {
            controller?.checkForUpdates(nil)
        }
    }

    /// The release's feed, in its Info.plist (`SUFeedURL`), for a copy run from Applications.
    private static var releaseFeed: URL? {
        #if DEBUG
        return nil
        #else
        let path = Bundle.main.bundleURL.resolvingSymlinksInPath().path
        let fromApplications = path.hasPrefix("/Applications/")
            || path.range(of: "^/Users/[^/]+/Applications/", options: .regularExpression) != nil
        guard fromApplications, let feed = Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") as? String else { return nil }
        return URL(string: feed)
        #endif
    }
}

/// The feed a build updates from, and its channel: a beta's build takes the feed's beta items as well as its releases.
final class UpdateDelegate: NSObject, SPUUpdaterDelegate {
    private let feed: URL

    init(feed: URL) {
        self.feed = feed
    }

    func feedURLString(for updater: SPUUpdater) -> String? {
        feed.absoluteString
    }

    func allowedChannels(for updater: SPUUpdater) -> Set<String> {
        Bundle.main.object(forInfoDictionaryKey: "VoxUpdateChannel") as? String == "beta" ? ["beta"] : []
    }
}

/// Sparkle's window, which names the running copy by its whole version (`VersionDisplay`). The protocol's other
/// requirements are the main actor's, so Swift puts the class there; this one is not, and touches no state.
final class UserDriverDelegate: NSObject, SPUStandardUserDriverDelegate {
    nonisolated func standardUserDriverRequestsVersionDisplayer() -> (any SUVersionDisplay)? {
        VersionDisplay()
    }
}

/// The versions in Sparkle's window: the running copy's whole version (`AppVersion`, 1.2.0-beta.3) where Sparkle would
/// show `CFBundleShortVersionString`'s numbers (1.2.0), so a beta is not named as the release it leads to. An update's
/// is the feed's `sparkle:shortVersionString`, already whole (site/build.py).
final class VersionDisplay: NSObject, SUVersionDisplay {
    func formatUpdateVersion(fromUpdate update: SUAppcastItem,
                             andBundleDisplayVersion inOutBundleDisplayVersion: AutoreleasingUnsafeMutablePointer<NSString>,
                             withBundleVersion bundleVersion: String) -> String {
        inOutBundleDisplayVersion.pointee = AppVersion.full as NSString
        return update.displayVersionString
    }

    func formatBundleDisplayVersion(_ bundleDisplayVersion: String, withBundleVersion bundleVersion: String,
                                    matchingUpdate: SUAppcastItem?) -> String {
        AppVersion.full
    }
}

/// Follows the model's observed `updatesOn`: `Updates.enabled` alone is read once, when the menu is built before the
/// launch has started the updater, and so left Check for Updates dimmed in a release (1.2.0-beta.2).
struct UpdateCommands: Commands {
    let model: AppModel

    var body: some Commands {
        // About names the whole version (AppVersion), where the system's panel would read the numbers alone.
        CommandGroup(replacing: .appInfo) {
            Button(tr("About {app}", ["app": Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "Vox Nubis"],
                      comment: "{app} is Vox Nubis.")) {
                NSApp.orderFrontStandardAboutPanel(options: [.applicationVersion: AppVersion.full])
                NSApp.activate()
            }

            Button(tr("Check for Updates…", comment: "The app menu's item, as Sparkle and macOS apps name it.")) { Updates.controller?.checkForUpdates(nil) }
                .disabled(!model.updatesOn)
        }
    }
}
