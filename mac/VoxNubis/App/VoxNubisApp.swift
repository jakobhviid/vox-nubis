import AppKit
import SwiftUI
import VoxCore
import os

/// Vox Nubis's log lines in the unified log: `log show --predicate 'subsystem == "dev.hviid.VoxNubis"'`, the same
/// subsystem in a Dev build, by category (`app`; the bridge's own lines are `vox_bridge`).
enum Log {
    static let app = Logger(subsystem: "dev.hviid.VoxNubis", category: "app")
}

/// Vox Nubis's start: the app, or with `--mcp` the stdio server an AI agent starts, which passes its lines to the app
/// (AgentBridge) and shows no window.
@main
enum VoxNubisLaunch {
    static func main() {
        if CommandLine.arguments.contains("--mcp") { AgentBridge.run() }
        VoxNubisApp.main()
    }
}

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
            UpdateCommands(model: model)
            ListCommands(model: model)
        }

        // Conversation windows, by token, restored at the next launch with the system's windows.
        WindowGroup(tr("Conversation", comment: "The title of a conversation's own window, before its conversation's name shows."), id: "conversation", for: String.self) { $token in
            if let token {
                ConversationWindow(token: token, model: model)
            }
        }
        .defaultSize(width: 520, height: 640)
        .windowResizability(.contentMinSize)

        // The call's window (docs/mac-design.md, "The call window"): one call at a time, so one window.
        Window(tr("Call", context: "window", comment: "The call window's title in the Window menu."), id: "call") {
            CallWindowView()
        }
        .defaultSize(width: 880, height: 620)
        .windowResizability(.contentMinSize)
        .restorationBehavior(.disabled)
        // A principal window, as FaceTime's: SwiftUI makes a second Window scene an associated one (auxiliary to the
        // window manager), whose green button zooms and which cannot have full screen.
        .windowManagerRole(.principal)

        // Help > Keyboard Shortcuts: the menu bar's keys, read from the menus.
        Window(tr("Keyboard Shortcuts", comment: "A Help menu item and the window it opens, which lists the menus' keys."), id: "shortcuts") {
            KeyboardShortcutsView()
        }
        .defaultSize(width: 640, height: 640)
        .windowResizability(.contentMinSize)

        // Settings (⌘,), its tabs in its toolbar (docs/mac-design.md, "Settings").
        Settings {
            SettingsWindow(model: model)
        }
        .windowResizability(.contentSize)

        // The menu bar item (Settings, Appearance, Show in Menu Bar; on by default), the way back with no window open.
        MenuBarItem(model: model)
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
        // Before the launch ends, so a click on a notification that launched the app is answered.
        Notifier.shared.start()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Restarted for an update where it ran with no window (`UpdateRestart`): back in the background.
        if UpdateRestart.launchesQuietly() {
            Log.app.info("launched: restarted for an update, in the background")
            Background.shared.startQuietly()
        }
        Launch.finished(notification)
        Updates.start(feed: LaunchArguments.current.updateFeed)
        AppModel.shared.updatesOn = Updates.enabled
        // HEIC photos sent as JPEGs, decoded by ImageIO (Settings, General, Send Pictures Smaller).
        setPictureReader(reader: PictureReading())
        // Video calls' H.264 through VideoToolbox, probed once on a thread of the bridge's (ARCHITECTURE.md, "Video on the
        // Mac"); VP8 stays libvpx's.
        setPlatformVideo(video: MacVideo())
        AppModel.shared.account.start()
        AppModel.shared.startOthers()
        Background.shared.start()
        AppIconChoice.applyAtLaunch()
        TextSize.followCommandEquals()
        // AI agents (Settings, AI Agents): served while it is on. A Dev build's `-aiAgents YES` turns it on, with Allow
        // Using the Window, as a checking agent's test profile does; `-aiAgentsAct YES` Allow Acting for You too.
        if LaunchArguments.current.aiAgents {
            SettingsModel.shared.change { $0.aiAgents = true; $0.aiAgentsInterface = true }
        }
        if LaunchArguments.current.aiAgentsAct {
            SettingsModel.shared.change { $0.aiAgents = true; $0.aiAgentsAct = true }
        }
        AgentServer.shared.update()
        // Files fetched to open elsewhere (Open With of a large video fetches it whole) kept to the core's limits.
        let files = TimelineTable.filesFolder
        Task.detached(priority: .background) {
            let freed = trimFetchedFiles(folder: files)
            if freed > 0 { Log.app.info("cache: \(freed, privacy: .public) bytes of fetched files trimmed") }
        }
    }

    /// The login item helper's URL, and files dropped on the Dock icon or opened with the app (Send To's card).
    func application(_ application: NSApplication, open urls: [URL]) {
        let (files, others) = OpenedURLs.split(urls)
        Launch.opened(others)
        SendTo.shared.receive(files)
    }

    /// An activity continued on this Mac: a Handoff from another, or a Spotlight item opened (Handoff.swift).
    func application(_ application: NSApplication, continue userActivity: NSUserActivity,
                     restorationHandler: @escaping ([any NSUserActivityRestoring]) -> Void) -> Bool {
        Handoff.continued(userActivity)
    }

    /// Closing the last window does not quit, as Messages and Mail run on with no window (docs/mac-design.md,
    /// "Running in the background"): messages notify and calls ring as with the window open.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    /// A click on the Dock icon, or opening the app again, with no window open: SwiftUI shows the main window, with
    /// the conversation that was open (ConversationList keeps it); a login's quiet start ends.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        Log.app.info("reopened, windows shown \(hasVisibleWindows, privacy: .public)")
        Background.shared.comeForward()
        return true
    }

    /// ⌘Q and the menu bar item's Quit quit at once, after the open conversations told their places and wrote their
    /// caches (two seconds at most): no more messages or calls until the app opens again. During a call they ask first,
    /// "Leave the call and quit?" ("Leave both calls and quit?" with a call on hold), with Quit the default, Cancel and "Don't ask again" (`Background.quitAsksFirst`);
    /// quitting leaves the call, telling the server, before the app ends.
    /// Below Quit's question: the call it leaves, and the call on hold beside it, both left too.
    static func quitWords(current: String?, held: String?) -> String {
        switch (current, held) {
        case let (current?, held?):
            return tr("Quitting Vox Nubis leaves the call in {name} and the call on hold in {held}.", ["name": current, "held": held], comment: "Below the question when one quits during a call with another call on hold. {name} is the current call's conversation, {held} the held call's.")
        case let (nil, held?):
            return tr("Quitting Vox Nubis leaves the call and the call on hold in {held}.", ["held": held], comment: "Below the question when one quits during a call whose conversation has no name yet, with another call on hold. {held} is the held call's conversation.")
        case let (current?, nil):
            return tr("Quitting Vox Nubis leaves the call in {name}.", ["name": current], comment: "Below the question when one quits during a call. {name} is the conversation's name.")
        case (nil, nil):
            return tr("Quitting Vox Nubis leaves the call.", comment: "Below the question when one quits during a call whose conversation has no name yet.")
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
            UpdateRestart.quitting()
            guard CallModel.shared.active else {
                // Each conversation's place told before the windows go, and its cache written with the messages
                // around it, so it opens there at the next launch. A call left just before (an update's restart
                // follows the last call's end) still puts the other accounts' statuses back.
                Task { @MainActor in
                    async let statuses: Void = CallModel.shared.statusesSettled()
                    await TimelineModel.quitting()
                    await statuses
                    NSApp.reply(toApplicationShouldTerminate: true)
                }
                return .terminateLater
            }
            if Background.shared.quitAsksFirst {
                let alert = NSAlert()
                alert.messageText = CallModel.shared.heldName == nil
                    ? tr("Leave the call and quit?", comment: "The question when one quits the app during a call.")
                    : tr("Leave both calls and quit?", comment: "The question when one quits the app during a call with another call on hold.")
                alert.informativeText = Self.quitWords(current: CallModel.shared.plan?.name, held: CallModel.shared.heldName)
                alert.addButton(withTitle: tr("Quit", comment: "The button that quits the app, in the question asked during a call."))
                alert.addButton(withTitle: tr("Cancel", comment: "The button that closes a question without doing anything."))
                alert.showsSuppressionButton = true
                alert.suppressionButton?.title = tr("Don't ask again", comment: "The checkbox in a question that stops the app from asking it again.")
                let answer = alert.runModal()
                if alert.suppressionButton?.state == .on && answer == .alertFirstButtonReturn {
                    Background.shared.quitWithoutAsking = true
                }
                Log.app.info("quit: asked during a call, quit \(answer == .alertFirstButtonReturn, privacy: .public)")
                guard answer == .alertFirstButtonReturn else { return .terminateCancel }
            }
            Task { @MainActor in
                async let conversations: Void = TimelineModel.quitting()
                await CallModel.shared.hangUpForQuit()
                await CallModel.shared.statusesSettled()
                await conversations
                NSApp.reply(toApplicationShouldTerminate: true)
            }
            return .terminateLater
        }
    }
}
