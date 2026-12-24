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
                    Button("Clear", role: .destructive) { model.clearHistory() }
                case .delete:
                    Button("Delete", role: .destructive) { model.deleteConversation() }
                case .remove(let person):
                    Button("Remove", role: .destructive) { model.changePerson(person, .remove) }
                case .ban(let person):
                    TextField("Note for moderators (optional)", text: $model.banNote)
                    Button("Ban", role: .destructive) { model.changePerson(person, .ban(note: model.banNote)) }
                }
                Button("Cancel", role: .cancel) {}
            } message: { question in
                switch question {
                case .clearHistory: Text("Every message is deleted for everyone. This cannot be undone.")
                case .delete: Text("It is deleted for everyone, with its messages.")
                case .remove: Text("They can come back only if someone adds them again, or it is open to join.")
                case .ban: Text("They are removed and cannot join again until the ban is lifted.")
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
        case .clearHistory: "Clear History?"
        case .delete: "Delete “\(model.details?.name ?? "")”?"
        case .remove(let person): "Remove \(person.name)?"
        case .ban(let person): "Ban \(person.name)?"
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
    static let colours: [(name: String, hex: String)] = [
        ("Blue", "007aff"), ("Purple", "af52de"), ("Pink", "ff2d55"), ("Red", "ff3b30"), ("Orange", "ff9500"),
        ("Yellow", "ffcc00"), ("Green", "28cd41"), ("Graphite", "8e8e93"),
    ]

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
                .help("Choose an Emoji")
                .accessibilityLabel(emoji.map { "Emoji: \(EmojiSet.name($0))" } ?? "Choose an Emoji")
                .popover(isPresented: $choosing, arrowEdge: .trailing) {
                    ReactionPicker(quick: []) { picked in
                        emoji = picked
                        choosing = false
                    }
                }
            } header: {
                SheetTitle(text: "Choose Emoji")
            } footer: {
                Text("Choose an emoji, then the colour behind it.").foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
            }
            Section("Background") {
                HStack(spacing: 10) {
                    swatch(name: "Default", hex: nil)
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
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { done(nil, nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button("Set") { done(emoji, colour) }.disabled(emoji == nil)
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
                TextField("Name", text: $name)
            } header: {
                SheetTitle(text: "Edit Conversation")
            }
            Section("Description") {
                TextEditor(text: $description)
                    .font(.body)
                    .frame(minHeight: 90)
                    .scrollContentBackground(.hidden)
                    .accessibilityLabel("Description")
            }
        }
        .formStyle(.grouped)
        .frame(width: 400)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { done(nil, nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button("Save") { done(name, description) }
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
                SecureField("Password", text: $password)
                    .onSubmit { if !password.isEmpty { done(password) } }
            } header: {
                SheetTitle(text: ask == .allowing ? "Allow Guests" : hasPassword ? "Change Password" : "Set Password")
            } footer: {
                Text(ask == .allowing ? "This server asks for a password: guests type it to join." : "Guests type it to join.")
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .frame(width: 360)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { done(nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button(ask == .allowing ? "Allow" : "Set") { done(password) }.disabled(password.isEmpty)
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
                    SheetTitle(text: "Permissions")
                    Text(description).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
            }
            Section {
                Button("Reset to Default") {
                    apply(nil)
                    dismiss()
                }
            }
        }
        .formStyle(.grouped)
        .frame(width: 360)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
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
        case .conversation: "What participants may do here, unless a moderator sets their own."
        case .person(let person): "What \(person.name) may do here."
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
            SheetTitle(text: "Add People").padding(.top, 16)
            TextField("Search", text: $term, prompt: Text("Name, group or email address"))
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
                    Button("Add") { add(candidate) }.controlSize(.small)
                }
                .accessibilityElement(children: .combine)
                .accessibilityValue(candidate.presence.map { statusColourWords(colour: $0) } ?? "")
                .accessibilityAction(named: "Add") { add(candidate) }
            }
            .listStyle(.inset)
            .overlay {
                if found.isEmpty {
                    Text(searching ? "Searching…" : term.trimmingCharacters(in: .whitespaces).isEmpty ? "Type a name to find someone." : "Nobody found.")
                        .foregroundStyle(.secondary)
                }
            }
            Text(said ?? " ").font(.callout).foregroundStyle(.secondary).lineLimit(2).padding(.horizontal, 16)
        }
        .frame(width: 400, height: 460)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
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
                        Button("Load More") { Task { await load(before: older) } }.frame(maxWidth: .infinity)
                    }
                }
                .padding(16)
            }
        }
        .frame(width: 440, height: 520)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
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
