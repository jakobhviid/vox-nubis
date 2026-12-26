import SwiftUI
import VoxCore

/// Breakout Rooms… (Conversation > Breakout Rooms…, Go To; docs/mac-design.md, "Breakout Rooms"), the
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
            SheetTitle(text: tr("Breakout Rooms", comment: "The title of the sheet that manages breakout rooms.")).padding(.top, 16)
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
            ToolbarItem(placement: .confirmationAction) { Button(tr("Done", comment: "The button that closes a sheet.")) { dismiss() } }
        }
        .alert(tr("Rename Room", comment: "The title of the question that renames a breakout room."), isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }), presenting: renaming) { room in
            TextField(tr("Name", comment: "Rename Room: the field for the room's name."), text: $newName)
            Button(tr("Rename", comment: "Rename Room: the button that renames the room.")) { rename(room) }
                .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty || newName.trimmingCharacters(in: .whitespaces) == room.name)
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
        }
        .alert(tr("Remove Breakout Rooms?", comment: "The question before the breakout rooms are removed."), isPresented: $confirmingRemove) {
            Button(tr("Remove", comment: "The button that removes the breakout rooms, in its question."), role: .destructive) {
                act(tr("Removed the breakout rooms", comment: "Said once the breakout rooms are removed.")) { try await account.removeBreakoutRooms(parent: model.token) }
            }
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
        } message: {
            Text(tr("The rooms are deleted, with their messages.", comment: "Below the question before the breakout rooms are removed."))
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
                LabeledContent(tr("Rooms", comment: "New Breakout Rooms: the number of rooms to make."), value: "\(amount)")
            }
            Picker(tr("Participants", comment: "New Breakout Rooms: how participants are put in the rooms."), selection: $mode) {
                ForEach(modes, id: \.mode) { choice in
                    Text(choice.label).tag(choice.mode)
                }
            }
            Button(tr("Create Rooms", comment: "New Breakout Rooms: the button that makes the rooms.")) {
                let placed = mode == .manual ? self.placed.filter { $0.value < UInt32(amount) } : [:]
                act(nil) { try await account.configureBreakoutRooms(parent: model.token, mode: mode, amount: UInt32(amount), placed: placed) }
            }
            .disabled(busy)
        } header: {
            Text(tr("New Breakout Rooms", comment: "The heading over the form that makes breakout rooms."))
        } footer: {
            VStack(alignment: .leading, spacing: 2) {
                Text(modes.first { $0.mode == mode }?.about ?? "")
                Text(tr("Split the participants into smaller conversations for a while, then bring them back.", comment: "Under New Breakout Rooms."))
            }
            .font(.caption).foregroundStyle(.secondary)
        }
    }

    // MARK: Once made

    @ViewBuilder private func configured(_ state: BreakoutState) -> some View {
        Section {
            Button(state.started ? tr("Close Rooms", comment: "Breakout Rooms: brings everyone back to the main room.") : tr("Open Rooms", comment: "Breakout Rooms: sends the participants to their rooms.")) {
                if state.started {
                    act(tr("Everyone is back in the main room", comment: "Said once the breakout rooms are closed.")) { try await account.stopBreakoutRooms(parent: model.token) }
                } else {
                    act(tr("The breakout rooms are open", comment: "Said once the breakout rooms are opened.")) { try await account.startBreakoutRooms(parent: model.token) }
                }
            }
            .disabled(busy)
        } header: {
            Text(state.started ? tr("Open", context: "rooms", comment: "The heading over breakout rooms that are open (participants are in them).") : tr("Closed", context: "rooms", comment: "The heading over breakout rooms that are closed (nobody is in them)."))
        } footer: {
            Text(tr(one: "{count} room", other: "{count} rooms", count: state.rooms.count, comment: "How many breakout rooms there are, before how participants are put in them (3 rooms · Automatic).") + " · " + state.modeLabel)
                .font(.caption).foregroundStyle(.secondary)
        }
        let asking = state.rooms.filter(\.askingForHelp)
        if !asking.isEmpty {
            Section(tr("Asking for Help", comment: "The breakout rooms whose participants asked a moderator for help.")) {
                ForEach(asking, id: \.token) { room in
                    HStack {
                        Label(room.name, systemImage: "questionmark.circle").foregroundStyle(.orange)
                        Spacer()
                        Button(tr("Dismiss", comment: "Breakout Rooms: ends a room's request for help without joining it.")) { act(nil) { try await account.dismissHelp(room: room.token) } }
                        Button(tr("Join", comment: "Breakout Rooms: joins a room.")) { join(room.token) }
                    }
                }
            }
        }
        Section(tr("Rooms", comment: "Breakout Rooms: the heading over the rooms.")) {
            ForEach(state.rooms, id: \.token) { room in
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 4) {
                            if room.askingForHelp { Image(systemName: "questionmark.circle").foregroundStyle(.orange) }
                            Text(room.name)
                        }
                        Text(room.members.isEmpty ? tr("Nobody yet", comment: "Under a breakout room nobody is in yet.") : room.members.joined(separator: ", "))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(tr("Rename…", comment: "Breakout Rooms: renames a room.")) { newName = room.name; renaming = room }.controlSize(.small)
                    Button(tr("Join", comment: "Breakout Rooms: joins a room.")) { join(room.token) }.controlSize(.small)
                }
                .accessibilityElement(children: .combine)
                .accessibilityAction(named: tr("Rename", comment: "Rename Room: the button that renames the room.")) { newName = room.name; renaming = room }
                .accessibilityAction(named: tr("Join", comment: "Breakout Rooms: joins a room.")) { join(room.token) }
            }
        }
        Section(tr("Message All Rooms", comment: "Breakout Rooms: the heading over the message sent to every room.")) {
            HStack {
                TextField(tr("Message", comment: "The name of the field of a message's text."), text: $message, prompt: Text(tr("A message to every room", comment: "Breakout Rooms: the placeholder of the message sent to every room.")))
                    .labelsHidden()
                    .onSubmit { broadcast() }
                Button(tr("Send", comment: "Breakout Rooms: sends the message to every room.")) { broadcast() }
                    .disabled(busy || message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        // Removing open rooms would end the calls in them: closing comes first, as on Linux.
        if !state.started {
            Section {
                Button(tr("Remove Breakout Rooms…", comment: "Breakout Rooms: removes the rooms, after asking."), role: .destructive) { confirmingRemove = true }.disabled(busy)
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
                    Text(tr("Nobody to place: only users who are not moderators go to a room.", comment: "Breakout Rooms, Who Goes Where, when nobody can be put in a room.")).foregroundStyle(.secondary)
                }
                ForEach(state.people, id: \.attendeeId) { person in
                    Picker(person.name, selection: Binding(get: { placed[person.attendeeId].map { Int($0) } ?? -1 }, set: { room in
                        placed[person.attendeeId] = room < 0 ? nil : UInt32(room)
                    })) {
                        Text(tr("No Room", comment: "The choice that puts a participant in no breakout room.")).tag(-1)
                        ForEach(Array(names.enumerated()), id: \.offset) { index, name in
                            Text(name).tag(index)
                        }
                    }
                }
                if state.configured {
                    Button(tr("Apply Changes", comment: "Breakout Rooms, Who Goes Where: moves the participants as chosen.")) {
                        let placed = self.placed
                        act(nil) { try await account.placeInBreakoutRooms(parent: model.token, placed: placed) }
                    }
                    .disabled(busy || !changed(state))
                }
            } header: {
                Text(tr("Who Goes Where", comment: "Breakout Rooms: the heading over which room each participant goes to."))
            } footer: {
                Text(tr("Moderators are in every room. Guests stay in the main room.", comment: "Breakout Rooms, under Who Goes Where.")).font(.caption).foregroundStyle(.secondary)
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
        act(tr("Sent to every room", comment: "Said once the message is sent to every breakout room.")) { try await account.broadcastToBreakoutRooms(parent: model.token, text: text) }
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

/// The bar over a breakout room, or over a main room whose rooms are open (docs/mac-design.md, "Breakout Rooms";
/// Linux's banner): what the account's place is, Ask for Help (or Withdraw Request) for a participant in a room,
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
                if choices.isEmpty { Button(tr("No Rooms", comment: "The dimmed item of the breakout rooms bar's menu while there are none.")) {}.disabled(true) }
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

    /// From this conversation to another: the call moves along when this client is in this conversation's call (as
    /// Linux's bar), else the other is opened.
    private func go(to target: String) {
        if movesCall(to: target) { return }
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
                if !movesCall(to: joined) { AppModel.shared.account.list.open(joined) }
            } catch {
                model.problem = error.localizedDescription
            }
            busy = false
        }
    }
}

extension BreakoutBar {
    /// This client's call is in the bar's conversation: it moves to `target`'s, which opens it too.
    fileprivate func movesCall(to target: String) -> Bool {
        let calls = CallModel.shared
        guard calls.active, calls.token == token else { return false }
        calls.move(to: target)
        return true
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
