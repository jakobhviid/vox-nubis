import AppKit
import SwiftUI
import VoxCore

/// Which way New Conversation's sheet opens: the people picker (⌘N), a group to name (New Group…, ⇧⌘N), or the open
/// conversations to join (Join Open Conversation…).
enum StartMode: String, Identifiable {
    case people, group, open

    var id: String { rawValue }
}

/// New Conversation (docs/mac-design.md, "Other parts, briefly"), as Linux's dialog: the people picker with the chosen
/// as tokens in a To: field, as Mail's address field has them; one user chosen is Talk (their one-to-one), anything
/// else is Next, which names the group. New Group… names a group first, its people optional; Join Open Conversation…
/// lists the conversations anyone here may join. What a choice makes, the group's name and starting it are the core's
/// (`vox_core::people`, through the bridge's `ConversationStarter`); a failure is said in the sheet in its words.
struct NewConversationSheet: View {
    let list: ConversationList
    let account: Account
    /// Where it opened: Back from the open conversations returns to the picker only if it opened there.
    let opened: StartMode
    @Environment(\.dismiss) private var dismiss
    @State private var mode: StartMode
    @State private var starter: ConversationStarter?
    @State private var chosen: [Candidate] = []
    @State private var term = ""
    @State private var found: [Candidate] = []
    @State private var highlighted = 0
    @State private var searching = false
    @State private var plan = StartPlan.nobody
    @State private var name = ""
    /// The name was typed, so choosing people no longer changes it.
    @State private var nameTyped = false
    @State private var working = false
    @State private var failure: String?
    @FocusState private var focus: Field?

    enum Field: Hashable { case people, name }

    /// With more than one account, the small "As: Work" choice of whom to start it as (SPEC.md, "More than one
    /// account"): the account chosen, and the way to choose another.
    var startingAs: (label: String, choose: AnyView)?

    init(list: ConversationList, account: Account, mode: StartMode, startingAs: (label: String, choose: AnyView)? = nil) {
        self.list = list
        self.account = account
        self.startingAs = startingAs
        opened = mode
        _mode = State(initialValue: mode)
    }

    var body: some View {
        Group {
            if mode == .open {
                OpenConversationsView(account: account, back: opened == .open ? nil : { mode = .people }) { token in
                    list.open(token)
                    dismiss()
                }
            } else {
                picker
            }
        }
        .frame(width: 440, height: 500)
        .task {
            do { starter = try account.conversationStarter() } catch { failure = error.localizedDescription }
        }
    }

    private var naming: Bool { mode == .group }

    // MARK: The picker

    private var picker: some View {
        VStack(alignment: .leading, spacing: 10) {
            SheetTitle(text: naming ? tr("New Group", comment: "The title of the sheet that starts a group conversation.") : tr("New Conversation", comment: "The title of the sheet that starts a conversation.")).padding(.top, 16)
            if let startingAs {
                startingAs.choose.padding(.horizontal, 16)
            }
            if naming {
                TextField(tr("Name", comment: "New Group: the name of the field for the group's name."), text: Binding(get: { name }, set: { name = $0; nameTyped = true }), prompt: Text(tr("Group name", comment: "New Group: the placeholder of the field for the group's name.")))
                    .textFieldStyle(.roundedBorder)
                    .focused($focus, equals: .name)
                    .onSubmit(primary)
                    .padding(.horizontal, 16)
            }
            TokenField(label: naming ? tr("People:", comment: "New Group: the label before the people chosen, as Mail's fields are labelled.") : tr("To:", comment: "New Conversation: the label before the person chosen, as Mail's To: field."), placeholder: tr("Name, group or email address", comment: "New Conversation: the people field's placeholder."),
                       tokens: chosen.map { FieldToken(key: $0.key, name: $0.name) }, term: $term, focus: $focus, field: .people,
                       returnPicks: !term.trimmingCharacters(in: .whitespaces).isEmpty,
                       remove: { key in if let candidate = chosen.first(where: { $0.key == key }) { unchoose(candidate) } },
                       removeLast: { if let last = chosen.last { unchoose(last) } },
                       move: { step in moveHighlight(step) }, submit: submitField)
                .padding(.horizontal, 16)
            results
            if let failure {
                Text(failure).font(.callout).foregroundStyle(.red).lineLimit(3).padding(.horizontal, 16)
            }
        }
        .padding(.bottom, 8)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(primaryTitle, action: primary)
                    .disabled(!primaryEnabled)
            }
        }
        .onAppear { focus = naming ? .name : .people }
        .task(id: term) { await search() }
    }

    /// The people found, or, with nothing typed or chosen, the other ways to start.
    @ViewBuilder private var results: some View {
        let typed = !term.trimmingCharacters(in: .whitespaces).isEmpty
        if typed {
            List {
                ForEach(Array(found.enumerated()), id: \.element.key) { index, candidate in
                    Button { choose(candidate) } label: { CandidateRow(candidate: candidate) }
                        .buttonStyle(.plain)
                        .listRowBackground(index == highlighted ? RoundedRectangle(cornerRadius: 6).fill(Color.accentColor.opacity(0.2)) : nil)
                        .accessibilityAddTraits(index == highlighted ? .isSelected : [])
                }
            }
            .listStyle(.inset)
            .overlay {
                if found.isEmpty { Text(searching ? tr("Searching…", comment: "New Conversation, while the server is asked for people.") : tr("Nobody found.", comment: "New Conversation, when the search finds nobody.")).foregroundStyle(.secondary) }
            }
        } else if chosen.isEmpty && !naming {
            List {
                if account.listsOpenConversations() {
                    otherWay(tr("Join an Open Conversation", comment: "New Conversation, before anything is typed: the way to the open conversations, listed in the sheet's place."), detail: tr("Conversations anyone here may join", comment: "New Conversation: under Join an Open Conversation."), symbol: "person.3", opensList: true) { mode = .open }
                }
                otherWay(tr("New Group…", comment: "New Conversation, before anything is typed: the way to start a group."), detail: tr("Name it now, add people now or later", comment: "New Conversation: under New Group…."), symbol: "square.and.pencil", opensList: false) {
                    mode = .group
                    name = ""
                    focus = .name
                }
            }
            .listStyle(.inset)
        } else {
            Spacer()
        }
    }

    /// A way to start other than choosing people: "›" where it opens a list in the sheet's place, its title's "…"
    /// where it asks for more (docs/palette.md, rule 2), never both.
    private func otherWay(_ title: String, detail: String, symbol: String, opensList: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: symbol).frame(width: 28).foregroundStyle(.secondary)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                    Text(detail).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if opensList {
                    Image(systemName: "chevron.forward").foregroundStyle(.tertiary).accessibilityHidden(true)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHint(opensList ? Text(tr("opens a list", comment: "What a screen reader says after a row that opens a list in its place.")) : Text(""))
    }

    // MARK: Choosing

    private func search() async {
        try? await Task.sleep(for: .milliseconds(200))
        guard !Task.isCancelled, let starter else { return }
        searching = true
        defer { searching = false }
        do {
            if let results = try await starter.search(term: term) {
                found = results
                highlighted = 0
                failure = nil
            }
        } catch {
            failure = error.localizedDescription
        }
    }

    private func choose(_ candidate: Candidate) {
        guard let starter, starter.choose(candidate: candidate) else { return }
        chosen = starter.chosen()
        term = ""
        found = []
        followChoice()
        focus = .people
    }

    private func unchoose(_ candidate: Candidate) {
        guard let starter else { return }
        starter.unchoose(candidate: candidate)
        chosen = starter.chosen()
        followChoice()
    }

    private func followChoice() {
        guard let starter else { return }
        plan = starter.plan()
        if naming && !nameTyped { name = starter.groupName() }
    }

    private func moveHighlight(_ step: Int) {
        guard !found.isEmpty else { return }
        highlighted = min(max(highlighted + step, 0), found.count - 1)
    }

    /// Return in the To: field: the person highlighted chosen, or, with nothing typed, the sheet's button.
    private func submitField() {
        if !term.trimmingCharacters(in: .whitespaces).isEmpty {
            if found.indices.contains(highlighted) { choose(found[highlighted]) }
        } else if primaryEnabled {
            primary()
        }
    }

    // MARK: Starting

    private var primaryTitle: String {
        if naming { return tr("Create Group", comment: "New Group: the button that makes the group.") }
        return plan == .group ? tr("Next", comment: "New Conversation with several people chosen: the button that goes on to name the group.") : tr("Talk", context: "verb", comment: "New Conversation: the button that opens the conversation with the person chosen.")
    }

    private var primaryEnabled: Bool {
        guard !working, starter != nil else { return false }
        if naming { return !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        return plan != .nobody
    }

    private func primary() {
        guard primaryEnabled, let starter else { return }
        if !naming && plan == .group {
            // Next: the group is named first, with the chosen names to start with (`vox_core::people::group_name`).
            mode = .group
            name = starter.groupName()
            nameTyped = false
            focus = .name
            return
        }
        working = true
        failure = nil
        Task {
            do {
                let started = try await starter.start(asGroup: naming, name: name)
                list.open(started.token)
                if !started.problems.isEmpty { list.failure = started.problems.joined(separator: "\n") }
                Log.app.info("new conversation: started one")
                dismiss()
            } catch {
                working = false
                failure = error.localizedDescription
            }
        }
    }
}

/// One chosen in a `TokenField`: its key and the name its token shows.
struct FieldToken: Hashable {
    let key: String
    let name: String
}

/// Mail's address field (docs/palette.md, rule 6): a label, the chosen as tokens, each with a button that takes it
/// back, and the field to type in, wrapping onto more lines as tokens are added. Delete in the empty field takes the
/// last token back; the arrows move the highlight through what was found; Return chooses the highlighted one where
/// `returnPicks`, and is otherwise the sheet's default button. New Conversation's people and Forward's conversations.
struct TokenField<Focus: Hashable>: View {
    let label: String
    let placeholder: String
    let tokens: [FieldToken]
    @Binding var term: String
    var focus: FocusState<Focus?>.Binding
    /// The value of `focus` that is this field's.
    let field: Focus
    /// Whether Return chooses (a row is highlighted), rather than being the sheet's button.
    let returnPicks: Bool
    let remove: (String) -> Void
    let removeLast: () -> Void
    let move: (Int) -> Void
    let submit: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(label).foregroundStyle(.secondary)
            FlowLayout(spacing: 4) {
                ForEach(tokens, id: \.key) { token in
                    HStack(spacing: 3) {
                        Text(token.name).lineLimit(1)
                        Button { remove(token.key) } label: { Image(systemName: "xmark").font(.system(size: 8, weight: .bold)) }
                            .buttonStyle(.plain)
                            .accessibilityLabel(tr("Remove {name}", ["name": token.name], comment: "What VoiceOver calls the small cross on a chosen person or conversation. {name} is its name."))
                    }
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(Capsule().fill(Color.accentColor.opacity(0.18)))
                    .accessibilityElement(children: .combine)
                    .accessibilityAction(named: tr("Remove", comment: "The VoiceOver action that takes a chosen person or conversation away.")) { remove(token.key) }
                }
                TextField(label, text: $term, prompt: Text(tokens.isEmpty ? placeholder : ""))
                    .textFieldStyle(.plain)
                    .labelsHidden()
                    .focused(focus, equals: field)
                    .frame(minWidth: 140)
                    .onSubmit(submit)
                    .onKeyPress(.downArrow) { move(1); return .handled }
                    .onKeyPress(.upArrow) { move(-1); return .handled }
                    .modifier(FieldKeys(focused: focus.wrappedValue == field, returnPicks: returnPicks,
                                        emptyAfterToken: term.isEmpty && !tokens.isEmpty, removeLast: removeLast, submit: submit))
            }
        }
        .padding(.horizontal, 8).padding(.vertical, 5)
        .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .textBackgroundColor)))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color(nsColor: .separatorColor)))
    }
}

/// Two keys of the To: field that never reach `onKeyPress` and `onSubmit` in time, watched for in the app's events
/// while the field has the keyboard's focus: Delete in the empty field after a token takes the token back (the field's
/// editor takes Delete first), and Return while a row is highlighted chooses it (the sheet's default button, Talk,
/// Next or Forward, takes Return first once something is chosen).
private struct FieldKeys: ViewModifier {
    let focused: Bool
    let returnPicks: Bool
    let emptyAfterToken: Bool
    let removeLast: () -> Void
    let submit: () -> Void
    @State private var watch = Watch()

    /// The monitor's view of the field, kept current from the view.
    final class Watch {
        var deleteArmed = false
        var returnArmed = false
        var removeLast: () -> Void = {}
        var submit: () -> Void = {}
        var monitor: Any?
    }

    private var state: [Bool] { [focused, returnPicks, emptyAfterToken] }

    func body(content: Content) -> some View {
        content
            .onChange(of: state, initial: true) {
                watch.deleteArmed = focused && emptyAfterToken
                watch.returnArmed = focused && returnPicks
                watch.removeLast = removeLast
                watch.submit = submit
            }
            .onAppear {
                let watch = watch
                watch.monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                    guard event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty else { return event }
                    switch event.keyCode {
                    case 51 where watch.deleteArmed: // Delete (backspace)
                        watch.removeLast()
                    case 36 where watch.returnArmed, 76 where watch.returnArmed: // Return, Enter
                        watch.submit()
                    default:
                        return event
                    }
                    return nil
                }
            }
            .onDisappear {
                if let monitor = watch.monitor { NSEvent.removeMonitor(monitor) }
                watch.monitor = nil
            }
    }
}

/// Lays its views out in rows, as wide as they ask, wrapping where the next does not fit; the last one (the field)
/// takes what is left of its row, or a row of its own when less than it needs is left.
struct FlowLayout: Layout {
    var spacing: CGFloat = 4

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        // An unbounded or absent proposal gets a sheet's width, so the field's frame stays finite.
        let width = proposal.width.flatMap { $0.isFinite ? max($0, 0) : nil } ?? 400
        let frames = place(subviews, width: width)
        return CGSize(width: width, height: frames.map(\.maxY).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (subview, frame) in zip(subviews, place(subviews, width: bounds.width)) {
            subview.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY), proposal: ProposedViewSize(frame.size))
        }
    }

    private func place(_ subviews: Subviews, width: CGFloat) -> [CGRect] {
        var frames: [CGRect] = []
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        for (index, subview) in subviews.enumerated() {
            var size = subview.sizeThatFits(.unspecified)
            let last = index == subviews.count - 1
            if last {
                let least = subview.sizeThatFits(ProposedViewSize(width: 0, height: nil)).width
                if width - x < least, x > 0 {
                    x = 0
                    y += rowHeight + spacing
                    rowHeight = 0
                }
                size.width = width - x
            } else if x + size.width > width, x > 0 {
                x = 0
                y += rowHeight + spacing
                rowHeight = 0
            }
            size.width = max(min(size.width, width), 0)
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
        return frames
    }
}

/// Someone found: their picture (a user's own), name and line.
struct CandidateRow: View {
    let candidate: Candidate
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        HStack(spacing: 8) {
            PictureCircle(drawn: drawn, fallback: candidate.fallback, size: 28)
                .presence(candidate.presence, size: 9)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(candidate.name).lineLimit(1)
                Text(candidate.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityValue(candidate.presence.map { statusColourWords(colour: $0) } ?? "")
        .task(id: "\(candidate.key):\(colorScheme == .dark)") {
            guard candidate.kind == .user else { return }
            drawn = await Pictures.shared.user(candidate.id, dark: colorScheme == .dark, points: 28, account: AppModel.shared.account.account)
        }
    }
}

/// Join Open Conversation…: the open conversations, all of them, then those a search finds, each joined with Join.
struct OpenConversationsView: View {
    let account: Account
    /// Back to New Conversation's picker, where it came from there.
    let back: (() -> Void)?
    let joined: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var term = ""
    @State private var found: [JoinableConversation]?
    @State private var failure: String?
    @State private var joinFailure: String?
    @State private var joining: String?
    @FocusState private var fieldFocused: Bool

    var body: some View {
        VStack(spacing: 10) {
            SheetTitle(text: tr("Open Conversations", comment: "The title of the sheet that lists the conversations anyone on the server may join.")).padding(.top, 16)
            TextField(tr("Search", comment: "The name of a search field for VoiceOver."), text: $term, prompt: Text(tr("Search open conversations", comment: "Open Conversations: the search field's placeholder.")))
                .textFieldStyle(.roundedBorder)
                .focused($fieldFocused)
                .padding(.horizontal, 16)
            List(found ?? [], id: \.token) { open in
                HStack(spacing: 8) {
                    OpenConversationPicture(open: open, account: account)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(open.name).lineLimit(1)
                        Text(open.line).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    if joining == open.token {
                        ProgressView().controlSize(.small)
                    } else {
                        Button(tr("Join", comment: "Open Conversations: the button that joins an open conversation.")) { join(open) }.controlSize(.small).disabled(joining != nil)
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityAction(named: tr("Join", comment: "Open Conversations: the button that joins an open conversation.")) { join(open) }
            }
            .listStyle(.inset)
            .overlay {
                if let failure, found == nil || found?.isEmpty == true {
                    ContentUnavailableView(tr("Cannot List Them", comment: "Open Conversations, when the server's list could not be read."), systemImage: "exclamationmark.triangle", description: Text(failure))
                } else if found == nil {
                    ProgressView()
                } else if found?.isEmpty == true {
                    ContentUnavailableView(tr("No Open Conversations", comment: "Open Conversations, when there are none."), systemImage: "person.3",
                                           description: Text(tr("None here is open to everyone, or none matches.", comment: "Open Conversations, under No Open Conversations.")))
                }
            }
            if let joinFailure {
                Text(joinFailure).font(.callout).foregroundStyle(.red).lineLimit(3).padding(.horizontal, 16)
            }
        }
        .padding(.bottom, 8)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { dismiss() } }
            if let back {
                ToolbarItem(placement: .navigation) { Button(tr("Back", comment: "Open Conversations: back to New Conversation."), action: back) }
            }
        }
        .onAppear { fieldFocused = true }
        .task(id: term) {
            if found != nil { try? await Task.sleep(for: .milliseconds(250)) }
            guard !Task.isCancelled else { return }
            do {
                let results = try await account.openConversations(term: term)
                guard !Task.isCancelled else { return }
                found = results
                failure = nil
            } catch {
                guard !Task.isCancelled else { return }
                failure = error.localizedDescription
            }
        }
    }

    private func join(_ open: JoinableConversation) {
        joining = open.token
        joinFailure = nil
        Task {
            do {
                let token = try await account.joinOpen(token: open.token)
                Log.app.info("new conversation: joined an open conversation")
                joined(token)
            } catch {
                joining = nil
                joinFailure = error.localizedDescription
            }
        }
    }
}

/// An open conversation's picture, by its token.
private struct OpenConversationPicture: View {
    let open: JoinableConversation
    let account: Account
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        PictureCircle(drawn: drawn, fallback: .symbol("person.2.fill"), size: 28)
            .accessibilityHidden(true)
            .task(id: "\(open.token):\(open.avatarVersion):\(colorScheme == .dark)") {
                drawn = await Pictures.shared.conversation(token: open.token, version: open.avatarVersion, dark: colorScheme == .dark, points: 28, account: account)
            }
    }
}

/// New Conversation as one of several accounts: the filter's account where one is chosen, else the one last started
/// from, with "As: Work" to choose another (`VoxApp.startingAccount`); choosing another opens the sheet anew for it, its
/// people and its open conversations.
struct NewConversationAs: View {
    let list: ConversationList
    let mode: StartMode
    @State private var key: String?

    var body: some View {
        let model = AppModel.shared
        let chosen = model.model(forKey: key ?? model.app.startingAccount()) ?? model.account
        let others = model.accounts.compactMap(\.details)
        let label = model.label(forKey: chosen.details?.key)?.text ?? ""
        let starting: (label: String, choose: AnyView)? = others.count > 1 ? (label, AnyView(
            Menu(accountAs(label: label, name: chosen.details?.displayName ?? "")) {
                ForEach(others, id: \.key) { details in
                    Button(model.label(forKey: details.key)?.text ?? details.displayName) {
                        key = details.key
                        model.app.rememberAccount(key: details.key)
                    }
                }
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .help(tr("Start It As", comment: "The tooltip of New Conversation's choice of account."))
        )) : nil
        NewConversationSheet(list: list, account: chosen.account, mode: mode, startingAs: starting)
            .id(chosen.details?.key ?? "")
    }
}
