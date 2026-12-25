import AppKit

/// What VoiceOver is told to say without moving its cursor (docs/mac-design.md, "Accessibility"): a change the person
/// did not move to, such as the microphone muted by its key or a reply started in the field below.
@MainActor
enum VoiceOver {
    /// Says `words` at `priority`: high interrupts what VoiceOver is saying, medium and low wait for it.
    static func say(_ words: String, priority: NSAccessibilityPriorityLevel = .medium, from element: Any? = nil) {
        guard !words.isEmpty else { return }
        NSAccessibility.post(element: element ?? NSApp.keyWindow ?? NSApp as Any, notification: .announcementRequested,
                             userInfo: [.announcement: words, .priority: priority.rawValue])
    }
}
