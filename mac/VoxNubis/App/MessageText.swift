import AppKit
import VoxCore

/// A message's text as the bubble draws it (docs/mac-design.md, "The timeline"): Talk's Markdown as text marks (bold,
/// italic, struck, code, quotes, lists, headings, fenced code, tables) through Foundation's Markdown parser, line breaks
/// kept as Talk keeps them, mentions in bold in the link colour (one of the person on a faint tint of it), named
/// objects as links, and web addresses in plain text made links. Measured here too, so a row's height is known before
/// it is drawn.
enum MessageText {
    struct Style {
        var font: NSFont
        var text: NSColor
        var secondary: NSColor
        var link: NSColor
        var mentionTint: NSColor
        var codeBackground: NSColor

        /// A bubble's text size: two points over the system's, as Messages' bubbles are larger than the rest of the
        /// window (docs/mac-design.md, "The timeline"), times the person's text size.
        static var bubbleSize: CGFloat { (NSFont.systemFontSize + 2) * TextSize.scale }

        static func standard(link: NSColor, size: CGFloat = bubbleSize) -> Style {
            Style(font: .systemFont(ofSize: size), text: .labelColor, secondary: .secondaryLabelColor, link: link,
                  mentionTint: link.withAlphaComponent(0.18), codeBackground: .labelColor.withAlphaComponent(0.08))
        }

        /// On one's own bubble, the accent: white text, links and mentions, a mention of oneself on a white tint.
        static func onAccent(size: CGFloat = bubbleSize) -> Style {
            Style(font: .systemFont(ofSize: size), text: .white, secondary: .white.withAlphaComponent(0.8), link: .white,
                  mentionTint: .white.withAlphaComponent(0.25), codeBackground: .white.withAlphaComponent(0.18))
        }
    }

    // Mentions and objects stand in the Markdown source as these, so a mark around one stays whole.
    private static let open: Character = "\u{E000}"
    private static let close: Character = "\u{E001}"

    static func attributed(parts: [TextPart], markdown: Bool, style: Style) -> NSAttributedString {
        var source = ""
        var stand: [TextPart] = []
        for part in parts {
            switch part {
            case .text(let text):
                source += text
            case .mention, .object:
                source += "\(open)\(stand.count)\(close)"
                stand.append(part)
            }
        }
        let result = markdown ? rendered(markdownSource: source, style: style) : plain(source, style: style)
        linkAddresses(in: result, style: style)
        replaceStandIns(in: result, stand: stand, style: style)
        return result
    }

    static func plain(_ text: String, style: Style) -> NSMutableAttributedString {
        NSMutableAttributedString(string: text, attributes: [.font: style.font, .foregroundColor: style.text])
    }

    /// Talk keeps a single line break as a break, where Markdown would join the lines: each line inside a paragraph
    /// ends in a hard break, outside fenced code.
    static func keepingBreaks(_ source: String) -> String {
        var lines = source.components(separatedBy: "\n")
        var fenced = false
        for index in lines.indices {
            let trimmed = lines[index].trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                fenced.toggle()
                continue
            }
            let next = index + 1 < lines.count ? lines[index + 1].trimmingCharacters(in: .whitespaces) : ""
            if !fenced && !trimmed.isEmpty && !next.isEmpty && !next.hasPrefix("```") {
                lines[index] += "  "
            }
        }
        return lines.joined(separator: "\n")
    }

    static func rendered(markdownSource: String, style: Style) -> NSMutableAttributedString {
        let options = AttributedString.MarkdownParsingOptions(allowsExtendedAttributes: false, interpretedSyntax: .full,
                                                              failurePolicy: .returnPartiallyParsedIfPossible)
        guard let parsed = try? AttributedString(markdown: keepingBreaks(markdownSource), options: options) else {
            return plain(markdownSource, style: style)
        }
        let out = NSMutableAttributedString()
        var lastBlock: [Int]?
        var lastItem: Int?
        var lastRow: Int?
        for run in parsed.runs {
            let text = String(parsed[run.range].characters)
            let components = run.presentationIntent?.components ?? []
            let block = components.map(\.identity)
            var prefix = ""
            if let lastBlock, lastBlock != block {
                // A new block: a new line; a new table row, a line; a new cell in the same row, a tab.
                let row = components.first { if case .tableRow = $0.kind { return true } else { return false } }?.identity
                if let row, row == lastRow { prefix = "\t" } else { prefix = "\n" }
            }
            lastRow = components.first { if case .tableRow = $0.kind { return true } else { return false } }?.identity
            var attributes: [NSAttributedString.Key: Any] = [.font: style.font, .foregroundColor: style.text]
            let paragraph = NSMutableParagraphStyle()
            paragraph.paragraphSpacing = 4
            var depth = 0
            var font = style.font
            for component in components.reversed() {
                switch component.kind {
                case .listItem(let ordinal):
                    depth += 1
                    if component.identity != lastItem {
                        lastItem = component.identity
                        let ordered = components.contains { if case .orderedList = $0.kind { return true } else { return false } }
                        prefix += ordered ? "\(ordinal).\t" : "•\t"
                    }
                case .blockQuote:
                    depth += 1
                    attributes[.foregroundColor] = style.secondary
                case .codeBlock:
                    font = .monospacedSystemFont(ofSize: style.font.pointSize - 1, weight: .regular)
                    attributes[.backgroundColor] = style.codeBackground
                case .header(let level):
                    font = .boldSystemFont(ofSize: style.font.pointSize + CGFloat(max(0, 4 - level)) * 1.5)
                case .thematicBreak:
                    prefix += "\u{2014}\u{2014}\u{2014}"
                default:
                    break
                }
            }
            if depth > 0 {
                let indent = CGFloat(depth) * 16
                paragraph.headIndent = indent
                paragraph.firstLineHeadIndent = indent - 12
                paragraph.tabStops = [NSTextTab(textAlignment: .left, location: indent)]
            }
            if let inline = run.inlinePresentationIntent {
                if inline.contains(.stronglyEmphasized) { font = NSFontManager.shared.convert(font, toHaveTrait: .boldFontMask) }
                if inline.contains(.emphasized) { font = NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask) }
                if inline.contains(.code) {
                    font = .monospacedSystemFont(ofSize: style.font.pointSize - 1, weight: .regular)
                    attributes[.backgroundColor] = style.codeBackground
                }
                if inline.contains(.strikethrough) { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            }
            if let link = run.link {
                attributes[.link] = link
                attributes[.foregroundColor] = style.link
            }
            attributes[.font] = font
            attributes[.paragraphStyle] = paragraph
            let prefixAttributes = attributes.filter { $0.key != .link && $0.key != .backgroundColor && $0.key != .strikethroughStyle }
            if !prefix.isEmpty { out.append(NSAttributedString(string: prefix, attributes: prefixAttributes)) }
            out.append(NSAttributedString(string: text, attributes: attributes))
            lastBlock = block
        }
        return out
    }

    /// Web addresses typed as text become links (Talk's own plain messages have them as text).
    private static func linkAddresses(in text: NSMutableAttributedString, style: Style) {
        guard let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue) else { return }
        let whole = NSRange(location: 0, length: text.length)
        for match in detector.matches(in: text.string, range: whole) {
            guard let url = match.url, text.attribute(.link, at: match.range.location, effectiveRange: nil) == nil else { continue }
            text.addAttributes([.link: url, .foregroundColor: style.link], range: match.range)
        }
    }

    private static func replaceStandIns(in text: NSMutableAttributedString, stand: [TextPart], style: Style) {
        guard !stand.isEmpty else { return }
        let pattern = "\(open)([0-9]+)\(close)"
        guard let expression = try? NSRegularExpression(pattern: pattern) else { return }
        let matches = expression.matches(in: text.string, range: NSRange(location: 0, length: text.length))
        for match in matches.reversed() {
            let number = (text.string as NSString).substring(with: match.range(at: 1))
            guard let index = Int(number), index < stand.count else { continue }
            var attributes = text.attributes(at: match.range.location, effectiveRange: nil)
            let font = attributes[.font] as? NSFont ?? style.font
            let shown: String
            switch stand[index] {
            case .mention(let name, let me):
                shown = "@" + name
                attributes[.font] = NSFontManager.shared.convert(font, toHaveTrait: .boldFontMask)
                attributes[.foregroundColor] = style.link
                if me { attributes[.backgroundColor] = style.mentionTint }
            case .object(let name, let link):
                shown = name
                if let link, let url = URL(string: link) {
                    attributes[.link] = url
                    attributes[.foregroundColor] = style.link
                }
            case .text(let words):
                shown = words
            }
            text.replaceCharacters(in: match.range, with: NSAttributedString(string: shown, attributes: attributes))
        }
    }

    /// The size the text takes at most `width` wide: its longest line's width, and its height.
    static func size(_ text: NSAttributedString, maxWidth: CGFloat) -> CGSize {
        guard text.length > 0 else { return .zero }
        let storage = NSTextStorage(attributedString: text)
        let container = NSTextContainer(size: CGSize(width: max(maxWidth, 1), height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        let layout = NSLayoutManager()
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        layout.ensureLayout(for: container)
        let used = layout.usedRect(for: container)
        return CGSize(width: ceil(used.width), height: ceil(used.height))
    }
}
