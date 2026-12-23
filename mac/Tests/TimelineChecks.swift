// The timeline's colours and text (check.py, `timeline`): one's own bubble's tint, its text, its time and its links
// read at WCAG AA (4.5:1) for the Mac's eight accent colours in both appearances, and Talk's Markdown, line breaks and
// mentions as the bubble draws them. The timeline against a server is checked in the app on the test VM.

import AppKit
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct TimelineChecks {
    @MainActor
    static func main() {
        for dark in [false, true] {
            let mode = dark ? "dark" : "light"
            let other = BubbleColors.otherBubble(dark: dark)
            expect(BubbleColors.contrast(BubbleColors.text(dark: dark), other) >= 4.5, "\(mode): text on others' bubbles")
            expect(BubbleColors.contrast(BubbleColors.foot(on: other, dark: dark), other) >= 4.5, "\(mode): the time on others' bubbles")
            for (name, accent) in BubbleColors.accents {
                let own = BubbleColors.ownBubble(accent: accent, dark: dark)
                let text = BubbleColors.contrast(BubbleColors.text(dark: dark), own)
                let foot = BubbleColors.contrast(BubbleColors.foot(on: own, dark: dark), own)
                let link = BubbleColors.contrast(BubbleColors.link(accent: accent, on: own, dark: dark), own)
                print(String(format: "%@ %@: text %.1f:1, time %.1f:1, link %.1f:1", mode, name, text, foot, link))
                expect(text >= 4.5, "\(mode) \(name): text on one's own bubble reads at \(text)")
                expect(foot >= 4.5, "\(mode) \(name): the time on one's own bubble reads at \(foot)")
                expect(link >= 4.5, "\(mode) \(name): a link on one's own bubble reads at \(link)")
            }
        }

        let style = MessageText.Style.standard(link: .linkColor)
        let marked = MessageText.attributed(parts: [.text(text: "**bold** and *italic*\nnext line\n\n- one\n- two\n\n`code`")], markdown: true, style: style)
        expect(marked.string.contains("bold and italic"), "marks taken out: \(marked.string.debugDescription)")
        expect(!marked.string.contains("**"), "no stars left")
        expect(marked.string.contains("next line"), "the second line kept")
        let breakAt = (marked.string as NSString).range(of: "next line").location
        let before = breakAt > 0 ? (marked.string as NSString).substring(with: NSRange(location: breakAt - 1, length: 1)) : ""
        expect(before == "\n" || before == "\u{2028}", "a single line break kept as a break: \(before.debugDescription)")
        expect(marked.string.contains("•\tone") && marked.string.contains("•\ttwo"), "list items with bullets: \(marked.string.debugDescription)")
        let boldFont = marked.attribute(.font, at: (marked.string as NSString).range(of: "bold").location, effectiveRange: nil) as? NSFont
        expect(boldFont?.fontDescriptor.symbolicTraits.contains(.bold) == true, "bold drawn bold")

        let mention = MessageText.attributed(parts: [.text(text: "**hi "), .mention(name: "Dana", me: true), .text(text: " there**")], markdown: true, style: style)
        expect(mention.string == "hi @Dana there", "a mention inside a mark: \(mention.string.debugDescription)")
        let at = (mention.string as NSString).range(of: "@Dana").location
        expect(mention.attribute(.backgroundColor, at: at, effectiveRange: nil) != nil, "a mention of the person on a tint")

        let plain = MessageText.attributed(parts: [.text(text: "see https://example.com now")], markdown: false, style: style)
        let link = (plain.string as NSString).range(of: "https://example.com").location
        expect(plain.attribute(.link, at: link, effectiveRange: nil) != nil, "an address in plain text is a link")

        let size = MessageText.size(NSAttributedString(string: String(repeating: "word ", count: 80), attributes: [.font: NSFont.systemFont(ofSize: 13)]), maxWidth: 200)
        expect(size.width <= 200 && size.height > 40, "long text wraps at the width: \(size)")

        print(failures == 0 ? "timeline checks passed" : "\(failures) timeline checks failed")
        exit(failures == 0 ? 0 : 1)
    }
}
