import AppKit
import Foundation

/// View > Make Text Bigger, Make Text Smaller and Make Text Normal Size (⌘+, ⌘−, ⌥⌘0; docs/mac-design.md,
/// "Accessibility", "Text size"), as Messages has them on macOS 27: the size of the messages' text and the composer's,
/// in steps, remembered on this Mac. A change is posted (`changed`), and the timeline measures its rows again.
enum TextSize {
    static let changed = Notification.Name("dev.hviid.VoxNubis.textSizeChanged")
    private static let key = "text.sizeStep"
    /// The steps, as a factor of the system's text size; `normal` is the system's own.
    private static let steps: [CGFloat] = [0.85, 1, 1.15, 1.3, 1.5, 1.75, 2]
    private static let normal = 1

    private static var step: Int {
        let stored = UserDefaults.standard.object(forKey: key) as? Int ?? normal
        return min(max(stored, 0), steps.count - 1)
    }

    /// The factor the messages' and the composer's text are drawn at.
    static var scale: CGFloat { steps[step] }

    static var canGrow: Bool { step < steps.count - 1 }
    static var canShrink: Bool { step > 0 }
    static var isNormal: Bool { step == normal }

    static func bigger() { set(step + 1) }

    /// ⌘= makes the text bigger too, as in Safari and Messages: the menu's key is ⌘+, which a keyboard types with
    /// Shift, and a menu item takes one key only.
    static func followCommandEquals() {
        NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command,
                  event.charactersIgnoringModifiers == "=" else { return event }
            MainActor.assumeIsolated { if canGrow { bigger() } }
            return nil
        }
    }
    static func smaller() { set(step - 1) }
    static func normalSize() { set(normal) }

    private static func set(_ next: Int) {
        let clamped = min(max(next, 0), steps.count - 1)
        guard clamped != step else { return }
        UserDefaults.standard.set(clamped, forKey: key)
        NotificationCenter.default.post(name: changed, object: nil)
    }
}
