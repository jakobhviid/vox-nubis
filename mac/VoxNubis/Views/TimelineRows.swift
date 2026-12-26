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

    /// The time line over the row, after a pause (`TimelineTable.pause`).
    var timeLine: Int64?
    /// A day's line: the time of the day's first message, said with the day.
    var dayTime: Int64?
    /// Read or Delivered under one's own message.
    var ownState = OwnState.none

    enum OwnState: String {
        case none, read, delivered
    }

    /// The room kept beside a bubble on its inner side, where the hover bar shows.
    var innerRoom: CGFloat { wide ? HoverBar.room : 60 }

    /// What the row's height depends on besides the row: measured again when it changes.
    var key: String { "\(lastOfRun):\(timeLine ?? 0):\(dayTime ?? 0):\(ownState.rawValue):\(wide)" }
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
                // Messages has no day headings: the time line over the day's first message says the day.
                TimeLine(text: context.dayTime.map { TimelineFormat.line($0) } ?? TimelineFormat.day(timestamp))
                    .accessibilityAddTraits(.isHeader)
            case .system(let shown, let more, let label):
                SystemLines(id: row.id, shown: shown, more: more, label: label, context: context)
            case .message(let message):
                if let line = message.threadLine, let thread = message.threadId {
                    // A reply whose thread's first message is not loaded: which thread, and a click opens it.
                    VStack(spacing: 0) {
                        ThreadLine(text: line, own: message.own, context: context) { context.model.showThread(thread, title: context.model.threadTitle(thread) ?? "") }
                        MessageRow(message: message, context: context, indent: 0)
                    }
                } else {
                    MessageRow(message: message, context: context, indent: 0)
                }
            case .threadReply(let message):
                MessageRow(message: message, context: context, indent: 28)
            case .pictures(let messages):
                PicturesRow(messages: messages, context: context)
            case .pending(let pending):
                PendingRow(pending: pending, context: context)
            case .gap:
                HStack(spacing: 6) {
                    ProgressView().controlSize(.small)
                    Text(tr("Loading messages…", comment: "The top of the timeline while older messages load.")).font(.caption).foregroundStyle(.secondary)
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

/// The time between runs, as Messages shows it: centred in small secondary type, the day and the time.
struct TimeLine: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary)
            .frame(maxWidth: .infinity).padding(.top, 12).padding(.bottom, 4)
    }
}

/// "New Messages": a line in the accent colour with the words in it.
struct NewMessagesLine: View {
    var body: some View {
        HStack(spacing: 8) {
            Rectangle().fill(Color.accentColor).frame(height: 1)
            Text(tr("New Messages", comment: "The line over the first unread message in the timeline.")).font(.caption.bold()).foregroundStyle(Color.accentColor).fixedSize()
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
                        Button(tr(one: "{count} more", other: "{count} more", count: more.count, comment: "A button after a line of the timeline's system messages that shows the others folded under it.")) {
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

/// The bubble's colours for the appearance and the accent (`BubbleColors`): one's own the accent with white text,
/// others' grey with the label colour, as Messages'.
struct BubbleLook {
    let own: Bool
    let fill: Color
    let link: NSColor
    let foot: Color
    let text: Color

    init(own: Bool, dark: Bool) {
        self.own = own
        let accent = NSColor.controlAccentColor
        if own {
            fill = Color(nsColor: BubbleColors.ownFill(accent: accent, dark: dark).color)
            link = BubbleColors.ownText.color
            foot = Color.white.opacity(0.85)
            text = .white
        } else {
            let bubble = BubbleColors.otherBubble(dark: dark)
            fill = Color(nsColor: bubble.color)
            link = BubbleColors.link(accent: accent, on: bubble, dark: dark).color
            foot = Color(nsColor: .labelColor).opacity(BubbleColors.footOpacity(dark: dark))
            text = Color(nsColor: .labelColor)
        }
    }

    /// The text's look in the bubble.
    var style: MessageText.Style { own ? .onAccent() : .standard(link: link) }
}

/// A bubble's tail, as Messages draws it on the last bubble of a run: at the lower corner on the sender's side,
/// curling outward six points past the side. Drawn for one's own (lower right), mirrored for others'; it covers the
/// rounded corner, so the bubble runs into it.
struct BubbleTail: Shape {
    var own: Bool

    func path(in rect: CGRect) -> Path {
        let x = rect.maxX
        let y = rect.maxY
        var path = Path()
        path.move(to: CGPoint(x: x - 24, y: y - 20))
        path.addLine(to: CGPoint(x: x, y: y - 20))
        path.addCurve(to: CGPoint(x: x + 6, y: y), control1: CGPoint(x: x, y: y - 7), control2: CGPoint(x: x + 2, y: y - 1.5))
        path.addCurve(to: CGPoint(x: x - 11, y: y - 0.5), control1: CGPoint(x: x + 0.5, y: y + 1), control2: CGPoint(x: x - 5, y: y + 0.5))
        path.addLine(to: CGPoint(x: x - 24, y: y))
        path.closeSubpath()
        guard !own else { return path }
        return path.applying(CGAffineTransform(a: -1, b: 0, c: 0, d: 1, tx: rect.minX + rect.maxX, ty: 0))
    }
}

/// A bubble's corners: rounder than before, as Messages' (18 points, at most half the height).
let bubbleRadius: CGFloat = 18

extension View {
    /// A bubble's background: its rounded shape with the tail where it ends a run, outlined while Increase Contrast
    /// is on.
    func bubbleBackground(fill: Color, tail: Bool, own: Bool, outlined: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: bubbleRadius, style: .continuous)
        return background {
            ZStack {
                shape.fill(fill)
                if tail { BubbleTail(own: own).fill(fill) }
                if outlined { shape.stroke(Color.primary.opacity(0.5), lineWidth: 1) }
            }
        }
    }
}

/// A message, as Messages lays one out: the time line over it after a pause, the author's name over the first bubble
/// of a run (groups only), their picture beside the last, the bubble with the quote, text, pictures, files, poll and
/// link card, and its foot where it was edited or pinned; the reactions as badges on its upper inner corner; Read or
/// Delivered under one's own last. The exact time is the tooltip, the hover bar's first word and the menu's first
/// line.
struct MessageRow: View {
    let message: MessageView
    let context: RowContext
    let indent: CGFloat
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let dark = colorScheme == .dark
        let look = BubbleLook(own: message.own, dark: dark)
        let showsPeople = context.isGroup && !message.own
        VStack(spacing: 0) {
            if let time = context.timeLine { TimeLine(text: TimelineFormat.line(time)) }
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
                VStack(alignment: message.own ? .trailing : .leading, spacing: 2) {
                    if showsPeople && !message.grouped {
                        Text(message.author).font(.system(size: 11)).foregroundStyle(.secondary).padding(.leading, 12)
                    }
                    // One's own message sent as one's other account (a federated pair): that account's label over it.
                    if let sentAs = message.sentAs, !message.grouped {
                        Text(sentAs).font(.system(size: 11)).foregroundStyle(.secondary).padding(.trailing, 12)
                    }
                    if let emoji = message.largeEmoji, !message.deleted {
                        Text(emoji).font(.system(size: 48 * TextSize.scale))
                            .help(TimelineFormat.full(message.timestamp))
                            .reactionBadges(message: message, context: context)
                            .hoverBar(message: message, rowID: rowID, context: context)
                        if message.edited || message.pinned { Foot(message: message, colour: Color.secondary) }
                    } else {
                        // The time is the bubble's own tooltip, under the badge and the hover bar: around them, it took
                        // the place of each reaction's tooltip (who reacted).
                        Bubble(message: message, context: context, look: look, tail: context.lastOfRun, outlined: contrast == .increased)
                            .help(TimelineFormat.full(message.timestamp))
                            .reactionBadges(message: message, context: context)
                            .hoverBar(message: message, rowID: rowID, context: context)
                    }
                }
                .frame(maxWidth: 560, alignment: message.own ? .trailing : .leading)
                if !message.own { Spacer(minLength: context.innerRoom) }
            }
            .padding(.top, message.reactions.isEmpty ? 0 : ReactionBadges.rise)
            if context.ownState != .none {
                OwnStateLine(state: context.ownState)
            }
        }
        .padding(.trailing, message.own ? indent : 0)
        .padding(.top, message.grouped && context.timeLine == nil ? 2 : 8)
        .padding(.bottom, 1)
        .contentShape(Rectangle())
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
        return message.label + ". " + (read ? tr("Read by everyone", comment: "The mark at the foot of one's own message: the server has it (Sent), or everyone in the conversation read it.") : tr("Sent", comment: "What VoiceOver says at the end of one's own message that the server has, not read by everyone yet."))
    }
}

/// A bubble's parts, one under another: as wide as its widest part (a short message makes a narrow bubble), the
/// foot, where there is one, at the trailing edge. Each part is measured once, at the width the bubble is offered, and
/// placed at exactly that size: measuring again at the bubble's own (narrower) width let a text wrap once more than
/// it was measured, so the bubble ended above its foot and cut the time off.
struct BubbleStack: Layout {
    var spacing: CGFloat
    /// The last part is the foot, placed at the trailing edge.
    var footLast = true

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
            let x = footLast && index == subviews.count - 1 ? bounds.maxX - size.width : bounds.minX
            subview.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: size.width, height: size.height))
            y += size.height + spacing
        }
    }
}

/// Read or Delivered under one's own last message, as Messages says it (Talk tells no time for it).
struct OwnStateLine: View {
    let state: RowContext.OwnState

    var body: some View {
        Text(state == .read ? tr("Read", context: "mark", comment: "The mark under one's own last message once everyone read it.") : tr("Delivered", comment: "The mark under one's own last message once the server has it."))
            .font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.trailing, 6).padding(.top, 3)
    }
}

/// A message's bubble.
struct Bubble: View {
    let message: MessageView
    let context: RowContext
    let look: BubbleLook
    var tail = false
    let outlined: Bool

    var body: some View {
        BubbleStack(spacing: 6, footLast: message.edited || message.pinned) {
            if let reply = message.reply {
                // A private reply's quote names the group it was written in ("Ben in Plans") and opens it there.
                let elsewhere = context.model.quotedPlace(message.id)
                Button { context.model.openQuote(of: message) } label: {
                    HStack(spacing: 6) {
                        Rectangle().fill(Color(nsColor: look.link)).frame(width: 3)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(elsewhere?.authorLine ?? reply.author).font(.system(size: 12, weight: .semibold))
                            Text(reply.deleted ? tr("Message deleted", comment: "In place of a deleted message.") : reply.text).font(.system(size: 12)).lineLimit(1)
                                .foregroundStyle(look.text.opacity(0.75))
                        }
                    }
                    .fixedSize(horizontal: false, vertical: true)
                }
                .buttonStyle(.plain)
                .help(elsewhere == nil ? tr("Go to the message", comment: "The tooltip of a reply's quote of the message it answers.") : tr("Go to the message in “{name}”", ["name": elsewhere?.authorLine ?? ""], comment: "The tooltip of a private reply's quote of a message in another conversation. {name} is who wrote it and where (Ben in Plans)."))
            }
            if message.deleted {
                Text(tr("Message deleted", comment: "In place of a deleted message.")).italic().foregroundStyle(.secondary)
            } else if hasText {
                let find = context.model.finding
                SelectableText(text: FindMarks.marked(MessageText.attributed(parts: message.parts, markdown: message.markdown,
                                                                             style: look.style),
                                                      term: find.showing ? find.searchable : nil, current: find.current == message.id))
            }
            ForEach(message.files.filter(\.picture), id: \.id) { file in
                PictureTile(file: file, files: message.files, context: context, maximum: 320)
            }
            ForEach(message.files.filter { !$0.picture }, id: \.id) { file in
                if file.voice && file.playsHere {
                    VoiceMessagePlayer(file: file, context: context, look: look)
                } else {
                    FileCard(file: file, files: message.files, context: context)
                }
            }
            if let poll = message.poll {
                PollCard(question: poll, line: message.pollLine, pollId: message.pollId, model: context.model)
            }
            if let card = context.model.card(for: message) {
                LinkCardView(card: card, context: context)
            }
            if message.edited || message.pinned {
                Foot(message: message, colour: look.foot)
            }
        }
        .foregroundStyle(look.text)
        .padding(.horizontal, 13).padding(.vertical, 8)
        .bubbleBackground(fill: look.fill, tail: tail, own: message.own, outlined: outlined)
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

/// A bubble's foot, where there is something to say: edited, and a pin. The time is out of the bubble (the time
/// lines, the hover bar, the tooltip), as in Messages.
struct Foot: View {
    let message: MessageView
    let colour: Color

    var body: some View {
        HStack(spacing: 4) {
            if message.edited { Text(tr("Edited", comment: "A message changed after it was sent.")) }
            if message.pinned { Image(systemName: "pin.fill").imageScale(.small) }
        }
        .font(.system(size: 11)).foregroundStyle(colour)
    }
}

/// Reactions as Messages' tapbacks: a small badge on the bubble's upper inner corner, raised half over it, holding
/// each emoji with its count where more than one gave it, one's own on the accent; a click adds or takes back that
/// reaction; who reacted is the tooltip, asked once the pointer reaches it. Talk's reactions are any emoji, many at
/// once, so the badge holds them all side by side, where Messages' holds one or a stack. Where the person may not
/// react (the core's `allowed`: a read-only conversation, the react permission taken, the lobby), the badge still says
/// who reacted, and its emoji are not buttons: a click changes nothing and they do not look pressable (DESIGN.md,
/// "What cannot be done"). VoiceOver reads the message row as one element, so the reason is the row's hint
/// (`messageActions`), not the badge's.
struct ReactionBadges: View {
    let message: MessageView
    let context: RowContext
    @Environment(\.colorScheme) private var colorScheme

    /// How far the badge stands over the bubble's top: the row keeps this room over the bubble. It reaches
    /// `overlap` points into the bubble, at its corner, so it covers no text.
    static let rise: CGFloat = 24
    static let overlap: CGFloat = 6

    var body: some View {
        let mayReact = context.model.offers(for: message).react
        HStack(spacing: 1) {
            ForEach(message.reactions, id: \.emoji) { reaction in
                ReactionChip(message: message.id, reaction: reaction, mayReact: mayReact, context: context)
            }
        }
        .padding(2)
        .background(Capsule().fill(BubbleLook(own: false, dark: colorScheme == .dark).fill))
        .background(Capsule().fill(Color(nsColor: .textBackgroundColor)).padding(-2))
    }
}

extension View {
    /// The time line over a row of pictures after a pause, and Read or Delivered under it.
    func timeAndState(_ context: RowContext) -> some View {
        VStack(spacing: 0) {
            if let time = context.timeLine { TimeLine(text: TimelineFormat.line(time)) }
            self
            if context.ownState != .none { OwnStateLine(state: context.ownState) }
        }
    }

    /// The reactions' badge on this bubble's upper inner corner, standing over its top.
    func reactionBadges(message: MessageView, context: RowContext) -> some View {
        overlay(alignment: message.own ? .topLeading : .topTrailing) {
            if !message.reactions.isEmpty {
                // A frame of no size at the bubble's upper inner corner, the badge drawn outward and upward from it,
                // reaching back over the corner by `overlap` points.
                ReactionBadges(message: message, context: context)
                    .fixedSize()
                    .offset(x: message.own ? ReactionBadges.overlap + 4 : -(ReactionBadges.overlap + 4), y: ReactionBadges.overlap)
                    .frame(width: 0, height: 0, alignment: message.own ? .bottomTrailing : .bottomLeading)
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
        .accessibilityLabel(who.isEmpty ? reaction.label : tr("{reaction}: {names}", ["reaction": reaction.label, "names": who], comment: "What VoiceOver says of a reaction on a message once who gave it is known. {reaction} is the emoji and its count, {names} who reacted."))
        // Asked at each hover: the bridge keeps the names by the core's fingerprints (`who_reacted`), so they are
        // fetched again only when the reactions changed, a reaction taken back and given by another included.
        .onHover { inside in
            guard inside, let conversation = context.model.conversation else { return }
            Task { who = (try? await conversation.whoReacted(id: message, emoji: reaction.emoji)) ?? "" }
        }
        // Until then, a changed count shows no names from before.
        .onChange(of: reaction) { who = "" }
    }

    /// The emoji, and the count where more than one gave it; one's own on the accent, as Messages marks one's own
    /// tapback. Where a click changes nothing, one's own is on a fainter accent, so it does not read as a control.
    private var chip: some View {
        HStack(spacing: 2) {
            Text(reaction.emoji).font(.system(size: 14))
            if reaction.count > 1 {
                Text("\(reaction.count)").font(.system(size: 11, weight: .semibold).monospacedDigit())
                    .foregroundStyle(reaction.own ? Color.white : Color.secondary)
            }
        }
        .padding(.horizontal, 5).padding(.vertical, 2)
        .background(Capsule().fill(reaction.own ? Color.accentColor.opacity(mayReact ? 1 : 0.5) : Color.clear))
    }
}

/// A picture in a bubble: the server's preview at the size its proportions give (a HEIC without one fetched whole and
/// drawn by ImageIO, `FileView.decodedHere`), a click opens Quick Look, dragging it out gives the file.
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
        .accessibilityLabel(file.video ? tr("Video {name}", ["name": file.name], comment: "What a screen reader says for a file in a message; {name} is the file's name.") : tr("Picture {name}", ["name": file.name], comment: "What a screen reader says for a file in a message; {name} is the file's name."))
        .task(id: "\(file.id):\(context.model.conversation != nil)") {
            let scale = NSScreen.main?.backingScaleFactor ?? 2
            let pixels = UInt32(max(size.width, size.height) * scale)
            guard let conversation = context.model.conversation else { return }
            image = await Pictures.shared.preview(file.id, points: max(size.width, size.height)) {
                try await conversation.filePicture(file: file, width: pixels, height: pixels, folder: TimelineTable.filesFolder)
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
        case .video?: file.playsHere ? tr("Video {name}", ["name": file.name], comment: "What a screen reader says for a file in a message; {name} is the file's name.") : tr("Video {name}, {note}", ["name": file.name, "note": playsElsewhere], comment: "What VoiceOver says for a video that plays in another app. {name} is the file's name, {note} says where it plays.")
        case .sound?: file.playsHere ? tr("Sound file {name}", ["name": file.name], comment: "What VoiceOver calls the player of a sound file. {name} is the file's name.") : tr("Sound file {name}, {note}", ["name": file.name, "note": playsElsewhere], comment: "What VoiceOver says for a sound file that plays in another app. {name} is the file's name, {note} says where it plays.")
        case nil: tr("File {name}", ["name": file.name], comment: "What a screen reader says for a file in a message; {name} is the file's name.")
        }
    }

    static func icon(_ file: FileView) -> NSImage {
        let type = UTType(mimeType: file.mimetype) ?? UTType(filenameExtension: (file.name as NSString).pathExtension) ?? .data
        return NSWorkspace.shared.icon(for: type)
    }
}

/// A link's preview card inside the bubble, as Messages': the picture across the top, the title and the site under
/// it on a grey of its own, the label colour on either side's bubble.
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
                    Text(card.title).font(.system(size: 13, weight: .semibold)).lineLimit(2).multilineTextAlignment(.leading)
                    if let description = card.description, !description.isEmpty {
                        Text(description).font(.system(size: 12)).lineLimit(2).foregroundStyle(.secondary)
                    }
                    Text(URL(string: card.url)?.host() ?? card.url).font(.system(size: 12)).foregroundStyle(.secondary)
                }
                .padding(.horizontal, 10).padding(.vertical, 8).frame(width: 280, alignment: .leading)
            }
            .foregroundStyle(Color(nsColor: .labelColor))
            .background(Color(nsColor: .quaternaryLabelColor).opacity(0.5))
            .background(Color(nsColor: .textBackgroundColor))
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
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
                .bubbleBackground(fill: BubbleLook(own: own, dark: colorScheme == .dark).fill, tail: context.lastOfRun, own: own, outlined: false)
                .fixedSize()
                .help(TimelineFormat.full(first.timestamp))
                .hoverBar(message: messages[messages.count - 1], rowID: context.model.rows.first { $0.content.holds(first.id) }?.id,
                          context: context)
                if let last = messages.last, last.edited || last.pinned {
                    Foot(message: last, colour: .secondary)
                }
            }
            if !own { Spacer(minLength: context.innerRoom) }
        }
        .timeAndState(context)
        .padding(.top, first.grouped && context.timeLine == nil ? 2 : 8)
        .contentShape(Rectangle())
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
                .foregroundStyle(look.text)
                .padding(.horizontal, 13).padding(.vertical, 8)
                .bubbleBackground(fill: look.fill, tail: true, own: true, outlined: false)
                .opacity(failed == nil ? 0.75 : 1)
                if failed != nil || pending.state == .unconfirmed {
                    HStack(spacing: 8) {
                        if failed != nil {
                            Text(pending.stateText).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                            Button(tr("Retry", comment: "A message not sent yet, its menu: sends it again.")) { context.model.retry(pending.referenceId) }
                        }
                        if pending.canDiscard { Button(tr("Discard", comment: "A message not sent yet, its menu: drops it.")) { context.model.discard(pending.referenceId) } }
                    }
                    .controlSize(.small)
                }
            }
            .frame(maxWidth: 520, alignment: .trailing)
        }
        .padding(.top, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(pending.label)
        .accessibilityAction(named: tr("Retry", comment: "A message not sent yet, its menu: sends it again.")) { if failed != nil { context.model.retry(pending.referenceId) } }
        .accessibilityAction(named: tr("Discard", comment: "A message not sent yet, its menu: drops it.")) { if pending.canDiscard { context.model.discard(pending.referenceId) } }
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
                    Text(question.isEmpty ? tr("Poll", comment: "A poll in the timeline without a question.") : question).font(.body.bold()).multilineTextAlignment(.leading)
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
        .help(tr("Open the Poll", comment: "The tooltip of a poll in the timeline."))
        .accessibilityLabel([question, line].compactMap { $0 }.joined(separator: ", "))
    }
}

/// Over a reply whose thread's first message is not loaded: "In thread “Release date”", quiet, in the accent colour, on
/// the bubble's side; a click opens the thread in the pane.
struct ThreadLine: View {
    let text: String
    let own: Bool
    let context: RowContext
    let action: () -> Void

    var body: some View {
        HStack {
            if own { Spacer(minLength: 60) }
            Button(action: action) {
                Label(text, systemImage: "arrowshape.turn.up.left.2").font(.caption.weight(.medium)).foregroundStyle(Color.accentColor).lineLimit(1)
            }
            .buttonStyle(.plain)
            .help(tr("Go to the Thread", comment: "The tooltip of the pill over the timeline's foot while a thread has new replies, and of the line over a reply in a thread."))
            if !own { Spacer(minLength: 60) }
        }
        .padding(.leading, own ? 0 : (context.isGroup ? 50 : 12))
        .padding(.trailing, own ? 12 : 0)
        .padding(.top, 8)
    }
}

/// A thread's summary under its first message: its title, how many replies (with an accent dot and "2 new replies"
/// while some are new, `vox_core::threads`), the disclosure that opens the newest replies in place, and All Replies,
/// which opens the thread in the thread pane.
struct ThreadSummary: View {
    let thread: ThreadView
    let context: RowContext

    var body: some View {
        HStack(spacing: 8) {
            if thread.own { Spacer(minLength: 60) }
            Button { context.model.openThread(thread.root, !thread.open) } label: {
                HStack(spacing: 6) {
                    Image(systemName: thread.open ? "chevron.down" : "chevron.right").imageScale(.small)
                    if !thread.title.isEmpty {
                        Text(thread.title).bold().lineLimit(1).truncationMode(.tail)
                    }
                    Text(tr(one: "{count} reply", other: "{count} replies", count: Int(thread.replies), comment: "Under a thread's first message in the timeline: how many replies it has.")).bold().foregroundStyle(Color.accentColor).fixedSize()
                    if let line = thread.unreadLine {
                        Circle().fill(Color.accentColor).frame(width: 7, height: 7)
                        Text(line).bold().foregroundStyle(Color.accentColor).fixedSize()
                    }
                    if let author = thread.lastAuthor, let time = thread.lastTime {
                        Text(tr("Last reply from {author}, {time}", ["author": author, "time": TimelineFormat.clock(time)], comment: "Under a thread in the timeline: {author} wrote the newest reply, {time} is when (a clock time or a date).")).foregroundStyle(.secondary)
                            // In a narrow timeline (the thread pane open) the line gives way first, cut short.
                            .lineLimit(1).truncationMode(.tail).layoutPriority(-1)
                    }
                    if thread.open && thread.notShown > 0 {
                        Text(tr(one: "{count} more in the thread", other: "{count} more in the thread", count: Int(thread.notShown), comment: "Under a thread opened in the timeline: the replies not shown there.")).foregroundStyle(.secondary).lineLimit(1).layoutPriority(-1)
                    }
                }
                .font(.callout)
            }
            .buttonStyle(.plain)
            // The whole thread with its own field, beside the timeline (docs/mac-design.md, "Threads").
            Button(tr("All Replies", comment: "Under a thread in the timeline: opens the whole thread beside the conversation.")) { context.model.showThread(thread.root, title: thread.title) }
                .buttonStyle(.link).font(.callout).fixedSize()
                .help(tr("Open the thread beside the conversation", comment: "The tooltip of All Replies."))
            if !thread.own { Spacer(minLength: 60) }
        }
        .padding(.leading, thread.own ? 0 : (context.isGroup ? 48 : 10))
        .padding(.trailing, thread.own ? 10 : 0)
        .padding(.vertical, 3)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(thread.label)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { context.model.openThread(thread.root, !thread.open) }
        .accessibilityAction(named: tr("All Replies", comment: "Under a thread in the timeline: opens the whole thread beside the conversation.")) { context.model.showThread(thread.root, title: thread.title) }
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

/// The hover bar (docs/mac-design.md, "The hover bar"): a small glass bar at the bubble's lower inner corner while
/// the pointer is over the message or the message has the keyboard's focus, with the message's time first, then Add
/// Reaction, Reply, Forward (its sheet) and More (the message's menu); the reactions' badge keeps the upper corner. Its room beside the bubble is kept while it is hidden (`RowContext.innerRoom`),
/// so nothing moves when it shows. Reply in Thread shows on a message in a thread, opening the thread pane. What it
/// offers is the menus' (`TimelineModel.offers(for:)`).
struct HoverBar: View {
    let message: MessageView
    let context: RowContext

    /// The room it needs beside a bubble: the time, five buttons and the gap to the bubble.
    nonisolated static let room: CGFloat = 212

    var body: some View {
        let offers = context.model.offers(for: message)
        HStack(spacing: 0) {
            Text(message.sentAs.map { accountLabelAnd(label: $0, line: TimelineFormat.clock(message.timestamp)) } ?? TimelineFormat.clock(message.timestamp))
                .font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
                .padding(.horizontal, 6)
            if offers.react {
                button(tr("Add Reaction", comment: "The small toolbar beside a message under the pointer, and the message menu's item."), key: "⌘T", symbol: "face.smiling") { context.table.showReactions(for: message.id) }
            }
            if offers.reply {
                button(tr("Reply", comment: "The small toolbar beside a message under the pointer, and the message menu's item."), key: "⌘R", symbol: "arrowshape.turn.up.left") { context.model.reply(to: message) }
            }
            if offers.forward {
                button(tr("Forward", comment: "The small toolbar beside a message under the pointer, and the message menu's item."), key: "⇧⌘F", symbol: "arrowshape.turn.up.right") { context.model.forwarding = message }
            }
            if offers.replyInThread {
                button(tr("Reply in Thread", comment: "The small toolbar beside a message under the pointer, and the message menu's item."), key: "⇧⌘R", symbol: "bubble.left.and.text.bubble.right") { context.model.replyInThread(message) }
            }
            button(tr("More", comment: "The small toolbar beside a message under the pointer; More opens the message's menu."), key: nil, symbol: "ellipsis") { context.table.showMenu(forMessage: message.id) }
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
    /// The hover bar at this view's lower inner corner, beside it: shown while the pointer is over the message's row
    /// (the table's one `hoveredRow`), the message has the keyboard's focus and the pointer is over no other row, or
    /// its reaction popover is open; only where the timeline is wide enough. So one bar shows by the pointer or the
    /// focus, never two.
    func hoverBar(message: MessageView, rowID: UInt64?, context: RowContext) -> some View {
        let model = context.model
        let barRow = model.hoveredRow ?? model.focusedRow
        let shown = context.wide && !message.deleted
            && ((rowID != nil && barRow == rowID) || model.reactingTo == message.id)
        return overlay(alignment: message.own ? .bottomLeading : .bottomTrailing) {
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
                Button(tr("Add Reaction", comment: "The small toolbar beside a message under the pointer, and the message menu's item.")) { context.table.showReactions(for: message.id) }
            }
            if offers.reply {
                Button(tr("Reply", comment: "The small toolbar beside a message under the pointer, and the message menu's item.")) { context.model.reply(to: message) }
            }
            if offers.replyPrivately {
                Button(tr("Reply Privately", comment: "A Message menu item: answer the message's author in a conversation of your own.")) { context.model.replyPrivately(message) }
            }
            if offers.forward {
                Button(tr("Forward", comment: "The small toolbar beside a message under the pointer, and the message menu's item.")) { context.model.forwarding = message }
            }
            if offers.replyInThread {
                Button(tr("Reply in Thread", comment: "The small toolbar beside a message under the pointer, and the message menu's item.")) { context.model.replyInThread(message) }
            }
            if let poll = message.pollId {
                Button(tr("Open Poll", comment: "A poll message's menu item: opens the poll's sheet.")) { context.model.openPoll(poll) }
            }
            if offers.copy {
                Button(tr("Copy", comment: "A message's menu item: copies its text.")) { TimelineTable.copy(message.plain) }
                Button(tr("Copy Link to Message", comment: "An Edit menu item: copies the focused message's link.")) { if let link = context.model.messageLink(message.id) { TimelineTable.copy(link) } }
            }
            if offers.edit {
                Button(tr("Edit", comment: "A Message menu item: change the text of one's message.")) { context.model.startEdit(message) }
            }
            if offers.delete {
                Button(tr("Delete…", comment: "A Message menu item: deletes the message, after asking.")) { context.table.confirmDelete(message) }
            }
        }
        .accessibilityAction(.showMenu) { context.table.showMenu(forMessage: message.id) }
        .accessibilityHint(!offers.react && !message.reactions.isEmpty ? failureFound(.react, .forbidden) : "")
    }
}
