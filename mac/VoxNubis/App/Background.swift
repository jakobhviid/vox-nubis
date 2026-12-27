import AppKit
import Observation
import SwiftUI
import UserNotifications
import VoxCore

/// Running in the background (docs/mac-design.md, "Running in the background"; ROADMAP.md, M3, step 10): closing the
/// last window does not quit; while no window is open the app leaves the Dock where Settings says so (Stay in the Dock
/// without a Window off, the menu bar item shown); the Dock icon's badge and the menu bar item follow the core's count
/// (`Account.background`, the conversations whose unread messages alert); a launch by the login item helper starts
/// with no window (Launch).
@MainActor
@Observable
final class Background {
    static let shared = Background()

    /// What the menu bar item and the Dock badge show, read again with the list.
    private(set) var view: BackgroundView
    /// A window of the app is open (shown or in the Dock); the menu bar's and the Dock's windows are not counted.
    private(set) var windowsOpen = false
    /// Now, to the second, while this client is in a call: the menu bar item's call row says how long it has run, and a
    /// SwiftUI menu reads its words when what it observes changes, not when it opens.
    private(set) var callClock = Date()
    @ObservationIgnored private var callTimer: Timer?

    /// The main window, once it has been shown (ContentView): while it is closed or in the Dock, the list follows no
    /// conversation, so the open one's notifications post and its view tells Talk nobody looks.
    @ObservationIgnored weak var mainWindow: NSWindow? {
        didSet { if let mainWindow { mainWindowChanged(mainWindow, closing: false) } }
    }

    /// The count last given to the Dock, so it is set only when it changes.
    @ObservationIgnored private var badgeShown: Int?
    /// The Dock icon's bounce for the ringing call, until it stops ringing (0: the app was active, so none).
    @ObservationIgnored private var ringAttention: Int?
    /// The windows that appear are closed: this launch is a login's, until the person asks for a window or a few
    /// seconds pass (windows restored by the system come a moment after the launch).
    @ObservationIgnored private var quietUntil: Date?
    /// A window of the app became key in this run: the person has seen it, so a URL from the login item helper now is
    /// not a launch's (registering the helper starts it at once).
    @ObservationIgnored private(set) var windowShownThisRun = false
    @ObservationIgnored private let started = Date()
    @ObservationIgnored private var watching = false

    private var account: Account { AppModel.shared.account.account }

    private init() {
        view = AppModel.shared.account.account.background()
    }

    /// Watches the windows coming and going, as the app finishes launching.
    func start() {
        guard !watching else { return }
        watching = true
        // SwiftUI's app lifecycle lets macOS end an app with no window shown (automatic termination), which would end
        // the messages and rings this one runs on for; off for the whole run, as Linux's keeps running. App Nap stays
        // allowed: Client Push's socket wakes the app when something arrives.
        ProcessInfo.processInfo.disableAutomaticTermination("Vox Nubis receives messages and calls with no window open.")
        let center = NotificationCenter.default
        let names: [Notification.Name] = [NSWindow.willCloseNotification, NSWindow.didBecomeKeyNotification,
                                          NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification,
                                          NSWindow.didChangeOcclusionStateNotification]
        for name in names {
            center.addObserver(forName: name, object: nil, queue: .main) { note in
                let window = note.object as? NSWindow
                let becameKey = note.name == NSWindow.didBecomeKeyNotification
                let closing = note.name == NSWindow.willCloseNotification
                MainActor.assumeIsolated {
                    guard let window, Background.counts(window) else { return }
                    Background.shared.windowNoticed(window, becameKey: becameKey, closing: closing)
                }
            }
        }
        windowsChanged()
    }

    // MARK: Windows and the Dock

    /// A window of the app's own: titled and not a panel (an alert, the menu bar item's menu and the status item's own
    /// window are not).
    static func counts(_ window: NSWindow) -> Bool {
        window.styleMask.contains(.titled) && !(window is NSPanel)
    }

    private func windowNoticed(_ window: NSWindow, becameKey: Bool, closing: Bool) {
        if window === mainWindow { mainWindowChanged(window, closing: closing) }
        if quietUntil.map({ Date() < $0 }) == true, window.isVisible, !becameKey {
            Log.app.info("background: a window appeared at a login launch, closed")
            window.close()
        }
        if becameKey {
            windowShownThisRun = true
            quietUntil = nil
        }
        // A window closing is still listed until its close is done.
        DispatchQueue.main.async { Background.shared.windowsChanged() }
    }

    private func mainWindowChanged(_ window: NSWindow, closing: Bool) {
        AppModel.shared.account.list.mainWindowShown(!closing && window.isVisible && !window.isMiniaturized)
    }

    /// Reads which windows are open, and puts the app in the Dock or takes it out: out only while no window is open,
    /// the menu bar item shows, and Stay in the Dock without a Window is off, so a running app always has a place to be
    /// clicked.
    func windowsChanged() {
        let open = NSApp.windows.contains { Background.counts($0) && ($0.isVisible || $0.isMiniaturized) }
        if open != windowsOpen {
            windowsOpen = open
            Log.app.info("background: \(open ? "a window is open" : "no window is open", privacy: .public)")
        }
        let settings = SettingsModel.shared.app
        let wanted: NSApplication.ActivationPolicy = !open && settings.showInMenuBar && !settings.stayInDock ? .accessory : .regular
        if NSApp.activationPolicy() != wanted {
            NSApp.setActivationPolicy(wanted)
            Log.app.info("background: \(wanted == .accessory ? "left the Dock" : "in the Dock", privacy: .public)")
        }
    }

    /// Shows the main window, with the conversation that was open: the menu bar item's Open, the Dock icon, ⌘0's kin.
    /// Back in the Dock first, so the window comes forward as a regular app's.
    func showMain(_ openWindow: OpenWindowAction) {
        quietUntil = nil
        if NSApp.activationPolicy() != .regular {
            NSApp.setActivationPolicy(.regular)
            Log.app.info("background: in the Dock")
        }
        openWindow(id: "main")
        NSApp.activate()
    }

    /// Brings the app forward for a window of its own to open over the others (Settings… from the menu bar item).
    func comeForward() {
        quietUntil = nil
        NSApp.activate()
    }

    // MARK: A login's launch

    /// Whether a URL from the login item helper now means a login: early in the run, before any window was seen. A
    /// later one (registering the helper starts it at once, with the app running) is not.
    var launching: Bool {
        !windowShownThisRun && Date().timeIntervalSince(started) < 20
    }

    /// The login item helper opened the app at a login: no window, and none restored, for a few seconds.
    func startQuietly() {
        quietUntil = Date().addingTimeInterval(5)
        for window in NSApp.windows where Background.counts(window) && window.isVisible {
            window.close()
        }
        Log.app.info("background: a login launch, started with no window")
        DispatchQueue.main.async { Background.shared.windowsChanged() }
    }

    // MARK: The badge and the menu bar item

    /// Reads the count, the ring and the call again (each list update, signing in and out, a ring's start and end, a
    /// change of this client's call) and gives the Dock its badge; a call ringing bounces the Dock icon until it stops,
    /// while another app is in front (`requestUserAttention(.criticalRequest)`).
    func refresh() {
        let read = account.background()
        if read != view { view = read }
        showBadge(Int(read.unreadConversations))
        if read.call != nil, callTimer == nil {
            callClock = Date()
            let timer = Timer(timeInterval: 1, repeats: true) { _ in
                MainActor.assumeIsolated { Background.shared.callClock = Date() }
            }
            // Common modes: it ticks on while the menu is open (the run loop tracks the menu then).
            RunLoop.main.add(timer, forMode: .common)
            callTimer = timer
        } else if read.call == nil, let timer = callTimer {
            timer.invalidate()
            callTimer = nil
        }
        if read.ringing != nil, ringAttention == nil {
            ringAttention = NSApp.requestUserAttention(.criticalRequest)
        } else if read.ringing == nil, let attention = ringAttention {
            NSApp.cancelUserAttentionRequest(attention)
            ringAttention = nil
        }
    }

    /// The Dock icon's badge through the notification centre, so System Settings' Badges switch for the app applies.
    private func showBadge(_ count: Int) {
        guard count != badgeShown else { return }
        badgeShown = count
        Task {
            do {
                try await UNUserNotificationCenter.current().setBadgeCount(count)
                Log.app.info("background: Dock badge \(count, privacy: .public)")
            } catch {
                Log.app.error("background: Dock badge \(count, privacy: .public) refused: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Asks macOS once whether the app may notify, with badges, alerts and sounds together, once signed in: the Dock's
    /// badge and the notifications (`Notifier`) need it, and macOS asks only once. Then whether it may read the Focus,
    /// for the ring.
    func askToNotify() {
        Task {
            let center = UNUserNotificationCenter.current()
            guard await center.notificationSettings().authorizationStatus == .notDetermined else {
                Notifier.shared.askForFocus()
                return
            }
            do {
                let allowed = try await center.requestAuthorization(options: [.badge, .alert, .sound])
                Log.app.info("background: notifications \(allowed ? "allowed" : "not allowed", privacy: .public)")
            } catch {
                Log.app.error("background: asking to notify failed: \(error.localizedDescription, privacy: .public)")
            }
            badgeShown = nil
            refresh()
            Notifier.shared.askForFocus()
        }
    }

    // MARK: Quitting

    /// Whether ⌘Q (or the menu bar item's Quit) should ask first: during a call, or with one on hold, "Leave the call
    /// and quit?" (the design, "Running in the background"), unless the person chose "Don't ask again".
    var quitAsksFirst: Bool { CallModel.shared.anyCall && !quitWithoutAsking }

    /// "Don't ask again" in ⌘Q's question during a call, kept in the app's own defaults.
    var quitWithoutAsking: Bool {
        get { UserDefaults.standard.bool(forKey: "quitDuringCallWithoutAsking") }
        set { UserDefaults.standard.set(newValue, forKey: "quitDuringCallWithoutAsking") }
    }
}
