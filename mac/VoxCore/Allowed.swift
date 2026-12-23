import Foundation

/// What the core says may be done (`vox_core::allowed`; DESIGN.md, "What cannot be done"), read as the views read it:
/// `No` is not shown, `NotNow` is shown disabled with its reason as the tooltip and VoiceOver's hint, `Yes` is shown
/// and works.
extension Offer {
    /// Shown at all: `Yes`, or `NotNow` disabled.
    public var shown: Bool { self != .no }

    /// It can be done now.
    public var usable: Bool { self == .yes }

    /// Why it is disabled, while it is only for now.
    public var reason: String? {
        if case .notNow(let reason) = self { return reason }
        return nil
    }
}
