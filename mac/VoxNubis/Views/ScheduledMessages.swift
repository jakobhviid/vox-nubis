import SwiftUI
import VoxCore

/// Scheduled Messages (Conversation > Scheduled Messages; docs/mac-design.md, "The composer"), as Linux's dialog: the
/// messages this account scheduled in the conversation, the soonest first, each with Edit… (its text and when it is
/// sent) and Cancel Message, and "Nothing scheduled" when there are none. Talk sends a scheduled message itself at its
/// time. The rules are the core's (`vox_core::send_later`: a change keeps its text and a time still to come), through
/// the bridge, and a failure is said in the sheet in the core's words. While the list shows it is read again every
/// minute (`scheduledReadEvery`), as Linux's, so what another device scheduled, changed or cancelled comes in: drawn
/// again only when it differs, and a failed reading keeps the list.
struct ScheduledMessagesSheet: View {
    let model: TimelineModel
    @Environment(\.dismiss) private var dismiss
    @State private var items: [ScheduledItem]?
    @State private var failure: String?
    @State private var editing: ScheduledItem?
    /// Messages being cancelled: hidden until the server answers.
    @State private var cancelling: Set<String> = []

    private var account: Account { model.accountForDetails }

    var body: some View {
        Group {
            if let editing {
                ScheduledEditor(item: editing, token: model.token, account: account) { changed in
                    self.editing = nil
                    if let changed {
                        model.notice = tr("Scheduled for {when}", ["when": Later.date(changed.sendAt).formatted(date: .abbreviated, time: .shortened)], comment: "Said once a message is scheduled. {when} is the date and time it will be sent.")
                        Task { await load() }
                    }
                }
            } else {
                list
            }
        }
        .frame(width: 440, height: 480)
        .task {
            await load()
            await follow()
        }
    }

    /// Reads the list again on the core's timer while the sheet is open (the task ends with it); not while a message
    /// is being edited, whose page shows nothing of the list.
    private func follow() async {
        let every = Duration.seconds(Int(scheduledReadEvery()))
        while !Task.isCancelled {
            try? await Task.sleep(for: every)
            guard !Task.isCancelled, editing == nil, cancelling.isEmpty else { continue }
            guard let read = try? await account.scheduledMessages(token: model.token) else {
                Log.app.info("scheduled: reading the open list again failed; it stays")
                continue
            }
            if read != items {
                items = read
                failure = nil
                Log.app.info("scheduled: the open list changed elsewhere")
            }
        }
    }

    private var list: some View {
        VStack(spacing: 10) {
            SheetTitle(text: tr("Scheduled Messages", comment: "The title of the sheet that lists the messages waiting to be sent later.")).padding(.top, 16)
            List(shown, id: \.id) { item in
                HStack(alignment: .top, spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(item.text.split(whereSeparator: \.isWhitespace).joined(separator: " ")).lineLimit(2)
                        Text(when(item)).font(.caption).foregroundStyle(item.failed ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                    }
                    Spacer()
                    Button(tr("Edit…", comment: "Scheduled Messages: the button that changes a scheduled message's text or time.")) { editing = item }.controlSize(.small)
                    Button { cancel(item) } label: { Image(systemName: "trash") }
                        .controlSize(.small)
                        .help(tr("Cancel Message", comment: "Scheduled Messages: the button that cancels a scheduled message, so it is never sent."))
                        .accessibilityLabel(tr("Cancel Message", comment: "Scheduled Messages: the button that cancels a scheduled message, so it is never sent."))
                }
                .padding(.vertical, 2)
                .accessibilityElement(children: .combine)
                .accessibilityAction(named: tr("Edit", comment: "A Message menu item: change the text of one's message.")) { editing = item }
                .accessibilityAction(named: tr("Cancel Message", comment: "Scheduled messages, a VoiceOver action: do not send this message.")) { cancel(item) }
                .contextMenu {
                    Button(tr("Edit…", comment: "Scheduled Messages: the button that changes a scheduled message's text or time.")) { editing = item }
                    Button(tr("Cancel Message", comment: "Scheduled Messages: the button that cancels a scheduled message, so it is never sent.")) { cancel(item) }
                }
            }
            .listStyle(.inset)
            .overlay {
                if items == nil && failure == nil {
                    ProgressView()
                } else if items != nil && shown.isEmpty {
                    ContentUnavailableView(tr("Nothing scheduled", comment: "Scheduled Messages, when no message waits."), systemImage: "clock",
                                           description: Text(tr("Send Later, in the + menu, schedules what you type.", comment: "Scheduled Messages, under Nothing scheduled.")))
                }
            }
            if let failure {
                Text(failure).font(.callout).foregroundStyle(.red).lineLimit(3).padding(.horizontal, 16)
            }
        }
        .padding(.bottom, 8)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button(tr("Done", comment: "The button that closes a sheet.")) { dismiss() } }
        }
    }

    private var shown: [ScheduledItem] { (items ?? []).filter { !cancelling.contains($0.id) } }

    /// When it goes; for one the server could not send, when it was due and "Not sent", as Linux says.
    private func when(_ item: ScheduledItem) -> String {
        let date = Later.date(item.sendAt).formatted(date: .abbreviated, time: .shortened)
        return item.failed ? tr("{when} · Not sent", ["when": date], comment: "Scheduled Messages: a message the server could not send. {when} is when it was due.") : date
    }

    private func load() async {
        do {
            items = try await account.scheduledMessages(token: model.token)
            failure = nil
        } catch {
            failure = error.localizedDescription
        }
    }

    private func cancel(_ item: ScheduledItem) {
        cancelling.insert(item.id)
        Task {
            do {
                try await account.cancelScheduled(token: model.token, id: item.id)
                Log.app.info("scheduled: cancelled a message")
                // The list again from the server, so the last one cancelled leaves "Nothing scheduled".
                await load()
            } catch {
                failure = error.localizedDescription
            }
            cancelling.remove(item.id)
        }
    }
}

/// Edit…: the message's text, and when it is sent, as the system's graphical date picker and the same time as fields
/// (Send Later's Custom… sheet); Save is dimmed, with why under it, while the core refuses the change.
private struct ScheduledEditor: View {
    let item: ScheduledItem
    let token: String
    let account: Account
    let done: (ScheduledItem?) -> Void
    @State private var text: String
    @State private var date: Date
    @State private var saving = false
    @State private var failure: String?
    @FocusState private var textFocused: Bool

    init(item: ScheduledItem, token: String, account: Account, done: @escaping (ScheduledItem?) -> Void) {
        self.item = item
        self.token = token
        self.account = account
        self.done = done
        _text = State(initialValue: item.text)
        _date = State(initialValue: Later.date(item.sendAt))
    }

    var body: some View {
        let refusal = scheduledChangeRefusal(text: text, at: Later.seconds(date))
        VStack(alignment: .leading, spacing: 10) {
            SheetTitle(text: tr("Edit Scheduled Message", comment: "The title of the sheet that changes a scheduled message.")).padding(.top, 16)
            TextEditor(text: $text)
                .font(.body)
                .scrollContentBackground(.hidden)
                .padding(6)
                .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .textBackgroundColor)))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color(nsColor: .separatorColor)))
                .frame(minHeight: 70, maxHeight: 110)
                .focused($textFocused)
                .accessibilityLabel(tr("Message", comment: "What VoiceOver calls the field of a message's text."))
            HStack(alignment: .top, spacing: 12) {
                DatePicker(tr("Send at", comment: "What VoiceOver calls the date picker of a scheduled message."), selection: $date, displayedComponents: [.date, .hourAndMinute])
                    .datePickerStyle(.graphical)
                    .labelsHidden()
                VStack(alignment: .leading, spacing: 8) {
                    Text(tr("Send At", comment: "Edit Scheduled Message: the heading over the time it is sent at.")).font(.headline)
                    DatePicker(tr("Send at", comment: "What VoiceOver calls the date picker of a scheduled message."), selection: $date, displayedComponents: [.date, .hourAndMinute])
                        .datePickerStyle(.stepperField)
                        .labelsHidden()
                    Text(refusal ?? date.formatted(date: .complete, time: .shortened))
                        .font(.callout)
                        .foregroundStyle(refusal == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let failure {
                Text(failure).font(.callout).foregroundStyle(.red).lineLimit(3)
            }
        }
        .padding(.horizontal, 16).padding(.bottom, 8)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel", comment: "The button that closes a sheet without doing anything.")) { done(nil) } }
            ToolbarItem(placement: .confirmationAction) {
                Button(tr("Save", comment: "The button that keeps the changes made in a sheet.")) { save() }
                    .disabled(refusal != nil || saving)
                    .accessibilityHint(refusal ?? "")
            }
        }
        .onAppear { textFocused = true }
    }

    private func save() {
        saving = true
        failure = nil
        Task {
            do {
                let changed = try await account.editScheduled(token: token, item: item, text: text, sendAt: Later.seconds(date))
                Log.app.info("scheduled: changed a message")
                done(changed)
            } catch {
                // The page stays, with what was typed.
                saving = false
                failure = error.localizedDescription
            }
        }
    }
}
