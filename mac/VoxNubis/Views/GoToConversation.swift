import SwiftUI
import VoxCore

/// Go to Conversation (⌘K; docs/mac-design.md, "The sidebar"): a small field over the current window, as Slack's and
/// Telegram's quick switchers are. It matches conversations (the core's `quick_switch`: names that start with the
/// term, then unread, then recent) and people; Return opens the first, the arrow keys choose another, and a person
/// with no one-to-one yet starts one. Escape closes it.
struct GoToConversation: View {
    let list: ConversationList
    /// Opens the chosen conversation, and closes the field.
    let open: (String) -> Void
    let cancel: () -> Void

    @State private var term = ""
    @State private var people: [PersonHit] = []
    @State private var chosen = 0
    @FocusState private var focused: Bool

    private enum Match: Identifiable {
        case conversation(ConversationRow)
        case person(PersonHit)

        var id: String {
            switch self {
            case .conversation(let row): "c:" + row.token
            case .person(let person): "p:" + person.userId
            }
        }
    }

    private var matches: [Match] {
        let conversations = list.quickSwitch(term)
        let known = Set(conversations.compactMap { $0.kind == .oneToOne ? $0.token : nil })
        let others = people.filter { $0.oneToOne.map { !known.contains($0) } ?? true }
        return conversations.map(Match.conversation) + others.map(Match.person)
    }

    var body: some View {
        let matches = self.matches
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
                TextField("Go to Conversation", text: $term, prompt: Text("Go to Conversation"))
                    .textFieldStyle(.plain).font(.title3)
                    .focused($focused)
                    .onSubmit { choose(matches) }
                    .accessibilityHint("Type a conversation's or a person's name. Return opens the first match.")
            }
            .padding(12)
            Divider()
            ScrollViewReader { scroll in
                List {
                    ForEach(Array(matches.enumerated()), id: \.element.id) { index, match in
                        matchRow(match)
                            .foregroundStyle(index == chosen ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                            .environment(\.backgroundProminence, index == chosen ? .increased : .standard)
                            .listRowSeparator(.hidden)
                            .listRowBackground(chosenBackground(index == chosen))
                            .contentShape(Rectangle())
                            .onTapGesture { chosen = index; choose(matches) }
                            .id(index)
                            .accessibilityAddTraits(index == chosen ? .isSelected : [])
                    }
                }
                .listStyle(.plain)
                .frame(height: 320)
                .onChange(of: chosen) { _, index in scroll.scrollTo(index) }
            }
        }
        .frame(width: 460)
        .onKeyPress(.downArrow) { chosen = min(chosen + 1, max(matches.count - 1, 0)); return .handled }
        .onKeyPress(.upArrow) { chosen = max(chosen - 1, 0); return .handled }
        .onExitCommand(perform: cancel)
        .onAppear { focused = true }
        .onChange(of: term) { chosen = 0 }
        .task(id: term) {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            people = await list.people(term)
        }
    }

    /// The chosen row looks like a selected row in a macOS 27 list: a rounded accent fill inset from the edges, no
    /// separators (docs/mac-design.md, "macOS 27's look").
    private func chosenBackground(_ isChosen: Bool) -> some View {
        RoundedRectangle(cornerRadius: 8)
            .fill(isChosen ? Color(nsColor: .selectedContentBackgroundColor) : .clear)
            .padding(.horizontal, 6)
    }

    @ViewBuilder private func matchRow(_ match: Match) -> some View {
        switch match {
        case .conversation(let row):
            HStack(spacing: 8) {
                ConversationPicture(row: row, size: 24)
                Text(row.name).lineLimit(1)
                if row.archived { Image(systemName: "archivebox").font(.caption).foregroundStyle(.secondary) }
                Spacer()
                if row.unread > 0 { Badge(count: row.unread, accent: row.badgeAccent) }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(rowLabel(row: row, time: ""))
        case .person(let person):
            HStack(spacing: 8) {
                PictureCircle(drawn: nil, fallback: .initials(person.name), size: 24)
                VStack(alignment: .leading, spacing: 0) {
                    Text(person.name).lineLimit(1)
                    Text(person.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer()
                Text(person.oneToOne == nil ? "New Conversation" : "Conversation").font(.caption).foregroundStyle(.secondary)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(person.oneToOne == nil ? "\(person.name), start a conversation" : person.name)
        }
    }

    private func choose(_ matches: [Match]) {
        guard matches.indices.contains(chosen) else { return }
        switch matches[chosen] {
        case .conversation(let row):
            open(row.token)
        case .person(let person):
            Task {
                if let token = await list.oneToOne(with: person) { open(token) }
            }
        }
    }
}
