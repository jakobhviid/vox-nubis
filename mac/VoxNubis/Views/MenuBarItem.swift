import AppKit
import SwiftUI
import VoxCore

/// The menu bar item (docs/mac-design.md, "Running in the background"; Linux's top bar icon): off by default, shown
/// from Settings, Appearance. The symbolic cloud as a template image, in the menu bar's own black or white, or the
/// blue cloud (Show in Color), each with Linux's badges, the most pressing first: a call ringing, a call this client
/// is in, unread messages that alert (a dot). Its menu is a menu, as the system's own items are, so it answers the
/// keyboard and VoiceOver as menus do. Its words are the core's (`Account.background`, the Go To commands' titles).
struct MenuBarItem: Scene {
    let model: AppModel
    private let settings = SettingsModel.shared
    private let background = Background.shared

    var body: some Scene {
        // Taken out of the menu bar by the person (⌘-dragged out), it stays out, as Settings then says.
        MenuBarExtra(isInserted: Binding(get: { settings.app.showInMenuBar },
                                         set: { shown in settings.change { $0.showInMenuBar = shown } })) {
            MenuBarMenu(model: model)
        } label: {
            Image(nsImage: MenuBarItem.icon(badge: background.view.badge, colour: settings.app.showInColor))
                .accessibilityLabel(model.product.name)
        }
        .menuBarExtraStyle(.menu)
    }

    /// The cloud for the badge: Linux's symbolic icon and its blue tray icon, at the menu bar's size
    /// (`Assets.xcassets`, made by `mac/menu-bar-icons.sh`). The symbolic one is a template, which the menu bar draws
    /// in its own colour.
    static func icon(badge: MenuBarBadge, colour: Bool) -> NSImage {
        let state = switch badge {
        case .ringing: "Ringing"
        case .inCall: "Call"
        case .unread: "Unread"
        case .none: ""
        }
        let name = "MenuBar" + (colour ? "Colour" : "Cloud") + state
        guard let image = NSImage(named: name) else { return NSImage() }
        image.isTemplate = !colour
        return image
    }
}

/// The menu: a ringing call and the call this client is in come above it with calls (step 12); Open Vox Nubis, and
/// "New Messages in 3 Conversations" while some alert (opening the newest); Status as radio items with Set Status
/// Message…; Settings… and Quit Vox Nubis.
private struct MenuBarMenu: View {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        let view = Background.shared.view
        let account = model.account
        // Step 12: "Bob Smith is calling" with Answer, Answer with Video and Decline; "Call: Design review · 12:04" with
        // Show Call, Mute and Leave Call; each followed by a divider.
        Button(view.openTitle) { Background.shared.showMain(openWindow) }
        if let first = view.firstUnread, !view.newMessagesTitle.isEmpty {
            Button(view.newMessagesTitle) { openConversation(first) }
        }
        if account.phase == .signedIn {
            Divider()
            StatusPicker(account: account)
            Button(MenuCommand.title("status-message")) {
                Background.shared.showMain(openWindow)
                account.editingStatusMessage = true
            }
            .disabled(!account.canSetStatus)
        }
        Divider()
        Button(MenuCommand.title("preferences")) {
            Background.shared.comeForward()
            openSettings()
        }
        Button(view.quitTitle) { NSApp.terminate(nil) }
    }

    /// Opens a conversation in the main window, or brings forward the window of its own it is open in.
    private func openConversation(_ token: String) {
        let list = model.account.list
        if list.windowTokens.contains(token) {
            Background.shared.comeForward()
            openWindow(value: token)
        } else {
            list.open(token)
            Background.shared.showMain(openWindow)
        }
    }
}
