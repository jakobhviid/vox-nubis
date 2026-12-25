import AppKit
import VoxCore

/// The composer's text as the text view holds it (docs/mac-design.md, "The composer"): plain text, with each mention a
/// token, an attachment drawn as a tinted capsule with the person's name, which deletes as one character, so the `@id`
/// it sends is never half edited. The parts cross the bridge as `ComposerPart`s; the core decides what they mean
/// (`vox_core::composer`).
enum ComposerText {
    /// The composer's font: the bubbles' size (`MessageText.Style.bubbleSize`, two points over the system's), as
    /// Messages' field writes at its bubbles' size.
    static var font: NSFont { .systemFont(ofSize: (NSFont.systemFontSize + 2) * TextSize.scale) }

    static var typingAttributes: [NSAttributedString.Key: Any] {
        [.font: font, .foregroundColor: NSColor.labelColor]
    }

    /// The parts as the text view's storage: text in the composer's font, mentions as tokens.
    static func attributed(_ parts: [ComposerPart]) -> NSAttributedString {
        let result = NSMutableAttributedString()
        for part in parts {
            switch part {
            case .text(let text):
                result.append(NSAttributedString(string: text, attributes: typingAttributes))
            case .mention(let text, let name):
                result.append(token(text: text, name: name))
            }
        }
        return result
    }

    /// A mention's token, as one attachment character.
    static func token(text: String, name: String) -> NSAttributedString {
        let attachment = MentionAttachment(text: text, name: name)
        let token = NSMutableAttributedString(attachment: attachment)
        token.addAttributes(typingAttributes, range: NSRange(location: 0, length: token.length))
        return token
    }

    /// The storage as parts: its text, and each token as its mention. Other attachments (none are let in) are left
    /// out.
    static func parts(_ text: NSAttributedString) -> [ComposerPart] {
        var parts: [ComposerPart] = []
        var literal = ""
        let string = text.string as NSString
        text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if let mention = value as? MentionAttachment {
                if !literal.isEmpty {
                    parts.append(.text(text: literal))
                    literal = ""
                }
                parts.append(.mention(text: mention.mentionText, name: mention.name))
            } else if value == nil {
                literal += string.substring(with: range)
            }
        }
        if !literal.isEmpty { parts.append(.text(text: literal)) }
        return parts
    }

    /// The text as sent: mentions as their `@id`.
    static func sentText(_ text: NSAttributedString) -> String {
        composerText(parts: parts(text))
    }

    /// The text as read in words: mentions by name, for VoiceOver and a copy outside the app.
    static func readable(_ text: NSAttributedString) -> String {
        parts(text).map { part in
            switch part {
            case .text(let text): return text
            case .mention(_, let name): return "@\(name)"
            }
        }.joined()
    }
}

/// A mention's token in the composer: the `@id` it sends, and the name it shows on a capsule tinted with the accent
/// colour, as the timeline's own bubbles are (`BubbleColors`). Drawn again when the appearance or the accent changes.
final class MentionAttachment: NSTextAttachment {
    let mentionText: String
    let name: String

    init(text: String, name: String) {
        mentionText = text
        self.name = name
        super.init(data: nil, ofType: nil)
        redraw()
    }

    required init?(coder: NSCoder) {
        fatalError("not coded")
    }

    /// Draws the capsule for `dark`, or, without it, for the appearance in effect where it is drawn: a token made
    /// outside a drawing pass (picked from the list, a draft put back) otherwise took the appearance the app started
    /// with.
    func redraw(dark: Bool? = nil) {
        let font = ComposerText.font
        let label = NSAttributedString(string: name, attributes: [.font: font, .foregroundColor: NSColor.labelColor])
        let textSize = label.size()
        let size = NSSize(width: ceil(textSize.width) + 12, height: ceil(font.ascender - font.descender) + 2)
        let name = self.name
        image = NSImage(size: size, flipped: false) { rect in
            let isDark = dark ?? (NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua)
            BubbleColors.ownBubble(accent: NSColor.controlAccentColor, dark: isDark).color.setFill()
            NSBezierPath(roundedRect: rect, xRadius: rect.height / 2, yRadius: rect.height / 2).fill()
            NSAttributedString(string: name, attributes: [.font: font, .foregroundColor: BubbleColors.text(dark: isDark).color])
                .draw(at: NSPoint(x: 6, y: (rect.height - textSize.height) / 2))
            return true
        }
        // Sitting on the baseline as the text around it does.
        bounds = CGRect(x: 0, y: font.descender - 1, width: size.width, height: size.height)
    }
}

/// Remind Me's times (docs/mac-design.md, "The message menu"), as Linux's: in an hour, tomorrow at 9:00, and next
/// Monday at 9:00, worked out by the core in the system's time zone (`Later`, `vox_core::send_later`), their titles
/// in the core's words with the time as the system writes it (`Later.words`). Each asked when chosen, so a menu left
/// open does not keep an old time.
enum RemindMe {
    static func choices() -> [(title: String, date: () -> Date)] {
        let words = Later.words
        return [(tr("In an Hour", comment: "An item of Remind Me and Send Later: an hour from now."), { Later.inAnHour() }),
                (words.tomorrow, { Later.tomorrowMorning() }),
                (words.nextMonday, { Later.nextMondayMorning() })]
    }
}
