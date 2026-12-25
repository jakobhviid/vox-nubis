import AppKit
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// The conversation's details, the split view's inspector at its trailing edge, 300 points wide (docs/mac-design.md,
/// "The details inspector"): the picture, name and description at the top with Edit… for moderators, then a segmented
/// control with the tabs Info, People and Shared, and Settings for moderators, as Xcode's and Keynote's inspectors
/// have tabs where Linux pushes pages, so each part is one click from any other. Info holds what is the person's own
/// (notifications, Archive beside Leave), Settings what moderators change for everyone. What it offers is the core's
/// (`DetailsModel.offers`); what is not offered is not shown.
struct DetailsInspector: View {
    @Bindable var model: DetailsModel
    let row: ConversationRow
    /// Leave Conversation…: the window's own question (`LeaveQuestion`), as the menus ask it.
    let leave: () -> Void
    /// Archive Conversation or Unarchive Conversation, as the menus do it (Edit > Undo Archive after).
    let archive: (Bool) -> Void
    @FocusState private var tabsFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            if let details = model.details {
                DetailsHeader(model: model, row: row, details: details)
                    .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 10)
                Picker(tr("Details", comment: "What VoiceOver calls the details inspector's tabs."), selection: $model.tab) {
                    Text(tr("Info", comment: "The details inspector's tab: the conversation's description and settings.")).tag(DetailsModel.Tab.info)
                    if details.offers.people { Text(tr("People", comment: "The details inspector's tab: the participants.")).tag(DetailsModel.Tab.people) }
                    Text(tr("Shared", comment: "The details inspector's tab: the pictures, files, links and polls shared in the conversation.")).tag(DetailsModel.Tab.shared)
                    if details.offers.moderation { Text(tr("Settings", comment: "The details inspector's tab, for moderators: the conversation's settings, guests, Clear History and Delete.")).tag(DetailsModel.Tab.settings) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .focused($tabsFocused)
                .padding(.horizontal, 16).padding(.bottom, 6)
                switch model.tab {
                case .info:
                    InfoTab(model: model, details: details, leave: leave, archive: archive)
                case .people where details.offers.people:
                    PeopleTab(model: model, offers: details.offers)
                case .settings where details.offers.moderation:
                    SettingsTab(model: model, details: details)
                case .settings:
                    InfoTab(model: model, details: details, leave: leave, archive: archive)
                case .people, .shared:
                    SharedTab(model: model)
                }
            } else {
                ContentUnavailableView(tr("No Details", comment: "The details inspector while it has nothing to show."), systemImage: "info.circle")
            }
        }
        .onChange(of: model.focusSerial) { _, _ in tabsFocused = true }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("Details", comment: "What VoiceOver calls the details inspector."))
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
                .accessibilityAddTraits(.isHeader)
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
                    Button(showsAll ? tr("Show Less", comment: "The details inspector: shows less of a long description.") : tr("Show More", comment: "The details inspector: shows the whole of a long description.")) { showsAll.toggle() }
                        .buttonStyle(.link)
                        .controlSize(.small)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if details.offers.edit {
                Button(tr("Edit…", comment: "The details inspector: changes the conversation's name and description.")) { model.editing = true }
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
                        Button(tr("Change Picture…", comment: "The details inspector's picture menu: chooses a picture file.")) { model.choosePictureFile() }
                        Button(tr("Choose from Photos…", comment: "The details inspector's picture menu: chooses a picture in the Photos library.")) { model.choosingPhoto = true }
                        // Only while the pasteboard holds an image (`ClipboardImage`: read while the app is active).
                        if ClipboardImage.shared.available {
                            Button(tr("Paste from Clipboard", comment: "The details inspector's picture menu: the picture on the clipboard.")) {
                                if let bytes = ClipboardImage.data() {
                                    model.setPicture(bytes)
                                } else {
                                    TimelineModel.find(model.token)?.problem = failureFound(.openFile, .unreadable)
                                }
                            }
                        }
                        Button(tr("Choose Emoji…", comment: "The details inspector's picture menu: makes the picture from an emoji.")) { model.choosingEmoji = true }
                        if details.customPicture {
                            Divider()
                            Button(tr("Remove Picture", comment: "The details inspector's picture menu: takes the conversation's picture away.")) { model.removePicture() }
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
                    .help(tr("Change Picture", comment: "The details inspector: the conversation's picture, a menu; its tooltip and name for VoiceOver."))
                    .accessibilityLabel(tr("Change Picture", comment: "The details inspector: the conversation's picture, a menu; its tooltip and name for VoiceOver."))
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

/// What is the person's own: notifications, a member's link while guests may join, and at the foot Archive
/// Conversation beside Leave Conversation….
private struct InfoTab: View {
    let model: DetailsModel
    let details: ConversationDetails
    let leave: () -> Void
    let archive: (Bool) -> Void

    private static let levels = levelChoices()

    var body: some View {
        let offers = details.offers
        Form {
            if offers.notifications { notifications(offers) }
            // Moderators have the link with Allow Guests, in Settings.
            if offers.link && !offers.guests { GuestsSection(model: model, details: details) }
            if offers.archive || offers.leave {
                Section {
                    if offers.archive {
                        Button(details.archived
                               ? tr("Unarchive Conversation", comment: "The details inspector, beside Leave Conversation: back to the conversation list.")
                               : tr("Archive Conversation", comment: "The details inspector, beside Leave Conversation: out of the conversation list, into Archived.")) {
                            archive(!details.archived)
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(Color.accentColor)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    if offers.leave { DestructiveRow(title: tr("Leave Conversation…", comment: "A conversation's menu item: leaves it, after asking."), action: leave) }
                }
            }
        }
        .formStyle(.grouped)
    }

    @ViewBuilder private func notifications(_ offers: DetailsOffers) -> some View {
        Section(tr("Notifications", comment: "The details inspector: the heading over the conversation's notifications.")) {
            if offers.level {
                Picker(tr("Messages", comment: "The details inspector, Notifications: which messages notify."), selection: Binding(get: { details.notifications }, set: { level in
                    model.change(.notifications(level: level)) { $0.notifications = level }
                })) {
                    ForEach(Self.levels, id: \.title) { Text($0.title).tag($0.level) }
                }
            }
            if offers.calls {
                Toggle(isOn: Binding(get: { details.calls }, set: { on in model.change(.callNotifications(on: on)) { $0.calls = on } })) {
                    Text(tr("Calls", comment: "The details inspector, Notifications: a switch."))
                    Text(tr("Ring when a call starts", comment: "The details inspector, Notifications, under Calls."))
                }
            }
            if offers.important {
                Toggle(isOn: Binding(get: { details.important }, set: { on in model.change(.important(on: on)) { $0.important = on } })) {
                    Text(tr("Important", comment: "The details inspector, Notifications: a switch, Talk's important conversation."))
                    Text(tr("Notify even on Do Not Disturb", comment: "The details inspector, Notifications, under Important."))
                }
            }
            if offers.sensitive {
                Toggle(isOn: Binding(get: { details.sensitive }, set: { on in model.change(.sensitive(on: on)) { $0.sensitive = on } })) {
                    Text(tr("Sensitive", comment: "The details inspector, Notifications: a switch, Talk's sensitive conversation."))
                    Text(tr("Hide message previews in notifications and the list", comment: "The details inspector, Notifications, under Sensitive."))
                }
            }
        }
    }
}

/// What moderators change for everyone (`DetailsOffers.moderation`): the conversation's settings, guests, and the
/// red rows at the foot, Clear History… and Delete Conversation….
private struct SettingsTab: View {
    let model: DetailsModel
    let details: ConversationDetails
    @State private var choosingTime = false
    @State private var lobbyTime = Date()

    private static let expirations = expirationChoices()
    private static let openTo = openToChoices()

    var body: some View {
        let offers = details.offers
        Form {
            if offers.settings { settings(offers) }
            if offers.guests { GuestsSection(model: model, details: details) }
            if offers.clearHistory || offers.delete {
                Section {
                    if offers.clearHistory { DestructiveRow(title: tr("Clear History…", comment: "The details inspector: deletes every message, after asking.")) { model.question = .clearHistory } }
                    if offers.delete { DestructiveRow(title: tr("Delete Conversation…", comment: "The details inspector: deletes the conversation for everyone, after asking.")) { model.question = .delete } }
                }
            }
        }
        .formStyle(.grouped)
    }

    @ViewBuilder private func settings(_ offers: DetailsOffers) -> some View {
        Section(tr("Conversation Settings", comment: "The details inspector: the heading over the conversation's settings.")) {
            if offers.readOnly {
                Toggle(isOn: Binding(get: { details.readOnly }, set: { on in model.change(.readOnly(on: on)) { $0.readOnly = on } })) {
                    Text(tr("Read-Only", comment: "The details inspector, Conversation Settings: a switch."))
                    Text(tr("Nobody can write until it is turned off", comment: "The details inspector, Conversation Settings, under Read-Only."))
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
                    Text(tr("Message Expiration", comment: "The details inspector, Conversation Settings: how long until messages disappear."))
                    Text(tr("Messages disappear after this long", comment: "The details inspector, Conversation Settings, under Message Expiration."))
                }
            }
            if offers.lobby {
                Toggle(isOn: Binding(get: { details.lobby }, set: { on in model.change(.lobby(on: on, opensAt: nil)) { $0.lobby = on; $0.lobbyOpensAt = nil } })) {
                    Text(tr("Lobby", comment: "The details inspector, Conversation Settings: a switch."))
                    Text(tr("Only moderators can chat and call until it is turned off", comment: "The details inspector, Conversation Settings, under Lobby."))
                }
                if details.lobby { lobbyTimeRow }
            }
            if offers.mentions {
                Toggle(isOn: Binding(get: { details.mentionsModeratorsOnly }, set: { on in
                    model.change(.mentionsModeratorsOnly(on: on)) { $0.mentionsModeratorsOnly = on }
                })) {
                    Text(tr("Only Moderators Mention Everyone", comment: "The details inspector, Conversation Settings: a switch."))
                    Text(tr("Others cannot write @all", comment: "The details inspector, Conversation Settings, under Only Moderators Mention Everyone."))
                }
            }
            if offers.listable {
                Picker(selection: Binding(get: { details.openTo }, set: { open in model.change(.openTo(openTo: open)) { $0.openTo = open } })) {
                    ForEach(Self.openTo, id: \.title) { Text($0.title).tag($0.openTo) }
                } label: {
                    Text(tr("Open Conversation", comment: "The details inspector, Conversation Settings: who may join without an invitation."))
                    Text(tr("Who can join without an invitation", comment: "The details inspector, Conversation Settings, under Open Conversation."))
                }
            }
            if offers.permissions {
                LabeledContent {
                    Button(tr("Permissions…", comment: "The details inspector: opens what participants may do.")) { model.permissionsFor = .conversation }
                } label: {
                    Text(tr("Permissions", comment: "The title of the sheet of what participants may do."))
                    Text(tr("What participants may do", comment: "The details inspector, Conversation Settings, under Permissions."))
                }
            }
        }
    }

    /// When the lobby opens by itself: set with a date and a time, still to come, and cleared.
    private var lobbyTimeRow: some View {
        LabeledContent {
            HStack(spacing: 6) {
                if details.lobbyOpensAt != nil {
                    Button(tr("Clear", comment: "The details inspector, Conversation Settings, the lobby's start time: removes it.")) { model.change(.lobby(on: true, opensAt: nil)) { $0.lobbyOpensAt = nil } }
                }
                Button(tr("Set…", comment: "The details inspector, Conversation Settings, the lobby's start time: chooses it.")) {
                    let nextHour = Calendar.current.nextDate(after: .now, matching: DateComponents(minute: 0), matchingPolicy: .nextTime) ?? .now
                    lobbyTime = details.lobbyOpensAt.map { Date(timeIntervalSince1970: TimeInterval($0)) } ?? nextHour
                    choosingTime = true
                }
                .popover(isPresented: $choosingTime, arrowEdge: .leading) {
                    VStack(spacing: 12) {
                        DatePicker(tr("Start Time", comment: "The details inspector, Conversation Settings: when the lobby opens by itself."), selection: $lobbyTime, in: Date.now..., displayedComponents: [.date, .hourAndMinute])
                            .datePickerStyle(.graphical)
                            .labelsHidden()
                        Button(tr("Set Start Time", comment: "The details inspector, Conversation Settings: sets when the lobby opens by itself.")) {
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
            Text(tr("Start Time", comment: "The details inspector, Conversation Settings: when the lobby opens by itself."))
            if let at = details.lobbyOpensAt {
                Text(tr("Opens by itself on {when}", ["when": Date(timeIntervalSince1970: TimeInterval(at)).formatted(date: .abbreviated, time: .shortened)], comment: "The details inspector, Conversation Settings, under Start Time. {when} is a date and time."))
            } else {
                Text(tr("None: a moderator turns the lobby off", comment: "The details inspector, Conversation Settings, under Start Time, while none is set."))
            }
        }
    }
}

/// Guests: for moderators Allow Guests and the password, in Settings; the link for them, and for everyone in Info
/// while guests may join.
private struct GuestsSection: View {
    let model: DetailsModel
    let details: ConversationDetails

    var body: some View {
        let offers = details.offers
        Section(tr("Guests", comment: "The details inspector: the heading over the settings for guests.")) {
            if offers.guests {
                Toggle(isOn: Binding(get: { details.guestsAllowed }, set: { model.setGuests($0) })) {
                    Text(tr("Allow Guests", comment: "The details inspector, Guests: a switch."))
                    Text(tr("Anyone with the link can join", comment: "The details inspector, Guests, under Allow Guests."))
                }
                if details.guestsAllowed {
                    LabeledContent {
                        HStack(spacing: 6) {
                            if details.hasPassword && !offers.passwordsForced {
                                Button(tr("Remove", comment: "The details inspector, Guests: removes the password.")) { model.change(.password(password: "")) { $0.hasPassword = false } }
                            }
                            Button(details.hasPassword ? tr("Change…", comment: "The details inspector, Guests: changes the password.") : tr("Set…", comment: "The details inspector, Guests: sets a password.")) { model.askingPassword = .setting }
                        }
                    } label: {
                        Text(tr("Password", comment: "The details inspector, Guests: the password guests type."))
                        Text(details.hasPassword ? tr("Set: guests type it to join", comment: "The details inspector, Guests, under Password.") : tr("Not set", comment: "The details inspector, Guests, under Password."))
                    }
                }
            }
            if offers.link {
                LabeledContent {
                    Button(tr("Copy Link", comment: "The details inspector, Guests: copies the conversation's link.")) {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(details.link, forType: .string)
                    }
                } label: {
                    Text(tr("Link", comment: "The details inspector, Guests: the conversation's link."))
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
                TextField(tr("Search People", comment: "The details inspector, People: the search field's name."), text: $model.peopleFilter, prompt: Text(tr("Search", comment: "The details inspector, People: the search field's placeholder.")))
                    .textFieldStyle(.roundedBorder)
                if offers.addPeople {
                    Button(tr("Add People…", comment: "The details inspector, People: adds people to the conversation."), systemImage: "person.badge.plus") { model.addingPeople = true }
                        .labelStyle(.iconOnly)
                        .help(tr("Add People…", comment: "The details inspector, People: adds people to the conversation."))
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
                        Section(tr("Banned", comment: "The details inspector, People: the heading over the banned.")) {
                            ForEach(people.banned, id: \.id) { banned in
                                HStack {
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(banned.name).lineLimit(1)
                                        if !banned.note.isEmpty {
                                            Text(banned.note).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                                        }
                                    }
                                    Spacer()
                                    Button(tr("Unban", comment: "The details inspector, People: lifts a ban.")) { model.unban(banned) }.controlSize(.small)
                                }
                            }
                        }
                    }
                }
                .listStyle(.inset)
                .scrollContentBackground(.hidden)
            } else if let failure = model.peopleFailure {
                ContentUnavailableView(tr("Cannot Show the Participants", comment: "The details inspector, People, when they could not be read."), systemImage: "exclamationmark.triangle", description: Text(failure))
                    .tabNote()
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
                Image(systemName: "phone.fill").foregroundStyle(.green).help(tr("In the Call", comment: "The details inspector, People: the mark of someone in the call.")).accessibilityLabel(tr("In the Call", comment: "The details inspector, People: the mark of someone in the call."))
            }
            if person.actions.any {
                Menu { PersonMenu(model: model, person: person) } label: { Image(systemName: "ellipsis") }
                    .menuStyle(.button)
                    .buttonStyle(.borderless)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help(tr("Participant Actions", comment: "The details inspector, People: a participant's menu; its tooltip and name for VoiceOver."))
                    .accessibilityLabel(tr("Participant Actions", comment: "The details inspector, People: a participant's menu; its tooltip and name for VoiceOver."))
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
        if actions.promote { Button(tr("Make Moderator", comment: "A participant's menu item.")) { model.changePerson(person, .promote) } }
        if actions.demote { Button(tr("Remove as Moderator", comment: "A participant's menu item.")) { model.changePerson(person, .demote) } }
        if actions.permissions { Button(tr("Permissions…", comment: "A participant's menu item: what that person may do.")) { model.permissionsFor = .person(person) } }
        if actions.resendInvitation { Button(tr("Send Invitation Again", comment: "A participant's menu item, for someone invited by email.")) { model.changePerson(person, .resendInvitation) } }
        if actions.remove || actions.ban { Divider() }
        if actions.remove { Button(tr("Remove…", comment: "A participant's menu item: removes them from the conversation, after asking."), role: .destructive) { model.question = .remove(person) } }
        if actions.ban {
            Button(tr("Ban…", comment: "A participant's menu item: bans them, after asking."), role: .destructive) {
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

private extension View {
    /// A tab's note in place of its content (nothing shared, or what could not be read): at the top of the tab, under
    /// the tabs, where the other tabs' content starts, so the header above stays where it is on every tab. Without the
    /// height, the inspector centred the header and the note together.
    func tabNote() -> some View {
        padding(.top, 24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

/// The pins, then Talk's kinds, each with Show All: pictures and videos as a grid that opens in Quick Look (a video
/// in the app's player), files, links, polls and the rest as rows.
private struct SharedTab: View {
    let model: DetailsModel

    var body: some View {
        Group {
            if let shared = model.shared {
                if shared.pinned.isEmpty && shared.sections.isEmpty {
                    ContentUnavailableView(tr("Nothing Shared Yet", comment: "The details inspector, Shared, while nothing was shared."), systemImage: "folder",
                                           description: Text(tr("Pictures, files, links and polls shared here show up here.", comment: "The details inspector, Shared, under Nothing Shared Yet.")))
                        .tabNote()
                } else {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 16) {
                            if !shared.pinned.isEmpty {
                                VStack(alignment: .leading, spacing: 6) {
                                    SharedHeading(title: tr("Pinned", comment: "The details inspector, Shared: the heading over the pinned messages."), showAll: nil)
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
                ContentUnavailableView(tr("Cannot Show the Shared Items", comment: "The details inspector, Shared, when they could not be read."), systemImage: "exclamationmark.triangle", description: Text(failure))
                    .tabNote()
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
            if let showAll { Button(tr("Show All", comment: "The details inspector, Shared: shows all of a kind of item."), action: showAll).buttonStyle(.link).controlSize(.small) }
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
        .help(tr("Go to the Message", comment: "The details inspector, Shared: goes to the message an item was shared in."))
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
            Button(tr("Quick Look", comment: "A Message menu item, as Finder names it: a preview of the message's file.")) { open() }
            Button(tr("Save As…", comment: "A File menu item: saves the focused message's file where one chooses.")) { TimelineModel.find(token)?.table?.saveAs(file) }
            Button(tr("Save to Downloads", comment: "A File menu item: saves the focused message's file in the Downloads folder.")) { TimelineModel.find(token)?.table?.saveToDownloads(file) }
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
                help: file.play != nil ? tr("Play", comment: "The details inspector, Shared: plays a video or sound file.") : tr("Quick Look", comment: "A Message menu item, as Finder names it: a preview of the message's file.")) {
                SharedWords.open(file, among: [file], in: token)
            }
            .contextMenu {
                Button(file.play != nil ? tr("Play", comment: "The details inspector, Shared: plays a video or sound file.") : tr("Quick Look", comment: "A Message menu item, as Finder names it: a preview of the message's file.")) { SharedWords.open(file, among: [file], in: token) }
                Button(tr("Save As…", comment: "A File menu item: saves the focused message's file where one chooses.")) { TimelineModel.find(token)?.table?.saveAs(file) }
                Button(tr("Save to Downloads", comment: "A File menu item: saves the focused message's file in the Downloads folder.")) { TimelineModel.find(token)?.table?.saveToDownloads(file) }
            }
        case .link(let url, let text):
            row(icon: Image(systemName: "globe"), title: url,
                detail: text == url ? "\(item.author) · \(SharedWords.time(item.timestamp))" : text,
                help: tr("Open in Browser", comment: "The details inspector, Shared: opens a link in the browser.")) {
                if let address = URL(string: url) { NSWorkspace.shared.open(address) }
            }
        case .poll(let id, let question):
            // The poll itself, to vote or see the results, as Linux's Shared opens it.
            row(icon: Image(systemName: "chart.bar.xaxis"), title: question,
                detail: "\(item.author) · \(SharedWords.time(item.timestamp))", help: tr("Open the Poll", comment: "The tooltip of a poll in the timeline.")) {
                TimelineModel.find(token)?.openPoll(id)
            }
            .contextMenu {
                Button(tr("Open Poll", comment: "A poll message's menu item: opens the poll's sheet.")) { TimelineModel.find(token)?.openPoll(id) }
                Button(tr("Go to the Message", comment: "The details inspector, Shared: goes to the message an item was shared in.")) { TimelineModel.find(token)?.goTo(item.messageId) }
            }
        case .object(let name, let link):
            row(icon: Image(systemName: "doc"), title: name,
                detail: "\(item.author) · \(SharedWords.time(item.timestamp))", help: link == nil ? "" : tr("Open in Browser", comment: "The details inspector, Shared: opens a link in the browser.")) {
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
