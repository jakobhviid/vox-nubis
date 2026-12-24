import AppKit

/// The timeline's colours (docs/mac-design.md, "The timeline"): one's own bubble the accent itself, as Messages' is
/// blue, with white text, the accent darkened as far as it takes for the white to read at 4.5:1 (WCAG AA); others'
/// bubbles a grey that follows the appearance, with the label colour, their foot (edited, pinned) the label colour at
/// 65% (light) and 75% (dark), mentions and links the accent, darkened in light mode or lightened in dark mode as far
/// as it takes to read at 4.5:1. The light tint of the accent (18% over the background in light mode, 30% in dark) is
/// the composer's mention chips'. `Tests/TimelineChecks.swift` checks all of it for the Mac's eight accent colours in
/// both appearances.
enum BubbleColors {
    static func tintOpacity(dark: Bool) -> CGFloat { dark ? 0.30 : 0.18 }
    static func footOpacity(dark: Bool) -> CGFloat { dark ? 0.75 : 0.65 }
    /// Others' bubbles: the label colour this faint over the background, a grey that follows the appearance.
    static func otherOpacity(dark: Bool) -> CGFloat { dark ? 0.16 : 0.09 }

    /// A colour as sRGB components, resolved in the given appearance.
    struct RGB: Equatable {
        var red: CGFloat, green: CGFloat, blue: CGFloat

        init(red: CGFloat, green: CGFloat, blue: CGFloat) {
            self.red = red
            self.green = green
            self.blue = blue
        }

        init(_ color: NSColor, dark: Bool) {
            var resolved = RGB(red: 0, green: 0, blue: 0)
            let appearance = NSAppearance(named: dark ? .darkAqua : .aqua) ?? NSAppearance.currentDrawing()
            appearance.performAsCurrentDrawingAppearance {
                let srgb = color.usingColorSpace(.sRGB) ?? .black
                resolved = RGB(red: srgb.redComponent, green: srgb.greenComponent, blue: srgb.blueComponent)
            }
            self = resolved
        }

        /// `self` at `opacity` over `background`.
        func over(_ background: RGB, opacity: CGFloat) -> RGB {
            RGB(red: red * opacity + background.red * (1 - opacity),
                green: green * opacity + background.green * (1 - opacity),
                blue: blue * opacity + background.blue * (1 - opacity))
        }

        /// WCAG's relative luminance.
        var luminance: CGFloat {
            func linear(_ value: CGFloat) -> CGFloat {
                value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
        }

        var color: NSColor { NSColor(srgbRed: red, green: green, blue: blue, alpha: 1) }
    }

    /// WCAG's contrast ratio between two colours, 1 to 21.
    static func contrast(_ first: RGB, _ second: RGB) -> CGFloat {
        let (lighter, darker) = (max(first.luminance, second.luminance), min(first.luminance, second.luminance))
        return (lighter + 0.05) / (darker + 0.05)
    }

    /// The timeline's background: the content's, white in light mode, as Messages' transcript is on macOS 27.
    static func background(dark: Bool) -> RGB { RGB(.textBackgroundColor, dark: dark) }

    static let white = RGB(red: 1, green: 1, blue: 1)

    /// One's own bubble with this accent: the accent, darkened in steps until white reads on it at 4.5:1.
    static func ownFill(accent: NSColor, dark: Bool) -> RGB {
        let start = RGB(accent, dark: dark)
        let black = RGB(red: 0, green: 0, blue: 0)
        var step: CGFloat = 0
        var color = start
        while contrast(white, color) < 4.5 && step < 1 {
            step += 0.02
            color = black.over(start, opacity: step)
        }
        return color
    }

    /// The text, the links, the mentions and the foot on one's own bubble.
    static let ownText = white

    /// The accent's light tint, for the composer's mention chips.
    static func ownBubble(accent: NSColor, dark: Bool) -> RGB {
        RGB(accent, dark: dark).over(background(dark: dark), opacity: tintOpacity(dark: dark))
    }

    static func otherBubble(dark: Bool) -> RGB {
        RGB(.labelColor, dark: dark).over(background(dark: dark), opacity: otherOpacity(dark: dark))
    }

    /// The bubble's text.
    static func text(dark: Bool) -> RGB { RGB(.labelColor, dark: dark) }

    /// The time and the read mark on a bubble.
    static func foot(on bubble: RGB, dark: Bool) -> RGB {
        RGB(.labelColor, dark: dark).over(bubble, opacity: footOpacity(dark: dark))
    }

    /// The accent for links and mentions on `bubble`: darkened (light) or lightened (dark) in steps until it reads at
    /// 4.5:1, at most all the way to black or white.
    static func link(accent: NSColor, on bubble: RGB, dark: Bool) -> RGB {
        let start = RGB(accent, dark: dark)
        let goal = dark ? RGB(red: 1, green: 1, blue: 1) : RGB(red: 0, green: 0, blue: 0)
        var step: CGFloat = 0
        var color = start
        while contrast(color, bubble) < 4.5 && step < 1 {
            step += 0.02
            color = goal.over(start, opacity: step)
        }
        return color
    }

    /// The Mac's eight accent colours, as System Settings names them: each the system colour it shows.
    static let accents: [(name: String, color: NSColor)] = [
        ("blue", .systemBlue), ("purple", .systemPurple), ("pink", .systemPink), ("red", .systemRed),
        ("orange", .systemOrange), ("yellow", .systemYellow), ("green", .systemGreen), ("graphite", .systemGray),
    ]
}
