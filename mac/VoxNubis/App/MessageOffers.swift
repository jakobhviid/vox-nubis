import Foundation
import VoxCore

/// What a message's menus offer (docs/mac-design.md, "The message menu", "The hover bar"): the context menu, the
/// Message menu in the menu bar and the hover bar all ask here, so the three never disagree. The decision is the
/// core's (`vox_core::allowed`, through the bridge's `Conversation.actions`), as Linux's menu takes it: what cannot
/// be done here is not offered.
struct MessageOffers: Equatable {
    var reply = false
    /// Reply Privately: another user's message in a group or public conversation, where the server has private replies,
    /// not for a guest account nor in a classified conversation (`vox_core::allowed`, through
    /// `Conversation.privateReply`).
    var replyPrivately = false
    /// Reply in Thread: a message in a thread, where one may write and the server has threads (`vox_core::allowed`).
    var replyInThread = false
    var react = false
    var edit = false
    var pin = false
    var markUnread = false
    var remind = false
    /// Forward…: a message that is not a system or deleted message (`vox_core::allowed`).
    var forward = false
    var delete = false
    /// Copy, Copy Link and Open in Browser, and a file's Save, Quick Look and Open With, are always there for a message
    /// not deleted.
    var copy = false

    static let none = MessageOffers()
}

extension TimelineModel {
    /// What may be done to `message` now. Asked as a menu opens or the focus moves, so it follows the conversation's
    /// permissions as they change.
    func offers(for message: MessageView) -> MessageOffers {
        // Read so a view that asks is drawn again when what may be done here changes (Observation).
        _ = here
        guard !message.deleted else { return .none }
        let may = actions(message.id)
        return MessageOffers(reply: may.reply, replyPrivately: offersPrivateReply(message.id), replyInThread: may.replyInThread, react: may.react, edit: may.edit, pin: may.pin, markUnread: may.markUnread,
                             remind: may.remind, forward: may.forward, delete: may.delete, copy: true)
    }
}
