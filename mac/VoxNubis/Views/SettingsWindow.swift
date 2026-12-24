import SwiftUI
import UserNotifications
import VoxCore

/// Settings (⌘,; docs/mac-design.md, "Settings"), made as Verso's is: tabs in its toolbar, each a grouped form with a
/// few settings to a box, each row a title and, where the title says too little, a line under it; the window's
/// height following the tab, animated, as the system's settings windows do; the last tab remembered. The tabs are
/// Linux's pages in the Mac's order, named by the core's catalog, as are the rows (`SettingsModel.title`).
struct SettingsWindow: View {
    @Bindable var model: AppModel
    /// The last tab, by the catalog page's key (`general`, `account`, `calls`...).
    @AppStorage(SettingsWindow.tabKey) private var tab = "general"
    static let tabKey = "settings.tab"
    /// The window's change of height between tabs, as the system's settings windows do.
    static let resizing = Animation.smooth(duration: 0.25)
    @State private var heights: [String: CGFloat] = [:]
    private let settings = SettingsModel.shared

    var body: some View {
        // The tab changes in an animated transaction, so the window, which SwiftUI sizes to the content above any
        // `.animation` modifier, grows or shrinks with it rather than jumping.
        TabView(selection: $tab.animation(SettingsWindow.resizing)) {
            page("general") { GeneralSettings(model: model) }
                .tabItem { Label(settings.tab(.general), systemImage: "gearshape") }.tag("general")
            page("account") { AccountsSettings(model: model) }
                .tabItem { Label(settings.tab(.accounts), systemImage: "at") }.tag("account")
            page("notifications") { NotificationSettings() }
                .tabItem { Label(settings.tab(.notifications), systemImage: "bell.badge") }.tag("notifications")
            page("calls") { AudioVideoSettings() }
                .tabItem { Label(settings.tab(.audioAndVideo), systemImage: "video") }.tag("calls")
            page("appearance") { AppearanceSettings() }
                .tabItem { Label(settings.tab(.appearance), systemImage: "paintpalette") }.tag("appearance")
            page("privacy") { PrivacySettings(model: model) }
                .tabItem { Label(settings.tab(.privacy), systemImage: "hand.raised") }.tag("privacy")
        }
        .frame(width: 640, height: heights[tab] ?? 420, alignment: .top)
        .onAppear { settings.refresh() }
        .onChange(of: tab) { settings.problem = nil }
    }

    /// A tab's form at its own height, measured, which the window takes.
    private func page(_ key: String, @ViewBuilder content: () -> some View) -> some View {
        content()
            .formStyle(.grouped)
            .scrollDisabled(true)
            // A form at its full height never scrolls under the tabs: no edge effect behind them.
            .scrollEdgeEffectHidden(true, for: .top)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                let fitted = min(max(height, 160), 760)
                // A tab measured the first time, or grown by a row, animates too; the window's first height does not.
                if heights.isEmpty { heights[key] = fitted } else { withAnimation(SettingsWindow.resizing) { heights[key] = fitted } }
            }
            .frame(maxHeight: .infinity, alignment: .top)
    }
}

/// A switch with its title and the line under it, kept at once.
struct SettingToggle: View {
    let title: String
    var line: String?
    @Binding var isOn: Bool

    var body: some View {
        Toggle(isOn: $isOn) {
            Text(title)
            if let line { Text(line) }
        }
    }
}

/// A failure in the core's words, at the top of a tab.
struct SettingsProblem: View {
    let settings: SettingsModel

    var body: some View {
        if let problem = settings.problem {
            Section {
                NoticeView(text: problem) { settings.problem = nil }
            }
        }
    }
}

// MARK: General

/// General: Background (Open at Login, Stay in the Dock without a Window), Messages, Archived Conversations.
struct GeneralSettings: View {
    @Bindable var model: AppModel
    private let settings = SettingsModel.shared

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            Section("Background") {
                SettingToggle(title: settings.title("start-at-login"), line: "Messages and calls reach this Mac only while \(model.product.name) runs.",
                              isOn: Binding(get: { settings.opensAtLogin }, set: { settings.setOpenAtLogin($0) }))
                if settings.loginItem == .requiresApproval {
                    LabeledContent {
                        Button("Allow in Login Items Settings…") { LoginItem.openSystemSettings() }
                    } label: {
                        Text("macOS asks you to allow it")
                        Text("System Settings, General, Login Items & Extensions")
                    }
                }
                // Off only while the menu bar item shows, so a running app always has a place to click.
                SettingToggle(title: settings.title("stay-in-dock"),
                              line: settings.app.showInMenuBar
                                  ? "Off, \(model.product.name) leaves the Dock when its last window closes and stays in the menu bar."
                                  : "On while the menu bar item is off, so \(model.product.name) can always be found.",
                              isOn: Binding(get: { settings.app.stayInDock || !settings.app.showInMenuBar },
                                            set: { on in settings.change { $0.stayInDock = on } }))
                    .disabled(!settings.app.showInMenuBar)
            }
            Section("Messages") {
                SettingToggle(title: settings.title("send-pictures-smaller"),
                              line: "Large photos are resized and sent without their location and other details. A HEIC photo is sent as a JPEG.",
                              isOn: Binding(get: { settings.app.sendSmallerPictures }, set: { on in settings.change { $0.sendSmallerPictures = on } }))
                SettingToggle(title: settings.title("link-previews"),
                              line: "Where the server has no preview, this Mac visits the link to make one, without your account.",
                              isOn: Binding(get: { settings.app.lookUpLinkPreviews }, set: { on in settings.change { $0.lookUpLinkPreviews = on } }))
            }
            Section("Archived Conversations") {
                // Talk's own setting, where the server has it (Talk 25.0.6 and later), the same on every device.
                if let unarchive = settings.talk?.unarchive {
                    Picker(selection: Binding(get: { unarchive }, set: { choice in
                        settings.showTalk { $0.unarchive = choice }
                        settings.setUnarchive(choice)
                    })) {
                        Text("Off").tag(UnarchiveChoice.off)
                        Text("Mentions Only").tag(UnarchiveChoice.mentionsOnly)
                        Text("All Messages").tag(UnarchiveChoice.allMessages)
                    } label: {
                        Text(settings.title("unarchive-on-new-messages"))
                        Text("Your setting in Talk, the same on every device.")
                    }
                }
                SettingToggle(title: settings.title("count-every-unread"),
                              line: "The Archived badge counts them all, not only mentions, direct messages and calls.",
                              isOn: Binding(get: { settings.app.countEveryUnread }, set: { on in
                                  settings.change { $0.countEveryUnread = on }
                                  model.account.list.reload()
                              }))
            }
        }
    }
}

// MARK: Notifications

/// Notifications: whether macOS allows them, the ring, its ringtone and its panel. A message's sound is its
/// notification's, under System Settings, so Linux's New Messages sound has no row here.
struct NotificationSettings: View {
    private let settings = SettingsModel.shared
    private let preview = RingtonePreview.shared
    /// The ringtones listed, read as the tab shows and after an import or a removal.
    @State private var system: [RingtoneChoice] = []
    @State private var own: [RingtoneChoice] = []
    @State private var imported: ImportedRingtone?
    @State private var defaultKey = ""

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            Section {
                LabeledContent {
                    Button("Open Notification Settings…") { settings.openNotificationSettings() }
                } label: {
                    Text(settings.title("show-notifications"))
                    Text(allowed)
                }
            }
            Section {
                Picker(selection: Binding(get: { settings.app.ring }, set: { ring in settings.change { $0.ring = ring } })) {
                    Text("Always").tag(Ring.always)
                    Text("Unless a Focus or Do Not Disturb").tag(Ring.unlessFocus)
                    Text("Never").tag(Ring.never)
                } label: {
                    Text(settings.title("call-sound"))
                    Text("When someone calls you.")
                }
                LabeledContent {
                    HStack {
                        Picker(settings.title("ringtone"), selection: ringtone) {
                            if !system.isEmpty {
                                Section("macOS") {
                                    ForEach(system, id: \.key) { tone in Text(named(tone)).tag(tone.key) }
                                }
                            }
                            Section("Vox Nubis") {
                                ForEach(own, id: \.key) { tone in Text(named(tone)).tag(tone.key) }
                            }
                            if let imported {
                                Section("Your Sound") {
                                    Text(imported.name).tag("imported")
                                }
                            }
                        }
                        .labelsHidden()
                        .fixedSize()
                        Button {
                            preview.toggle(ringtone.wrappedValue)
                        } label: {
                            Image(systemName: preview.playing ? "stop.fill" : "play.fill")
                                .frame(width: 14)
                        }
                        .help(preview.playing ? "Stop" : "Play")
                        .accessibilityLabel(preview.playing ? "Stop" : "Play")
                    }
                } label: {
                    Text(settings.title("ringtone"))
                }
                LabeledContent {
                    HStack {
                        if imported != nil {
                            Button("Remove") {
                                preview.stop()
                                Ringtones.removeImported()
                                reload()
                            }
                        }
                        Button("Choose a Sound…") {
                            preview.stop()
                            Ringtones.choose { reload() }
                        }
                    }
                } label: {
                    Text("Sound File")
                    Text(imported?.name ?? "A sound of your own, at most 30 seconds long.")
                }
                SettingToggle(title: settings.title("ring-in-panel"),
                              line: "A small window at the top of the screen with Answer and Decline. Off, a ringing call is a time-sensitive notification only.",
                              isOn: Binding(get: { settings.app.ringInPanel }, set: { on in settings.change { $0.ringInPanel = on } }))
            }
        }
        .onAppear { reload() }
        .onDisappear { preview.stop() }
    }

    /// The chosen ringtone, as the menu shows it: the default's own key where none is chosen, the fallback's where
    /// the chosen one is gone. Choosing the default's tone keeps the default.
    private var ringtone: Binding<String> {
        Binding(get: {
            let chosen = settings.app.ringtone
            let listed = (system + own).map(\.key) + (imported != nil ? ["imported"] : [])
            return listed.contains(chosen) ? chosen : (chosen.isEmpty ? defaultKey : Ringtones.fallbackKey)
        }, set: { key in
            preview.stop()
            settings.change { $0.ringtone = key == defaultKey ? "" : key }
        })
    }

    /// A tone's name, the default's marked as the system's pickers mark it.
    private func named(_ tone: RingtoneChoice) -> String {
        tone.key == defaultKey ? "\(tone.name) (Default)" : tone.name
    }

    private func reload() {
        system = Ringtones.system()
        own = Ringtones.own()
        imported = Ringtones.imported
        defaultKey = Ringtones.defaultKey
    }

    private var allowed: String {
        switch settings.notifications {
        case .authorized, .provisional, .ephemeral: "Allowed"
        case .denied: "Turned off in System Settings"
        case .notDetermined: "Not asked yet"
        @unknown default: "Not known"
        }
    }
}

// MARK: Appearance

/// Appearance: the app icon's look (Grey or Sky) and the menu bar item (on by default).
struct AppearanceSettings: View {
    private let settings = SettingsModel.shared
    @AppStorage(AppIconChoice.key) private var look = AppIconLook.grey
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            Section {
                LabeledContent(settings.title("app-icon")) {
                    HStack(alignment: .top, spacing: 4) {
                        ForEach(AppIconLook.allCases) { each in
                            AppIconChoiceTile(look: each, chosen: each == look, dark: colorScheme == .dark) { look = each }
                        }
                    }
                }
            } footer: {
                Text("The Dock and the app switcher show it while Vox Nubis runs, in the light or dark appearance. Finder and Launchpad keep Grey.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .onChange(of: look) { AppIconChoice.apply() }
            Section(settings.group("top-bar-icon-colour") ?? "") {
                SettingToggle(title: settings.title("show-in-top-bar"),
                              line: "The cloud in the menu bar, with its badges and a menu of calls, status and more.",
                              isOn: Binding(get: { settings.app.showInMenuBar }, set: { on in settings.change { $0.showInMenuBar = on } }))
                SettingToggle(title: settings.title("top-bar-icon-colour"),
                              line: "The blue cloud, rather than the menu bar's black or white.",
                              isOn: Binding(get: { settings.app.showInColor }, set: { on in settings.change { $0.showInColor = on } }))
                    .disabled(!settings.app.showInMenuBar)
            }
        }
    }
}

// MARK: Privacy

/// Privacy: the account's own settings in Talk, the same on every device (hidden where the server has neither, and
/// while signed out), and forgetting what Go To learned on this Mac.
struct PrivacySettings: View {
    @Bindable var model: AppModel
    @State private var confirmingForget = false
    private let settings = SettingsModel.shared

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            if let talk = settings.talk, talk.shareReadStatus != nil || talk.shareTyping != nil {
                Section {
                    if let share = talk.shareReadStatus {
                        SettingToggle(title: settings.title("share-read-status"), line: "And see when others have read your messages.",
                                      isOn: Binding(get: { share }, set: { on in
                                          settings.showTalk { $0.shareReadStatus = on }
                                          settings.setShareReadStatus(on)
                                      }))
                    }
                    if let share = talk.shareTyping {
                        SettingToggle(title: settings.title("share-typing"), line: "And see when others are typing.",
                                      isOn: Binding(get: { share }, set: { on in
                                          settings.showTalk { $0.shareTyping = on }
                                          settings.setShareTyping(on)
                                      }))
                    }
                } header: {
                    Text("Your account's settings in Talk, the same on every device.")
                        .fontWeight(.regular).foregroundStyle(.secondary)
                }
            }
            Section {
                LabeledContent {
                    Button("Forget…", role: .destructive) { confirmingForget = true }
                } label: {
                    Text(settings.title("forget-go-to"))
                    Text("The order Go To learned from what you picked. Kept only on this Mac.")
                }
            }
        }
        // No default button: forgetting cannot be undone (HIG, "Alerts").
        .alert("Forget What Go To Has Learned?", isPresented: $confirmingForget) {
            Button("Cancel", role: .cancel) {}
            Button("Forget", role: .destructive) { settings.forgetGoTo() }
        } message: {
            Text("Go To shows the conversations as on its first run again. Nothing else is removed.")
        }
    }
}
