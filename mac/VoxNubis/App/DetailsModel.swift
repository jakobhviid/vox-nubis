import AppKit
import Foundation
import ImageIO
import Observation
import UniformTypeIdentifiers
import VoxCore

/// The open conversation's details, as the inspector shows them (docs/mac-design.md, "The details inspector"): the
/// store's details and offers and its participants, which the bridge tells the conversation's timeline as they change
/// (`TimelineEvent.details`, `.people`; `vox_core::details::Offers`), so the inspector keeps no copy (docs/store.md,
/// stage 4a); the participants wanted when their tab shows, the shared items asked for then; and the questions,
/// sheets and changes the inspector, the menus and Go To start. The rules are the core's: what is not
/// offered is not shown (DESIGN.md, "What cannot be done"). A failure is said in the conversation's problem bar, in
/// the core's words, which the bridge has already made (`crate::failure::worded`).
@MainActor
@Observable
final class DetailsModel {
    enum Tab: Hashable { case info, people, shared, settings }

    /// A question before something that cannot be undone, as a sheet on the window with no default button.
    enum Question: Identifiable {
        case clearHistory
        case delete
        case remove(Person)
        case ban(Person)

        var id: String {
            switch self {
            case .clearHistory: "clear"
            case .delete: "delete"
            case .remove(let person): "remove:\(person.attendeeId)"
            case .ban(let person): "ban:\(person.attendeeId)"
            }
        }
    }

    /// Whose permissions the permissions sheet sets.
    enum PermissionsFor: Identifiable {
        case conversation
        case person(Person)

        var id: String {
            switch self {
            case .conversation: "conversation"
            case .person(let person): "person:\(person.attendeeId)"
            }
        }
    }

    /// The guests' password asked for: to allow guests with it (the server wants one), or to set or change it.
    enum PasswordAsk: Identifiable {
        case allowing
        case setting

        var id: Self { self }
    }

    let token: String
    /// The details as the store has them, or as a change answered only by the server shows them until the server
    /// answers (`change`).
    var details: ConversationDetails? { shownChange ?? timeline.details }
    var tab = Tab.info
    var people: People? { timeline.people }
    var peopleFailure: String? { timeline.peopleFailure }
    /// The People tab's search field: names that contain it.
    var peopleFilter = ""
    private(set) var shared: SharedOverview?
    private(set) var sharedFailure: String?
    var question: Question?
    /// The note with a ban, typed in the ban's question.
    var banNote = ""
    var askingPassword: PasswordAsk?
    var editing = false
    var addingPeople = false
    var permissionsFor: PermissionsFor?
    /// Show All's sheet: one kind's every item.
    var showingAll: SharedSection?
    /// The system's photo picker, for the conversation's picture.
    var choosingPhoto = false
    /// Choose Emoji…'s sheet, for the conversation's picture.
    var choosingEmoji = false
    /// The picture is on its way to the server.
    private(set) var changingPicture = false
    /// Asks the inspector to take the keyboard's focus (Go to Details, ⌃4).
    var focusSerial = 0

    @ObservationIgnored private let account: Account
    /// The conversation's timeline, which the store's details and participants come to.
    @ObservationIgnored private let timeline: TimelineModel
    /// A moderator's change shown before the server answers; gone when the store's details next change, or as it
    /// fails (the switch turned back).
    private var shownChange: ConversationDetails?
    @ObservationIgnored private var detailsSeen: ConversationDetails?

    private static var open: [String: WeakDetails] = [:]

    /// The details of a conversation open in a window, for the menus and Go To.
    static func find(_ token: String) -> DetailsModel? { open[token]?.model }

    init(token: String, account: Account, timeline: TimelineModel) {
        self.token = token
        self.account = account
        self.timeline = timeline
    }

    func registerOpen() { Self.open[token] = WeakDetails(model: self) }
    func unregisterOpen() { if Self.open[token]?.model === self { Self.open[token] = nil } }

    var offers: DetailsOffers? { details?.offers }

    /// The store's details changed (`TimelineModel.details`): a change shown ahead of the server gives way to them.
    func storeChanged() {
        guard timeline.details != detailsSeen else { return }
        detailsSeen = timeline.details
        shownChange = nil
    }

    /// Says a failure in the conversation's problem bar.
    private func say(_ error: Error, _ what: String) {
        let words = error.localizedDescription
        Log.app.error("details: \(what, privacy: .public) failed: \(words, privacy: .public)")
        if !words.isEmpty { TimelineModel.find(token)?.problem = words }
    }

    // MARK: Changes

    /// Makes a change; the row shows it at once (`shown`), the store follows, and a failure turns it back.
    func change(_ change: DetailsChange, shown: ((inout ConversationDetails) -> Void)? = nil) {
        if let shown, var details { shown(&details); shownChange = details }
        Task {
            do {
                let outcome = try await account.changeDetails(token: token, change: change)
                if outcome == .passwordNeeded { askingPassword = .allowing }
                Log.app.info("details: a change was made")
            } catch {
                say(error, "a change")
                shownChange = nil
            }
        }
    }

    /// Allow Guests turned: where the server wants a password, it is asked for first.
    func setGuests(_ allowed: Bool) {
        if allowed && offers?.passwordsForced == true {
            askingPassword = .allowing
            return
        }
        change(.guests(allowed: allowed, password: nil)) { $0.guestsAllowed = allowed }
    }

    /// The password typed in its sheet: guests allowed with it, or it set.
    func setPassword(_ password: String, for ask: PasswordAsk) {
        switch ask {
        case .allowing: change(.guests(allowed: true, password: password))
        case .setting: change(.password(password: password))
        }
    }

    func edit(name: String, description: String) {
        change(.edit(name: name, description: description))
    }

    /// Clear History and Delete Conversation, once the person said so.
    func clearHistory() {
        Task {
            do { try await account.clearHistory(token: token) } catch { say(error, "clearing the history") }
        }
    }

    func deleteConversation() {
        Task {
            do { try await account.deleteConversation(token: token) } catch { say(error, "deleting") }
        }
    }

    // MARK: The picture

    /// Change Picture…: an image chosen with the open panel, as a sheet on the window.
    func choosePictureFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = false
        panel.message = tr("Choose a picture for the conversation.", comment: "The line at the top of the panel that chooses a conversation's picture.")
        panel.prompt = tr("Choose", comment: "The button of a panel that chooses a file.")
        let handle: (NSApplication.ModalResponse) -> Void = { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            guard let bytes = try? Data(contentsOf: url) else {
                TimelineModel.find(self?.token ?? "")?.problem = failureFound(.openFile, .localMissing)
                return
            }
            self?.setPicture(bytes)
        }
        if let window = NSApp.keyWindow { panel.beginSheetModal(for: window, completionHandler: handle) } else { handle(panel.runModal()) }
    }

    /// An image as the conversation's picture: what the core reads goes as it is; any other image the system reads
    /// (HEIC from Photos, TIFF, GIF) is drawn upright as a PNG first (`PictureUpload`). The core makes it square.
    func setPicture(_ bytes: Data) {
        guard let prepared = PictureUpload.prepared(bytes) else {
            TimelineModel.find(token)?.problem = failureFound(.openFile, .unreadable)
            return
        }
        changingPicture = true
        Task {
            do {
                try await account.setPicture(token: token, image: prepared)
                Log.app.info("details: the picture was changed")
            } catch {
                say(error, "changing the picture")
            }
            changingPicture = false
        }
    }

    /// Choose Emoji…'s Set: the emoji on the colour (six hex digits) or Talk's default, drawn by the server.
    func setEmojiPicture(_ emoji: String, colour: String?) {
        changingPicture = true
        Task {
            do {
                try await account.setEmojiPicture(token: token, emoji: emoji, colour: colour)
                Log.app.info("details: the picture was set to an emoji")
            } catch {
                say(error, "setting the emoji picture")
            }
            changingPicture = false
        }
    }

    /// Remove Picture: back to the generated one.
    func removePicture() {
        changingPicture = true
        Task {
            do {
                try await account.removePicture(token: token)
                Log.app.info("details: the picture was removed")
            } catch {
                say(error, "removing the picture")
            }
            changingPicture = false
        }
    }

    // MARK: People

    /// People shows: the store fetches the participants where it has none or old ones, and follows them (a change
    /// made here, someone added, removed or promoted on any device); they come as `TimelineModel.people`.
    func wantPeople() {
        account.wantParticipants(token: token)
    }

    /// The participants the search field leaves, in the core's order.
    var shownPeople: [Person] {
        let all = people?.people ?? []
        let typed = peopleFilter.trimmingCharacters(in: .whitespaces)
        guard !typed.isEmpty else { return all }
        return all.filter { $0.name.localizedCaseInsensitiveContains(typed) || $0.actorId.localizedCaseInsensitiveContains(typed) }
    }

    func changePerson(_ person: Person, _ change: PersonChange) {
        Task {
            do {
                try await account.changePerson(token: token, person: person, change: change)
                Log.app.info("details: a participant was changed")
            } catch {
                say(error, "changing a participant")
            }
        }
    }

    func unban(_ banned: Banned) {
        Task {
            do { try await account.unban(token: token, banId: banned.id) } catch { say(error, "lifting a ban") }
        }
    }

    /// Add People's search, for this conversation.
    func peoplePicker() async throws -> PeoplePicker {
        try await account.peoplePicker(token: token)
    }

    // MARK: Shared

    func loadShared() async {
        do {
            shared = try await account.sharedOverview(token: token)
            sharedFailure = nil
        } catch {
            sharedFailure = error.localizedDescription
        }
    }

    func sharedPage(_ kind: SharedItemKind, before: Int64?) async throws -> SharedPage {
        try await account.sharedPage(token: token, kind: kind, before: before)
    }
}

struct WeakDetails {
    weak var model: DetailsModel?
}

/// A picture made ready for the core (`vox_core::pictures::square_avatar`, which reads PNG, JPEG, WebP and BMP): those
/// go as they are; another image the system reads is drawn upright by ImageIO and written as a PNG, at most 1024
/// pixels, so the core squares it as it squares the rest.
enum PictureUpload {
    static let readByCore: Set<String> = [UTType.png.identifier, UTType.jpeg.identifier, UTType.webP.identifier, UTType.bmp.identifier]

    static func prepared(_ data: Data) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), let type = CGImageSourceGetType(source) as String? else { return nil }
        if readByCore.contains(type) { return data }
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
                                        kCGImageSourceThumbnailMaxPixelSize: 1024]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        let written = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(written, UTType.png.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(destination, image, nil)
        return CGImageDestinationFinalize(destination) ? written as Data : nil
    }
}
