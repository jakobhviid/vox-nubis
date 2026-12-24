import AppKit
import SwiftUI
import VoxCore

/// The call's window (docs/mac-design.md, "The call window"): dark whatever the system's appearance, as FaceTime's is;
/// the conversation's name as its title with one state as its subtitle, the layout (Grid, Speaker View) at the title
/// bar's trailing end; the tiles where the core's layout puts them (`vox_core::call_layout`, through the bridge), each
/// with its video or picture, its name, a muted microphone, a numbered raised hand and a blue ring while speaking; one
/// glass bar of controls at the foot (Microphone and Camera with their devices, Share Screen, Raise Hand, More, Leave
/// with End Call for Everyone for moderators); "You are muted" over it with Unmute; ⌥Space held to talk while muted.
/// Before joining, the sheet: the camera's preview and switch, the microphone's level and devices, Join Muted, the
/// recording's line, Join.
///
/// Closing it during the call leaves the mini window (`MiniWindow`); before joining, it is Cancel.
struct CallWindowView: View {
    @State private var model = CallModel.shared
    @FocusState private var focused: Bool

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            stage
                .navigationTitle(model.plan?.name ?? "Call")
                .navigationSubtitle(model.subtitle(now: context.date))
        }
        .frame(minWidth: 480, minHeight: 360)
        .background(Color(white: 0.08))
        .safeAreaInset(edge: .bottom) { controls }
        .overlay(alignment: .bottom) {
            VStack(spacing: 8) {
                if let problem = model.cameraProblem { notice(problem, symbol: "video.slash.fill") }
                if model.mutedNoticeShown { mutedNotice }
            }
            .padding(.bottom, 84)
        }
        .animation(.easeOut(duration: 0.2), value: model.mutedNoticeShown)
        .preferredColorScheme(.dark)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Picker("Layout", selection: Binding(get: { model.layout }, set: { model.setLayout($0) })) {
                    Label("Grid", systemImage: "square.grid.2x2").tag(CallLayout.grid)
                    Label("Speaker View", systemImage: "rectangle.inset.topleft.filled").tag(CallLayout.speaker)
                }
                .pickerStyle(.segmented)
                .labelStyle(.iconOnly)
                .disabled(model.stage != .inCall)
                .help("Grid (⌥⌘1) or Speaker View (⌥⌘2)")
            }
        }
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onAppear { focused = true }
        // Push to talk: ⌥Space held unmutes a muted microphone, letting go mutes it again (`vox_core::call_basics`;
        // docs/mac-design.md, "Calls"). ⌥Space types a no-break space, so both characters count.
        .onKeyPress(phases: [.down, .up]) { press in
            guard press.key == .space || press.characters == "\u{00A0}" else { return .ignored }
            if press.phase == .down {
                guard press.modifiers.contains(.option) else { return .ignored }
                model.talk(true)
            } else {
                model.talk(false)
            }
            return .handled
        }
        .onChange(of: focused) { _, isFocused in if !isFocused { model.talk(false) } }
        .sheet(isPresented: Binding(get: { model.stage == .beforeJoining }, set: { shown in if !shown && model.stage == .beforeJoining { model.hangUp() } })) {
            BeforeJoiningSheet(model: model)
        }
        .confirmationDialog("End the call for everyone?", isPresented: $model.askingEnd) {
            Button("End Call for Everyone", role: .destructive) { model.endForEveryone() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Everyone in \u{201C}\(model.plan?.name ?? "")\u{201D} leaves the call.")
        }
        .onAppear { CallWindowWatch.shared.windowOpen = true }
        .onDisappear { model.windowClosed() }
        .background(WindowAccessor { window in
            window.identifier = NSUserInterfaceItemIdentifier("call")
            window.tabbingMode = .disallowed
        })
    }

    @ViewBuilder private var stage: some View {
        switch model.stage {
        case .failed(let words), .ended(let words):
            ContentUnavailableView {
                Label(model.stage == .ended(words) ? "The Call Ended" : "Could Not Join", systemImage: "phone.down")
            } description: {
                Text(words)
            }
        default:
            GeometryReader { geometry in
                arranged(in: geometry.size)
                    .frame(width: geometry.size.width, height: geometry.size.height)
                    .onAppear { model.stageSize = geometry.size }
                    .onChange(of: geometry.size) { _, size in model.stageSize = size }
            }
            .padding(12)
        }
    }

    /// The tiles as the core arranges them.
    @ViewBuilder private func arranged(in size: CGSize) -> some View {
        switch model.arrangement {
        case .waiting(let own):
            VStack(spacing: 10) {
                if let own { tile(own).frame(width: 300, height: 170) }
                Text(model.plan?.name ?? "").font(.title2.weight(.semibold))
                Text(model.stage == .inCall ? "Waiting for others to join" : "Joining").foregroundStyle(.secondary)
            }
        case .solo(let other, let own):
            let corner = min(240, max(120, size.width / 4))
            ZStack(alignment: .bottomTrailing) {
                tile(other)
                if let own { tile(own).frame(width: corner, height: corner * 9 / 16).padding(12).shadow(radius: 8) }
            }
        case .grid(let tiles, let across, _, _):
            let columns = max(1, Int(across))
            let rows = max(1, Int(ceil(Double(tiles.count) / Double(columns))))
            let width = min((size.width - CGFloat(columns - 1) * 10) / CGFloat(columns),
                            ((size.height - CGFloat(rows - 1) * 10) / CGFloat(rows)) * 16 / 9)
            LazyVGrid(columns: Array(repeating: GridItem(.fixed(max(80, width)), spacing: 10), count: columns), spacing: 10) {
                ForEach(tiles, id: \.self) { key in tile(key).frame(height: max(45, width * 9 / 16)) }
            }
        case .stage(let onStage, let strip, let below):
            let layout = below ? AnyLayout(VStackLayout(spacing: 8)) : AnyLayout(HStackLayout(spacing: 8))
            layout {
                tile(onStage)
                if !strip.isEmpty {
                    ScrollView(below ? .horizontal : .vertical) {
                        let items = ForEach(strip, id: \.self) { key in tile(key).frame(width: 160, height: 90) }
                        if below { HStack(spacing: 8) { items } } else { VStack(spacing: 8) { items } }
                    }
                    .scrollIndicators(.never)
                    .frame(width: below ? nil : 160, height: below ? 90 : nil)
                }
            }
        }
    }

    @ViewBuilder private func tile(_ key: String) -> some View {
        Group {
            if key == VideoTiles.own {
                OwnTile(model: model)
            } else if let name = model.screens[key] {
                TileFrame(name: name, muted: false, speaking: false) {
                    if model.pictured.contains(key) { VideoTile(key: key, fit: true) } else { ProgressView() }
                }
            } else if let person = model.people.first(where: { $0.sessionId == key }) {
                PersonTile(person: person, speaking: model.speaking.contains(key), video: person.cameraOn && model.pictured.contains(key))
            }
        }
        .onTapGesture { model.click(key) }
    }

    /// The foot's glass bar.
    private var controls: some View {
        HStack(spacing: 12) {
            HStack(spacing: 0) {
                Button {
                    model.setMuted(!model.muted)
                } label: {
                    Image(systemName: model.muted ? "mic.slash.fill" : "mic.fill").font(.title3).frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .help(model.muted ? "Unmute (⇧⌘M)" : "Mute (⇧⌘M)")
                .accessibilityLabel(model.muted ? "Unmute" : "Mute")
                .disabled(model.stage != .inCall)
                DevicesMenu(model: model)
            }
            .glassEffect(.regular.interactive(), in: .capsule)
            HStack(spacing: 0) {
                Button {
                    Task { await model.setCamera(!model.cameraOn) }
                } label: {
                    Image(systemName: model.cameraOn ? "video.fill" : "video.slash.fill").font(.title3).frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .help(model.cameraOn ? "Turn Camera Off (⇧⌘O)" : "Turn Camera On (⇧⌘O)")
                .accessibilityLabel(model.cameraOn ? "Turn Camera Off" : "Turn Camera On")
                CamerasMenu(model: model)
            }
            .glassEffect(.regular.interactive(), in: .capsule)
            round(model.sharing == nil ? "rectangle.on.rectangle" : "rectangle.on.rectangle.slash",
                  help: model.sharing == nil ? "Share Screen (⇧⌘E)" : "Stop Sharing (⇧⌘E)") {
                if model.sharing == nil { model.startSharing() } else { model.stopSharing() }
            }
            .disabled(model.stage != .inCall)
            round(model.ownHand > 0 ? "hand.raised.fill" : "hand.raised",
                  help: model.ownHand > 0 ? "Lower Hand (⇧⌘Y)" : "Raise Hand (⇧⌘Y)") {
                model.raiseHand(model.ownHand == 0)
            }
            .disabled(model.stage != .inCall)
            Menu {
                Button("Video Effects…") { SystemCaptureMenus.show(.videoEffects, camera: Devices.camera(named: SettingsModel.shared.app.camera)) }
                Button("Show Mini Window") { MiniWindow.shared.show() }
                    .disabled(model.stage != .inCall)
            } label: {
                Image(systemName: "ellipsis").font(.title3).frame(width: 44, height: 44)
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .glassEffect(.regular.interactive(), in: .circle)
            .help("More")
            HStack(spacing: 0) {
                Button {
                    model.hangUp()
                } label: {
                    Image(systemName: "phone.down.fill").font(.title3).foregroundStyle(.white).frame(width: 56, height: 44)
                }
                .buttonStyle(.plain)
                .help("Leave (⇧⌘H)")
                .accessibilityLabel("Leave")
                if model.canEndForEveryone {
                    Menu {
                        Button("End Call for Everyone…") { model.askEndForEveryone() }
                    } label: {
                        Image(systemName: "chevron.up").font(.caption.weight(.semibold)).foregroundStyle(.white).frame(width: 24, height: 44)
                    }
                    .menuStyle(.button)
                    .buttonStyle(.plain)
                    .menuIndicator(.hidden)
                    .help("End Call for Everyone")
                }
            }
            .glassEffect(.regular.tint(.red).interactive(), in: .capsule)
        }
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity)
    }

    private func round(_ symbol: String, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.title3).frame(width: 44, height: 44)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .help(help)
        .accessibilityLabel(help.components(separatedBy: " (").first ?? help)
    }

    private func notice(_ words: String, symbol: String) -> some View {
        Label(words, systemImage: symbol)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .glassEffect(.regular, in: .capsule)
    }

    /// "You are muted", once per stretch of speech, with Unmute (docs/mac-design.md, "The call window").
    private var mutedNotice: some View {
        HStack(spacing: 12) {
            Image(systemName: "mic.slash.fill").foregroundStyle(.red)
            Text("You are muted")
            Button("Unmute") { model.unmuteFromNotice() }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .glassEffect(.regular, in: .capsule)
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .accessibilityElement(children: .combine)
    }
}

/// The chevron beside Mute: the microphones and the speakers, System Default first, kept as Settings' choice.
private struct DevicesMenu: View {
    let model: CallModel
    private var settings: SettingsModel { SettingsModel.shared }

    var body: some View {
        Menu {
            Section("Microphone") {
                device("System Default", chosen: settings.app.microphone.isEmpty) { model.choose(microphone: "") }
                ForEach(Devices.microphones(), id: \.self) { name in
                    device(name, chosen: settings.app.microphone == name) { model.choose(microphone: name) }
                }
            }
            Section("Speakers") {
                device("System Default", chosen: settings.app.speakers.isEmpty) { model.choose(speakers: "") }
                ForEach(Devices.speakers().map(\.name), id: \.self) { name in
                    device(name, chosen: settings.app.speakers == name) { model.choose(speakers: name) }
                }
            }
        } label: {
            Image(systemName: "chevron.up").font(.caption.weight(.semibold)).frame(width: 26, height: 44)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .help("Microphone and Speakers")
    }

    private func device(_ name: String, chosen: Bool, choose: @escaping () -> Void) -> some View {
        Toggle(name, isOn: Binding(get: { chosen }, set: { if $0 { choose() } }))
    }
}

/// The chevron beside Camera: the cameras, System Default first (it follows the system, Continuity Camera included),
/// kept as Settings' choice; then the system's Video Effects.
private struct CamerasMenu: View {
    let model: CallModel
    private var settings: SettingsModel { SettingsModel.shared }

    var body: some View {
        Menu {
            Section("Camera") {
                Toggle("System Default", isOn: Binding(get: { settings.app.camera.isEmpty }, set: { if $0 { model.choose(camera: "") } }))
                ForEach(Devices.cameras(), id: \.self) { name in
                    Toggle(name, isOn: Binding(get: { settings.app.camera == name }, set: { if $0 { model.choose(camera: name) } }))
                }
            }
            Divider()
            Button("Video Effects…") { SystemCaptureMenus.show(.videoEffects, camera: Devices.camera(named: settings.app.camera)) }
        } label: {
            Image(systemName: "chevron.up").font(.caption.weight(.semibold)).frame(width: 26, height: 44)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .help("Cameras and Video Effects")
    }
}

/// A tile's frame: dark, rounded, the picture centred, the name in a pill at the foot, a raised hand with its number
/// at the top, a blue ring while speaking.
private struct TileFrame<Picture: View>: View {
    let name: String
    let muted: Bool
    let speaking: Bool
    /// The raised hand's words ("Hand 2 of 3"), empty while lowered.
    var hand = ""
    /// The hand's place in the order, from 1.
    var handNumber: UInt32 = 0
    @ViewBuilder let picture: Picture

    var body: some View {
        RoundedRectangle(cornerRadius: 14)
            .fill(Color(white: 0.16))
            .overlay { picture.clipShape(RoundedRectangle(cornerRadius: 14)) }
            .overlay(alignment: .bottomLeading) {
                HStack(spacing: 5) {
                    if muted { Image(systemName: "mic.slash.fill").foregroundStyle(.red) }
                    Text(name).lineLimit(1)
                }
                .font(.callout)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(.black.opacity(0.45), in: Capsule())
                .padding(8)
            }
            .overlay(alignment: .topLeading) {
                if !hand.isEmpty {
                    HStack(spacing: 4) {
                        Image(systemName: "hand.raised.fill")
                        if handNumber > 0 { Text("\(handNumber)") }
                    }
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.black)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .background(.yellow, in: Capsule())
                    .padding(8)
                    .help(hand)
                }
            }
            .overlay {
                RoundedRectangle(cornerRadius: 14).strokeBorder(Color.accentColor, lineWidth: speaking ? 3 : 0)
            }
            .animation(.easeOut(duration: 0.15), value: speaking)
            .contentShape(RoundedRectangle(cornerRadius: 14))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(name)\(muted ? ", muted" : "")\(speaking ? ", speaking" : "")\(hand.isEmpty ? "" : ", \(hand)")")
            .accessibilityAddTraits(.isButton)
    }
}

private struct OwnTile: View {
    let model: CallModel
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let me = AppModel.shared.account.details
        TileFrame(name: "You", muted: model.muted, speaking: model.ownSpeaking && !model.muted, hand: model.ownHandWords, handNumber: model.ownHand) {
            if model.cameraOn && model.pictured.contains(VideoTiles.own) {
                VideoTile(key: VideoTiles.own, mirrored: !LaunchArguments.current.testCamera)
            } else {
                PictureCircle(drawn: drawn, fallback: .initials(me?.displayName ?? "You"), size: 72)
            }
        }
        .task(id: me?.userId) {
            guard let user = me?.userId else { return }
            drawn = await Pictures.shared.user(user, dark: true, points: 72, account: AppModel.shared.account.account)
        }
    }
}

private struct PersonTile: View {
    let person: CallPerson
    let speaking: Bool
    let video: Bool
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        TileFrame(name: person.name, muted: !person.microphoneOn, speaking: speaking && person.microphoneOn, hand: person.handWords, handNumber: person.hand) {
            if video {
                VideoTile(key: person.sessionId)
            } else {
                PictureCircle(drawn: drawn, fallback: .initials(person.name), size: 72)
            }
        }
        .task(id: person.userId) {
            guard !person.userId.isEmpty else { return }
            drawn = await Pictures.shared.user(person.userId, dark: true, points: 72, account: AppModel.shared.account.account)
        }
    }
}

/// The sheet before joining (docs/mac-design.md, "The call window"): the camera's preview and switch, the microphone's
/// level and the devices, Join Muted, the recording's line where the server asks for consent, and Join (or Agree and
/// Join) as the default.
private struct BeforeJoiningSheet: View {
    @Bindable var model: CallModel
    private var settings: SettingsModel { SettingsModel.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Join the Call").font(.title2.weight(.semibold))
            Text(model.plan?.name ?? "").foregroundStyle(.secondary)
            ZStack {
                RoundedRectangle(cornerRadius: 12).fill(Color(white: 0.12))
                if model.cameraOn && model.pictured.contains(VideoTiles.own) {
                    VideoTile(key: VideoTiles.own, mirrored: !LaunchArguments.current.testCamera)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                } else if model.cameraOn {
                    ProgressView()
                } else {
                    Label(model.cameraProblem ?? "Camera Off", systemImage: "video.slash.fill").foregroundStyle(.secondary).padding()
                }
            }
            .frame(width: 284, height: 160)
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .combine)
            .accessibilityLabel("Camera Preview")
            Form {
                Toggle("Camera", isOn: Binding(get: { model.cameraOn }, set: { on in Task { await model.setCamera(on) } }))
                Picker("Camera Device", selection: Binding(get: { settings.app.camera }, set: { model.choose(camera: $0) })) {
                    Text("System Default").tag("")
                    Divider()
                    ForEach(Devices.cameras(), id: \.self) { Text($0).tag($0) }
                }
                Picker("Microphone", selection: Binding(get: { settings.app.microphone }, set: { model.choose(microphone: $0) })) {
                    Text("System Default").tag("")
                    Divider()
                    ForEach(Devices.microphones(), id: \.self) { Text($0).tag($0) }
                }
                LabeledContent("Input Level") {
                    if model.microphoneRefused {
                        Text("Not allowed: System Settings, Privacy & Security, Microphone").foregroundStyle(.secondary)
                    } else {
                        Gauge(value: model.meter) { EmptyView() }
                            .gaugeStyle(.accessoryLinearCapacity)
                            .tint(.green)
                            .frame(width: 200)
                            .accessibilityLabel("Input Level")
                    }
                }
                Picker("Speakers", selection: Binding(get: { settings.app.speakers }, set: { model.choose(speakers: $0) })) {
                    Text("System Default").tag("")
                    Divider()
                    ForEach(Devices.speakers().map(\.name), id: \.self) { Text($0).tag($0) }
                }
                Toggle("Join Muted", isOn: $model.joinMuted)
            }
            .formStyle(.grouped)
            if let line = model.plan?.recordingLine {
                Label(line, systemImage: "record.circle").foregroundStyle(.red)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { model.hangUp() }
                    .keyboardShortcut(.cancelAction)
                Button(model.plan?.joinLabel ?? "Join") { model.join() }
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
                    .tint(.green)
            }
        }
        .padding(20)
        .frame(width: 440)
    }
}
