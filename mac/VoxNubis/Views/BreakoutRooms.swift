import SwiftUI
import VoxCore

/// Breakout Rooms… (Conversation > Breakout Rooms…, Go To; docs/mac-design.md, "Polls, Breakout Rooms"), the
/// moderators' sheet, as Linux's dialog: before any rooms, how many and how they are filled (with who goes where when
/// the moderator places people); once made, open or close them, the rooms asking for help (Dismiss, Join), each room
/// with who is in it (Rename…, Join), a message to every room, who goes where with Apply Changes, and Remove Breakout
/// Rooms… while they are closed. Who may manage them is the core's (`Here.breakoutRooms`); what is where, the draft
/// and what applying it takes are `vox_core::breakout`'s. Requests for help and who is where change while it is
/// open: it is fetched again every 10 seconds while nothing is being changed.
struct BreakoutRoomsSheet: View {
    let model: TimelineModel
    @Environment(\.dismiss) private var dismiss
    @State private var state: BreakoutState?
    @State private var failure: String?
    @State private var notice: String?
    @State private var busy = false
    /// The draft: how many rooms and how they are filled (before they are made), and who goes where.
    @State private var mode = RoomMode.automatic
    @State private var amount = 2
    @State private var placed: [Int64: UInt32] = [:]
    @State private var message = ""
    @State private var renaming: BreakoutRoom?
    @State private var newName = ""
    @State private var confirmingRemove = false

    private var account: Account { model.accountForDetails }
    private let modes = breakoutModes()
    private let limits = breakoutRoomLimits()

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle(text: "Breakout Rooms").padding(.top, 16)
            if let state {
                Form {
                    if state.configured { configured(state) } else { new(state) }
                    assignments(state)
                }
                .formStyle(.grouped)
            } else if failure == nil {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if let shown = failure ?? notice {
                Text(shown).font(.callout).foregroundStyle(failure == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                    .lineLimit(3).padding(.horizontal, 20).padding(.vertical, 6)
            }
        }
        .frame(width: 480, height: 620)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
        }
        .alert("Rename Room", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }), presenting: renaming) { room in
            TextField("Name", text: $newName)
            Button("Rename") { rename(room) }
                .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty || newName.trimmingCharacters(in: .whitespaces) == room.name)
            Button("Cancel", role: .cancel) {}
        }
        .alert("Remove Breakout Rooms?", isPresented: $confirmingRemove) {
            Button("Remove", role: .destructive) {
                act("Removed the breakout rooms") { try await account.removeBreakoutRooms(parent: model.token) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The rooms are deleted, with their messages.")
        }
        .task {
            await load(fresh: true)
            // Requests for help and who joined which room change while it is open.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(10))
                if !Task.isCancelled && !editing { await load(fresh: false) }
            }
        }
    }

    // MARK: Before the rooms

    @ViewBuilder private func new(_ state: BreakoutState) -> some View {
        Section {
            Stepper(value: $amount, in: Int(limits.first ?? 1)...Int(limits.last ?? 20)) {
                LabeledContent("Rooms", value: "\(amount)")
            }
            Picker("Participants", selection: $mode) {
                ForEach(modes, id: \.mode) { choice in
                    Text(choice.label).tag(choice.mode)
                }
            }
            Button("Create Rooms") {
                let placed = mode == .manual ? self.placed.filter { $0.value < UInt32(amount) } : [:]
                act(nil) { try await account.configureBreakoutRooms(parent: model.token, mode: mode, amount: UInt32(amount), placed: placed) }
            }
            .disabled(busy)
        } header: {
            Text("New Breakout Rooms")
        } footer: {
            VStack(alignment: .leading, spacing: 2) {
                Text(modes.first { $0.mode == mode }?.about ?? "")
                Text("Split the participants into smaller conversations for a while, then bring them back.")
            }
            .font(.caption).foregroundStyle(.secondary)
        }
    }

    // MARK: Once made

    @ViewBuilder private func configured(_ state: BreakoutState) -> some View {
        Section {
            Button(state.started ? "Close Rooms" : "Open Rooms") {
                if state.started {
                    act("Everyone is back in the main room") { try await account.stopBreakoutRooms(parent: model.token) }
                } else {
                    act("The breakout rooms are open") { try await account.startBreakoutRooms(parent: model.token) }
                }
            }
            .disabled(busy)
        } header: {
            Text(state.started ? "Open" : "Closed")
        } footer: {
            Text("\(state.rooms.count == 1 ? "1 room" : "\(state.rooms.count) rooms") · \(state.modeLabel)")
                .font(.caption).foregroundStyle(.secondary)
        }
        let asking = state.rooms.filter(\.askingForHelp)
        if !asking.isEmpty {
            Section("Asking for Help") {
                ForEach(asking, id: \.token) { room in
                    HStack {
                        Label(room.name, systemImage: "questionmark.circle").foregroundStyle(.orange)
                        Spacer()
                        Button("Dismiss") { act(nil) { try await account.dismissHelp(room: room.token) } }
                        Button("Join") { join(room.token) }
                    }
                }
            }
        }
        Section("Rooms") {
            ForEach(state.rooms, id: \.token) { room in
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 4) {
                            if room.askingForHelp { Image(systemName: "questionmark.circle").foregroundStyle(.orange) }
                            Text(room.name)
                        }
                        Text(room.members.isEmpty ? "Nobody yet" : room.members.joined(separator: ", "))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Rename…") { newName = room.name; renaming = room }.controlSize(.small)
                    Button("Join") { join(room.token) }.controlSize(.small)
                }
                .accessibilityElement(children: .combine)
                .accessibilityAction(named: "Rename") { newName = room.name; renaming = room }
                .accessibilityAction(named: "Join") { join(room.token) }
            }
        }
        Section("Message All Rooms") {
            HStack {
                TextField("Message", text: $message, prompt: Text("A message to every room"))
                    .labelsHidden()
                    .onSubmit { broadcast() }
                Button("Send") { broadcast() }
                    .disabled(busy || message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        // Removing open rooms would end the calls in them: closing comes first, as on Linux.
        if !state.started {
            Section {
                Button("Remove Breakout Rooms…", role: .destructive) { confirmingRemove = true }.disabled(busy)
            }
        }
    }

    /// Who goes where: with rooms made, the rooms people are in, to change and apply; before, in manual mode, the
    /// rooms they are made with.
    @ViewBuilder private func assignments(_ state: BreakoutState) -> some View {
        if state.configured || mode == .manual {
            let names = state.configured ? state.rooms.map(\.name) : (1...max(1, amount)).map { breakoutDraftRoomName(number: UInt32($0)) }
            Section {
                if state.people.isEmpty {
                    Text("Nobody to place: only users who are not moderators go to a room.").foregroundStyle(.secondary)
                }
                ForEach(state.people, id: \.attendeeId) { person in
                    Picker(person.name, selection: Binding(get: { placed[person.attendeeId].map { Int($0) } ?? -1 }, set: { room in
                        placed[person.attendeeId] = room < 0 ? nil : UInt32(room)
                    })) {
                        Text("No Room").tag(-1)
                        ForEach(Array(names.enumerated()), id: \.offset) { index, name in
                            Text(name).tag(index)
                        }
                    }
                }
                if state.configured {
                    Button("Apply Changes") {
                        let placed = self.placed
                        act(nil) { try await account.placeInBreakoutRooms(parent: model.token, placed: placed) }
                    }
                    .disabled(busy || !changed(state))
                }
            } header: {
                Text("Who Goes Where")
            } footer: {
                Text("Moderators are in every room. Guests stay in the main room.").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    // MARK: Doing

    /// Whether the moderator is in the middle of something a fetch would lose.
    private var editing: Bool {
        guard let state else { return true }
        return busy || !state.configured || !message.isEmpty || renaming != nil || changed(state)
    }

    /// Who goes where differs from the server's.
    private func changed(_ state: BreakoutState) -> Bool {
        let now = Dictionary(uniqueKeysWithValues: state.people.compactMap { person in person.room.map { (person.attendeeId, $0) } })
        return now != placed
    }

    private func load(fresh: Bool) async {
        do {
            let loaded = try await account.breakoutRooms(parent: model.token)
            let wasConfigured = state?.configured == true
            if fresh || loaded.configured || wasConfigured {
                placed = Dictionary(uniqueKeysWithValues: loaded.people.compactMap { person in person.room.map { (person.attendeeId, $0) } })
                if loaded.configured {
                    mode = loaded.mode
                    amount = loaded.rooms.count
                }
            }
            state = loaded
            failure = nil
        } catch {
            failure = error.localizedDescription
        }
    }

    /// A change on the server, then the sheet from what the server has; `done` said in passing.
    private func act(_ done: String?, _ work: @escaping () async throws -> Void) {
        busy = true
        failure = nil
        notice = nil
        Task {
            do {
                try await work()
                notice = done
                Log.app.info("breakout rooms: a change was taken")
            } catch {
                failure = error.localizedDescription
            }
            busy = false
            await load(fresh: true)
        }
    }

    private func broadcast() {
        let text = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        message = ""
        act("Sent to every room") { try await account.broadcastToBreakoutRooms(parent: model.token, text: text) }
    }

    private func rename(_ room: BreakoutRoom) {
        let name = newName
        act(nil) { try await account.renameBreakoutRoom(room: room.token, name: name) }
    }

    /// Joins a room as a moderator (they are in every room): it opens in the window.
    private func join(_ token: String) {
        Task {
            do {
                try await account.holdConversation(token: token)
                dismiss()
                AppModel.shared.account.list.open(token)
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}

/// The bar over a breakout room, or over a main room whose rooms are open (docs/mac-design.md, "Polls, Breakout
/// Rooms"; Linux's banner): what the account's place is, Ask for Help (or Withdraw Request) for a participant in a room,
/// and Back to Main Room, Go to Your Room or Choose a Room. Its words and what it offers are the core's
/// (`vox_core::breakout::Place::banner`), kept on the timeline's model by `BreakoutBannerLoader`.
struct BreakoutBar: View {
    let model: TimelineModel
    @State private var choices: [BreakoutRoom] = []
    @State private var busy = false

    private var token: String { model.token }
    private var account: Account { model.accountForDetails }

    var body: some View {
        if let banner = model.breakoutBanner {
            HStack(spacing: 8) {
                Image(systemName: banner.askingForHelp ? "questionmark.circle.fill" : "rectangle.split.3x1")
                    .foregroundStyle(banner.askingForHelp ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                Text(banner.title).lineLimit(2)
                Spacer(minLength: 0)
                if let help = banner.help {
                    Button(help) { askForHelp(!banner.askingForHelp) }.disabled(busy)
                }
                if let go = banner.go, let goTo = banner.goTo { goButton(go, goTo) }
            }
            .padding(.horizontal, 12).padding(.vertical, 7)
            .glassEffect(.regular, in: .rect(cornerRadius: 12))
            .accessibilityElement(children: .contain)
            .accessibilityLabel(banner.title)
        }
    }

    @ViewBuilder private func goButton(_ title: String, _ goTo: BreakoutGo) -> some View {
        switch goTo {
        case .parent(let token), .room(let token):
            Button(title) { go(to: token) }.buttonStyle(.borderedProminent).disabled(busy)
        case .choose(let parent):
            Menu(title) {
                ForEach(choices, id: \.token) { room in
                    Button(room.name) { choose(room.token, in: parent) }
                }
                if choices.isEmpty { Button("No Rooms") {}.disabled(true) }
            }
            .fixedSize()
            .task(id: parent) { choices = (try? await account.breakoutRoomChoices(parent: parent)) ?? [] }
        }
    }

    private func askForHelp(_ asking: Bool) {
        busy = true
        Task {
            do {
                try await account.setAskingForHelp(token: token, asking: asking)
                await BreakoutBannerLoader.load(into: model)
            } catch {
                model.problem = error.localizedDescription
            }
            busy = false
        }
    }

    private func go(to target: String) {
        busy = true
        Task {
            do {
                try await account.holdConversation(token: target)
                AppModel.shared.account.list.open(target)
                Log.app.info("breakout rooms: went to another room")
            } catch {
                model.problem = error.localizedDescription
            }
            busy = false
        }
    }

    private func choose(_ room: String, in parent: String) {
        busy = true
        Task {
            do {
                let joined = try await account.switchBreakoutRoom(parent: parent, target: room)
                AppModel.shared.account.list.open(joined)
            } catch {
                model.problem = error.localizedDescription
            }
            busy = false
        }
    }
}

/// Keeps the breakout bar's banner on the timeline's model, asked again with each change of the list. A view that is
/// always on screen (the timeline's background), since the bar itself is not there while it has nothing to say.
struct BreakoutBannerLoader: View {
    let model: TimelineModel
    /// Read so the banner follows each change of the list.
    private var generation: Int { AppModel.shared.account.list.generation }

    var body: some View {
        Color.clear
            .accessibilityHidden(true)
            .task(id: generation) {
                // A moment later, so a burst of changes asks once.
                try? await Task.sleep(for: .milliseconds(300))
                guard !Task.isCancelled else { return }
                await Self.load(into: model)
            }
    }

    static func load(into model: TimelineModel) async {
        model.breakoutBanner = (try? await model.accountForDetails.breakoutBanner(token: model.token)) ?? nil
    }
}
