import AppKit
import SwiftUI
import VoxCore

/// The details' questions and sheets, on the conversation whether its inspector shows or not, so the menus and Go To
/// reach them too (Rename Conversation…, Add People…, Delete Conversation…). What cannot be undone asks first in the
/// system's alert, a sheet on the window, with no default button (docs/mac-design.md, "macOS 27's look"): Return does
/// nothing and Escape cancels.
struct DetailsQuestions: ViewModifier {
    @Bindable var model: DetailsModel

    func body(content: Content) -> some View {
        content
            .alert(title, isPresented: Binding(get: { model.question != nil }, set: { if !$0 { model.question = nil } }), presenting: model.question) { question in
                switch question {
                case .clearHistory:
                    Button(tr("Clear", comment: "The button that clears a conversation's history, in its question."), role: .destructive) { model.clearHistory() }
                case .delete:
                    Button(tr("Delete", comment: "The button that deletes, in its question."), role: .destructive) { model.deleteConversation() }
                case .remove(let person):
                    Button(tr("Remove", comment: "The button that removes a participant from the conversation, in its question."), role: .destructive) { model.changePerson(person, .remove) }
                case .ban(let person):
                    TextField(tr("Note for moderators (optional)", comment: "The field in the question before banning someone."), text: $model.banNote)
                    Button(tr("Ban", comment: "The button that bans a participant, in its question."), role: .destructive) { model.changePerson(person, .ban(note: model.banNote)) }
                }
                Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
            } message: { question in
                switch question {
                case .clearHistory: Text(tr("Every message is deleted for everyone. This cannot be undone.", comment: "Below the question before a conversation's history is cleared."))
                case .delete: Text(tr("It is deleted for everyone, with its messages.", comment: "Below the question before a conversation is deleted."))
                case .remove: Text(tr("They can come back only if someone adds them again, or it is open to join.", comment: "Below the question before a participant is removed."))
                case .ban: Text(tr("They are removed and cannot join again until the ban is lifted.", comment: "Below the question before a participant is banned."))
                }
            }
            .sheet(isPresented: $model.editing) {
                if let details = model.details {
                    EditSheet(name: details.ownName, description: details.description) { name, description in
                        model.editing = false
                        if let name, let description { model.edit(name: name, description: description) }
                    }
                }
            }
            .sheet(item: $model.askingPassword) { ask in
                PasswordSheet(ask: ask, hasPassword: model.details?.hasPassword == true) { password in
                    model.askingPassword = nil
                    if let password { model.setPassword(password, for: ask) }
                }
            }
            .sheet(item: $model.permissionsFor) { whose in
                PermissionsSheet(model: model, whose: whose)
            }
            .sheet(isPresented: $model.addingPeople) {
                AddPeopleSheet(model: model)
            }
            .sheet(isPresented: $model.choosingEmoji) {
                EmojiPictureSheet { emoji, colour in
                    model.choosingEmoji = false
                    if let emoji { model.setEmojiPicture(emoji, colour: colour) }
                }
            }
            .sheet(item: Binding(get: { model.showingAll.map(ShownSection.init) }, set: { model.showingAll = $0?.section })) { shown in
                ShowAllSheet(model: model, section: shown.section)
            }
    }

    private var title: String {
        switch model.question {
        case .clearHistory: tr("Clear History?", comment: "The question before a conversation's history is cleared.")
        case .delete: tr("Delete “{name}”?", ["name": model.details?.name ?? ""], comment: "The question before a conversation is deleted. {name} is its name.")
        case .remove(let person): tr("Remove {name}?", ["name": person.name], comment: "The question before a participant is removed. {name} is the person's name.")
        case .ban(let person): tr("Ban {name}?", ["name": person.name], comment: "The question before a participant is banned. {name} is the person's name.")
        case nil: ""
        }
    }
}

/// Show All's section, as a sheet's item.
private struct ShownSection: Identifiable {
    let section: SharedSection
    var id: String { section.title }
}

/// The sheets' title over their form, as the system's sheets have one (Mail's Add Account; Set Status Message's).
struct SheetTitle: View {
    let text: String

    var body: some View {
        Text(text).font(.title3.bold()).foregroundStyle(.primary)
            .frame(maxWidth: .infinity)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Choose Emoji…: one emoji on a colour as the conversation's picture, as Linux's picker sets it; the server draws
/// it (docs/mac-design.md, "The details inspector"). The picture as it will look, at 96 points, opens the app's emoji
/// popover (open as the sheet opens, as Linux's chooser is); under it the colours as System Settings shows its accent
/// colours, Talk's default first. Set waits for an emoji.
private struct EmojiPictureSheet: View {
    let done: (String?, String?) -> Void
    @State private var emoji: String?
    @State private var colour: String?
    @State private var choosing = false

    /// The colours behind the emoji: macOS's accent colours, by their names in System Settings (light appearance's
    /// values, as the server draws one picture for both). Linux offers GNOME's.
    static var colours: [(name: String, hex: String)] {
        [
            (tr("Blue", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "007aff"),
            (tr("Purple", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "af52de"),
            (tr("Pink", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "ff2d55"),
            (tr("Red", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "ff3b30"),
            (tr("Orange", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "ff9500"),
            (tr("Yellow", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "ffcc00"),
            (tr("Green", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "28cd41"),
            (tr("Graphite", comment: "A colour behind a conversation's emoji picture, as macOS names its accent colours in System Settings."), "8e8e93"),
        ]
    }

    var body: some View {
        Form {
            Section {
                Button { choosing = true } label: {
                    Circle()
                        .fill(colour.map { Color(hex: $0) } ?? Color.secondary.opacity(0.25))
                        .frame(width: 96, height: 96)
                        .overlay {
                            if let emoji {
                                Text(emoji).font(.system(size: 48))
                            } else {
                                Image(systemName: "face.smiling").font(.system(size: 40)).foregroundStyle(.secondary)
                            }
                        }
                }
                .buttonStyle(.plain)
                .frame(maxWidth: .infinity)
                .help(tr("Choose an Emoji", comment: "The button before the status message field, its tooltip and its name for VoiceOver."))
                .accessibilityLabel(emoji.map { tr("Emoji: {name}", ["name": EmojiSet.name($0)], comment: "What VoiceOver calls the status message's emoji button with an emoji chosen. {name} is the emoji's name.") }
                                    ?? tr("Choose an Emoji", comment: "The button before the status message field, its tooltip and its name for VoiceOver."))
                .popover(isPresented: $choosing, arrowEdge: .trailing) {
                    ReactionPicker(quick: []) { picked in
                        emoji = picked
                        choosing = false
                    }
                }
            } header: {
                SheetTitle(text: tr("Choose Emoji", comment: "The title of the sheet that makes a conversation's picture from an emoji."))
            } footer: {
                Text(tr("Choose an emoji, then the colour behind it.", comment: "Choose Emoji: under the emoji.")).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
            }
            Section(tr("Background", comment: "Choose Emoji: the colour behind the emoji.")) {
                HStack(spacing: 10) {
                    swatch(name: tr("Default", comment: "Choose Emoji: no colour of one's own behind the emoji; the server's."), hex: nil)
                    ForEach(Self.colours, id: \.hex) { choice in
                        swatch(name: choice.name, hex: choice.hex)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 4)
            }
        }
        .formStyle(.grouped)
        .frame(width: 400)
        .fixedSize(horizontal: false, vertical: true)
        .onAppear { choosing = true }
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { done(nil, nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("Set", comment: "Choose Emoji: the button that sets the picture.")) { done(emoji, colour) }.disabled(emoji == nil)
            }
        }
    }

    /// A colour as System Settings' accent colours: a disc, the chosen one with a white dot in its middle and a ring.
    private func swatch(name: String, hex: String?) -> some View {
        let chosen = colour == hex
        return Button { colour = hex } label: {
            Circle()
                .fill(hex.map { Color(hex: $0) } ?? Color.secondary.opacity(0.25))
                .frame(width: 22, height: 22)
                .overlay { if chosen { Circle().fill(.white).frame(width: 7, height: 7) } }
                .padding(2)
                .overlay { if chosen { Circle().strokeBorder(Color.secondary.opacity(0.6), lineWidth: 1.5) } }
        }
        .buttonStyle(.plain)
        .help(name)
        .accessibilityLabel(name)
        .accessibilityAddTraits(chosen ? [.isButton, .isSelected] : .isButton)
    }
}

/// Edit…: the name and the description.
private struct EditSheet: View {
    @State var name: String
    @State var description: String
    let done: (String?, String?) -> Void

    var body: some View {
        Form {
            Section {
                TextField(tr("Name", comment: "Edit Conversation: the conversation's name."), text: $name)
            } header: {
                SheetTitle(text: tr("Edit Conversation", comment: "The title of the sheet that changes a conversation's name and description."))
            }
            Section(tr("Description", comment: "Edit Conversation: the conversation's description, and its field's name.")) {
                TextEditor(text: $description)
                    .font(.body)
                    .frame(minHeight: 90)
                    .scrollContentBackground(.hidden)
                    .accessibilityLabel(tr("Description", comment: "Edit Conversation: the conversation's description, and its field's name."))
            }
        }
        .formStyle(.grouped)
        .frame(width: 400)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { done(nil, nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("Save", comment: "The button that keeps the changes made in a sheet.")) { done(name, description) }
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
    }
}

/// The password guests type to join, never showing the one set: to set or change it, or to allow guests with it.
private struct PasswordSheet: View {
    let ask: DetailsModel.PasswordAsk
    let hasPassword: Bool
    let done: (String?) -> Void
    @State private var password = ""

    var body: some View {
        Form {
            Section {
                SecureField(tr("Password", comment: "The field for a conversation's password for guests."), text: $password)
                    .onSubmit { if !password.isEmpty { done(password) } }
            } header: {
                SheetTitle(text: ask == .allowing ? tr("Allow Guests", comment: "The title of the sheet that asks for a password before guests are allowed.") : hasPassword ? tr("Change Password", comment: "The title of the sheet that changes the conversation's password for guests.") : tr("Set Password", comment: "The title of the sheet that sets a password for guests."))
            } footer: {
                Text(ask == .allowing ? tr("This server asks for a password: guests type it to join.", comment: "Allow Guests, under its title.") : tr("Guests type it to join.", comment: "The password sheet, under its title."))
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .frame(width: 360)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { done(nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button(ask == .allowing ? tr("Allow", comment: "Allow Guests: the button that allows guests with the password.") : tr("Set", comment: "The password sheet's button that sets the password.")) { done(password) }.disabled(password.isEmpty)
            }
        }
    }
}

/// The permissions' switches, each applied as it is turned, and Reset to Default: the conversation's defaults, or
/// one participant's own. Bits the sheet does not show are kept.
private struct PermissionsSheet: View {
    let model: DetailsModel
    let whose: DetailsModel.PermissionsFor
    @Environment(\.dismiss) private var dismiss
    @State private var bits: UInt32 = 0

    private static let choices = permissionChoices()

    var body: some View {
        Form {
            Section {
                ForEach(Self.choices, id: \.bit) { choice in
                    Toggle(choice.title, isOn: Binding(get: { bits & choice.bit != 0 }, set: { on in
                        guard let changed = toggledPermissions(current: bits, bit: choice.bit, on: on) else { return }
                        bits = changed
                        apply(changed)
                    }))
                }
            } header: {
                VStack(spacing: 4) {
                    SheetTitle(text: tr("Permissions", comment: "The title of the sheet of what participants may do."))
                    Text(description).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
            }
            Section {
                Button(tr("Reset to Default", comment: "Permissions: back to the server's defaults.")) {
                    apply(nil)
                    dismiss()
                }
            }
        }
        .formStyle(.grouped)
        .frame(width: 360)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button(tr("Done", comment: "The button that closes a sheet.")) { dismiss() } }
        }
        .onAppear {
            switch whose {
            case .conversation: bits = model.details?.defaultPermissions ?? 0
            case .person(let person): bits = person.permissions
            }
        }
    }

    private var description: String {
        switch whose {
        case .conversation: tr("What participants may do here, unless a moderator sets their own.", comment: "Permissions, for the whole conversation.")
        case .person(let person): tr("What {name} may do here.", ["name": person.name], comment: "Permissions, for one participant. {name} is the person's name.")
        }
    }

    private func apply(_ changed: UInt32?) {
        switch whose {
        case .conversation: model.change(.defaultPermissions(bits: changed))
        case .person(let person): model.changePerson(person, .permissions(bits: changed))
        }
    }
}

/// Add People: the people picker (`vox_core::people::Picker`, through the bridge's `PeoplePicker`), each person added
/// at once with a word on it, the sheet staying for the next; the account and those already in are not offered.
struct AddPeopleSheet: View {
    let model: DetailsModel
    @Environment(\.dismiss) private var dismiss
    @State private var picker: PeoplePicker?
    @State private var term = ""
    @State private var found: [Candidate] = []
    @State private var said: String?
    @State private var searching = false
    @FocusState private var fieldFocused: Bool

    var body: some View {
        VStack(spacing: 10) {
            SheetTitle(text: tr("Add People", comment: "The title of the sheet that adds people to a conversation.")).padding(.top, 16)
            TextField(tr("Search", comment: "The name of a search field for VoiceOver."), text: $term, prompt: Text(tr("Name, group or email address", comment: "New Conversation: the people field's placeholder.")))
                .textFieldStyle(.roundedBorder)
                .focused($fieldFocused)
                .padding(.horizontal, 16)
            List(found, id: \.key) { candidate in
                HStack(spacing: 8) {
                    PictureCircle(drawn: nil, fallback: candidate.fallback, size: 28)
                        .presence(candidate.presence, size: 9)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(candidate.name).lineLimit(1)
                        Text(candidate.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    Button(tr("Add", comment: "Add People: the button that adds the person.")) { add(candidate) }.controlSize(.small)
                }
                .accessibilityElement(children: .combine)
                .accessibilityValue(candidate.presence.map { statusColourWords(colour: $0) } ?? "")
                .accessibilityAction(named: tr("Add", comment: "Add People: the button that adds the person.")) { add(candidate) }
            }
            .listStyle(.inset)
            .overlay {
                if found.isEmpty {
                    Text(searching ? tr("Searching…", comment: "New Conversation, while the server is asked for people.") : term.trimmingCharacters(in: .whitespaces).isEmpty ? tr("Type a name to find someone.", comment: "Add People, before anything is typed.") : tr("Nobody found.", comment: "New Conversation, when the search finds nobody."))
                        .foregroundStyle(.secondary)
                }
            }
            Text(said ?? " ").font(.callout).foregroundStyle(.secondary).lineLimit(2).padding(.horizontal, 16)
        }
        .frame(width: 400, height: 460)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button(tr("Done", comment: "The button that closes a sheet.")) { dismiss() } }
        }
        .task {
            fieldFocused = true
            do { picker = try await model.peoplePicker() } catch { said = error.localizedDescription }
        }
        .task(id: term) {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled, let picker else { return }
            searching = true
            defer { searching = false }
            do {
                if let results = try await picker.search(term: term) { found = results }
            } catch {
                said = error.localizedDescription
            }
        }
        .onDisappear { Task { await model.loadPeople() } }
    }

    private func add(_ candidate: Candidate) {
        found.removeAll { $0.key == candidate.key }
        guard let picker else { return }
        Task {
            do { said = try await picker.add(candidate: candidate) } catch { said = error.localizedDescription }
            await model.loadPeople()
        }
    }
}

extension Candidate {
    var key: String { "\(kind):\(id)" }

    /// A user's presence dot (`statusDot`, the core's); none for a group, a team, an address or a phone number.
    var presence: StatusColour? { kind == .user ? status.flatMap { statusDot(status: $0) } : nil }

    var fallback: PictureCircle.Fallback {
        switch kind {
        case .group: .symbol("person.2.fill")
        case .team: .symbol("person.3.fill")
        case .email: .symbol("envelope.fill")
        case .phone: .symbol("phone.fill")
        default: .initials(name)
        }
    }
}

/// Show All: one kind's every item, a page at a time.
private struct ShowAllSheet: View {
    let model: DetailsModel
    let section: SharedSection
    @Environment(\.dismiss) private var dismiss
    @State private var items: [SharedItem] = []
    @State private var older: Int64?
    @State private var loading = true
    @State private var failure: String?

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle(text: section.title).padding(.vertical, 12)
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    SharedItems(token: model.token, kind: section.kind, items: items)
                    if let failure { Text(failure).foregroundStyle(.secondary) }
                    if loading {
                        ProgressView().frame(maxWidth: .infinity)
                    } else if let older {
                        Button(tr("Load More", comment: "A list of shared items: loads the older ones.")) { Task { await load(before: older) } }.frame(maxWidth: .infinity)
                    }
                }
                .padding(16)
            }
        }
        .frame(width: 440, height: 520)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button(tr("Done", comment: "The button that closes a sheet.")) { dismiss() } }
        }
        .task { await load(before: nil) }
    }

    private func load(before: Int64?) async {
        loading = true
        defer { loading = false }
        do {
            let page = try await model.sharedPage(section.kind, before: before)
            items += page.items
            older = page.older
            failure = nil
        } catch {
            failure = error.localizedDescription
        }
    }
}
