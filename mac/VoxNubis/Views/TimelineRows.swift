import AppKit
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// What a row needs from around it.
struct RowContext {
    let isGroup: Bool
    /// The last of its author's run: their picture goes beside it, where the eye ends, as Messages places it.
    let lastOfRun: Bool
    let model: TimelineModel
    let table: TimelineTable
    /// The timeline is 520 points wide or more: the hover bar has its room beside the bubbles (docs/mac-design.md,
    /// "Narrow sizes"); narrower, the context menu and the Message menu keep every action.
    var wide = true

    /// The room kept beside a bubble on its inner side, where the hover bar shows.
    var innerRoom: CGFloat { wide ? HoverBar.room : 60 }
}

/// One row of the timeline (docs/mac-design.md, "The timeline"), as the bridge describes it. Each row is one element
/// for VoiceOver, read in the core's words, with the message's actions as its custom actions.
struct TimelineRowView: View {
    let row: TimelineRow
    let context: RowContext

    var body: some View {
        Group {
            switch row.content {
            case .newMessages:
                NewMessagesLine()
            case .day(let timestamp):
                Text(TimelineFormat.day(timestamp))
                    .font(.caption.bold()).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity).padding(.vertical, 8)
                    .accessibilityAddTraits(.isHeader)
            case .system(let shown, let more, let label):
                SystemLines(id: row.id, shown: shown, more: more, label: label, context: context)
            case .message(let message):
                MessageRow(message: message, context: context, indent: 0)
            case .threadReply(let message):
                MessageRow(message: message, context: context, indent: 28)
            case .pictures(let messages):
                PicturesRow(messages: messages, context: context)
            case .pending(let pending):
                PendingRow(pending: pending, context: context)
            case .gap:
                HStack(spacing: 6) {
                    ProgressView().controlSize(.small)
                    Text("Loading messages…").font(.caption).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity).padding(.vertical, 10)
            case .thread(let thread):
                ThreadSummary(thread: thread, context: context)
            case .typing:
                Text(context.model.typingLine.isEmpty ? " " : context.model.typingLine)
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, context.isGroup ? 48 : 10).padding(.vertical, 2)
                    .accessibilityHidden(context.model.typingLine.isEmpty)
            }
        }
        .padding(.horizontal, 12)
    }
}

/// "New Messages": a line in the accent colour with the words in it.
struct NewMessagesLine: View {
    var body: some View {
        HStack(spacing: 8) {
            Rectangle().fill(Color.accentColor).frame(height: 1)
            Text("New Messages").font(.caption.bold()).foregroundStyle(Color.accentColor).fixedSize()
            Rectangle().fill(Color.accentColor).frame(height: 1)
        }
        .padding(.vertical, 6)
        .accessibilityElement(children: .combine)
    }
}

/// A system message, or a folded run: the most telling line with "N more", opened in place.
struct SystemLines: View {
    let id: UInt64
    let shown: SystemLine
    let more: [SystemLine]
    let label: String
    let context: RowContext

    var body: some View {
        let open = context.model.unfolded.contains(id)
        VStack(spacing: 2) {
            if open {
                ForEach((more + [shown]).sorted { $0.id < $1.id }, id: \.id) { line in
                    Text("\(line.text) · \(TimelineFormat.clock(line.timestamp))")
                }
            } else {
                HStack(spacing: 6) {
                    Text("\(shown.text) · \(TimelineFormat.clock(shown.timestamp))")
                    if !more.isEmpty {
                        Button("\(more.count) more") {
                            context.model.toggleFold(id)
                            if let index = context.model.rows.firstIndex(where: { $0.id == id }) { context.table.rowChanged(index) }
                        }
                        .buttonStyle(.link).font(.caption.bold())
                    }
                }
            }
        }
        .font(.caption).foregroundStyle(.secondary).multilineTextAlignment(.center)
        .frame(maxWidth: .infinity).padding(.vertical, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
    }
}

/// The bubble's colours for the appearance and the accent (`BubbleColors`).
struct BubbleLook {
    let fill: Color
    let link: NSColor
    let foot: Color

    init(own: Bool, dark: Bool) {
        let accent = NSColor.controlAccentColor
        let bubble = own ? BubbleColors.ownBubble(accent: accent, dark: dark) : BubbleColors.otherBubble(dark: dark)
        fill = Color(nsColor: bubble.color)
        link = BubbleColors.link(accent: accent, on: bubble, dark: dark).color
        foot = Color(nsColor: .labelColor).opacity(BubbleColors.footOpacity(dark: dark))
    }
}

/// A message: the author's name over the first bubble of a run (groups only), their picture beside the last, the
/// bubble with the quote, text, pictures, files, poll and link card, its foot, and the reactions under it.
struct MessageRow: View {
    let message: MessageView
    let context: RowContext
    let indent: CGFloat
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var hovering = false

    var body: some View {
        let dark = colorScheme == .dark
        let look = BubbleLook(own: message.own, dark: dark)
        let showsPeople = context.isGroup && !message.own
        HStack(alignment: .bottom, spacing: 8) {
            if message.own { Spacer(minLength: context.innerRoom) }
            if showsPeople {
                Group {
                    if context.lastOfRun {
                        PersonPicture(message: message, context: context)
                    } else {
                        Color.clear
                    }
                }
                .frame(width: 30, height: 30)
                .padding(.leading, indent)
            } else if !message.own && indent > 0 {
                Color.clear.frame(width: indent, height: 1)
            }
            VStack(alignment: message.own ? .trailing : .leading, spacing: 3) {
                if showsPeople && !message.grouped {
                    Text(message.author).font(.caption.bold()).foregroundStyle(.secondary).padding(.leading, 10)
                }
                if let emoji = message.largeEmoji, !message.deleted {
                    Text(emoji).font(.system(size: 44))
                        .hoverBar(message: message, rowID: rowID, hovering: hovering, context: context)
                    Foot(message: message, context: context, colour: Color.secondary)
                } else {
                    Bubble(message: message, context: context, look: look, outlined: contrast == .increased)
                        .hoverBar(message: message, rowID: rowID, hovering: hovering, context: context)
                }
                if !message.reactions.isEmpty {
                    Reactions(message: message, context: context)
                }
            }
            .frame(maxWidth: 520, alignment: message.own ? .trailing : .leading)
            if !message.own { Spacer(minLength: context.innerRoom) }
        }
        .padding(.trailing, message.own ? indent : 0)
        .padding(.top, message.grouped ? 1 : 6)
        .padding(.bottom, 1)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibleLabel)
        .messageActions(message: message, context: context)
    }

    /// The row's identity in the table (the focused message is a row).
    private var rowID: UInt64? { context.model.rows.first { $0.content.holds(message.id) }?.id }

    /// The core's words, with one's own message's state.
    private var accessibleLabel: String {
        guard message.own, !message.deleted else { return message.label }
        let read = context.model.lastCommonRead.map { message.id <= $0 } ?? false
        return message.label + (read ? ". Read by everyone" : ". Sent")
    }
}

/// A bubble's parts, one under another: as wide as its widest part (a short message makes a narrow bubble), the
/// last part, the foot, at the trailing edge. Each part is measured once, at the width the bubble is offered, and
/// placed at exactly that size: measuring again at the bubble's own (narrower) width let a text wrap once more than
/// it was measured, so the bubble ended above its foot and cut the time off.
struct BubbleStack: Layout {
    var spacing: CGFloat

    struct Measured {
        var width: CGFloat?
        var sizes: [CGSize] = []
    }

    func makeCache(subviews: Subviews) -> Measured { Measured() }

    func updateCache(_ cache: inout Measured, subviews: Subviews) { cache = Measured() }

    private func sizes(_ width: CGFloat?, subviews: Subviews, cache: inout Measured) -> [CGSize] {
        if cache.width == width, cache.sizes.count == subviews.count, !cache.sizes.isEmpty { return cache.sizes }
        let sizes = subviews.map { $0.sizeThatFits(ProposedViewSize(width: width, height: nil)) }
        cache = Measured(width: width, sizes: sizes)
        return sizes
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Measured) -> CGSize {
        let sizes = sizes(proposal.width, subviews: subviews, cache: &cache)
        let height = sizes.map(\.height).reduce(0, +) + spacing * CGFloat(max(0, sizes.count - 1))
        return CGSize(width: sizes.map(\.width).max() ?? 0, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Measured) {
        let sizes = sizes(proposal.width ?? cache.width, subviews: subviews, cache: &cache)
        var y = bounds.minY
        for (index, subview) in subviews.enumerated() {
            let size = sizes[index]
            let x = index == subviews.count - 1 ? bounds.maxX - size.width : bounds.minX
            subview.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: size.width, height: size.height))
            y += size.height + spacing
        }
    }
}

/// A message's bubble.
struct Bubble: View {
    let message: MessageView
    let context: RowContext
    let look: BubbleLook
    let outlined: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        BubbleStack(spacing: 6) {
            if let reply = message.reply {
                Button { context.model.goTo(reply.id) } label: {
                    HStack(spacing: 6) {
                        Rectangle().fill(Color(nsColor: look.link)).frame(width: 3)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(reply.author).font(.caption.bold())
                            Text(reply.deleted ? "Message deleted" : reply.text).font(.caption).lineLimit(1)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .fixedSize(horizontal: false, vertical: true)
                }
                .buttonStyle(.plain)
                .help("Go to the message")
            }
            if message.deleted {
                Text("Message deleted").italic().foregroundStyle(.secondary)
            } else if hasText {
                let find = context.model.finding
                SelectableText(text: FindMarks.marked(MessageText.attributed(parts: message.parts, markdown: message.markdown,
                                                                             style: .standard(link: look.link)),
                                                      term: find.showing ? find.searchable : nil, current: find.current == message.id))
            }
            ForEach(message.files.filter(\.picture), id: \.id) { file in
                PictureTile(file: file, files: message.files, context: context, maximum: 320)
            }
            ForEach(message.files.filter { !$0.picture }, id: \.id) { file in
                FileCard(file: file, files: message.files, context: context)
            }
            if let poll = message.poll {
                PollCard(question: poll, line: message.pollLine, pollId: message.pollId, model: context.model)
            }
            if let card = context.model.card(for: message) {
                LinkCardView(card: card, context: context)
            }
            Foot(message: message, context: context, colour: look.foot)
        }
        .padding(.horizontal, 10).padding(.vertical, 7)
        .background(shape.fill(look.fill))
        .overlay { if outlined { shape.stroke(Color.primary.opacity(0.5), lineWidth: 1) } }
        .fixedSize(horizontal: false, vertical: true)
    }

    /// Text besides the files: a file's message is its name alone, which the card shows.
    private var hasText: Bool {
        guard !message.plain.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        return message.parts.contains { part in
            if case .text(let text) = part { return !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            return true
        }
    }
}

/// A bubble's foot: edited, a pin, the time, and one's own state.
struct Foot: View {
    let message: MessageView
    let context: RowContext
    let colour: Color

    var body: some View {
        HStack(spacing: 4) {
            if message.edited { Text("edited") }
            if message.pinned { Image(systemName: "pin.fill").imageScale(.small) }
            Text(TimelineFormat.clock(message.timestamp))
            if message.own && !message.deleted {
                let read = context.model.lastCommonRead.map { message.id <= $0 } ?? false
                Image(systemName: read ? "checkmark.circle.fill" : "checkmark").imageScale(.small)
                    .help(read ? "Read by everyone" : "Sent")
            }
        }
        .font(.caption2).foregroundStyle(colour)
    }
}

/// Reactions as chips under the bubble: the emoji and the count, one's own outlined in the accent; a click adds or
/// takes back that reaction; who reacted is the tooltip, asked once the pointer reaches the chip. Where the person
/// may not react (the core's `allowed`: a read-only conversation, the react permission taken, the lobby), the chips
/// still say who reacted, and are not buttons: a click changes nothing and they do not look pressable (DESIGN.md,
/// "What cannot be done"). VoiceOver reads the message row as one element, so the reason is the row's hint
/// (`messageActions`), not the chip's.
struct Reactions: View {
    let message: MessageView
    let context: RowContext

    var body: some View {
        let mayReact = context.model.offers(for: message).react
        HStack(spacing: 4) {
            ForEach(message.reactions, id: \.emoji) { reaction in
                ReactionChip(message: message.id, reaction: reaction, mayReact: mayReact, context: context)
            }
        }
    }
}

struct ReactionChip: View {
    let message: Int64
    let reaction: ReactionView
    let mayReact: Bool
    let context: RowContext
    @State private var who = ""

    var body: some View {
        Group {
            if mayReact {
                Button { context.model.react(message, reaction.emoji) } label: { chip }
                    .buttonStyle(.plain)
            } else {
                chip
            }
        }
        .help(who.isEmpty ? reaction.label : who)
        .accessibilityLabel(who.isEmpty ? reaction.label : "\(reaction.label): \(who)")
        .onHover { inside in
            guard inside, who.isEmpty, let conversation = context.model.conversation else { return }
            Task { who = (try? await conversation.whoReacted(id: message, emoji: reaction.emoji)) ?? "" }
        }
    }

    /// The emoji and the count in a capsule; one's own outlined in the accent. Where a click changes nothing, the fill
    /// is the plainer one, so it does not read as a control.
    private var chip: some View {
        HStack(spacing: 3) {
            Text(reaction.emoji)
            Text("\(reaction.count)").font(.caption.monospacedDigit())
        }
        .padding(.horizontal, 7).padding(.vertical, 2)
        .background(Capsule().fill(reaction.own ? Color.accentColor.opacity(mayReact ? 0.18 : 0.1) : Color.primary.opacity(mayReact ? 0.07 : 0.04)))
        .overlay(Capsule().stroke(reaction.own ? Color.accentColor.opacity(mayReact ? 1 : 0.5) : Color.clear, lineWidth: 1))
    }
}

/// A picture in a bubble: the server's preview at the size its proportions give, a click opens Quick Look, dragging
/// it out gives the file.
struct PictureTile: View {
    let file: FileView
    let files: [FileView]
    let context: RowContext
    let maximum: CGFloat
    /// The size the gallery gives it (`Gallery`); the picture fills it.
    var fixed: CGSize?
    @State private var image: NSImage?

    var body: some View {
        let size = fixed ?? Self.size(file, maximum: maximum)
        ZStack {
            Color.primary.opacity(0.06)
            if let image {
                Image(nsImage: image).resizable().aspectRatio(contentMode: .fill)
            }
            if file.video {
                Image(systemName: "play.circle.fill").font(.system(size: 36)).foregroundStyle(.white).shadow(radius: 3)
            }
        }
        .frame(width: size.width, height: size.height)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .contentShape(Rectangle())
        .onTapGesture { context.table.open(file, among: files) }
        .onDrag { context.table.dragProvider(file) }
        .help(file.name)
        .accessibilityLabel(file.video ? "Video \(file.name)" : "Picture \(file.name)")
        .task(id: "\(file.id):\(context.model.conversation != nil)") {
            let scale = NSScreen.main?.backingScaleFactor ?? 2
            let pixels = UInt32(max(size.width, size.height) * scale)
            guard let conversation = context.model.conversation else { return }
            image = await Pictures.shared.preview(file.id, points: max(size.width, size.height)) {
                try await conversation.filePreview(fileId: file.id, width: pixels, height: pixels)
            }
        }
    }

    /// The tile's size: the picture's proportions within `maximum`, a box where the server gave none.
    static func size(_ file: FileView, maximum: CGFloat) -> CGSize {
        guard let width = file.width, let height = file.height, width > 0, height > 0 else {
            return CGSize(width: maximum * 0.75, height: maximum * 0.56)
        }
        let scale = min(maximum / CGFloat(width), maximum / CGFloat(height), 1)
        return CGSize(width: max(80, CGFloat(width) * scale), height: max(60, CGFloat(height) * scale))
    }
}

/// A file: the file type's own icon, the name and size; a double click opens it, a click Quick Look. A video or sound
/// file plays in the app's player on a click instead, with a play mark on its icon; one whose kind the Mac's player
/// does not open (WebM, Matroska, Ogg) says so under its name, so Open With is the person's first thought
/// (docs/mac-design.md, "Videos").
struct FileCard: View {
    let file: FileView
    let files: [FileView]
    let context: RowContext

    var body: some View {
        HStack(spacing: 8) {
            Image(nsImage: Self.icon(file)).resizable().frame(width: 32, height: 32)
                .overlay(alignment: .bottomTrailing) {
                    if file.play != nil && file.playsHere {
                        Image(systemName: "play.circle.fill").font(.system(size: 14)).symbolRenderingMode(.palette)
                            .foregroundStyle(.white, Color.accentColor).offset(x: 3, y: 3)
                    }
                }
            VStack(alignment: .leading, spacing: 1) {
                Text(file.name).lineLimit(2)
                if let size = file.size {
                    Text(ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file))
                        .font(.caption).foregroundStyle(.secondary)
                }
                if file.play != nil && !file.playsHere {
                    Text(Self.playsElsewhere).font(.caption).foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(8)
        .frame(width: 260)
        .background(RoundedRectangle(cornerRadius: 8).fill(Color.primary.opacity(0.06)))
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { context.table.openFile(file) }
        .onTapGesture { context.table.open(file, among: files) }
        .onDrag { context.table.dragProvider(file) }
        .accessibilityLabel(Self.label(file))
    }

    /// The core's words under a video that plays in another app.
    static let playsElsewhere = playsElsewhereWords()

    static func label(_ file: FileView) -> String {
        switch file.play {
        case .video?: file.playsHere ? "Video \(file.name)" : "Video \(file.name), \(playsElsewhere)"
        case .sound?: file.playsHere ? "Sound file \(file.name)" : "Sound file \(file.name), \(playsElsewhere)"
        case nil: "File \(file.name)"
        }
    }

    static func icon(_ file: FileView) -> NSImage {
        let type = UTType(mimeType: file.mimetype) ?? UTType(filenameExtension: (file.name as NSString).pathExtension) ?? .data
        return NSWorkspace.shared.icon(for: type)
    }
}

/// A link's preview card: the picture, the title and the site.
struct LinkCardView: View {
    let card: LinkCard
    let context: RowContext
    @State private var image: NSImage?

    var body: some View {
        Button { if let url = URL(string: card.url) { NSWorkspace.shared.open(url) } } label: {
            VStack(alignment: .leading, spacing: 0) {
                if card.imageUrl != nil {
                    ZStack {
                        Color.primary.opacity(0.06)
                        if let image { Image(nsImage: image).resizable().aspectRatio(contentMode: .fill) }
                    }
                    .frame(width: 280, height: 140).clipped()
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(card.title).font(.callout.bold()).lineLimit(2).multilineTextAlignment(.leading)
                    if let description = card.description, !description.isEmpty {
                        Text(description).font(.caption).lineLimit(2).foregroundStyle(.secondary)
                    }
                    Text(URL(string: card.url)?.host() ?? card.url).font(.caption).foregroundStyle(.secondary)
                }
                .padding(8).frame(width: 280, alignment: .leading)
            }
            .background(.background.opacity(0.6))
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.12)))
        }
        .buttonStyle(.plain)
        .onDrag { NSItemProvider(object: (URL(string: card.url) ?? URL(fileURLWithPath: "/")) as NSURL) }
        .task(id: "\(card.imageUrl ?? ""):\(context.model.conversation != nil)") {
            guard let url = card.imageUrl, let conversation = context.model.conversation else { return }
            image = await Pictures.shared.preview("link:\(url)", points: 280) { try await conversation.linkPicture(url: url) }
        }
    }
}

/// Pictures sent alone one after another: tiles in one bubble that hugs them (`Gallery`), on the sender's side as
/// other bubbles are; its width follows the number of pictures and their proportions.
struct PicturesRow: View {
    let messages: [MessageView]
    let context: RowContext
    @Environment(\.colorScheme) private var colorScheme
    @State private var hovering = false

    var body: some View {
        let first = messages[0]
        let own = first.own
        let files = messages.flatMap(\.files)
        let showsPeople = context.isGroup && !own
        let rows = Gallery.rows(files.map { file in
            guard let width = file.width, let height = file.height, width > 0, height > 0 else { return nil }
            return CGFloat(width) / CGFloat(height)
        })
        HStack(alignment: .bottom, spacing: 8) {
            if own { Spacer(minLength: context.innerRoom) }
            if showsPeople {
                Group { if context.lastOfRun { PersonPicture(message: first, context: context) } else { Color.clear } }
                    .frame(width: 30, height: 30)
            }
            VStack(alignment: own ? .trailing : .leading, spacing: 3) {
                if showsPeople && !first.grouped {
                    Text(first.author).font(.caption.bold()).foregroundStyle(.secondary).padding(.leading, 10)
                }
                VStack(alignment: own ? .trailing : .leading, spacing: Gallery.gap) {
                    ForEach(rows.indices, id: \.self) { line in
                        HStack(spacing: Gallery.gap) {
                            ForEach(rows[line].indices, id: \.self) { column in
                                let index = rows[..<line].map(\.count).reduce(0, +) + column
                                if files.indices.contains(index) {
                                    PictureTile(file: files[index], files: files, context: context, maximum: Gallery.width,
                                                fixed: rows[line][column])
                                }
                            }
                        }
                    }
                }
                .padding(4)
                .background(RoundedRectangle(cornerRadius: 14).fill(BubbleLook(own: own, dark: colorScheme == .dark).fill))
                .fixedSize()
                .hoverBar(message: messages[messages.count - 1], rowID: context.model.rows.first { $0.content.holds(first.id) }?.id,
                          hovering: hovering, context: context)
                if let last = messages.last {
                    Foot(message: last, context: context, colour: .secondary)
                }
            }
            if !own { Spacer(minLength: context.innerRoom) }
        }
        .padding(.top, first.grouped ? 1 : 6)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(messages.map(\.label).joined(separator: ". "))
        .messageActions(message: messages[messages.count - 1], context: context)
    }
}

/// A message on its way (the outbox's states, docs/mac-design.md, "The timeline"): on one's own side, faded until the
/// server has it, its state beside it in the core's words: a clock while it waits ("Waiting to send", offline too),
/// how far a file got while it is sent, a clock and Discard while its arrival is not confirmed, and an error with the
/// reason, Retry and Discard once it failed. Its menu has the same, with Edit while it has not left.
struct PendingRow: View {
    let pending: PendingView
    let context: RowContext
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let look = BubbleLook(own: true, dark: colorScheme == .dark)
        let failed: String? = { if case .failed(let reason) = pending.state { return reason } else { return nil } }()
        HStack {
            Spacer(minLength: 60)
            VStack(alignment: .trailing, spacing: 4) {
                BubbleStack(spacing: 4) {
                    if let name = pending.fileName {
                        Label(name, systemImage: "doc").lineLimit(1).truncationMode(.middle)
                        if pending.state == .sending {
                            if let done = context.model.progress[pending.referenceId] {
                                ProgressView(value: done).progressViewStyle(.linear).frame(minWidth: 140)
                            } else {
                                ProgressView().progressViewStyle(.linear).frame(minWidth: 140)
                            }
                        }
                    }
                    if !pending.text.isEmpty { Text(pending.text) }
                    HStack(spacing: 4) {
                        Image(systemName: failed == nil ? "clock" : "exclamationmark.circle.fill")
                            .foregroundStyle(failed == nil ? look.foot : Color.red)
                        if failed == nil { Text(pending.stateText) }
                    }
                    .font(.caption2).foregroundStyle(look.foot)
                }
                .padding(.horizontal, 10).padding(.vertical, 7)
                .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(look.fill))
                .opacity(failed == nil ? 0.75 : 1)
                if failed != nil || pending.state == .unconfirmed {
                    HStack(spacing: 8) {
                        if failed != nil {
                            Text(pending.stateText).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                            Button("Retry") { context.model.retry(pending.referenceId) }
                        }
                        if pending.canDiscard { Button("Discard") { context.model.discard(pending.referenceId) } }
                    }
                    .controlSize(.small)
                }
            }
            .frame(maxWidth: 520, alignment: .trailing)
        }
        .padding(.top, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(pending.label)
        .accessibilityAction(named: "Retry") { if failed != nil { context.model.retry(pending.referenceId) } }
        .accessibilityAction(named: "Discard") { if pending.canDiscard { context.model.discard(pending.referenceId) } }
    }
}

/// A poll in its message's bubble: its question and whether it ended (the core's line); a click opens the poll, to vote
/// or see the results.
struct PollCard: View {
    let question: String
    let line: String?
    let pollId: Int64?
    let model: TimelineModel

    var body: some View {
        Button { if let pollId { model.openPoll(pollId) } } label: {
            HStack(spacing: 10) {
                Image(systemName: "chart.bar.xaxis").font(.title3).foregroundStyle(.secondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text(question.isEmpty ? "Poll" : question).font(.body.bold()).multilineTextAlignment(.leading)
                    if let line { Text(line).font(.caption).foregroundStyle(.secondary) }
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").imageScale(.small).foregroundStyle(.tertiary)
            }
            .padding(8)
            .background(RoundedRectangle(cornerRadius: 8).fill(Color.primary.opacity(0.06)))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(pollId == nil)
        .help("Open the Poll")
        .accessibilityLabel([question, line].compactMap { $0 }.joined(separator: ", "))
    }
}

/// A thread's summary under its first message: the disclosure opens the newest replies in place, All Replies opens
/// the thread in the thread pane.
struct ThreadSummary: View {
    let thread: ThreadView
    let context: RowContext

    var body: some View {
        HStack(spacing: 8) {
            if thread.own { Spacer(minLength: 60) }
            Button { context.model.openThread(thread.root, !thread.open) } label: {
                HStack(spacing: 6) {
                    Image(systemName: thread.open ? "chevron.down" : "chevron.right").imageScale(.small)
                    Text(thread.replies == 1 ? "1 reply" : "\(thread.replies) replies").bold().foregroundStyle(Color.accentColor)
                    if let author = thread.lastAuthor, let time = thread.lastTime {
                        Text("Last reply from \(author), \(TimelineFormat.clock(time))").foregroundStyle(.secondary)
                    }
                    if thread.open && thread.notShown > 0 {
                        Text("\(thread.notShown) more in the thread").foregroundStyle(.secondary)
                    }
                }
                .font(.callout)
            }
            .buttonStyle(.plain)
            // The whole thread with its own field, beside the timeline (docs/mac-design.md, "Threads").
            Button("All Replies") { context.model.showThread(thread.root, title: thread.title) }
                .buttonStyle(.link).font(.callout)
                .help("Open the thread beside the conversation")
            if !thread.own { Spacer(minLength: 60) }
        }
        .padding(.leading, thread.own ? 0 : (context.isGroup ? 48 : 10))
        .padding(.trailing, thread.own ? 10 : 0)
        .padding(.vertical, 3)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(thread.label)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { context.model.openThread(thread.root, !thread.open) }
        .accessibilityAction(named: "All Replies") { context.model.showThread(thread.root, title: thread.title) }
    }
}

/// A person's picture beside their run.
struct PersonPicture: View {
    let message: MessageView
    let context: RowContext
    @Environment(\.colorScheme) private var colorScheme
    @State private var drawn: Pictures.Drawn?

    var body: some View {
        let dark = colorScheme == .dark
        PictureCircle(drawn: drawn, fallback: .initials(message.author), size: 30)
            .task(id: "\(message.actorId):\(dark):\(context.model.conversation != nil)") {
                guard message.actorType == "users", let conversation = context.model.conversation else { return }
                drawn = Pictures.shared.cached("user:\(message.actorId):\(dark):30")
                guard drawn == nil else { return }
                let fetched = await Pictures.shared.person(message.actorId, dark: dark, points: 30, conversation: conversation)
                guard !Task.isCancelled else { return }
                drawn = fetched
            }
            .accessibilityHidden(true)
    }
}

/// A bubble's text in an `NSTextView`: selectable as all Mac text is (Look Up, Translate, Services, a double click
/// selects a word), its links clickable, measured for the width it is offered.
struct SelectableText: NSViewRepresentable {
    let text: NSAttributedString

    func makeNSView(context: Context) -> BubbleTextView {
        // TextKit 1, the engine `MessageText.size` measures with: TextKit 2, NSTextView's default, lays out lists and
        // quotes taller than that, and the text ran past the height its bubble was given.
        let view = BubbleTextView(usingTextLayoutManager: false)
        view.isEditable = false
        view.isSelectable = true
        view.drawsBackground = false
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.isVerticallyResizable = false
        view.isHorizontallyResizable = false
        view.textContainer?.widthTracksTextView = true
        view.linkTextAttributes = [.cursor: NSCursor.pointingHand, .underlineStyle: NSUnderlineStyle.single.rawValue]
        view.setAccessibilityElement(false)
        view.textStorage?.setAttributedString(text)
        return view
    }

    func updateNSView(_ view: BubbleTextView, context: Context) {
        if view.textStorage?.isEqual(to: text) != true {
            view.textStorage?.setAttributedString(text)
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: BubbleTextView, context: Context) -> CGSize? {
        MessageText.size(text, maxWidth: proposal.width ?? 500)
    }
}

/// A bubble's text view: its menu is the message's, with the system's items for the selection after ours.
final class BubbleTextView: NSTextView {
    /// The table the bubble is in, and its controller.
    private var timeline: TimelineTable? {
        var view: NSView? = superview
        while let current = view, !(current is TimelineTableView) { view = current.superview }
        return (view as? TimelineTableView)?.controller
    }

    // A click into the text focuses its message, as a click beside it does; the Message menu follows.
    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { timeline?.select(rowOf: self) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        timeline?.focusMayHaveMoved()
        return resigned
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let system = super.menu(for: event)
        var view: NSView? = superview
        while let current = view, !(current is TimelineTableView) { view = current.superview }
        guard let table = view as? TimelineTableView, let controller = table.controller else { return system }
        let selected = selectedRanges.compactMap { range -> String? in
            let range = range.rangeValue
            return range.length > 0 ? (string as NSString).substring(with: range) : nil
        }.joined(separator: "\n")
        return controller.textMenu(for: event, system: system, selection: selected)
    }
}

/// The hover bar (docs/mac-design.md, "The hover bar"): a small glass bar at the bubble's upper inner corner while
/// the pointer is over the message or the message has the keyboard's focus, with Add Reaction, Reply, Forward (its
/// sheet) and More (the message's menu). Its room beside the bubble is kept while it is hidden (`RowContext.innerRoom`),
/// so nothing moves when it shows. Reply in Thread shows on a message in a thread, opening the thread pane. What it
/// offers is the menus' (`TimelineModel.offers(for:)`).
struct HoverBar: View {
    let message: MessageView
    let context: RowContext

    /// The room it needs beside a bubble: five buttons and the gap to the bubble.
    nonisolated static let room: CGFloat = 168

    var body: some View {
        let offers = context.model.offers(for: message)
        HStack(spacing: 0) {
            if offers.react {
                button("Add Reaction", key: "⌘T", symbol: "face.smiling") { context.table.showReactions(for: message.id) }
            }
            if offers.reply {
                button("Reply", key: "⌘R", symbol: "arrowshape.turn.up.left") { context.model.reply(to: message) }
            }
            if offers.forward {
                button("Forward", key: "⇧⌘F", symbol: "arrowshape.turn.up.right") { context.model.forwarding = message }
            }
            if offers.replyInThread {
                button("Reply in Thread", key: "⇧⌘R", symbol: "bubble.left.and.text.bubble.right") { context.model.replyInThread(message) }
            }
            button("More", key: nil, symbol: "ellipsis") { context.table.showMenu(forMessage: message.id) }
        }
        .padding(2)
        .glassEffect(.regular, in: .capsule)
    }

    private func button(_ title: String, key: String?, symbol: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 13, weight: .medium)).frame(width: 28, height: 24)
        }
        .buttonStyle(.borderless)
        .help(key.map { "\(title) (\($0))" } ?? title)
        .accessibilityLabel(title)
    }
}

extension View {
    /// The hover bar at this view's upper inner corner, beside it: shown while the pointer is over the message's row, the
    /// message has the keyboard's focus, or its reaction popover is open; only where the timeline is wide enough.
    func hoverBar(message: MessageView, rowID: UInt64?, hovering: Bool, context: RowContext) -> some View {
        let shown = context.wide && !message.deleted
            && (hovering || (rowID != nil && context.model.focusedRow == rowID) || context.model.reactingTo == message.id)
        return overlay(alignment: message.own ? .topLeading : .topTrailing) {
            // Made only while shown: what it offers is asked of the core then. Its room beside the bubble is kept
            // by the row (`RowContext.innerRoom`), so nothing moves.
            if shown {
                // A frame of no width at the bubble's edge, the bar drawn outward from it, beside the bubble.
                HoverBar(message: message, context: context)
                    .fixedSize()
                    .padding(message.own ? .trailing : .leading, 6)
                    .frame(width: 0, alignment: message.own ? .trailing : .leading)
                    .accessibilityHidden(true)
            }
        }
    }

    /// A message's actions for VoiceOver (VO-Command-Space), as the hover bar and the menu have them, so VoiceOver
    /// reaches them without the pointer: Add Reaction, Reply, Copy, Copy Link to Message, Edit, Delete…, and the menu
    /// itself (VO-Shift-M). Where its reactions are read but reacting is not allowed, the hint says so in the core's
    /// words.
    func messageActions(message: MessageView, context: RowContext) -> some View {
        let offers = context.model.offers(for: message)
        return accessibilityActions {
            if offers.react {
                Button("Add Reaction") { context.table.showReactions(for: message.id) }
            }
            if offers.reply {
                Button("Reply") { context.model.reply(to: message) }
            }
            if offers.forward {
                Button("Forward") { context.model.forwarding = message }
            }
            if offers.replyInThread {
                Button("Reply in Thread") { context.model.replyInThread(message) }
            }
            if let poll = message.pollId {
                Button("Open Poll") { context.model.openPoll(poll) }
            }
            if offers.copy {
                Button("Copy") { TimelineTable.copy(message.plain) }
                Button("Copy Link to Message") { if let link = context.model.messageLink(message.id) { TimelineTable.copy(link) } }
            }
            if offers.edit {
                Button("Edit") { context.model.startEdit(message) }
            }
            if offers.delete {
                Button("Delete…") { context.table.confirmDelete(message) }
            }
        }
        .accessibilityAction(.showMenu) { context.table.showMenu(forMessage: message.id) }
        .accessibilityHint(!offers.react && !message.reactions.isEmpty ? failureFound(.react, .forbidden) : "")
    }
}
