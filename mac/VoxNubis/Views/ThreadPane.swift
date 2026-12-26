import AppKit
import SwiftUI
import VoxCore

/// The toolbar's Threads (and View > Threads, Go To): the conversation's recent threads in a popover, as Linux's
/// Threads dialog lists them, each with its title, its replies and when the last came, newest activity first; one
/// opens in the thread pane (docs/mac-design.md, "Threads"). New Thread… starts one where Talk allows it. The list is
/// the store's (`vox_core::store::threads`, `Conversation.threads`): the one kept from the last run at once where
/// nothing is known yet, then the server's, read again as the model hears `TimelineEvent.threads`. A row's menu has
/// Rename… where the core lets the person rename the thread (`ThreadItem.renamable`), which renames it in place, in
/// the row: the new title shows at once, and a refusal is said under the list with the title as it was. A thread with
/// new replies (the store's read state) has its title bold, an accent dot and "2 new replies".
struct ThreadsPopover: View {
    /// The open conversation's model, whose conversation holds the store's threads.
    let model: TimelineModel?
    let token: String
    let account: Account
    /// The person may start a thread here (`Here.startThread`).
    let canStart: Bool
    let open: (ThreadItem) -> Void
    let start: () -> Void
    @State private var list: ThreadsList?
    /// A rename refused, in the core's words.
    @State private var refusal: String?
    /// The thread whose row is being renamed.
    @State private var renaming: Int64?

    private var threads: [ThreadItem]? { list?.threads }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(tr("Threads", comment: "The heading of the pane that lists the conversation's threads.")).font(.headline).padding(.horizontal, 14).padding(.top, 12).padding(.bottom, 6)
                .accessibilityAddTraits(.isHeader)
            Group {
                if let threads, !threads.isEmpty {
                    List(threads, id: \.id) { thread in
                        if renaming == thread.id {
                            VStack(alignment: .leading, spacing: 2) {
                                ThreadRenameField(current: thread.title, font: .body.bold()) { title in
                                    rename(thread, to: title)
                                } done: {
                                    renaming = nil
                                }
                                Text(detail(thread)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            }
                        } else {
                            let new = thread.newReplies
                            Button { open(thread) } label: {
                                HStack(alignment: .firstTextBaseline) {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(thread.title.isEmpty ? tr("Thread", comment: "A thread without a title, in the threads pane.") : thread.title)
                                            .fontWeight(new > 0 ? .bold : .medium).lineLimit(2)
                                        Text(detail(thread)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                    }
                                    Spacer(minLength: 4)
                                    if new > 0 {
                                        HStack(spacing: 5) {
                                            Circle().fill(Color.accentColor).frame(width: 7, height: 7)
                                            Text(threadNewRepliesLine(count: new)).font(.caption.bold()).foregroundStyle(Color.accentColor)
                                        }
                                    }
                                    Image(systemName: "chevron.right").imageScale(.small).foregroundStyle(.tertiary)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel([thread.title, detail(thread), new > 0 ? threadNewRepliesLine(count: new) : nil].compactMap { $0 }.joined(separator: ", "))
                            .contextMenu {
                                if thread.renamable {
                                    Button(tr("Rename…", comment: "A thread's menu item: changes its title.")) { renaming = thread.id }
                                }
                            }
                            .accessibilityActions {
                                if thread.renamable {
                                    Button(tr("Rename…", comment: "A thread's menu item: changes its title.")) { renaming = thread.id }
                                }
                            }
                        }
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                } else if threads != nil {
                    ContentUnavailableView(tr("No Threads Yet", comment: "The threads pane while the conversation has none."), systemImage: "bubble.left.and.text.bubble.right",
                                           description: Text(canStart ? tr("Start one with New Thread…", comment: "Under No Threads Yet, where one may start a thread.") : tr("Threads started here show up here.", comment: "Under No Threads Yet, where one may not start a thread.")))
                } else if let failure = list?.failure {
                    Text(failure).font(.callout).foregroundStyle(.secondary).padding(14)
                } else {
                    ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .frame(height: listHeight)
            // A failed fetch under the list it knows, which stays.
            if let failure = list?.failure, threads?.isEmpty == false {
                Text(failure).font(.caption).foregroundStyle(.secondary).lineLimit(3).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14).padding(.vertical, 6)
            }
            if let refusal {
                Text(refusal).font(.caption).foregroundStyle(.red).lineLimit(3).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14).padding(.vertical, 6)
            }
            if canStart {
                Divider()
                Button(tr("New Thread…", comment: "The composer's + menu: starts a thread."), systemImage: "plus") { start() }
                    .buttonStyle(.borderless)
                    .padding(.horizontal, 14).padding(.vertical, 8)
            }
        }
        .frame(width: 320)
        .onAppear {
            model?.conversation?.wantThreads()
            read()
        }
        .onChange(of: model?.threadsSerial) { _, _ in read() }
        // A role or the conversation changed: who may rename a thread follows.
        .onChange(of: model?.here) { _, _ in read() }
        .onChange(of: model?.unreadThreads) { _, _ in read() }
    }

    /// As tall as its rows, up to about seven; room for the empty state's words otherwise.
    private var listHeight: CGFloat {
        guard let threads, !threads.isEmpty else { return 180 }
        return min(CGFloat(threads.count) * 46 + 12, 320)
    }

    /// "3 replies · 10:05", with the last reply's author where the server says.
    private func detail(_ thread: ThreadItem) -> String {
        var parts = [thread.repliesLine]
        if thread.lastActivity > 0 { parts.append(SharedWords.time(thread.lastActivity)) }
        if let author = thread.lastAuthor, thread.replies > 0 { parts.append(author) }
        return parts.joined(separator: " · ")
    }

    /// The store's threads as they are now.
    private func read() {
        guard let now = model?.conversation?.threads(), now != list else { return }
        if list?.threads == nil, let count = now.threads?.count { Log.app.info("threads: listed \(count) threads\(now.cached ? " as kept" : "")") }
        list = now
    }

    /// Renames a thread from its row, as the store's intent: the row shows the new title at once (told with
    /// `TimelineEvent.threads`), and a refusal is said under the list, the title as it was. Nothing to wait for here.
    private func rename(_ thread: ThreadItem, to title: String) -> String? {
        refusal = nil
        let (account, token) = (account, token)
        Task {
            do {
                _ = try await account.renameThread(token: token, threadId: thread.id, title: title)
                Log.app.info("threads: renamed a thread from the list")
            } catch {
                refusal = error.localizedDescription
            }
        }
        return nil
    }
}

/// The thread pane (docs/mac-design.md, "Threads"): one thread in the inspector's place, at the window's trailing
/// side, beside the conversation, as Slack and Teams show a thread: its title and count, its messages oldest first,
/// drawn as the timeline draws them (`MessageRow`: bubbles, pictures, files, reactions, links, the hover bar and the
/// context menu), older pages as the person scrolls up, and a field of its own that replies in the thread. The bell in
/// its header says how the thread notifies (following it, Talk's four levels). What it shows is the store's
/// (`Conversation.threadPage`): what the timeline holds of the thread at once, then the server's, read again as the
/// model hears `TimelineEvent.threads` (a reply from anyone, a rename, a level). Showing the thread reads its replies,
/// so its summary drops its mark. Linux shows the same in its details panel.
/// Where the core lets the person rename it (`ThreadItem.renamable`), the header's menu has Rename…, and a double click
/// on the title does the same: the title becomes a field in place, as Finder and Notes rename. A rename and a level
/// show at once; a refusal is said under the messages, the value as it was.
struct ThreadPane: View {
    let model: TimelineModel
    let thread: ThreadRef
    let here: Here
    let close: () -> Void
    @State private var page: ThreadPage?
    /// A reply, a rename or a level refused, in the core's words.
    @State private var failure: String?
    @State private var text = ""
    @State private var sending = false
    @State private var renaming = false
    @FocusState private var fieldFocused: Bool
    /// Whether the pane's window is the key window of the app in front: only then are its replies seen.
    @Environment(\.controlActiveState) private var activeState

    private var info: ThreadItem? { page?.info }
    private var messages: [MessageView]? { page.flatMap { $0.messages.isEmpty && $0.loading ? nil : $0.messages } }
    private var title: String { info.map { $0.title.isEmpty ? nil : $0.title }.flatMap { $0 } ?? (thread.title.isEmpty ? tr("Thread", comment: "A thread without a title, in the threads pane.") : thread.title) }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    if renaming {
                        ThreadRenameField(current: title, font: .headline) { newTitle in
                            rename(to: newTitle)
                        } done: {
                            renaming = false
                        }
                    } else {
                        Text(title).font(.headline).lineLimit(2).accessibilityAddTraits(.isHeader)
                            .onTapGesture(count: 2) { if info?.renamable == true { renaming = true } }
                    }
                    if let info { Text(info.repliesLine).font(.caption).foregroundStyle(.secondary) }
                }
                Spacer(minLength: 0)
                if let info, !renaming { bell(info) }
                if info?.renamable == true && !renaming {
                    Menu {
                        Button(tr("Rename…", comment: "A thread's menu item: changes its title.")) { renaming = true }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .menuStyle(.button)
                    .buttonStyle(.borderless)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help(tr("Thread Menu", comment: "The menu button in an open thread's header, its tooltip and its name for VoiceOver."))
                    .accessibilityLabel(tr("Thread Menu", comment: "The menu button in an open thread's header, its tooltip and its name for VoiceOver."))
                }
                Button(action: close) { Image(systemName: "xmark") }
                    .buttonStyle(.borderless)
                    .help(tr("Close the Thread", comment: "The cross in an open thread's header, its tooltip and its name for VoiceOver."))
                    .accessibilityLabel(tr("Close the Thread", comment: "The cross in an open thread's header, its tooltip and its name for VoiceOver."))
            }
            .padding(.horizontal, 14).padding(.vertical, 10)
            Divider()
            ScrollViewReader { scroller in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if page?.hasOlder == true {
                            Button(tr("Show Older Replies", comment: "At the top of an open thread, while it has older replies than shown.")) { model.conversation?.olderThread(threadId: thread.id) }
                                .buttonStyle(.link).font(.callout)
                                .frame(maxWidth: .infinity).padding(.vertical, 6)
                                .onAppear { model.conversation?.olderThread(threadId: thread.id) }
                        }
                        let shown = messages ?? []
                        ForEach(Array(shown.enumerated()), id: \.element.id) { index, message in
                            // The last of its author's run: the next message starts a new header, or there is none.
                            let lastOfRun = index + 1 >= shown.count || !shown[index + 1].grouped
                            row(message, lastOfRun: lastOfRun).id(message.id)
                        }
                    }
                    .padding(.vertical, 8)
                }
                .defaultScrollAnchor(.bottom)
                .overlay {
                    if messages == nil && page?.failure == nil { ProgressView() }
                    if let failure = page?.failure, messages == nil {
                        ContentUnavailableView(tr("Cannot Show the Thread", comment: "An open thread, when its messages could not be read."), systemImage: "exclamationmark.triangle", description: Text(failure))
                    }
                }
                .onChange(of: messages?.last?.id) { _, last in
                    if let last { scroller.scrollTo(last, anchor: .bottom) }
                }
            }
            if let words = failure ?? (messages != nil ? page?.failure : nil) {
                Text(words).font(.caption).foregroundStyle(.red).lineLimit(2).padding(.horizontal, 12).padding(.top, 4)
            }
            field
        }
        .background(Color(nsColor: .textBackgroundColor))
        .task(id: thread.id) {
            renaming = false
            failure = nil
            model.conversation?.wantThread(threadId: thread.id)
            read()
        }
        .onChange(of: thread.id) { old, _ in model.conversation?.unwantThread(threadId: old) }
        .onDisappear { model.conversation?.unwantThread(threadId: thread.id) }
        // The store's threads changed: a reply from anyone, a rename, a level, the server's page.
        .onChange(of: model.threadsSerial) { _, _ in read() }
        // A role or the conversation changed: whether the thread may be renamed here follows.
        .onChange(of: model.here) { _, _ in read() }
        .onChange(of: model.threadFieldSerial, initial: true) { _, _ in
            DispatchQueue.main.async { fieldFocused = true }
        }
        // Its window comes forward (clicked, or the app activated): the replies it shows are seen then.
        .onChange(of: activeState) { _, state in
            if state == .key { saw() }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("Thread {title}", ["title": title], comment: "What VoiceOver calls an open thread. {title} is its title."))
    }

    /// Its own field, as the composer's look: a glass capsule with the send arrow once there is text; Return sends,
    /// Option-Return breaks the line. In its place, the line that says why where the person may not write.
    @ViewBuilder private var field: some View {
        if let silence = here.silence {
            SilenceLine(text: silence)
        } else {
            HStack(alignment: .bottom, spacing: 6) {
                TextField(tr("Reply in Thread", comment: "An open thread's field, empty, and its name."), text: $text, prompt: Text(tr("Reply in Thread", comment: "An open thread's field, empty, and its name.")), axis: .vertical)
                    .textFieldStyle(.plain)
                    .lineLimit(1...6)
                    .focused($fieldFocused)
                    .onSubmit { send() }
                    .disabled(!here.write.usable)
                if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Button(action: send) {
                        Image(systemName: "arrow.up.circle.fill").font(.system(size: 20)).foregroundStyle(Color.accentColor)
                    }
                    .buttonStyle(.plain)
                    .disabled(sending)
                    .help(tr("Send", comment: "What VoiceOver calls the send button."))
                    .accessibilityLabel(tr("Send", comment: "What VoiceOver calls the send button."))
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 7)
            .glassEffect(.regular, in: .rect(cornerRadius: 17))
            .padding(10)
        }
    }

    /// A message as the timeline draws it, where the timeline's table is there to act through; else the plain row.
    @ViewBuilder private func row(_ message: MessageView, lastOfRun: Bool) -> some View {
        if let table = model.table {
            MessageRow(message: message, context: RowContext(isGroup: model.isGroup, lastOfRun: lastOfRun, model: model, table: table, wide: false), indent: 0)
                .padding(.horizontal, 8)
        } else {
            ThreadMessageRow(message: message, model: model).padding(.horizontal, 12).padding(.vertical, 4)
        }
    }

    /// The bell: how the thread notifies the account, Talk's four levels, the one in effect checked; a choice shows at
    /// once (the store's intent) and goes to the server.
    private func bell(_ info: ThreadItem) -> some View {
        let levels = threadLevels()
        let name = tr("Thread Notifications", comment: "The bell in an open thread's header: its tooltip and its name for VoiceOver; how the thread notifies.")
        return Menu {
            Picker(name, selection: Binding(get: { Int(info.level) }, set: { setLevel(UInt32($0)) })) {
                ForEach(Array(levels.enumerated()), id: \.offset) { index, level in Text(level).tag(index) }
            }
            .pickerStyle(.inline)
            .labelsHidden()
        } label: {
            Image(systemName: info.level == 3 ? "bell.slash" : "bell")
        }
        .menuStyle(.button)
        .buttonStyle(.borderless)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(name)
        .accessibilityLabel(name)
        .accessibilityValue(Int(info.level) < levels.count ? levels[Int(info.level)] : "")
    }

    private func setLevel(_ level: UInt32) {
        failure = nil
        let (account, token, id) = (model.accountForDetails, model.token, thread.id)
        Task {
            do {
                _ = try await account.setThreadLevel(token: token, threadId: id, level: level)
                Log.app.info("threads: changed how a thread notifies")
            } catch {
                failure = error.localizedDescription
            }
        }
    }

    /// The thread as the store holds it now; the replies it shows are seen.
    private func read() {
        guard let now = model.conversation?.threadPage(threadId: thread.id), now != page else { return }
        let newest = now.messages.last?.id != page?.messages.last?.id
        page = now
        if newest { saw() }
    }

    /// The pane shows the thread, in the key window of the app in front: its replies are seen, and its summary drops
    /// its mark. Loaded behind another window, they are seen once its window comes forward (`activeState`).
    private func saw() {
        guard NSApp.isActive, activeState == .key, let newest = messages?.last?.id else { return }
        model.sawThread(thread.id, upTo: newest)
    }

    /// Renames the thread from the header, as the store's intent: the header shows the new title at once, others see
    /// it with the server's `thread_renamed`; a refusal is said under the messages. Nothing to wait for here.
    private func rename(to newTitle: String) -> String? {
        failure = nil
        let (account, token, id) = (model.accountForDetails, model.token, thread.id)
        Task {
            do {
                _ = try await account.renameThread(token: token, threadId: id, title: newTitle)
                Log.app.info("threads: renamed a thread from the pane")
            } catch {
                failure = error.localizedDescription
            }
        }
        return nil
    }

    private func send() {
        let reply = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !reply.isEmpty, !sending else { return }
        sending = true
        text = ""
        Task {
            do {
                try await model.accountForDetails.replyInThread(token: model.token, threadId: thread.id, text: reply)
                // The reply comes into the timeline with the chat's next answer, and the store's page with it.
                model.conversation?.wantThread(threadId: thread.id)
            } catch {
                // Nothing typed is lost: it goes back in the field.
                if text.isEmpty { text = reply }
                failure = error.localizedDescription
            }
            sending = false
        }
    }
}

/// Renaming a thread in place, as Finder and Notes rename: the title becomes a field with the focus and all of it
/// selected. Return renames, or ends where nothing changed; Escape leaves it as it was; a click elsewhere renames where
/// the title is a new one Talk takes (`threadNewTitle`), else leaves it. The core's words say why a title cannot be
/// taken (`threadRenameRefusal`), under the field. The rename itself shows at once and the field ends; the server's
/// refusal is said by whoever asked (the popover under its list, the pane under its messages).
struct ThreadRenameField: View {
    let current: String
    let font: Font
    /// Renames to the title given: the core's words where it cannot be sent, or none once asked (a rename is the
    /// store's intent, shown at once; its refusal is said where the rename was asked).
    let rename: (String) -> String?
    let done: () -> Void
    @State private var text = ""
    @State private var failure: String?
    @State private var started = false
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            TextField(tr("Title", comment: "A thread's title, the field that renames it and its name."), text: $text, prompt: Text(tr("Title", comment: "A thread's title, the field that renames it and its name.")))
                .textFieldStyle(.roundedBorder)
                .font(font)
                .focused($focused)
                .onSubmit { commit(ending: true) }
                .onExitCommand { done() }
                .onChange(of: text) { _, _ in failure = nil }
                .accessibilityLabel(tr("Title", comment: "A thread's title, the field that renames it and its name."))
            if let words = failure ?? threadRenameRefusal(title: text) {
                Text(words).font(.caption).foregroundStyle(failure == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                    .lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .onAppear {
            guard !started else { return }
            started = true
            text = current
            DispatchQueue.main.async { focused = true }
        }
        .onChange(of: focused) { _, now in
            // The focus went elsewhere (a click outside): rename where the title is a new one, else leave it.
            if !now && started && failure == nil { commit(ending: false) }
        }
    }

    /// Renames where the title is new and taken; `ending` (Return) also ends where nothing changed. A title refused by
    /// the core keeps the field, with its words, for Return; for a click away it leaves the title as it was.
    private func commit(ending: Bool) {
        guard let title = threadNewTitle(title: text, current: current) else {
            if threadRenameRefusal(title: text) == nil || !ending { done() }
            return
        }
        if let failed = rename(title) {
            failure = failed
            focused = true
        } else {
            done()
        }
    }
}

/// A message in the thread pane: the author and time over its text in a bubble of the timeline's colours; files by
/// name, opened as the timeline opens them.
struct ThreadMessageRow: View {
    let message: MessageView
    let model: TimelineModel
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let look = BubbleLook(own: message.own, dark: colorScheme == .dark)
        VStack(alignment: message.own ? .trailing : .leading, spacing: 2) {
            if !message.grouped {
                HStack(spacing: 6) {
                    Text(message.own ? tr("You", comment: "One's own message's author, in a thread.") : message.author).font(.caption.bold())
                    Text(TimelineFormat.clock(message.timestamp)).font(.caption).foregroundStyle(.secondary)
                }
                .padding(.horizontal, 4)
            }
            VStack(alignment: .leading, spacing: 4) {
                if message.deleted {
                    Text(tr("Message deleted", comment: "In place of a deleted message.")).italic().foregroundStyle(.secondary)
                } else {
                    if !message.plain.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && message.files.isEmpty {
                        SelectableText(text: MessageText.attributed(parts: message.parts, markdown: message.markdown, style: look.style))
                    }
                    ForEach(message.files, id: \.id) { file in
                        Button { model.table?.open(file, among: message.files) } label: {
                            Label(file.name, systemImage: file.picture ? "photo" : "doc").lineLimit(1)
                        }
                        .buttonStyle(.link)
                    }
                    if let poll = message.poll {
                        PollCard(question: poll, line: message.pollLine, pollId: message.pollId, model: model)
                    }
                }
            }
            .foregroundStyle(look.text)
            .padding(.horizontal, 12).padding(.vertical, 7)
            .bubbleBackground(fill: look.fill, tail: false, own: message.own, outlined: false)
            .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: message.own ? .trailing : .leading)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(message.label)
    }
}

/// New Thread… (the + menu, the Threads list): a thread started with a title and its first message, where Talk allows
/// it (`Here.startThread`). What it needs is the core's (`vox_core::threads::start_refusal`); Start Thread is dimmed,
/// with why, until then. The new thread opens in the thread pane.
struct NewThreadSheet: View {
    let model: TimelineModel
    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var text = ""
    @State private var failure: String?
    @State private var busy = false
    @FocusState private var titleFocused: Bool

    private var refusal: String? { threadStartRefusal(title: title, text: text) }

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle(text: tr("New Thread", comment: "The title of the sheet that starts a thread.")).padding(.top, 16)
            Form {
                TextField(tr("Title", comment: "A thread's title, the field that renames it and its name."), text: $title, prompt: Text(tr("What is it about?", comment: "New Thread: the title field's placeholder.")))
                    .focused($titleFocused)
                TextField(tr("Message", comment: "The name of the field of a message's text."), text: $text, prompt: Text(tr("The first message", comment: "New Thread: the message field's placeholder.")), axis: .vertical)
                    .lineLimit(3...8)
            }
            .formStyle(.grouped)
            if let shown = failure ?? (title.isEmpty && text.isEmpty ? nil : refusal) {
                Text(shown).font(.callout).foregroundStyle(failure == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                    .lineLimit(3).padding(.horizontal, 20).padding(.bottom, 6)
            }
        }
        .frame(width: 420, height: 320)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("Start Thread", comment: "New Thread: the button that starts the thread.")) { start() }.disabled(busy || refusal != nil)
            }
        }
        .onAppear { titleFocused = true }
    }

    private func start() {
        busy = true
        failure = nil
        let shownTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                let id = try await model.accountForDetails.startThread(token: model.token, title: title, text: text)
                Log.app.info("threads: started a thread")
                model.table?.scrollToBottom()
                dismiss()
                model.showThread(id, title: shownTitle)
            } catch {
                failure = error.localizedDescription
            }
            busy = false
        }
    }
}
