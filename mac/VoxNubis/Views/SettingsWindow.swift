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
            page("agents", scrolls: true) { AgentsSettings() }
                .tabItem { Label(settings.tab(.aiAgents), systemImage: "sparkles") }.tag("agents")
        }
        .frame(width: 640, height: heights[tab] ?? 420, alignment: .top)
        .onAppear { settings.refresh() }
        .onChange(of: tab) { settings.problem = nil }
    }

    /// A tab's form at its own height, measured, which the window takes, up to 760 points. A tab that `scrolls` (AI
    /// Agents, whose activity list grows with each agent) scrolls past that, where another would be cut off.
    @ViewBuilder
    private func page(_ key: String, scrolls: Bool = false, @ViewBuilder content: () -> some View) -> some View {
        let measured = content()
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
        if scrolls {
            ScrollView { measured }
                .scrollEdgeEffectHidden(true, for: .top)
                .frame(maxHeight: .infinity, alignment: .top)
        } else {
            measured.frame(maxHeight: .infinity, alignment: .top)
        }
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

/// General: Background (Open at Login, Stay in the Dock without a Window), Messages, Archived Conversations, and in a
/// copy that updates itself, Updates (Get Beta Versions).
struct GeneralSettings: View {
    @Bindable var model: AppModel
    private let settings = SettingsModel.shared

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            Section(tr("Background", comment: "Settings, General: the heading over what the app does while no window is open.")) {
                SettingToggle(title: settings.title("start-at-login"), line: tr("Messages and calls reach this Mac only while {app} runs.", ["app": model.product.name], comment: "Below the question asked after the first sign-in, whether to open the app at login. {app} is Vox Nubis."),
                              isOn: Binding(get: { settings.opensAtLogin }, set: { settings.setOpenAtLogin($0) }))
                if settings.loginItem == .requiresApproval {
                    LabeledContent {
                        Button(tr("Allow in Login Items Settings…", comment: "Settings, General: opens macOS's Login Items settings, where the app may be allowed to open at login.")) { LoginItem.openSystemSettings() }
                    } label: {
                        Text(tr("macOS asks you to allow it", comment: "Settings, General, when macOS waits for Open at Login to be allowed."))
                        Text(tr("System Settings, General, Login Items & Extensions", comment: "Settings, General: where macOS allows an app to open at login, as its System Settings names the places."))
                    }
                }
                // Off only while the menu bar item shows, so a running app always has a place to click.
                SettingToggle(title: settings.title("stay-in-dock"),
                              line: settings.app.showInMenuBar
                                  ? tr("Off, {app} leaves the Dock when its last window closes and stays in the menu bar.", ["app": model.product.name], comment: "Settings, General, under Stay in Dock. {app} is Vox Nubis.")
                                  : tr("On while the menu bar item is off, so {app} can always be found.", ["app": model.product.name], comment: "Settings, General, under Stay in Dock while the menu bar item is off. {app} is Vox Nubis."),
                              isOn: Binding(get: { settings.app.stayInDock || !settings.app.showInMenuBar },
                                            set: { on in settings.change { $0.stayInDock = on } }))
                    .disabled(!settings.app.showInMenuBar)
            }
            Section(tr("Messages", comment: "Settings, General: the heading over the settings of messages.")) {
                SettingToggle(title: settings.title("send-pictures-smaller"),
                              line: tr("Large photos are resized and sent without their location and other details. A HEIC photo is sent as a JPEG.", comment: "Settings, General, under Send Pictures Smaller."),
                              isOn: Binding(get: { settings.app.sendSmallerPictures }, set: { on in settings.change { $0.sendSmallerPictures = on } }))
                SettingToggle(title: settings.title("link-previews"),
                              line: tr("Where the server has no preview, this Mac visits the link to make one, without your account.", comment: "Settings, General, under the setting for link previews."),
                              isOn: Binding(get: { settings.app.lookUpLinkPreviews }, set: { on in settings.change { $0.lookUpLinkPreviews = on } }))
            }
            Section(tr("Archived Conversations", comment: "Settings, General: the heading over the settings of archived conversations.")) {
                // Talk's own setting, where the server has it (Talk 25.0.6 and later), the same on every device.
                if let unarchive = settings.talk?.unarchive {
                    Picker(selection: Binding(get: { unarchive }, set: { choice in
                        settings.showTalk { $0.unarchive = choice }
                        settings.setUnarchive(choice)
                    })) {
                        Text(tr("Off", comment: "A conversation's notifications: for every message, only when one is mentioned, or none.")).tag(UnarchiveChoice.off)
                        Text(tr("Mentions Only", comment: "A conversation's notifications: for every message, only when one is mentioned, or none.")).tag(UnarchiveChoice.mentionsOnly)
                        Text(tr("All Messages", comment: "A conversation's notifications: for every message, only when one is mentioned, or none.")).tag(UnarchiveChoice.allMessages)
                    } label: {
                        Text(settings.title("unarchive-on-new-messages"))
                        Text(tr("Your setting in Talk, the same on every device.", comment: "Settings: under a setting the server keeps for the account."))
                        // With more than one account: those whose own value was changed elsewhere.
                        if let differs = settings.talk?.unarchiveDiffers { Text(differs) }
                    }
                }
                SettingToggle(title: settings.title("count-every-unread"),
                              line: tr("The Archived badge counts them all, not only mentions, direct messages and calls.", comment: "Settings, General, under the setting that counts every unread archived conversation."),
                              isOn: Binding(get: { settings.app.countEveryUnread }, set: { on in
                                  settings.change { $0.countEveryUnread = on }
                                  model.account.list.reload()
                              }))
            }
            // Sparkle's channel (Updates): the releases, and the betas before each where it is on. Its default waits for
            // the feed, read once as the tab opens.
            if model.updatesOn {
                Section(tr("Updates", comment: "Settings, General: the heading over how the app updates itself.")) {
                    SettingToggle(title: tr("Get Beta Versions", comment: "Settings, General, Updates: whether the app updates to betas too, as macOS apps name it."),
                                  line: tr("Betas come before each release, to try what is coming. Turned off, the next release replaces a beta.", comment: "Settings, General, under Get Beta Versions."),
                                  isOn: Binding(get: { model.getBetaVersions ?? false }, set: { Updates.setBetaVersions($0) }))
                        .disabled(model.getBetaVersions == nil)
                }
                .onAppear { Updates.readFeedForDefault() }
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
                    Button(tr("Open Notification Settings…", comment: "Settings, Notifications: opens macOS's notification settings for the app.")) { settings.openNotificationSettings() }
                } label: {
                    Text(settings.title("show-notifications"))
                    Text(allowed)
                }
            }
            Section {
                Picker(selection: Binding(get: { settings.app.ring }, set: { ring in settings.change { $0.ring = ring } })) {
                    Text(tr("Always", comment: "Settings, Notifications, Ring: whether a call rings aloud.")).tag(Ring.always)
                    Text(tr("Unless a Focus or Do Not Disturb", comment: "Settings, Notifications, Ring: rings unless a Focus is on, as macOS names Focus.")).tag(Ring.unlessFocus)
                    Text(tr("Never", comment: "Settings, Notifications, Ring: whether a call rings aloud.")).tag(Ring.never)
                } label: {
                    Text(settings.title("call-sound"))
                    Text(tr("When someone calls you.", comment: "Settings, Notifications, under Ring."))
                }
                LabeledContent {
                    HStack {
                        Picker(settings.title("ringtone"), selection: ringtone) {
                            if !system.isEmpty {
                                Section(tr("macOS", comment: "Settings, Notifications: the heading over macOS's own ringtones. A name, usually kept.")) {
                                    ForEach(system, id: \.key) { tone in Text(named(tone)).tag(tone.key) }
                                }
                            }
                            Section("Vox Nubis") {
                                ForEach(own, id: \.key) { tone in Text(named(tone)).tag(tone.key) }
                            }
                            if let imported {
                                Section(tr("Your Sound", comment: "Settings, Notifications: the heading over one's own ringtone.")) {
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
                        .help(preview.playing ? tr("Stop", comment: "The button that stops the ringtone playing in Settings.") : tr("Play", comment: "The button that plays the ringtone in Settings."))
                        .accessibilityLabel(preview.playing ? tr("Stop", comment: "The button that stops the ringtone playing in Settings.") : tr("Play", comment: "The button that plays the ringtone in Settings."))
                    }
                } label: {
                    Text(settings.title("ringtone"))
                }
                LabeledContent {
                    HStack {
                        if imported != nil {
                            Button(tr("Remove", comment: "Settings, Notifications: removes one's own ringtone.")) {
                                preview.stop()
                                Ringtones.removeImported()
                                reload()
                            }
                        }
                        Button(tr("Choose a Sound…", comment: "Settings, Notifications: chooses a sound file as one's own ringtone.")) {
                            preview.stop()
                            Ringtones.choose { reload() }
                        }
                    }
                } label: {
                    Text(tr("Sound File", comment: "Settings, Notifications: the row of one's own ringtone."))
                    Text(imported?.name ?? tr("A sound of your own, at most 30 seconds long.", comment: "Settings, Notifications: under Sound File, while there is none."))
                }
                SettingToggle(title: settings.title("ring-in-panel"),
                              line: tr("A small window at the top of the screen with Answer and Decline. Off, a ringing call is a time-sensitive notification only.", comment: "Settings, Notifications, under the setting that rings in a panel."),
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
        tone.key == defaultKey ? tr("{name} (Default)", ["name": tone.name], comment: "Settings, Notifications: the ringtone a choice of none plays. {name} is its name.") : tone.name
    }

    private func reload() {
        system = Ringtones.system()
        own = Ringtones.own()
        imported = Ringtones.imported
        defaultKey = Ringtones.defaultKey
    }

    private var allowed: String {
        switch settings.notifications {
        case .authorized, .provisional, .ephemeral: tr("Allowed", comment: "Settings, Notifications: whether macOS lets the app notify.")
        case .denied: tr("Turned off in System Settings", comment: "Settings, Notifications: whether macOS lets the app notify.")
        case .notDetermined: tr("Not asked yet", comment: "Settings, Notifications: whether macOS lets the app notify.")
        @unknown default: tr("Not known", comment: "Settings, Notifications: whether macOS lets the app notify.")
        }
    }
}

// MARK: Appearance

/// Appearance: the app icon, one look for light mode and one for dark mode (`AppIconChoiceSection`), and the menu bar
/// item (on by default).
struct AppearanceSettings: View {
    private let settings = SettingsModel.shared

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            AppIconChoiceSection(title: settings.title("app-icon"))
            Section(settings.group("top-bar-icon-colour") ?? "") {
                SettingToggle(title: settings.title("show-in-top-bar"),
                              line: tr("The cloud in the menu bar, with its badges and a menu of calls, status and more.", comment: "Settings, Appearance, under Show in Menu Bar."),
                              isOn: Binding(get: { settings.app.showInMenuBar }, set: { on in settings.change { $0.showInMenuBar = on } }))
                SettingToggle(title: settings.title("top-bar-icon-colour"),
                              line: tr("The blue cloud, rather than the menu bar's black or white.", comment: "Settings, Appearance, under the menu bar icon's Show in Color."),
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
                        SettingToggle(title: settings.title("share-read-status"), line: [tr("And see when others have read your messages.", comment: "Settings, Privacy, under Share Read Status: what sharing it gives in return."), talk.shareReadStatusDiffers].compactMap { $0 }.joined(separator: "\n"),
                                      isOn: Binding(get: { share }, set: { on in
                                          settings.showTalk { $0.shareReadStatus = on }
                                          settings.setShareReadStatus(on)
                                      }))
                    }
                    if let share = talk.shareTyping {
                        SettingToggle(title: settings.title("share-typing"), line: [tr("And see when others are typing.", comment: "Settings, Privacy, under the setting that shares one's typing: what sharing it gives in return."), talk.shareTypingDiffers].compactMap { $0 }.joined(separator: "\n"),
                                      isOn: Binding(get: { share }, set: { on in
                                          settings.showTalk { $0.shareTyping = on }
                                          settings.setShareTyping(on)
                                      }))
                    }
                } header: {
                    Text(tr("Your account's settings in Talk, the same on every device.", comment: "Settings, Privacy: under the settings the server keeps for the account."))
                        .fontWeight(.regular).foregroundStyle(.secondary)
                }
            }
            Section {
                LabeledContent {
                    Button(tr("Forget…", comment: "Settings, Privacy: forgets the order Go To learned, after asking."), role: .destructive) { confirmingForget = true }
                } label: {
                    Text(settings.title("forget-go-to"))
                    Text(tr("The order Go To learned from what you picked. Kept only on this Mac.", comment: "Settings, Privacy, under the setting that forgets what Go To learned."))
                }
            }
        }
        // No default button: forgetting cannot be undone (HIG, "Alerts").
        .alert(tr("Forget What Go To Has Learned?", comment: "The question before Go To's learned order is forgotten."), isPresented: $confirmingForget) {
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
            Button(tr("Forget", comment: "The button that forgets Go To's learned order, in its question."), role: .destructive) { settings.forgetGoTo() }
        } message: {
            Text(tr("Go To shows the conversations as on its first run again. Nothing else is removed.", comment: "Below the question before Go To's learned order is forgotten."))
        }
    }
}
