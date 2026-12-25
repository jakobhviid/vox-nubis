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
        AppModel.shared.getBetaVersions = UpdateChannel.chosen
        if LaunchArguments.current.checkForUpdates {
            controller?.checkForUpdates(nil)
        }
    }

    /// Reads the feed without a window, where Get Beta Versions has no value yet, so Settings shows its default
    /// (`UpdateChannel`); the delegate decides it as the feed is read.
    static func readFeedForDefault() {
        guard UpdateChannel.chosen == nil, let updater = controller?.updater, !updater.sessionInProgress else { return }
        updater.checkForUpdateInformation()
    }

    /// Get Beta Versions, turned on or off in Settings.
    static func setBetaVersions(_ on: Bool) {
        UpdateChannel.choose(on)
        AppModel.shared.getBetaVersions = on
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

/// Settings, General, Updates, Get Beta Versions: whether this Mac takes the feed's items on Sparkle's `beta` channel
/// as well as its releases. One build goes to beta and then to stable unchanged (ARCHITECTURE.md, "Releases"), so the
/// channel is the person's choice, not the build's. Its default is decided once, the first time the feed is read: on
/// where the running build is newer than the feed's newest release (a beta tester, who installed a beta), off
/// otherwise; kept from then on, so a beta that becomes the release leaves its testers on the beta channel.
enum UpdateChannel {
    static let key = "updates.getBetaVersions"

    /// The choice, or nil until the feed has been read once and the person has not chosen.
    static var chosen: Bool? { UserDefaults.standard.object(forKey: key) as? Bool }

    static func choose(_ on: Bool) {
        UserDefaults.standard.set(on, forKey: key)
    }

    /// The default for a build numbered `running`, where the feed's newest release is numbered `newestRelease` (none
    /// where the feed has no release yet): on only where the running build is newer.
    static func defaultOn(running: String, newestRelease: String?) -> Bool {
        guard let newestRelease else { return true }
        return SUStandardVersionComparator.default.compareVersion(running, toVersion: newestRelease) == .orderedDescending
    }

    /// The newest release's build number among a feed's items: those on no channel.
    static func newestRelease(_ items: [SUAppcastItem]) -> String? {
        items.filter { $0.channel == nil }.map(\.versionString)
            .max { SUStandardVersionComparator.default.compareVersion($0, toVersion: $1) == .orderedAscending }
    }
}

/// The feed a build updates from, and its channels: the releases, and the betas where Get Beta Versions is on.
final class UpdateDelegate: NSObject, SPUUpdaterDelegate {
    private let feed: URL

    init(feed: URL) {
        self.feed = feed
    }

    func feedURLString(for updater: SPUUpdater) -> String? {
        feed.absoluteString
    }

    /// Sparkle calls this with the whole feed before it filters the items by channel (`allowedChannels`), so the
    /// default is decided in time for the check that read it.
    func updater(_ updater: SPUUpdater, didFinishLoading appcast: SUAppcast) {
        guard UpdateChannel.chosen == nil else { return }
        let running = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "0"
        let newest = UpdateChannel.newestRelease(appcast.items)
        let on = UpdateChannel.defaultOn(running: running, newestRelease: newest)
        UpdateChannel.choose(on)
        Log.app.info("updates: Get Beta Versions \(on ? "on" : "off", privacy: .public) by default, build \(running, privacy: .public), newest release \(newest ?? "none", privacy: .public)")
        Task { @MainActor in AppModel.shared.getBetaVersions = on }
    }

    func allowedChannels(for updater: SPUUpdater) -> Set<String> {
        UpdateChannel.chosen == true ? ["beta"] : []
    }
}

/// Sparkle's window, which names the running copy by its whole version (`VersionDisplay`). The protocol's other
/// requirements are the main actor's, so Swift puts the class there; this one is not, and touches no state.
final class UserDriverDelegate: NSObject, SPUStandardUserDriverDelegate {
    nonisolated func standardUserDriverRequestsVersionDisplayer() -> (any SUVersionDisplay)? {
        VersionDisplay()
    }
}

/// The versions in Sparkle's window, each with its build number beside it, as About shows the running copy's
/// (`AppVersion.shown`): two builds of one version (a beta and the build after it) differ only there. An update's
/// version is the feed's `sparkle:shortVersionString` and its build `sparkle:version` (site/build.py).
final class VersionDisplay: NSObject, SUVersionDisplay {
    func formatUpdateVersion(fromUpdate update: SUAppcastItem,
                             andBundleDisplayVersion inOutBundleDisplayVersion: AutoreleasingUnsafeMutablePointer<NSString>,
                             withBundleVersion bundleVersion: String) -> String {
        inOutBundleDisplayVersion.pointee = AppVersion.shown as NSString
        return AppVersion.shown(version: update.displayVersionString, build: update.versionString)
    }

    func formatBundleDisplayVersion(_ bundleDisplayVersion: String, withBundleVersion bundleVersion: String,
                                    matchingUpdate: SUAppcastItem?) -> String {
        AppVersion.shown
    }
}

/// Follows the model's observed `updatesOn`: `Updates.enabled` alone is read once, when the menu is built before the
/// launch has started the updater, and so left Check for Updates dimmed in a release (1.2.0-beta.2).
struct UpdateCommands: Commands {
    let model: AppModel

    var body: some Commands {
        // About names the version with the build number beside it (AppVersion.shown), as Linux's About does; the empty
        // `.version` keeps the panel from adding the build number in brackets a second time.
        CommandGroup(replacing: .appInfo) {
            Button(tr("About {app}", ["app": Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "Vox Nubis"],
                      comment: "{app} is Vox Nubis.")) {
                NSApp.orderFrontStandardAboutPanel(options: [.applicationVersion: AppVersion.shown, .version: ""])
                NSApp.activate()
            }

            Button(tr("Check for Updates…", comment: "The app menu's item, as Sparkle and macOS apps name it.")) { Updates.controller?.checkForUpdates(nil) }
                .disabled(!model.updatesOn)
        }
    }
}
