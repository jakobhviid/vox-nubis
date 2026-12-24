import AppKit
import SwiftUI
import VoxCore

/// The call's window (docs/mac-design.md, "The call window"), audio first: dark whatever the system's appearance, as
/// FaceTime's is; the conversation's name as its title with one state as its subtitle; a tile per person with their
/// picture, name, a muted microphone and a blue ring while they speak; one glass bar of controls at the foot
/// (Microphone with its devices, Leave); "You are muted" over it with Unmute; ⌥Space held to talk while muted. Before
/// joining, the sheet: the microphone's level and devices, Join Muted, the recording's line, Join.
///
/// Closing it leaves the call, as on Linux, until the mini window comes (the second half of step 12).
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
            if model.mutedNoticeShown { mutedNotice.padding(.bottom, 84) }
        }
        .animation(.easeOut(duration: 0.2), value: model.mutedNoticeShown)
        .preferredColorScheme(.dark)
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
        .onDisappear { if model.active { model.hangUp() } }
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
            if model.people.isEmpty && model.stage == .inCall {
                waiting
            } else {
                tiles
            }
        }
    }

    /// Nobody else in the call yet: the conversation's name rather than one's own tile filling the stage.
    private var waiting: some View {
        VStack(spacing: 10) {
            OwnTile(model: model, size: 96).frame(width: 260, height: 160)
            Text(model.plan?.name ?? "").font(.title2.weight(.semibold))
            Text("Waiting for others to join").foregroundStyle(.secondary)
        }
    }

    /// Everyone, one's own first, 16:9 tiles that fill the stage.
    private var tiles: some View {
        GeometryReader { geometry in
            let count = model.people.count + 1
            let columns = max(1, Int(ceil(Double(count).squareRoot())))
            let rows = Int(ceil(Double(count) / Double(columns)))
            let width = min((geometry.size.width - 24 - CGFloat(columns - 1) * 10) / CGFloat(columns),
                            ((geometry.size.height - 24 - CGFloat(rows - 1) * 10) / CGFloat(rows)) * 16 / 9)
            let grid = Array(repeating: GridItem(.fixed(max(80, width)), spacing: 10), count: columns)
            LazyVGrid(columns: grid, spacing: 10) {
                OwnTile(model: model, size: min(96, width / 3)).frame(height: max(45, width * 9 / 16))
                ForEach(model.people, id: \.sessionId) { person in
                    PersonTile(person: person, speaking: model.speaking.contains(person.sessionId), size: min(96, width / 3))
                        .frame(height: max(45, width * 9 / 16))
                }
            }
            .frame(width: geometry.size.width, height: geometry.size.height)
        }
        .padding(12)
    }

    /// The foot's glass bar: Microphone with its devices, Leave in red.
    private var controls: some View {
        HStack(spacing: 14) {
            HStack(spacing: 0) {
                Button {
                    model.setMuted(!model.muted)
                } label: {
                    Image(systemName: model.muted ? "mic.slash.fill" : "mic.fill")
                        .font(.title3)
                        .frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .help(model.muted ? "Unmute (⇧⌘M)" : "Mute (⇧⌘M)")
                .accessibilityLabel(model.muted ? "Unmute" : "Mute")
                .disabled(model.stage != .inCall)
                DevicesMenu(model: model)
            }
            .glassEffect(.regular.interactive(), in: .capsule)
            Button {
                model.hangUp()
            } label: {
                Image(systemName: "phone.down.fill")
                    .font(.title3)
                    .foregroundStyle(.white)
                    .frame(width: 64, height: 44)
            }
            .buttonStyle(.plain)
            .glassEffect(.regular.tint(.red).interactive(), in: .capsule)
            .help("Leave (⇧⌘H)")
            .accessibilityLabel("Leave")
        }
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity)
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

/// A tile's frame: dark, rounded, the picture centred, the name in a pill at the foot, a blue ring while speaking.
private struct TileFrame<Picture: View>: View {
    let name: String
    let muted: Bool
    let speaking: Bool
    @ViewBuilder let picture: Picture

    var body: some View {
        RoundedRectangle(cornerRadius: 14)
            .fill(Color(white: 0.16))
            .overlay { picture }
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
            .overlay {
                RoundedRectangle(cornerRadius: 14).strokeBorder(Color.accentColor, lineWidth: speaking ? 3 : 0)
            }
            .animation(.easeOut(duration: 0.15), value: speaking)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(name)\(muted ? ", muted" : "")\(speaking ? ", speaking" : "")")
    }
}

private struct OwnTile: View {
    let model: CallModel
    let size: CGFloat
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let me = AppModel.shared.account.details
        TileFrame(name: "You", muted: model.muted, speaking: model.ownSpeaking && !model.muted) {
            PictureCircle(drawn: drawn, fallback: .initials(me?.displayName ?? "You"), size: size)
        }
        .task(id: me?.userId) {
            guard let user = me?.userId else { return }
            drawn = await Pictures.shared.user(user, dark: true, points: size, account: AppModel.shared.account.account)
        }
    }
}

private struct PersonTile: View {
    let person: CallPerson
    let speaking: Bool
    let size: CGFloat
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        TileFrame(name: person.name, muted: !person.microphoneOn, speaking: speaking && person.microphoneOn) {
            PictureCircle(drawn: drawn, fallback: .initials(person.name), size: size)
        }
        .task(id: person.userId) {
            guard !person.userId.isEmpty else { return }
            drawn = await Pictures.shared.user(person.userId, dark: true, points: size, account: AppModel.shared.account.account)
        }
    }
}

/// The sheet before joining (docs/mac-design.md, "The call window"): the microphone's level and the devices, Join
/// Muted, the recording's line where the server asks for consent, and Join (or Agree and Join) as the default.
private struct BeforeJoiningSheet: View {
    @Bindable var model: CallModel
    private var settings: SettingsModel { SettingsModel.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Join the Call").font(.title2.weight(.semibold))
            Text(model.plan?.name ?? "").foregroundStyle(.secondary)
            Form {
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
