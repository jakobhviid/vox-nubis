import AppKit
import Foundation

/// Undo in the Edit menu for what Linux takes back in a toast (docs/mac-design.md, "Other parts": toasts do not exist
/// on the Mac): Archive, Leave's Archive Instead and Mark Unread from Here, each named after the act ("Undo Archive"),
/// on the window's own undo manager, as Mail's Undo Archive is. Its undo registers the act again, for Redo.
@MainActor
final class UndoAction: NSObject {
    private static let shared = UndoAction()

    /// The undo manager of the window the person acts in: the main window, also while an alert's sheet is in front.
    static var manager: UndoManager? { (NSApp.mainWindow ?? NSApp.keyWindow)?.undoManager }

    /// Registers `undo` on `manager` as "Undo `name`"; `undo` registers its own undo for Redo.
    static func register(_ manager: UndoManager?, name: String, _ undo: @escaping @MainActor () -> Void) {
        guard let manager else { return }
        manager.registerUndo(withTarget: shared, selector: #selector(run(_:)), object: Box(undo))
        manager.setActionName(name)
    }

    @objc private func run(_ box: Box) {
        box.action()
    }

    private final class Box: NSObject {
        let action: @MainActor () -> Void

        init(_ action: @escaping @MainActor () -> Void) {
            self.action = action
        }
    }
}
