import AppKit
import SwiftUI
import VoxCore

/// The call's window (docs/mac-design.md, "The call window"): dark whatever the system's appearance, as FaceTime's is;
/// the conversation's name as its title with one state as its subtitle, the layout (Grid, Speaker View) at the title
/// bar's trailing end; the tiles where the core's layout puts them (`vox_core::call_layout`, through the bridge; the
/// grid's pages with a pager under it, Page Up and Page Down), each
/// with its video or picture, its name, a muted microphone, a numbered raised hand and a blue ring while speaking; one
/// glass bar of controls at the foot (Microphone and Camera with their devices, Share Screen, Raise Hand, Reactions,
/// More, Leave with End Call for Everyone for moderators); "You are muted" over it with Unmute; ⌥Space held to talk
/// while muted; others' raised hands said over it a moment ("Bob raised a hand"). Reactions, sent or received, float
/// up over the stage's lower left with who sent them, and fade.
/// Before joining, the sheet: the camera's preview and switch, the microphone's level and devices, Join Muted, the
/// recording's line, Join.
///
/// The title bar's Chat button opens the Chat inspector at the window's trailing side: the call's conversation, its
/// timeline and composer, a second view of the conversation the main window may show too (`CallChat`).
///
/// Closing it during the call leaves the mini window (`MiniWindow`); before joining, it is Cancel.
struct CallWindowView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var model = CallModel.shared
    @FocusState private var focused: Bool
    /// The Reactions popover is open.
    @State private var reacting = false
    /// The controls over video: floating, shown or hidden (`ControlsHiding`).
    @State private var hiding = ControlsHiding()
    /// The controls' size, measured: what they cover while they float, and whether they fit beside a strip.
    @State private var controlsSize = CGSize(width: 520, height: 72)
    /// Where the controls are in the window's stage, measured, for the tiles' names they would cover.
    @State private var controlsFrame = CGRect.zero

    var body: some View {
        stageAndControls
            // The chat beside the call, in the inspector's place: the stage and its controls keep the rest of the
            // window, centred on it.
            .inspector(isPresented: Binding(get: { model.chatShown }, set: { model.chatShown = $0 })) {
                // Made only while it shows: SwiftUI keeps a hidden inspector's content, whose timeline would read
                // what arrives unseen, and its conversation stays open for nothing. Made again each time it stops
                // showing: the window closed into the mini window keeps its views, and a timeline opened again would
                // keep the rows it had.
                if let token = model.token, model.chatShown {
                    CallChat(token: token)
                        // Made again for another conversation too: the call moved with breakout rooms.
                        .id("\(model.chatHidings) \(token)")
                        .inspectorColumnWidth(min: 300, ideal: 340, max: 480)
                }
            }
            .preferredColorScheme(.dark)
            .toolbar { titleBar }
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
            // The grid's pages, as on Linux.
            .onKeyPress(keys: [.pageUp, .pageDown]) { press in
                guard model.paged else { return .ignored }
                model.turnPage(press.key == .pageDown)
                return .handled
            }
            // Escape leaves full screen, as in FaceTime and a video player.
            .onExitCommand {
                guard let window = NSApp.windows.first(where: { $0.identifier?.rawValue.hasPrefix("call") == true }), window.styleMask.contains(.fullScreen) else { return }
                window.toggleFullScreen(nil)
            }
            .sheet(isPresented: Binding(get: { model.stage == .beforeJoining }, set: { shown in if !shown && model.stage == .beforeJoining { model.hangUp() } })) {
                BeforeJoiningSheet(model: model)
            }
            .confirmationDialog(tr("End the call for everyone?", comment: "The question before a moderator ends the call for everyone."), isPresented: $model.askingEnd) {
                Button(tr("End Call for Everyone", comment: "A moderator's way to end a call, for every participant."), role: .destructive) { model.endForEveryone() }
                Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
            } message: {
                Text(tr("Everyone in “{name}” leaves the call.", ["name": model.plan?.name ?? ""], comment: "Below the question before a moderator ends the call for everyone. {name} is the conversation's name."))
            }
            .onAppear { CallWindowWatch.shared.windowOpen = true }
            .onDisappear {
                hiding.stop()
                model.windowClosed()
            }
            .background(WindowAccessor { window in
                window.identifier = NSUserInterfaceItemIdentifier("call")
                window.tabbingMode = .disallowed
                hiding.start(in: window)
            })
            .onChange(of: floats, initial: true) { _, floats in hiding.floating = floats }
            .onChange(of: reacting) { _, open in hiding.popoverOpen = open }
            .onChange(of: saying, initial: true) { _, saying in hiding.saying = saying }
            // A new line of live transcription is a line to read: the controls and the lines over them come back.
            .onChange(of: model.caption) { _, caption in if caption != nil { hiding.show() } }
    }

    /// The stage with its glass bar of controls at the foot and the notices over it. Over video the controls float
    /// over the stage's foot instead, centred on the stage alone beside a strip at its side, and hide a while after the
    /// pointer last moved (`ControlsHiding`; docs/mac-design.md, "The call window").
    private var stageAndControls: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            stage
                // With more than one account, the account's label after the name ("Design review · Work").
                .navigationTitle(model.plan.map { plan in accountTitled(title: plan.name, label: model.token.flatMap { AppModel.shared.label(ofNamed: $0)?.text } ?? "") } ?? tr("Call", context: "window", comment: "The call window's title in the Window menu."))
                .navigationSubtitle(model.subtitle(now: context.date))
        }
        .frame(minWidth: 480, minHeight: 360)
        .background(Color(white: 0.08))
        // The call on hold: "On hold: Design review", or "On Hold" for this window's own, with Resume.
        .safeAreaInset(edge: .top) {
            if let line = model.holdLine {
                HStack(spacing: 10) {
                    Image(systemName: "pause.circle.fill").foregroundStyle(.secondary).accessibilityHidden(true)
                    Text(line).font(.callout).lineLimit(1)
                    Spacer(minLength: 8)
                    Button(callResumeLabel()) { model.resume() }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(.regularMaterial)
                .accessibilityElement(children: .contain)
            }
        }
        // Over the call, clear of a strip of people under the stage and of the controls floating over its foot.
        .overlay { ReactionsLayer(floating: model.floating, clearance: floats ? max(24, floatingLift + 8) : 72 + stripBelowHeight) }
        .overlay(alignment: .bottom) {
            VStack(spacing: 8) {
                if let caption = model.caption { captionLine(caption) }
                if let words = model.handNotice { handNotice(words) }
                if let problem = model.cameraProblem { notice(problem, symbol: "video.slash.fill") }
                if model.mutedNoticeShown { mutedNotice }
            }
            .padding(.bottom, floats ? floatingLift + 8 : 12)
            .padding(.trailing, stripInset)
        }
        .overlay(alignment: .bottom) {
            if floats {
                controls
                    .padding(.bottom, Self.floatMargin)
                    .padding(.trailing, stripInset)
                    .opacity(hiding.shown ? 1 : 0)
                    .allowsHitTesting(hiding.shown)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: hiding.shown)
            }
        }
        .safeAreaInset(edge: .bottom) {
            if !floats { controls }
        }
        // The pointer moving over the window brings the controls back.
        .onContinuousHover { phase in
            if case .active = phase { hiding.show() }
        }
        // The tiles' names the floating controls would cover sit above them while they show (`TileFrame`).
        .environment(\.callControlsCover, floats && hiding.shown ? controlsFrame : nil)
        .coordinateSpace(.named(CallWindowView.space))
        .animation(.easeOut(duration: 0.2), value: model.mutedNoticeShown)
        .animation(.easeOut(duration: 0.2), value: model.handNotice)
    }

    /// How far the floating controls sit from the stage's foot and sides.
    static let floatMargin: CGFloat = 16
    /// The call window's own coordinates, in which the tiles and the controls measure where they are.
    nonisolated static let space = "call-stage"
    /// The space above and below the controls in their bar under the stage.
    static let barPadding: CGFloat = 14

    /// The controls float over the stage's foot: someone's video or a shared screen shows, and neither the grid's
    /// pager nor a strip under the stage would sit under them (`call_basics::controls_float`).
    private var floats: Bool {
        model.stage == .inCall && callControlsFloat(video: model.videoOnStage, pages: model.paged, stripBelow: stripBelowHeight > 0)
    }

    /// What the floating controls take of the stage's foot while they show: what sits above them is lifted by it.
    private var floatingLift: CGFloat {
        floats && hiding.shown ? Self.floatMargin + controlsSize.height : 0
    }

    /// A line over the controls says something they should stay up for: live transcription's line, a camera's
    /// problem, "You are muted".
    private var saying: Bool { model.caption != nil || model.cameraProblem != nil || model.mutedNoticeShown }

    /// Beside a strip of people at the stage's side, the floating controls and the notices are centred on the stage
    /// alone, so they never cover the strip; where the controls would not fit there, on both together.
    private var stripInset: CGFloat {
        guard case .stage(_, let strip, let below) = model.arrangement, !below, !strip.isEmpty else { return 0 }
        let inset: CGFloat = 160 + 8
        return model.stageSize.width - inset >= controlsSize.width + 2 * Self.floatMargin ? inset : 0
    }

    /// The title bar: the recording's mark in its centre, the status place (as Xcode's activity), while the server
    /// records the call or tries to; at its trailing end the layout, and the Chat button with its unread badge.
    @ToolbarContentBuilder private var titleBar: some ToolbarContent {
        if model.stage == .inCall, model.recording != .off {
            ToolbarItem(placement: .status) { RecordingBadge(recording: model.recording) }
                .sharedBackgroundVisibility(.hidden)
        }
        ToolbarItem(placement: .primaryAction) {
            Picker(tr("Layout", comment: "The call window's choice between Grid and Speaker View."), selection: Binding(get: { model.layout }, set: { model.setLayout($0) })) {
                Label(tr("Grid", comment: "A call's layout: everyone in tiles of one size."), systemImage: "square.grid.2x2").tag(CallLayout.grid)
                Label(tr("Speaker View", comment: "A call's layout: the one who speaks, large."), systemImage: "rectangle.inset.topleft.filled").tag(CallLayout.speaker)
            }
            .pickerStyle(.segmented)
            .labelStyle(.iconOnly)
            .disabled(model.stage != .inCall)
            .help(tr("Grid (⌥⌘1) or Speaker View (⌥⌘2)", comment: "The tooltip of the call window's layout choice, with its keys."))
        }
        ToolbarItem(placement: .primaryAction) { chatButton }
    }

    @ViewBuilder private var stage: some View {
        switch model.stage {
        case .failed(let words), .ended(let words):
            ContentUnavailableView {
                Label(model.stage == .ended(words) ? tr("The Call Ended", comment: "The call window once the call ended.") : tr("Could Not Join", comment: "The call window when the call could not be joined."), systemImage: "phone.down")
            } description: {
                Text(words)
            }
        default:
            GeometryReader { geometry in
                arranged(in: geometry.size)
                    .frame(width: geometry.size.width, height: geometry.size.height)
                    // One's own share as the others see it, in the stage's upper right corner while sharing (the
                    // stage shows one tile then, without one's own).
                    .overlay(alignment: .topTrailing) { OwnSharePreview(within: geometry.size.width).padding(8) }
                    // Laid out as if the controls were under the stage while they float over it, so the strip's
                    // side does not change as they move there and back.
                    .onChange(of: geometry.size.height - (floats ? controlsSize.height + 2 * Self.barPadding : 0), initial: true) { _, height in
                        model.stageSize = CGSize(width: geometry.size.width, height: height)
                    }
                    .onChange(of: geometry.size.width) { _, width in model.stageSize.width = width }
            }
            .padding(12)
        }
    }

    /// The height of a strip of people under the stage, with its spacing; 0 without one.
    private var stripBelowHeight: CGFloat {
        if case .stage(_, let strip, let below) = model.arrangement, below, !strip.isEmpty { return 98 }
        return 0
    }

    /// The tiles as the core arranges them.
    @ViewBuilder private func arranged(in size: CGSize) -> some View {
        switch model.arrangement {
        case .waiting(let own):
            VStack(spacing: 10) {
                if let own { tile(own).frame(width: 300, height: 170) }
                Text(model.plan?.name ?? "").font(.title2.weight(.semibold))
                Text(model.stage == .inCall ? tr("Waiting for others to join", comment: "The call window's stage while nobody else is in the call.") : tr("Joining", comment: "The green toolbar button while joining a call.")).foregroundStyle(.secondary)
            }
        case .solo(let other, let own):
            let corner = min(240, max(120, size.width / 4))
            // One's own corner tile sits above the floating controls where they would cover it.
            let covered = floatingLift > 0 && size.width - 12 - corner < (size.width + controlsSize.width) / 2
            ZStack(alignment: .bottomTrailing) {
                tile(other)
                if let own { tile(own).frame(width: corner, height: corner * 9 / 16).padding(12).padding(.bottom, covered ? floatingLift : 0).shadow(radius: 8) }
            }
        case .grid(let tiles, _, _, _, _) where tiles.isEmpty:
            // Everyone hidden (Hide My Video and Hide People Without Video), as Linux's stage says.
            ContentUnavailableView(tr("Nobody Shown", comment: "A call's stage when everyone is hidden: one's own video and those without video."), systemImage: "video.slash")
        case .grid(let tiles, let across, let page, let pages, let cells):
            // Laid out for the page's cells, so a later page's tiles keep the first page's size, from its upper left;
            // the pager under the grid while there is more than one page.
            let paged = pages > 1
            let height = size.height - (paged ? Pager.height + 10 : 0)
            let columns = max(1, Int(across))
            let rows = max(1, Int(ceil(Double(max(Int(cells), tiles.count)) / Double(columns))))
            let width = max(80, min((size.width - CGFloat(columns - 1) * 10) / CGFloat(columns),
                                    ((height - CGFloat(rows - 1) * 10) / CGFloat(rows)) * 16 / 9))
            VStack(spacing: 10) {
                LazyVGrid(columns: Array(repeating: GridItem(.fixed(width), spacing: 10), count: columns), spacing: 10) {
                    ForEach(tiles, id: \.self) { key in tile(key).frame(height: max(45, width * 9 / 16)) }
                }
                .frame(width: CGFloat(columns) * width + CGFloat(columns - 1) * 10,
                       height: CGFloat(rows) * max(45, width * 9 / 16) + CGFloat(rows - 1) * 10, alignment: .topLeading)
                if paged { Pager(page: page, pages: pages) { model.turnPage($0) } }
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
                PersonTile(person: person, speaking: model.speaking.contains(key), video: person.cameraOn && model.pictured.contains(key), pinned: model.pinned == key)
            }
        }
        .modifier(TileMenu(key: key, model: model))
    }

    /// The title bar's Chat button: shows or hides the Chat inspector; while it is hidden, the conversation's unread
    /// messages on its badge, as the sidebar counts them.
    private var chatButton: some View {
        let unread = model.chatUnread
        return Button {
            model.setChatShown(!model.chatShown)
        } label: {
            Label {
                Text(tr("Chat", context: "call", comment: "The call window's title bar button that shows or hides the call's conversation beside the call."))
            } icon: {
                // The count in an accent pill beside the symbol, "99+" above 99: inside the button, as the title bar's
                // glass cuts off what lies over its edge.
                HStack(spacing: 4) {
                    Image(systemName: model.chatShown ? "bubble.left.and.bubble.right.fill" : "bubble.left.and.bubble.right")
                    if unread > 0 {
                        Text(unread > 99 ? "99+" : "\(unread)")
                            .font(.caption2.bold()).monospacedDigit().foregroundStyle(.white)
                            .padding(.horizontal, 5).padding(.vertical, 1)
                            .background(Capsule().fill(Color.accentColor))
                            .accessibilityHidden(true)
                    }
                }
            }
        }
        .disabled(model.token == nil)
        .help(model.chatShown ? tr("Hide Chat (⇧⌘C)", comment: "The tooltip of the call window's Chat button while the chat shows beside the call, with its key.")
                              : tr("Show Chat (⇧⌘C)", comment: "The tooltip of the call window's Chat button while the chat is hidden, with its key."))
        .accessibilityLabel(MenuCommand.title(model.chatShown ? "hide-chat" : "show-chat"))
        .accessibilityValue(unread > 0 ? miniUnreadLabel(count: unread) : "")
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
                .help(model.muted ? tr("Unmute (⇧⌘M)", comment: "The tooltip of the call window's microphone button, with its key.") : tr("Mute (⇧⌘M)", comment: "The tooltip of the call window's microphone button, with its key."))
                .accessibilityLabel(model.muted ? tr("Unmute", comment: "A call's button that turns the microphone on.") : tr("Mute", comment: "A call's button that turns the microphone off."))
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
                .help(model.cameraOn ? tr("Turn Camera Off (⇧⌘O)", comment: "The tooltip of the toolbar's camera button during a call, with its key.") : tr("Turn Camera On (⇧⌘O)", comment: "The tooltip of the toolbar's camera button during a call, with its key."))
                .accessibilityLabel(model.cameraOn ? tr("Turn Camera Off", comment: "The conversation's toolbar button during a call.") : tr("Turn Camera On", comment: "The conversation's toolbar button during a call."))
                CamerasMenu(model: model)
            }
            .glassEffect(.regular.interactive(), in: .capsule)
            round(model.sharing == nil ? "rectangle.on.rectangle" : "rectangle.on.rectangle.slash",
                  help: model.sharing == nil ? tr("Share Screen (⇧⌘E)", comment: "The tooltip of the call window's screen button, with its key. VoiceOver says the words before the parenthesis.") : tr("Stop Sharing (⇧⌘E)", comment: "The tooltip of the call window's screen button, with its key. VoiceOver says the words before the parenthesis.")) {
                if model.sharing == nil { model.startSharing() } else { model.stopSharing() }
            }
            .disabled(model.stage != .inCall)
            round(model.ownHand > 0 ? "hand.raised.fill" : "hand.raised",
                  help: model.ownHand > 0 ? tr("Lower Hand (⇧⌘Y)", comment: "The tooltip of the call window's hand button, with its key. VoiceOver says the words before the parenthesis.") : tr("Raise Hand (⇧⌘Y)", comment: "The tooltip of the call window's hand button, with its key. VoiceOver says the words before the parenthesis.")) {
                model.raiseHand(model.ownHand == 0)
            }
            .disabled(model.stage != .inCall)
            ReactionsButton(model: model, shown: $reacting)
            // Live transcription's switch, where the server offers it, beside Reactions as Linux has it.
            if model.transcriptionOffered {
                let words = tr("Live Transcription", comment: "A call's switch that shows the server's live captions of what is said, and its tooltip.")
                Toggle(isOn: Binding(get: { model.transcriptionOn }, set: { model.setTranscription($0) })) {
                    Image(systemName: model.transcriptionOn ? "captions.bubble.fill" : "captions.bubble").font(.title3).frame(width: 44, height: 44)
                }
                .toggleStyle(.button)
                .buttonStyle(.plain)
                .glassEffect(model.transcriptionOn ? .regular.tint(.accentColor).interactive() : .regular.interactive(), in: .circle)
                .help(words)
                .accessibilityLabel(words)
                .disabled(model.stage != .inCall)
            }
            Menu {
                Button(tr("Video Effects…", comment: "The call window's menu item that opens macOS's Video Effects, as macOS names them.")) { SystemCaptureMenus.show(.videoEffects, camera: Devices.camera(named: SettingsModel.shared.app.camera)) }
                Divider()
                Toggle(tr("Hide My Video", comment: "The call window's More menu: one's own tile is not shown, to oneself."), isOn: Binding(get: { model.hidesOwn }, set: { model.setHidesOwn($0) }))
                    .disabled(model.stage != .inCall)
                Toggle(tr("Hide People Without Video", comment: "The call window's More menu: participants whose camera is off are not shown."), isOn: Binding(get: { model.hidesWithoutVideo }, set: { model.setHidesWithoutVideo($0) }))
                    .disabled(model.stage != .inCall)
                Divider()
                Button(tr("Show Mini Window", comment: "The call window's menu item that shows the small call window.")) { MiniWindow.shared.show() }
                    .disabled(model.stage != .inCall)
            } label: {
                Image(systemName: "ellipsis").font(.title3).frame(width: 44, height: 44)
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .glassEffect(.regular.interactive(), in: .circle)
            .help(tr("More", comment: "The tooltip of the call window's menu button."))
            HStack(spacing: 0) {
                Button {
                    model.hangUp()
                } label: {
                    Image(systemName: "phone.down.fill").font(.title3).foregroundStyle(.white).frame(width: 56, height: 44)
                }
                .buttonStyle(.plain)
                .help(tr("Leave (⇧⌘H)", comment: "The tooltip of a call's red button that leaves the call, with its key."))
                .accessibilityLabel(tr("Leave", comment: "What VoiceOver calls a call's red button that leaves the call."))
                if model.canEndForEveryone {
                    Menu {
                        Button(tr("End Call for Everyone…", comment: "The menu beside a call's red button: ends the call for every participant, after asking.")) { model.askEndForEveryone() }
                    } label: {
                        Image(systemName: "chevron.up").font(.caption.weight(.semibold)).foregroundStyle(.white).frame(width: 24, height: 44)
                    }
                    .menuStyle(.button)
                    .buttonStyle(.plain)
                    .menuIndicator(.hidden)
                    .help(tr("End Call for Everyone", comment: "A moderator's way to end a call, for every participant."))
                    .accessibilityLabel(tr("End Call for Everyone", comment: "A moderator's way to end a call, for every participant."))
                }
            }
            .glassEffect(.regular.tint(.red).interactive(), in: .capsule)
        }
        .padding(.vertical, floats ? 0 : Self.barPadding)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { controlsSize = $0 }
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { controlsFrame = $0 }
        .onHover { hiding.pointerOn = $0 }
        .frame(maxWidth: floats ? nil : .infinity)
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

    /// Live transcription's latest line, in the core's words ("Bob: Good morning"), over the controls as Linux shows
    /// it: two lines at most, its newest words kept.
    private func captionLine(_ caption: String) -> some View {
        Text(caption)
            .lineLimit(2)
            .truncationMode(.head)
            .multilineTextAlignment(.center)
            .frame(maxWidth: 640)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .glassEffect(.regular, in: .rect(cornerRadius: 14))
            .accessibilityLabel(caption)
            .accessibilityAddTraits(.updatesFrequently)
    }

    /// Others' raised hands, in the core's words ("Bob raised a hand"), for a few seconds: in place over the controls,
    /// as "You are muted" is, since the Mac has no toasts.
    private func handNotice(_ words: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "hand.raised.fill").foregroundStyle(.yellow).accessibilityHidden(true)
            Text(words)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .glassEffect(.regular, in: .capsule)
        .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
        .accessibilityElement(children: .combine)
    }

    /// "You are muted", once per stretch of speech, with Unmute (docs/mac-design.md, "The call window").
    private var mutedNotice: some View {
        HStack(spacing: 12) {
            Image(systemName: "mic.slash.fill").foregroundStyle(.red)
            Text(tr("You are muted", comment: "The notice in the call window when one speaks while muted."))
            Button(tr("Unmute", comment: "A call's button that turns the microphone on.")) { model.unmuteFromNotice() }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .glassEffect(.regular, in: .capsule)
        .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
        .accessibilityElement(children: .combine)
    }
}

/// The call window's Chat inspector (docs/mac-design.md, "The call window"): the call's conversation as the main window
/// shows it, its timeline and composer (`ConversationPane`), so a full-screen call can still read and write. Its
/// timeline is a second view of the conversation where the main window shows it too (ARCHITECTURE.md, "One
/// conversation in two places"): one timeline and outbox, the draft following from one composer to the other, the
/// "New Messages" line in the same place. Opened as the inspector shows and closed as it goes; opened at the newest.
private struct CallChat: View {
    let token: String

    var body: some View {
        if let row = AppModel.shared.account.list.row(token) {
            CallChatPane(row: row)
        } else {
            ProgressView()
        }
    }
}

private struct CallChatPane: View {
    let row: ConversationRow
    @State private var timeline: TimelineModel

    init(row: ConversationRow) {
        self.row = row
        let isGroup = row.kind != .oneToOne && row.kind != .formerOneToOne && row.kind != .noteToSelf
        _timeline = State(initialValue: TimelineModel(token: row.token, name: row.name, isGroup: isGroup, account: AppModel.shared.account.account, besideCall: true))
    }

    var body: some View {
        ConversationPane(model: timeline, here: row.here)
    }
}

/// The call window's controls over video (docs/mac-design.md, "The call window"; `call_basics::controls_hide`): while
/// they float, they hide three seconds after the pointer last moved over the window, a key was pressed in it or it
/// came forward, each of which shows them again; not while a menu or the Reactions popover is open, the keyboard is
/// in them (Tab pressed since the last click), VoiceOver runs (asked each time), a line over them says something, or
/// the pointer rests on them. With Reduce Motion they go without fading.
@MainActor
@Observable
final class ControlsHiding {
    private(set) var shown = true
    /// The controls float over video: only then do they hide.
    var floating = false {
        didSet { if floating != oldValue { show() } }
    }
    var popoverOpen = false {
        didSet { if !popoverOpen && oldValue { show() } }
    }
    var saying = false {
        didSet { if saying && !oldValue { show() } }
    }
    var pointerOn = false
    @ObservationIgnored private var menusOpen = 0
    @ObservationIgnored private var tabbed = false
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var observers: [NSObjectProtocol] = []
    @ObservationIgnored private var monitor: Any?
    @ObservationIgnored private weak var window: NSWindow?

    /// Watches the call window's keys, clicks and coming forward, and the menus' tracking (the controls' menus are
    /// AppKit menus).
    func start(in window: NSWindow) {
        guard self.window !== window else { return }
        stop()
        self.window = window
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { self.menusOpen += 1 }
        })
        observers.append(center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated {
                self.menusOpen = max(0, self.menusOpen - 1)
                self.show()
            }
        })
        observers.append(center.addObserver(forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main) { _ in
            MainActor.assumeIsolated { self.show() }
        })
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown]) { [weak self] event in
            MainActor.assumeIsolated {
                guard let self, event.window === self.window else { return }
                if event.type == .leftMouseDown {
                    self.tabbed = false
                } else {
                    if event.keyCode == 48 { self.tabbed = true }
                    self.show()
                }
            }
            return event
        }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        window = nil
    }

    /// The controls show, and while they float hide again after the core's delay.
    func show() {
        if !shown { shown = true }
        timer?.invalidate()
        timer = nil
        guard floating else { return }
        timer = Timer.scheduledTimer(withTimeInterval: Double(miniTimings().controlsHideMs) / 1000, repeats: false) { _ in
            MainActor.assumeIsolated { self.timeUp() }
        }
    }

    /// The delay ran out: they hide unless something holds them up; moved meanwhile, the timer runs again.
    private func timeUp() {
        timer = nil
        let held = CallControlsHeld(menuOpen: menusOpen > 0 || popoverOpen, keyboardInside: tabbed,
                                    screenReader: NSWorkspace.shared.isVoiceOverEnabled, saying: saying, pointerOn: pointerOn)
        if callControlsHide(video: floating, held: held) { shown = false }
    }
}

/// The pager under a call's grid while it has more than one page, as Linux's: Previous Page, "1 of 2", Next Page, in a
/// glass capsule; Page Up and Page Down turn them too.
private struct Pager: View {
    static let height: CGFloat = 36
    let page: UInt32
    let pages: UInt32
    let turn: (Bool) -> Void

    var body: some View {
        HStack(spacing: 2) {
            arrow("chevron.left", help: tr("Previous Page (Page Up)", comment: "The buttons that move between pages of tiles in a call, with their keys. VoiceOver says the words before the parenthesis."), forward: false)
                .disabled(page == 0)
            Text(CallModel.pageWords(page: page, pages: pages))
                .monospacedDigit()
                .padding(.horizontal, 4)
            arrow("chevron.right", help: tr("Next Page (Page Down)", comment: "The buttons that move between pages of tiles in a call, with their keys. VoiceOver says the words before the parenthesis."), forward: true)
                .disabled(page + 1 >= pages)
        }
        .padding(.horizontal, 6)
        .frame(height: Self.height)
        .glassEffect(.regular, in: .capsule)
    }

    private func arrow(_ symbol: String, help: String, forward: Bool) -> some View {
        Button {
            turn(forward)
        } label: {
            Image(systemName: symbol).font(.body.weight(.semibold)).frame(width: 30, height: 30).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help)
        .accessibilityLabel(help.components(separatedBy: " (").first ?? help)
    }
}

/// The Reactions button: a popover of the server's emoji, six to a line, as Linux's and Talk's own picker; one chosen
/// goes to everyone and floats up here as "You".
private struct ReactionsButton: View {
    let model: CallModel
    @Binding var shown: Bool

    var body: some View {
        let words = tr("React", comment: "The button that sends an emoji as a reaction in a call.")
        Button {
            shown.toggle()
        } label: {
            Image(systemName: "face.smiling").font(.title3).frame(width: 44, height: 44)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .circle)
        .help(words)
        .accessibilityLabel(words)
        .disabled(model.stage != .inCall || model.reactions.isEmpty)
        .popover(isPresented: $shown, arrowEdge: .top) {
            LazyVGrid(columns: Array(repeating: GridItem(.fixed(38), spacing: 2), count: 6), spacing: 2) {
                ForEach(model.reactions, id: \.self) { emoji in
                    Button {
                        model.react(emoji)
                        shown = false
                    } label: {
                        Text(emoji).font(.system(size: 26)).frame(width: 38, height: 38).contentShape(Rectangle())
                    }
                    .buttonStyle(.borderless)
                    .help(emoji)
                }
            }
            .padding(8)
        }
    }
}

/// Reactions floating over the stage: from its lower left, spread so several at once do not cover each other, rising
/// and fading out (`FloatingReaction.seconds`), each with who sent it in a dark pill under it; with Reduce Motion they
/// fade where they are. Every click goes through to the tiles, and VoiceOver hears them as they come (`CallModel`).
private struct ReactionsLayer: View {
    let floating: [FloatingReaction]
    /// What is kept clear at the stage's foot: the controls, a strip of people under the stage.
    let clearance: CGFloat

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .bottomLeading) {
                ForEach(floating) { reaction in
                    FloatingReactionView(reaction: reaction, rise: max(0, min(geometry.size.height * 0.6, geometry.size.height - clearance - 80)))
                        .padding(.leading, 24 + min(CGFloat(reaction.id * 53 % 160), max(0, geometry.size.width - 120)))
                        .padding(.bottom, clearance)
                }
            }
            .frame(width: geometry.size.width, height: geometry.size.height, alignment: .bottomLeading)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private struct FloatingReactionView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var solid
    let reaction: FloatingReaction
    let rise: CGFloat
    @State private var risen = false
    @State private var faded = false

    var body: some View {
        VStack(spacing: 2) {
            Text(reaction.emoji).font(.system(size: 44))
            Text(reaction.name)
                .font(.caption.weight(.medium))
                .foregroundStyle(.white)
                .lineLimit(1)
                .frame(maxWidth: 120)
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(solid ? Color.black : Color.black.opacity(0.55), in: Capsule())
                .fixedSize(horizontal: false, vertical: true)
        }
        .offset(y: risen && !reduceMotion ? -rise : 0)
        .opacity(faded ? 0 : 1)
        .onAppear {
            withAnimation(.easeOut(duration: FloatingReaction.seconds)) { risen = true }
            withAnimation(.easeIn(duration: FloatingReaction.seconds * 0.3).delay(FloatingReaction.seconds * 0.7)) { faded = true }
        }
    }
}

/// The chevron beside Mute: the microphones and the speakers, System Default first, kept as Settings' choice.
private struct DevicesMenu: View {
    let model: CallModel
    private var settings: SettingsModel { SettingsModel.shared }

    var body: some View {
        Menu {
            Section(tr("Microphone", comment: "The heading over the microphones, in a call's menus and the join sheet.")) {
                device(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's."), chosen: settings.app.microphone.isEmpty) { model.choose(microphone: "") }
                ForEach(Devices.microphones(), id: \.self) { name in
                    device(name, chosen: settings.app.microphone == name) { model.choose(microphone: name) }
                }
            }
            Section(tr("Speakers", comment: "The heading over the speakers, in a call's menus and the join sheet.")) {
                device(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's."), chosen: settings.app.speakers.isEmpty) { model.choose(speakers: "") }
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
        .help(tr("Microphone and Speakers", comment: "The tooltip of the call window's menu of microphones and speakers."))
        // Its symbol's name would be its name ("Go Up").
        .accessibilityLabel(tr("Microphone and Speakers", comment: "The tooltip of the call window's menu of microphones and speakers."))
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
            Section(tr("Camera", comment: "The heading over the cameras, in a call's menu.")) {
                Toggle(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's."), isOn: Binding(get: { settings.app.camera.isEmpty }, set: { if $0 { model.choose(camera: "") } }))
                ForEach(Devices.cameras(), id: \.self) { name in
                    Toggle(name, isOn: Binding(get: { settings.app.camera == name }, set: { if $0 { model.choose(camera: name) } }))
                }
            }
            Divider()
            Button(tr("Video Effects…", comment: "The call window's menu item that opens macOS's Video Effects, as macOS names them.")) { SystemCaptureMenus.show(.videoEffects, camera: Devices.camera(named: settings.app.camera)) }
        } label: {
            Image(systemName: "chevron.up").font(.caption.weight(.semibold)).frame(width: 26, height: 44)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .help(tr("Cameras and Video Effects", comment: "The tooltip of the call window's menu of cameras."))
        // Its symbol's name would be its name ("Go Up").
        .accessibilityLabel(tr("Cameras and Video Effects", comment: "The tooltip of the call window's menu of cameras."))
    }
}

/// A tile's click, its menu and its double click (DESIGN.md, "The call window"; Linux's tile menu): a click puts it on
/// the stage and takes it back; its menu (a right click, or its button in the upper right corner while the pointer is
/// over it, as Linux's) has what the core offers for it now (`CallModel.tileMenus`: Put on Stage or Back to Layout, Pin
/// for Me or Unpin, Open in New Window for a shared screen, Hide My Video on one's own), also VoiceOver's actions on the
/// tile; a double click on a shared screen opens it in a window of its own.
private struct TileMenu: ViewModifier {
    let key: String
    let model: CallModel
    @State private var hovering = false

    private var items: [CallTileItem] { model.tileMenus[key] ?? [] }
    private var screen: Bool { key.hasPrefix("screen:") }

    func body(content: Content) -> some View {
        clicks(content)
            .contextMenu {
                ForEach(items, id: \.action) { item in
                    Button(item.label) { model.perform(item.action, on: key) }
                }
            }
            .overlay(alignment: .topTrailing) {
                if !items.isEmpty {
                    Menu {
                        ForEach(items, id: \.action) { item in
                            Button(item.label) { model.perform(item.action, on: key) }
                        }
                    } label: {
                        Image(systemName: "ellipsis").font(.body.weight(.semibold)).frame(width: 28, height: 28).contentShape(Circle())
                    }
                    .menuStyle(.button)
                    .buttonStyle(.plain)
                    .menuIndicator(.hidden)
                    .glassEffect(.regular.interactive(), in: .circle)
                    .help(tr("Tile Menu", comment: "The tooltip of the button that opens the menu of a participant's tile in a call."))
                    .padding(8)
                    .opacity(hovering ? 1 : 0)
                    // VoiceOver has the same items as the tile's actions.
                    .accessibilityHidden(true)
                }
            }
            .onHover { hovering = $0 }
            .accessibilityActions {
                ForEach(items, id: \.action) { item in
                    Button(item.label) { model.perform(item.action, on: key) }
                }
            }
    }
}

extension TileMenu {
    /// A shared screen's tile takes a double click too (which holds its single click back a moment); a person's only
    /// the click.
    @ViewBuilder fileprivate func clicks(_ content: Content) -> some View {
        if screen {
            content
                .onTapGesture(count: 2) { model.openShare(key) }
                .onTapGesture { model.click(key) }
        } else {
            content.onTapGesture { model.click(key) }
        }
    }
}

extension EnvironmentValues {
    /// Where the call window's floating controls are while they show over the stage, in its coordinates
    /// (`CallWindowView.space`): the tiles' names they would cover sit above them.
    @Entry var callControlsCover: CGRect? = nil
}

/// A tile's frame: dark, rounded, the picture centred, the name in a pill at the foot, a raised hand with its number
/// at the top, a blue ring while speaking. VoiceOver reads it as one line: "Carol Weber, speaking, camera on".
private struct TileFrame<Picture: View>: View {
    @Environment(\.accessibilityReduceTransparency) private var solid
    @Environment(\.colorSchemeContrast) private var contrast
    let name: String
    let muted: Bool
    let speaking: Bool
    /// The person's camera is on (their picture may still be on its way).
    var cameraOn = false
    /// The raised hand's words ("Hand 2 of 3"), empty while lowered.
    var hand = ""
    /// The hand's place in the order, from 1.
    var handNumber: UInt32 = 0
    /// Pinned for oneself (Pin for Me): a pin in the name's pill.
    var pinned = false
    @ViewBuilder let picture: Picture
    @Environment(\.callControlsCover) private var cover
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var tileFrame = CGRect.zero
    @State private var pillSize = CGSize.zero

    /// How far the name's pill sits from the tile's foot.
    static var nameMargin: CGFloat { 8 }

    var body: some View {
        RoundedRectangle(cornerRadius: 14)
            .fill(Color(white: 0.16))
            .overlay { picture.clipShape(RoundedRectangle(cornerRadius: 14)) }
            .overlay(alignment: .bottomLeading) {
                HStack(spacing: 5) {
                    if muted { Image(systemName: "mic.slash.fill").foregroundStyle(.red) }
                    Text(name).lineLimit(1)
                    if pinned {
                        Image(systemName: "pin.fill")
                            .help(tr("Pinned for you", comment: "The tooltip of the pin on a tile one pinned to the stage of a call, for oneself alone."))
                    }
                }
                .font(.callout)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(solid || contrast == .increased ? Color.black : Color.black.opacity(0.45), in: Capsule())
                .onGeometryChange(for: CGSize.self) { $0.size } action: { pillSize = $0 }
                .padding(.horizontal, Self.nameMargin)
                .padding(.bottom, nameLift)
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: nameLift)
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
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(CallWindowView.space)) } action: { tileFrame = $0 }
            .contentShape(RoundedRectangle(cornerRadius: 14))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(spoken)
            .accessibilityAddTraits(.isButton)
    }

    /// The name's distance from the tile's foot: above the floating controls while they show over it, as Linux lifts
    /// its names; only a name they would cover moves, and never out of its own tile.
    private var nameLift: CGFloat {
        guard let cover, tileFrame.width > 0 else { return Self.nameMargin }
        let left = tileFrame.minX + Self.nameMargin
        let right = left + pillSize.width
        let beside = right <= cover.minX || left >= cover.maxX
        guard !beside, tileFrame.maxY > cover.minY else { return Self.nameMargin }
        let highest = tileFrame.height - pillSize.height - Self.nameMargin
        return max(Self.nameMargin, min((tileFrame.maxY - cover.minY).rounded(.up) + Self.nameMargin, highest))
    }

    /// What VoiceOver reads for the tile: its name, then each state that holds.
    private var spoken: String {
        var words = [name]
        if pinned { words.append(tr("pinned", comment: "What VoiceOver adds after a call tile's name while one pinned it for oneself.")) }
        if muted { words.append(tr("muted", comment: "What VoiceOver adds after a call tile's name while that person's microphone is off.")) }
        if speaking { words.append(tr("speaking", comment: "What VoiceOver adds after a call tile's name while that person speaks.")) }
        if cameraOn { words.append(tr("camera on", comment: "What VoiceOver adds after a call tile's name while that person's camera is on.")) }
        if !hand.isEmpty { words.append(hand) }
        return words.joined(separator: ", ")
    }
}

private struct OwnTile: View {
    let model: CallModel
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let me = AppModel.shared.account.details
        TileFrame(name: tr("You", comment: "One's own tile's name in a call."), muted: model.muted, speaking: model.ownSpeaking && !model.muted, cameraOn: model.cameraOn, hand: model.ownHandWords, handNumber: model.ownHand) {
            if model.cameraOn && model.pictured.contains(VideoTiles.own) {
                VideoTile(key: VideoTiles.own, mirrored: !LaunchArguments.current.testCamera)
            } else {
                PictureCircle(drawn: drawn, fallback: .initials(me?.displayName ?? tr("You", comment: "One's own tile's name in a call.")), size: 72)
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
    var pinned = false
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        TileFrame(name: person.name, muted: !person.microphoneOn, speaking: speaking && person.microphoneOn, cameraOn: person.cameraOn, hand: person.handWords, handNumber: person.hand, pinned: pinned) {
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
            Text(tr("Join the Call", comment: "The title of the sheet before joining a call, with the camera and microphone.")).font(.title2.weight(.semibold))
            Text(model.plan?.name ?? "").foregroundStyle(.secondary)
            ZStack {
                RoundedRectangle(cornerRadius: 12).fill(Color(white: 0.12))
                if model.cameraOn && model.pictured.contains(VideoTiles.own) {
                    VideoTile(key: VideoTiles.own, mirrored: !LaunchArguments.current.testCamera)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                } else if model.cameraOn {
                    ProgressView()
                } else {
                    Label(model.cameraProblem ?? tr("Camera Off", comment: "The join sheet's preview while the camera is off."), systemImage: "video.slash.fill").foregroundStyle(.secondary).padding()
                }
            }
            .frame(width: 284, height: 160)
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .combine)
            .accessibilityLabel(tr("Camera Preview", comment: "What VoiceOver calls the camera's picture in Settings, Audio and Video."))
            Form {
                Toggle(tr("Camera", comment: "The join sheet's switch for the camera."), isOn: Binding(get: { model.cameraOn }, set: { on in Task { await model.setCamera(on) } }))
                Picker(tr("Camera Device", comment: "The join sheet's choice of camera."), selection: Binding(get: { settings.app.camera }, set: { model.choose(camera: $0) })) {
                    Text(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's.")).tag("")
                    Divider()
                    ForEach(Devices.cameras(), id: \.self) { Text($0).tag($0) }
                }
                Picker(tr("Microphone", comment: "The heading over the microphones, in a call's menus and the join sheet."), selection: Binding(get: { settings.app.microphone }, set: { model.choose(microphone: $0) })) {
                    Text(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's.")).tag("")
                    Divider()
                    ForEach(Devices.microphones(), id: \.self) { Text($0).tag($0) }
                }
                LabeledContent(tr("Input Level", comment: "Settings, Audio and Video: the microphone's level meter, and its name for VoiceOver.")) {
                    if model.microphoneRefused {
                        Text(tr("Not allowed: System Settings, Privacy & Security, Microphone", comment: "Settings, Audio and Video, when the microphone is not allowed: where macOS allows it, as its System Settings names the places.")).foregroundStyle(.secondary)
                    } else {
                        Gauge(value: model.meter) { EmptyView() }
                            .gaugeStyle(.accessoryLinearCapacity)
                            .tint(.green)
                            .frame(width: 200)
                            .accessibilityLabel(tr("Input Level", comment: "Settings, Audio and Video: the microphone's level meter, and its name for VoiceOver."))
                    }
                }
                Picker(tr("Speakers", comment: "The heading over the speakers, in a call's menus and the join sheet."), selection: Binding(get: { settings.app.speakers }, set: { model.choose(speakers: $0) })) {
                    Text(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's.")).tag("")
                    Divider()
                    ForEach(Devices.speakers().map(\.name), id: \.self) { Text($0).tag($0) }
                }
                Toggle(tr("Join Muted", comment: "The join sheet's switch: join the call with the microphone off."), isOn: $model.joinMuted)
            }
            .formStyle(.grouped)
            if let line = model.plan?.recordingLine {
                Label(line, systemImage: "record.circle").foregroundStyle(.red)
            }
            HStack {
                Spacer()
                Button(tr("Cancel", comment: "The button that closes a sheet without doing anything."), role: .cancel) { model.hangUp() }
                    .keyboardShortcut(.cancelAction)
                Button(model.plan?.joinLabel ?? tr("Join", comment: "The join sheet's button that joins the call.")) { model.join() }
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
                    .tint(.green)
            }
        }
        .padding(20)
        .frame(width: 440)
    }
}

/// The call window's mark while the server records the call (docs/mac-design.md, "The call window"): a red dot and
/// "Recording" in a capsule tinted red, "Recording Soon" while it starts, and "Recording Failed" with a warning sign for
/// the dot once it failed, as Linux's header has it. The words and the tooltip are the core's
/// (`call_basics::Recording`); VoiceOver reads its words, and hears its changes from `CallModel`.
struct RecordingBadge: View {
    let recording: CallRecording

    var body: some View {
        let mark = recordingMark(recording: recording)
        HStack(spacing: 6) {
            // The words say it all to VoiceOver: the dot and the sign are left out.
            Group {
                if recording == .failed {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.yellow)
                } else {
                    Circle().fill(.red).frame(width: 8, height: 8)
                }
            }
            .accessibilityHidden(true)
            Text(mark.label).foregroundStyle(recording == .failed ? Color.primary : Color.red)
        }
        .font(.callout.weight(.semibold))
        .padding(.leading, 8).padding(.trailing, 10).padding(.vertical, 4)
        .background(Color.red.opacity(0.18), in: .capsule)
        .fixedSize()
        .help(mark.tooltip)
    }
}
