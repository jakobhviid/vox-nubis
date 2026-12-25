import SwiftUI
import VoxCore

/// A poll (docs/mac-design.md, "Polls, Breakout Rooms"), as Linux's poll dialog: its question and who made it, the
/// options to vote for (one, or several up to its maximum), Vote, and Change Vote once voted; the results as Talk lets
/// them show (once voted in a public poll, or once it ended), each option's count and share and, where the poll is not
/// anonymous, who picked it; End Poll for its author or a moderator. Opened from the poll's card, the message's menus
/// and the inspector's Shared. What shows when, and whether a choice is taken, is the core's (`vox_core::polls`); a
/// failure is said in the sheet in the core's words.
struct PollSheet: View {
    let model: TimelineModel
    let poll: PollRef
    @Environment(\.dismiss) private var dismiss
    @State private var details: PollDetails?
    @State private var failure: String?
    /// The options picked, by index: the account's own vote to start with.
    @State private var picked: Set<UInt32> = []
    @State private var busy = false
    @State private var confirmingEnd = false

    private var account: Account { model.accountForDetails }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            SheetTitle(text: tr("Poll", comment: "The title of the sheet that shows a poll and takes a vote.")).frame(maxWidth: .infinity).padding(.top, 16)
            if let details {
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(details.question).font(.title3.bold()).fixedSize(horizontal: false, vertical: true)
                            Text(details.byline).font(.callout).foregroundStyle(.secondary)
                        }
                        VStack(alignment: .leading, spacing: 10) {
                            ForEach(details.options, id: \.index) { option in optionRow(option, in: details) }
                        }
                        if let voters = details.votersLine {
                            Text(voters).font(.callout).foregroundStyle(.secondary)
                        }
                        if details.anonymous && !details.closed {
                            Label(tr("Anonymous: the results show when the poll ends, without who voted.", comment: "A poll's sheet, for an anonymous poll."), systemImage: "eye.slash")
                                .font(.caption).foregroundStyle(.secondary)
                        } else if details.canVote && !details.resultsVisible {
                            Label(tr("The results show once you vote.", comment: "A poll's sheet, before one votes."), systemImage: "chart.bar")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.horizontal, 20)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            } else if failure == nil {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if let failure {
                Text(failure).font(.callout).foregroundStyle(.red).lineLimit(3).padding(.horizontal, 20)
            }
        }
        .padding(.bottom, 12)
        .frame(width: 420, height: 480)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Done", comment: "The button that closes a sheet.")) { dismiss() } }
            if details?.canClose == true {
                ToolbarItem(placement: .destructiveAction) {
                    Button(tr("End Poll…", comment: "A poll's sheet: ends the poll, after asking."), role: .destructive) { confirmingEnd = true }.disabled(busy)
                }
            }
            if details?.canVote == true {
                ToolbarItem(placement: .confirmationAction) {
                    Button(details?.voted == true ? tr("Change Vote", comment: "A poll's sheet: votes again, after one has voted.") : tr("Vote", comment: "A poll's sheet: votes for the options chosen.")) { vote() }
                        .disabled(busy || picked.isEmpty || picked == ownVote)
                }
            }
        }
        // As Linux's End Poll, asked first here: it cannot be taken back (HIG, "Alerts": no default button).
        .alert(tr("End the poll?", comment: "The question before a poll is ended."), isPresented: $confirmingEnd) {
            Button(tr("End Poll", comment: "The button that ends a poll, in its question."), role: .destructive) { end() }
            Button(tr("Cancel", comment: "The button that closes a question without doing anything."), role: .cancel) {}
        } message: {
            Text(tr("Nobody can vote after it ends, and everyone sees the results.", comment: "Below the question before a poll is ended."))
        }
        .task {
            await load()
            // Others' votes and an end come in while it is open, as the breakout rooms sheet's changes do.
            while !Task.isCancelled && details?.closed != true {
                try? await Task.sleep(for: .seconds(10))
                if !Task.isCancelled && !busy { await refresh() }
            }
        }
    }

    /// The options the account voted for, as the server has them.
    private var ownVote: Set<UInt32> { Set(details?.options.filter(\.votedSelf).map(\.index) ?? []) }

    /// One option: a radio button or a checkbox while it is open to vote, and its result under it where it shows.
    @ViewBuilder private func optionRow(_ option: PollOption, in details: PollDetails) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if details.canVote {
                if details.maxChoices == 1 {
                    Button { picked = [option.index] } label: {
                        HStack(spacing: 6) {
                            Image(systemName: picked.contains(option.index) ? "largecircle.fill.circle" : "circle")
                                .foregroundStyle(picked.contains(option.index) ? Color.accentColor : .secondary)
                            Text(option.text).fixedSize(horizontal: false, vertical: true)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(picked.contains(option.index) ? [.isButton, .isSelected] : .isButton)
                } else {
                    Toggle(isOn: Binding(get: { picked.contains(option.index) }, set: { on in
                        if on { picked.insert(option.index) } else { picked.remove(option.index) }
                    })) {
                        Text(option.text).fixedSize(horizontal: false, vertical: true)
                    }
                    .toggleStyle(.checkbox)
                    // At the maximum, the others wait: the core would refuse more (`check_choice`).
                    .disabled(!picked.contains(option.index) && details.maxChoices.map { picked.count >= Int($0) } == true)
                }
            } else {
                HStack(spacing: 6) {
                    if option.votedSelf { Image(systemName: "checkmark").foregroundStyle(Color.accentColor) }
                    Text(option.text).bold(option.votedSelf)
                }
            }
            if let result = option.resultLine {
                ProgressView(value: Double(option.share)).progressViewStyle(.linear)
                    .accessibilityHidden(true)
                Text(result).font(.caption).foregroundStyle(.secondary)
                if !option.voters.isEmpty {
                    Text(option.voters.joined(separator: ", ")).font(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityLabel(tr("Voted for it: {names}", ["names": option.voters.joined(separator: ", ")], comment: "What VoiceOver says of an option's voters in a poll's results. {names} are their names."))
                }
            }
        }
        .padding(.leading, details.canVote ? 0 : 2)
    }

    private func load() async {
        do {
            let poll = try await account.poll(token: model.token, pollId: poll.id)
            show(poll)
        } catch {
            failure = error.localizedDescription
        }
    }

    /// The poll as it is now, keeping a choice being changed and a failure being read.
    private func refresh() async {
        guard let poll = try? await account.poll(token: model.token, pollId: poll.id) else { return }
        let changing = picked != ownVote
        details = poll
        if !changing || !poll.canVote { picked = Set(poll.options.filter(\.votedSelf).map(\.index)) }
    }

    private func show(_ poll: PollDetails) {
        details = poll
        picked = Set(poll.options.filter(\.votedSelf).map(\.index))
        failure = nil
    }

    private func vote() {
        let choice = picked.sorted()
        busy = true
        Task {
            do {
                show(try await account.vote(token: model.token, pollId: poll.id, choice: choice))
                Log.app.info("polls: voted")
            } catch {
                failure = error.localizedDescription
                await reloadKeepingFailure()
            }
            busy = false
        }
    }

    private func end() {
        busy = true
        Task {
            do {
                show(try await account.endPoll(token: model.token, pollId: poll.id))
                Log.app.info("polls: ended a poll")
            } catch {
                failure = error.localizedDescription
                await reloadKeepingFailure()
            }
            busy = false
        }
    }

    /// The poll as it is now after a refusal, with why under it, as Linux shows it.
    private func reloadKeepingFailure() async {
        let why = failure
        if let poll = try? await account.poll(token: model.token, pollId: poll.id) { show(poll) }
        failure = why
    }
}

/// New Poll… (the + menu, Message > New Poll…, Go To), as Linux's: the question, the options (added, removed and put
/// in order), whether it is anonymous (the results only when it ends, as counts), and how many options may be chosen.
/// What a poll needs is the core's (`vox_core::polls::new_poll`): Create Poll stays dimmed, with why under the fields,
/// until it can be made.
struct NewPollSheet: View {
    let model: TimelineModel
    @Environment(\.dismiss) private var dismiss
    @State private var question = ""
    @State private var options: [PollOptionDraft] = [PollOptionDraft(), PollOptionDraft()]
    @State private var anonymous = false
    @State private var several = false
    /// With several choices: at most this many; 0 for any number.
    @State private var most = 0
    @State private var failure: String?
    @State private var busy = false
    @FocusState private var focused: UUID?
    @FocusState private var questionFocused: Bool

    private var filled: [String] { options.map(\.text).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty } }
    private var refusal: String? { newPollRefusal(question: question, options: options.map(\.text)) }

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle(text: tr("New Poll", comment: "The title of the sheet that makes a poll.")).padding(.top, 16)
            Form {
                Section {
                    TextField(tr("Question", comment: "New Poll: the name of the question's field."), text: $question, prompt: Text(tr("What do you want to ask?", comment: "New Poll: the question field's placeholder.")), axis: .vertical)
                        .lineLimit(1...3)
                        .focused($questionFocused)
                }
                Section(tr("Options", comment: "New Poll: the heading over the answers to choose between.")) {
                    ForEach(Array(options.enumerated()), id: \.element.id) { index, option in
                        HStack(spacing: 6) {
                            Image(systemName: "line.3.horizontal").foregroundStyle(.tertiary).accessibilityHidden(true)
                            TextField(tr("Option {number}", ["number": index + 1], comment: "New Poll: an answer's field, its name and placeholder. {number} is its place, 1, 2, 3."), text: binding(option.id), prompt: Text(tr("Option {number}", ["number": index + 1], comment: "New Poll: an answer's field, its name and placeholder. {number} is its place, 1, 2, 3.")))
                                .labelsHidden()
                                .focused($focused, equals: option.id)
                                .onSubmit { addOrMove(after: index) }
                            Button { remove(option.id) } label: { Image(systemName: "minus.circle") }
                                .buttonStyle(.borderless)
                                .disabled(options.count <= 2)
                                .help(tr("Remove Option", comment: "New Poll: removes an answer."))
                                .accessibilityLabel(tr("Remove Option {number}", ["number": index + 1], comment: "What VoiceOver calls an answer's remove button in New Poll. {number} is its place."))
                        }
                        .contextMenu {
                            Button(tr("Move Up", comment: "New Poll: moves an answer up the list.")) { move(index, by: -1) }.disabled(index == 0)
                            Button(tr("Move Down", comment: "New Poll: moves an answer down the list.")) { move(index, by: 1) }.disabled(index == options.count - 1)
                            Divider()
                            Button(tr("Remove Option", comment: "New Poll: removes an answer.")) { remove(option.id) }.disabled(options.count <= 2)
                        }
                        .accessibilityAction(named: tr("Move Up", comment: "New Poll: moves an answer up the list.")) { move(index, by: -1) }
                        .accessibilityAction(named: tr("Move Down", comment: "New Poll: moves an answer down the list.")) { move(index, by: 1) }
                    }
                    .onMove { from, to in options.move(fromOffsets: from, toOffset: to) }
                    Button(tr("Add Option", comment: "New Poll: adds an answer."), systemImage: "plus") { add() }
                        .buttonStyle(.borderless)
                }
                Section {
                    Toggle(tr("Anonymous Poll", comment: "New Poll: a switch, the results without who voted."), isOn: $anonymous)
                    Toggle(tr("Allow Several Choices", comment: "New Poll: a switch, a voter may choose more than one answer."), isOn: $several)
                    if several {
                        Stepper(value: $most, in: 0...max(0, filled.count - 1)) {
                            Text(most < 2 ? tr("Any number of choices", comment: "New Poll: how many answers a voter may choose, with no limit.") : tr(one: "At most {count} choice", other: "At most {count} choices", count: most, comment: "New Poll: how many answers a voter may choose."))
                        }
                        // One choice is no choice of several: the step skips it, up from any number to 2, down to any.
                        .onChange(of: most) { old, value in if value == 1 { most = old == 0 ? min(2, max(0, filled.count - 1)) : 0 } }
                    }
                } footer: {
                    Text(anonymous ? tr("The results show when the poll ends, as counts only.", comment: "New Poll, under the switches, for an anonymous poll.") : tr("Voters see the results, and who voted for what, once they vote.", comment: "New Poll, under the switches."))
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            if let shown = failure ?? (question.isEmpty && filled.isEmpty ? nil : refusal) {
                Text(shown).font(.callout).foregroundStyle(failure == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                    .lineLimit(3).padding(.horizontal, 20).padding(.bottom, 6)
            }
        }
        .frame(width: 440, height: 560)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("Create Poll", comment: "New Poll: the button that makes and sends the poll.")) { create() }.disabled(busy || refusal != nil)
            }
        }
        .onAppear { questionFocused = true }
    }

    private func binding(_ id: UUID) -> Binding<String> {
        Binding(get: { options.first { $0.id == id }?.text ?? "" },
                set: { text in if let index = options.firstIndex(where: { $0.id == id }) { options[index].text = text } })
    }

    private func add() {
        let option = PollOptionDraft()
        options.append(option)
        focused = option.id
    }

    /// Return in an option: to the next, or a new one after the last.
    private func addOrMove(after index: Int) {
        if index + 1 < options.count { focused = options[index + 1].id } else { add() }
    }

    private func remove(_ id: UUID) {
        guard options.count > 2 else { return }
        options.removeAll { $0.id == id }
    }

    private func move(_ index: Int, by step: Int) {
        let target = index + step
        guard options.indices.contains(index), options.indices.contains(target) else { return }
        options.swapAt(index, target)
    }

    private func create() {
        let maxVotes: UInt32 = several ? UInt32(max(most, 0)) : 1
        busy = true
        failure = nil
        Task {
            do {
                try await model.accountForDetails.createPoll(token: model.token, question: question, options: options.map(\.text),
                                                             anonymous: anonymous, maxVotes: maxVotes)
                Log.app.info("polls: made a poll")
                // The poll's message comes with the next poll of the chat: followed in, as a message sent is.
                model.table?.scrollToBottom()
                dismiss()
            } catch {
                failure = error.localizedDescription
            }
            busy = false
        }
    }
}

/// An option being typed in New Poll…, with an identity that lasts while it moves.
struct PollOptionDraft: Identifiable, Equatable {
    let id = UUID()
    var text = ""
}
