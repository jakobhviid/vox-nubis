import AppKit
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// The conversation's details, the split view's inspector at its trailing edge, 300 points wide (docs/mac-design.md,
/// "The details inspector"): the picture, name and description at the top with Edit… for moderators, then a segmented
/// control with three tabs, Info, People and Shared, as Xcode's and Keynote's inspectors have tabs where Linux pushes
/// pages, so each part is one click from any other. What it offers is the core's (`DetailsModel.offers`); what is not
/// offered is not shown.
struct DetailsInspector: View {
    @Bindable var model: DetailsModel
    let row: ConversationRow
    /// Leave Conversation…: the window's own question (`LeaveQuestion`), as the menus ask it.
    let leave: () -> Void
    @FocusState private var tabsFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            if let details = model.details {
                DetailsHeader(model: model, row: row, details: details)
                    .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 10)
                Picker("Details", selection: $model.tab) {
                    Text("Info").tag(DetailsModel.Tab.info)
                    if details.offers.people { Text("People").tag(DetailsModel.Tab.people) }
                    Text("Shared").tag(DetailsModel.Tab.shared)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .focused($tabsFocused)
                .padding(.horizontal, 16).padding(.bottom, 6)
                switch model.tab {
                case .info:
                    InfoTab(model: model, details: details, leave: leave)
                case .people where details.offers.people:
                    PeopleTab(model: model, offers: details.offers)
                case .people, .shared:
                    SharedTab(model: model)
                }
            } else {
                ContentUnavailableView("No Details", systemImage: "info.circle")
            }
        }
        .onChange(of: model.focusSerial) { _, _ in tabsFocused = true }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Details")
    }
}

/// The picture, the name and the description, and Edit… for moderators of a group. Where the picture may be changed
/// (`DetailsOffers.picture`), a button at its foot opens its menu, as Linux's: Change Picture… (the open panel),
/// Choose from Photos… (the system's picker), Paste from Clipboard while the pasteboard holds an image, Choose Emoji…
/// (an emoji on a colour, drawn by the server), and Remove Picture where one is set; an image dropped on it is taken
/// too.
private struct DetailsHeader: View {
    @Bindable var model: DetailsModel
    let row: ConversationRow
    let details: ConversationDetails
    @State private var showsAll = false
    @State private var photos: [PhotosPickerItem] = []
    @State private var dropTargeted = false

    /// A description longer than this many characters, or of more than one line, reads as a paragraph.
    private static let short = 70

    var body: some View {
        VStack(spacing: 6) {
            picture
            Text(details.name)
                .font(.title3.bold())
                .multilineTextAlignment(.center)
                .textSelection(.enabled)
            if !details.description.isEmpty {
                let isShort = details.description.count <= Self.short && !details.description.contains("\n")
                Text(details.description)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(isShort ? .center : .leading)
                    .frame(maxWidth: .infinity, alignment: isShort ? .center : .leading)
                    .lineLimit(showsAll || isShort ? nil : 4)
                    .textSelection(.enabled)
                if !isShort {
                    Button(showsAll ? "Show Less" : "Show More") { showsAll.toggle() }
                        .buttonStyle(.link)
                        .controlSize(.small)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if details.offers.edit {
                Button("Edit…") { model.editing = true }
                    .controlSize(.small)
                    .padding(.top, 2)
            }
        }
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder private var picture: some View {
        if details.offers.picture {
            ConversationPicture(row: row, size: 64)
                .opacity(model.changingPicture ? 0.5 : 1)
                .overlay { if model.changingPicture { ProgressView().controlSize(.small) } }
                .overlay(Circle().strokeBorder(Color.accentColor, lineWidth: dropTargeted ? 3 : 0))
                .overlay(alignment: .bottomTrailing) {
                    Menu {
                        Button("Change Picture…") { model.choosePictureFile() }
                        Button("Choose from Photos…") { model.choosingPhoto = true }
                        // Only while the pasteboard holds an image (`ClipboardImage`: read while the app is active).
                        if ClipboardImage.shared.available {
                            Button("Paste from Clipboard") {
                                if let bytes = ClipboardImage.data() {
                                    model.setPicture(bytes)
                                } else {
                                    TimelineModel.find(model.token)?.problem = failureFound(.openFile, .unreadable)
                                }
                            }
                        }
                        Button("Choose Emoji…") { model.choosingEmoji = true }
                        if details.customPicture {
                            Divider()
                            Button("Remove Picture") { model.removePicture() }
                        }
                    } label: {
                        Image(systemName: "pencil")
                    }
                    .menuStyle(.button)
                    .menuIndicator(.hidden)
                    .buttonStyle(.glass)
                    .buttonBorderShape(.circle)
                    .controlSize(.small)
                    .fixedSize()
                    .offset(x: 6, y: 4)
                    .disabled(model.changingPicture)
                    .onHover { if $0 { ClipboardImage.shared.check() } }
                    .help("Change Picture")
                    .accessibilityLabel("Change Picture")
                }
                .dropDestination(for: URL.self) { urls, _ in
                    guard let url = urls.first, let bytes = try? Data(contentsOf: url) else { return false }
                    model.setPicture(bytes)
                    return true
                } isTargeted: { dropTargeted = $0 }
                .photosPicker(isPresented: $model.choosingPhoto, selection: $photos, maxSelectionCount: 1, matching: .images)
                .onChange(of: photos) { _, items in
                    guard let item = items.first else { return }
                    photos = []
                    Task {
                        if let bytes = try? await item.loadTransferable(type: Data.self) {
                            model.setPicture(bytes)
                        } else {
                            TimelineModel.find(model.token)?.problem = failureFound(.openFile, .unreadable)
                        }
                    }
                }
        } else {
            ConversationPicture(row: row, size: 64)
        }
    }
}

// MARK: Info

/// Notifications, the conversation's settings for moderators, guests, and the red rows at the foot.
private struct InfoTab: View {
    let model: DetailsModel
    let details: ConversationDetails
    let leave: () -> Void
    @State private var choosingTime = false
    @State private var lobbyTime = Date()

    private static let levels = levelChoices()
    private static let expirations = expirationChoices()
    private static let openTo = openToChoices()

    var body: some View {
        let offers = details.offers
        Form {
            if offers.notifications { notifications(offers) }
            if offers.settings { settings(offers) }
            if offers.guests || offers.link { guests(offers) }
            if offers.clearHistory || offers.leave || offers.delete {
                Section {
                    if offers.clearHistory { DestructiveRow(title: "Clear History…") { model.question = .clearHistory } }
                    if offers.leave { DestructiveRow(title: "Leave Conversation…", action: leave) }
                    if offers.delete { DestructiveRow(title: "Delete Conversation…") { model.question = .delete } }
                }
            }
        }
        .formStyle(.grouped)
    }

    @ViewBuilder private func notifications(_ offers: DetailsOffers) -> some View {
        Section("Notifications") {
            if offers.level {
                Picker("Messages", selection: Binding(get: { details.notifications }, set: { level in
                    model.change(.notifications(level: level)) { $0.notifications = level }
                })) {
                    ForEach(Self.levels, id: \.title) { Text($0.title).tag($0.level) }
                }
            }
            if offers.calls {
                Toggle(isOn: Binding(get: { details.calls }, set: { on in model.change(.callNotifications(on: on)) { $0.calls = on } })) {
                    Text("Calls")
                    Text("Ring when a call starts")
                }
            }
            if offers.important {
                Toggle(isOn: Binding(get: { details.important }, set: { on in model.change(.important(on: on)) { $0.important = on } })) {
                    Text("Important")
                    Text("Notify even on Do Not Disturb")
                }
            }
            if offers.sensitive {
                Toggle(isOn: Binding(get: { details.sensitive }, set: { on in model.change(.sensitive(on: on)) { $0.sensitive = on } })) {
                    Text("Sensitive")
                    Text("Hide message previews in notifications and the list")
                }
            }
        }
    }

    @ViewBuilder private func settings(_ offers: DetailsOffers) -> some View {
        Section("Conversation Settings") {
            if offers.readOnly {
                Toggle(isOn: Binding(get: { details.readOnly }, set: { on in model.change(.readOnly(on: on)) { $0.readOnly = on } })) {
                    Text("Read-Only")
                    Text("Nobody can write until it is turned off")
                }
            }
            if offers.expiration {
                Picker(selection: Binding(get: { details.expiration }, set: { seconds in
                    model.change(.expiration(seconds: seconds)) { $0.expiration = seconds }
                })) {
                    ForEach(Self.expirations, id: \.seconds) { Text($0.title).tag($0.seconds) }
                    // An expiration the choices lack shows as it is, not as Off.
                    if !Self.expirations.contains(where: { $0.seconds == details.expiration }) {
                        Text(Duration.seconds(Int64(details.expiration)).formatted(.units(allowed: [.weeks, .days, .hours, .minutes], width: .wide)))
                            .tag(details.expiration)
                    }
                } label: {
                    Text("Message Expiration")
                    Text("Messages disappear after this long")
                }
            }
            if offers.lobby {
                Toggle(isOn: Binding(get: { details.lobby }, set: { on in model.change(.lobby(on: on, opensAt: nil)) { $0.lobby = on; $0.lobbyOpensAt = nil } })) {
                    Text("Lobby")
                    Text("Only moderators can chat and call until it is turned off")
                }
                if details.lobby { lobbyTimeRow }
            }
            if offers.mentions {
                Toggle(isOn: Binding(get: { details.mentionsModeratorsOnly }, set: { on in
                    model.change(.mentionsModeratorsOnly(on: on)) { $0.mentionsModeratorsOnly = on }
                })) {
                    Text("Only Moderators Mention Everyone")
                    Text("Others cannot write @all")
                }
            }
            if offers.listable {
                Picker(selection: Binding(get: { details.openTo }, set: { open in model.change(.openTo(openTo: open)) { $0.openTo = open } })) {
                    ForEach(Self.openTo, id: \.title) { Text($0.title).tag($0.openTo) }
                } label: {
                    Text("Open Conversation")
                    Text("Who can join without an invitation")
                }
            }
            if offers.permissions {
                LabeledContent {
                    Button("Permissions…") { model.permissionsFor = .conversation }
                } label: {
                    Text("Permissions")
                    Text("What participants may do")
                }
            }
        }
    }

    /// When the lobby opens by itself: set with a date and a time, still to come, and cleared.
    private var lobbyTimeRow: some View {
        LabeledContent {
            HStack(spacing: 6) {
                if details.lobbyOpensAt != nil {
                    Button("Clear") { model.change(.lobby(on: true, opensAt: nil)) { $0.lobbyOpensAt = nil } }
                }
                Button("Set…") {
                    let nextHour = Calendar.current.nextDate(after: .now, matching: DateComponents(minute: 0), matchingPolicy: .nextTime) ?? .now
                    lobbyTime = details.lobbyOpensAt.map { Date(timeIntervalSince1970: TimeInterval($0)) } ?? nextHour
                    choosingTime = true
                }
                .popover(isPresented: $choosingTime, arrowEdge: .leading) {
                    VStack(spacing: 12) {
                        DatePicker("Start Time", selection: $lobbyTime, in: Date.now..., displayedComponents: [.date, .hourAndMinute])
                            .datePickerStyle(.graphical)
                            .labelsHidden()
                        Button("Set Start Time") {
                            choosingTime = false
                            let at = Int64(lobbyTime.timeIntervalSince1970)
                            model.change(.lobby(on: true, opensAt: at)) { $0.lobbyOpensAt = at }
                        }
                        .keyboardShortcut(.defaultAction)
                        .disabled(lobbyTime <= .now)
                    }
                    .padding(16)
                }
            }
        } label: {
            Text("Start Time")
            if let at = details.lobbyOpensAt {
                Text("Opens by itself on \(Date(timeIntervalSince1970: TimeInterval(at)).formatted(date: .abbreviated, time: .shortened))")
            } else {
                Text("None: a moderator turns the lobby off")
            }
        }
    }

    @ViewBuilder private func guests(_ offers: DetailsOffers) -> some View {
        Section("Guests") {
            if offers.guests {
                Toggle(isOn: Binding(get: { details.guestsAllowed }, set: { model.setGuests($0) })) {
                    Text("Allow Guests")
                    Text("Anyone with the link can join")
                }
                if details.guestsAllowed {
                    LabeledContent {
                        HStack(spacing: 6) {
                            if details.hasPassword && !offers.passwordsForced {
                                Button("Remove") { model.change(.password(password: "")) { $0.hasPassword = false } }
                            }
                            Button(details.hasPassword ? "Change…" : "Set…") { model.askingPassword = .setting }
                        }
                    } label: {
                        Text("Password")
                        Text(details.hasPassword ? "Set: guests type it to join" : "Not set")
                    }
                }
            }
            if offers.link {
                LabeledContent {
                    Button("Copy Link") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(details.link, forType: .string)
                    }
                } label: {
                    Text("Link")
                    Text(details.link).lineLimit(1).truncationMode(.middle)
                }
            }
        }
    }
}

/// A row at the foot that starts something that cannot be undone: red, as Mail's and Settings' are, and asking first.
private struct DestructiveRow: View {
    let title: String
    let action: () -> Void

    var body: some View {
        Button(role: .destructive, action: action) {
            Text(title).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(.red)
    }
}

// MARK: People

/// The participants in the core's order, with a search field, Add People… for moderators, each person's menu, and the
/// banned last.
private struct PeopleTab: View {
    @Bindable var model: DetailsModel
    let offers: DetailsOffers

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                TextField("Search People", text: $model.peopleFilter, prompt: Text("Search"))
                    .textFieldStyle(.roundedBorder)
                if offers.addPeople {
                    Button("Add People…", systemImage: "person.badge.plus") { model.addingPeople = true }
                        .labelStyle(.iconOnly)
                        .help("Add People…")
                }
            }
            .padding(.horizontal, 16)
            if let people = model.people {
                List {
                    Section {
                        ForEach(model.shownPeople, id: \.attendeeId) { person in
                            PersonRow(model: model, person: person)
                        }
                    } header: {
                        HStack {
                            Text(people.heading)
                            Spacer()
                            Text(people.online).foregroundStyle(.secondary)
                        }
                    }
                    if !people.banned.isEmpty {
                        Section("Banned") {
                            ForEach(people.banned, id: \.id) { banned in
                                HStack {
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(banned.name).lineLimit(1)
                                        if !banned.note.isEmpty {
                                            Text(banned.note).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                                        }
                                    }
                                    Spacer()
                                    Button("Unban") { model.unban(banned) }.controlSize(.small)
                                }
                            }
                        }
                    }
                }
                .listStyle(.inset)
                .scrollContentBackground(.hidden)
            } else if let failure = model.peopleFailure {
                ContentUnavailableView("Cannot Show the Participants", systemImage: "exclamationmark.triangle", description: Text(failure))
            } else {
                ProgressView().frame(maxHeight: .infinity)
            }
        }
        .task { await model.loadPeople() }
    }
}

/// A participant: their picture with their status, their name and line, the call, and their menu, as a menu button and
/// as the row's context menu.
private struct PersonRow: View {
    let model: DetailsModel
    let person: Person

    var body: some View {
        HStack(spacing: 8) {
            ParticipantPicture(person: person, size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(person.name).lineLimit(1)
                if !person.line.isEmpty {
                    Text(person.line).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 4)
            if person.inCall {
                Image(systemName: "phone.fill").foregroundStyle(.green).help("In the Call").accessibilityLabel("In the Call")
            }
            if person.actions.any {
                Menu { PersonMenu(model: model, person: person) } label: { Image(systemName: "ellipsis") }
                    .menuStyle(.button)
                    .buttonStyle(.borderless)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help("Participant Actions")
                    .accessibilityLabel("Participant Actions")
            }
        }
        .contextMenu { if person.actions.any { PersonMenu(model: model, person: person) } }
        .accessibilityElement(children: .combine)
    }
}

/// What may be done to a participant (`vox_core::participants::actions`), in Linux's order; Remove… and Ban… ask first.
private struct PersonMenu: View {
    let model: DetailsModel
    let person: Person

    var body: some View {
        let actions = person.actions
        if actions.promote { Button("Make Moderator") { model.changePerson(person, .promote) } }
        if actions.demote { Button("Remove as Moderator") { model.changePerson(person, .demote) } }
        if actions.permissions { Button("Permissions…") { model.permissionsFor = .person(person) } }
        if actions.resendInvitation { Button("Send Invitation Again") { model.changePerson(person, .resendInvitation) } }
        if actions.remove || actions.ban { Divider() }
        if actions.remove { Button("Remove…", role: .destructive) { model.question = .remove(person) } }
        if actions.ban {
            Button("Ban…", role: .destructive) {
                model.banNote = ""
                model.question = .ban(person)
            }
        }
    }
}

extension PersonActions {
    var any: Bool { promote || demote || remove || permissions || resendInvitation || ban }
}

/// A participant's picture: a user's own, else their initials or their kind's symbol, with their status.
struct ParticipantPicture: View {
    let person: Person
    let size: CGFloat
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let dark = colorScheme == .dark
        PictureCircle(drawn: drawn, fallback: fallback, size: size)
            .presence(person.status.flatMap { statusDot(status: $0) }, size: size * 0.3)
            .task(id: "\(person.userId ?? ""):\(dark)") {
                guard let user = person.userId else { return }
                drawn = await Pictures.shared.user(user, dark: dark, points: size, account: AppModel.shared.account.account)
            }
            .accessibilityHidden(true)
    }

    private var fallback: PictureCircle.Fallback {
        switch person.kind {
        case .group: .symbol("person.2.fill")
        case .team: .symbol("person.3.fill")
        case .email: .symbol("envelope.fill")
        case .phone: .symbol("phone.fill")
        default: .initials(person.name)
        }
    }
}

// MARK: Shared

/// The pins, then Talk's kinds, each with Show All: pictures and videos as a grid that opens in Quick Look (a video
/// in the app's player), files, links, polls and the rest as rows.
private struct SharedTab: View {
    let model: DetailsModel

    var body: some View {
        Group {
            if let shared = model.shared {
                if shared.pinned.isEmpty && shared.sections.isEmpty {
                    ContentUnavailableView("Nothing Shared Yet", systemImage: "folder",
                                           description: Text("Pictures, files, links and polls shared here show up here."))
                } else {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 16) {
                            if !shared.pinned.isEmpty {
                                VStack(alignment: .leading, spacing: 6) {
                                    SharedHeading(title: "Pinned", showAll: nil)
                                    ForEach(shared.pinned, id: \.messageId) { pin in PinnedRow(token: model.token, pin: pin) }
                                }
                            }
                            ForEach(shared.sections, id: \.kind) { section in
                                VStack(alignment: .leading, spacing: 6) {
                                    SharedHeading(title: section.title, showAll: section.more ? { model.showingAll = section } : nil)
                                    SharedItems(token: model.token, kind: section.kind, items: section.items)
                                }
                            }
                        }
                        .padding(.horizontal, 16).padding(.vertical, 10)
                    }
                }
            } else if let failure = model.sharedFailure {
                ContentUnavailableView("Cannot Show the Shared Items", systemImage: "exclamationmark.triangle", description: Text(failure))
            } else {
                ProgressView().frame(maxHeight: .infinity)
            }
        }
        .task { await model.loadShared() }
    }
}

private struct SharedHeading: View {
    let title: String
    let showAll: (() -> Void)?

    var body: some View {
        HStack {
            Text(title).font(.headline).accessibilityAddTraits(.isHeader)
            Spacer()
            if let showAll { Button("Show All", action: showAll).buttonStyle(.link).controlSize(.small) }
        }
    }
}

/// A pinned message: its author, time and text; a click goes to it in the timeline.
private struct PinnedRow: View {
    let token: String
    let pin: PinnedItem

    var body: some View {
        Button { TimelineModel.find(token)?.goTo(pin.messageId) } label: {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "pin.fill").foregroundStyle(.secondary)
                VStack(alignment: .leading, spacing: 1) {
                    Text(pin.text).lineLimit(2)
                    Text("\(pin.author) · \(SharedWords.time(pin.timestamp))").font(.caption).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("Go to the Message")
    }
}

/// One kind's items: a grid of thumbnails for pictures and videos, rows for the rest.
struct SharedItems: View {
    let token: String
    let kind: SharedItemKind
    let items: [SharedItem]

    var body: some View {
        if kind == .media {
            let files = items.compactMap(\.file)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 78), spacing: 6)], spacing: 6) {
                ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                    SharedThumbnail(token: token, file: file) { SharedWords.open(file, among: files, in: token) }
                }
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in SharedRow(token: token, item: item) }
            }
        }
    }
}

extension SharedItem {
    var file: FileView? {
        if case .file(let file) = content { return file }
        return nil
    }
}

/// What the shared items say and do, shared by the tab and Show All.
enum SharedWords {
    static func time(_ seconds: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .abbreviated, time: .shortened)
    }

    /// A picture or a file opens as a click on it in the timeline does: a video or sound file in the app's player,
    /// anything else in Quick Look, among the others shown.
    @MainActor static func open(_ file: FileView, among files: [FileView], in token: String) {
        TimelineModel.find(token)?.table?.open(file, among: files)
    }
}

/// A picture's or video's thumbnail, the server's preview, square; a video with a play mark.
private struct SharedThumbnail: View {
    let token: String
    let file: FileView
    let open: () -> Void
    @State private var image: NSImage?

    var body: some View {
        Button(action: open) {
            Color(nsColor: .quaternaryLabelColor)
                .aspectRatio(1, contentMode: .fit)
                .overlay {
                    if let image { Image(nsImage: image).resizable().aspectRatio(contentMode: .fill) }
                }
                .overlay {
                    if file.video {
                        Image(systemName: "play.fill").font(.system(size: 14, weight: .semibold)).foregroundStyle(.white)
                            .frame(width: 30, height: 30)
                            .glassEffect(.regular, in: .circle)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(file.name)
        .accessibilityLabel(file.name)
        .contextMenu {
            Button("Quick Look") { open() }
            Button("Save As…") { TimelineModel.find(token)?.table?.saveAs(file) }
            Button("Save to Downloads") { TimelineModel.find(token)?.table?.saveToDownloads(file) }
        }
        .task(id: file.id) {
            guard file.picture, let conversation = TimelineModel.find(token)?.conversation else { return }
            image = await Pictures.shared.preview(file.id, points: 160) {
                try await conversation.filePicture(file: file, width: 320, height: 320, folder: TimelineTable.filesFolder)
            }
        }
    }
}

/// A file, a link, a poll or another kind of item as a row.
private struct SharedRow: View {
    let token: String
    let item: SharedItem

    var body: some View {
        switch item.content {
        case .file(let file):
            row(icon: Image(nsImage: NSWorkspace.shared.icon(for: UTType(mimeType: file.mimetype) ?? .data)),
                title: file.name,
                detail: [file.size.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) }, item.author, SharedWords.time(item.timestamp)]
                    .compactMap { $0 }.joined(separator: " · "),
                help: file.play != nil ? "Play" : "Quick Look") {
                SharedWords.open(file, among: [file], in: token)
            }
            .contextMenu {
                Button(file.play != nil ? "Play" : "Quick Look") { SharedWords.open(file, among: [file], in: token) }
                Button("Save As…") { TimelineModel.find(token)?.table?.saveAs(file) }
                Button("Save to Downloads") { TimelineModel.find(token)?.table?.saveToDownloads(file) }
            }
        case .link(let url, let text):
            row(icon: Image(systemName: "globe"), title: url,
                detail: text == url ? "\(item.author) · \(SharedWords.time(item.timestamp))" : text,
                help: "Open in Browser") {
                if let address = URL(string: url) { NSWorkspace.shared.open(address) }
            }
        case .poll(let id, let question):
            // The poll itself, to vote or see the results, as Linux's Shared opens it.
            row(icon: Image(systemName: "chart.bar.xaxis"), title: question,
                detail: "\(item.author) · \(SharedWords.time(item.timestamp))", help: "Open the Poll") {
                TimelineModel.find(token)?.openPoll(id)
            }
            .contextMenu {
                Button("Open Poll") { TimelineModel.find(token)?.openPoll(id) }
                Button("Go to the Message") { TimelineModel.find(token)?.goTo(item.messageId) }
            }
        case .object(let name, let link):
            row(icon: Image(systemName: "doc"), title: name,
                detail: "\(item.author) · \(SharedWords.time(item.timestamp))", help: link == nil ? "" : "Open in Browser") {
                if let link, let address = URL(string: link) { NSWorkspace.shared.open(address) }
            }
        }
    }

    private func row(icon: Image, title: String, detail: String, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(alignment: .top, spacing: 8) {
                icon.resizable().aspectRatio(contentMode: .fit).frame(width: 22, height: 22).foregroundStyle(.secondary)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).lineLimit(1).truncationMode(.middle)
                    Text(detail).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help)
    }
}
