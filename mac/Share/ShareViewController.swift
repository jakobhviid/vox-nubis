import AppKit
import Observation
import SwiftUI
import UniformTypeIdentifiers

/// Vox Nubis's share extension (ARCHITECTURE.md, "The share extension"): Share > Vox Nubis in Safari, Finder, TextEdit
/// and any app that shares text, a link or files. Its sheet picks a conversation from the list the app wrote into the
/// App Group's container and leaves the share in the group's inbox for the app to send, then opens the app's `share`
/// URL. It has no network, no credential and no bridge: the sandbox and the App Group alone.
final class ShareViewController: NSViewController {
    private let model = ShareModel()

    override var nibName: NSNib.Name? { nil }

    override func loadView() {
        let host = NSHostingView(rootView: ShareSheet(model: model))
        host.frame = NSRect(origin: .zero, size: ShareSheet.size)
        view = host
        preferredContentSize = ShareSheet.size
        model.context = extensionContext
        model.load()
    }
}

/// What the sheet shows and does: the shared items read from the extension's context, the conversations from the
/// app's list, the one chosen, and Send.
@MainActor
@Observable
final class ShareModel {
    @ObservationIgnored var context: NSExtensionContext?
    /// The app's list of conversations; none where the app has not written one (never signed in, or signed out).
    private(set) var targets: ShareTargets?
    /// The message: the shared text and link as the sheet opens, editable.
    var text = ""
    /// The shared files, copied into the extension's own temporary folder as they were read.
    private(set) var files: [URL] = []
    var filter = ""
    var chosen: ConversationRef?
    private(set) var reading = 0
    private(set) var failed = false
    @ObservationIgnored private var sharedText: String?
    @ObservationIgnored private var link: URL?
    /// What the field was last given, to tell the person's own text from it.
    @ObservationIgnored private var filled = ""
    @ObservationIgnored private let folder = FileManager.default.temporaryDirectory.appending(path: "share-" + UUID().uuidString, directoryHint: .isDirectory)

    /// The conversations for what is typed: those that take files where files are shared.
    var rows: [(ref: ConversationRef, conversation: ShareTargets.Conversation)] {
        (targets?.matching(filter) ?? []).filter { files.isEmpty || $0.conversation.files }
    }

    var canSend: Bool {
        reading == 0 && chosen != nil && rows.contains { $0.ref == chosen } && (!files.isEmpty || !ShareFiles.text(text).isEmpty)
    }

    func load() {
        if let group = ShareFiles.group, let root = ShareFiles.root(group: group),
           let data = try? Data(contentsOf: ShareFiles.conversations(root)) {
            targets = try? JSONDecoder().decode(ShareTargets.self, from: data)
        }
        let items = context?.inputItems.compactMap { $0 as? NSExtensionItem } ?? []
        for item in items {
            for provider in item.attachments ?? [] { read(provider) }
            if let words = item.attributedContentText?.string, !words.isEmpty, sharedText == nil { sharedText = words }
        }
        refill()
        chosen = rows.first?.ref
    }

    /// One shared item: a file (Finder, TextEdit's document) copied in, a web link, or text.
    private func read(_ provider: NSItemProvider) {
        if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            // The file itself, by its URL, so it keeps its name (a file representation is a copy under a made-up name).
            reading += 1
            let folder = folder
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier) { item, _ in
                let url = (item as? URL) ?? (item as? Data).flatMap { URL(dataRepresentation: $0, relativeTo: nil) }
                let copied = url.flatMap { Self.copy($0, into: folder) }
                Task { @MainActor in self.finished(file: copied) }
            }
        } else if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
            reading += 1
            _ = provider.loadObject(ofClass: NSURL.self) { object, _ in
                let url = (object as? NSURL).map { $0 as URL }
                Task { @MainActor in
                    if let url, !url.isFileURL { self.link = url }
                    self.finished(file: nil)
                }
            }
        } else if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
            reading += 1
            let folder = folder
            // A picture with no file of its own comes as a copy under a made-up name: the provider's name for it.
            let named = provider.suggestedName
            _ = provider.loadFileRepresentation(for: .image) { url, _, _ in
                let copied = url.flatMap { Self.copy($0, into: folder, named: named) }
                Task { @MainActor in self.finished(file: copied) }
            }
        } else if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
            reading += 1
            _ = provider.loadObject(ofClass: NSString.self) { object, _ in
                let words = (object as? NSString).map { $0 as String }
                Task { @MainActor in
                    if let words { self.sharedText = words }
                    self.finished(file: nil)
                }
            }
        }
    }

    private func finished(file: URL?) {
        if let file { files.append(file) }
        reading -= 1
        refill()
        if chosen == nil || !rows.contains(where: { $0.ref == chosen }) { chosen = rows.first?.ref }
    }

    /// The field takes the shared text and link while the person has not changed what it was given.
    private func refill() {
        guard text == filled else { return }
        filled = ShareFiles.prefill(text: sharedText, link: link)
        text = filled
    }

    /// A file handed over for the handler's duration, copied while it may still be read.
    nonisolated private static func copy(_ url: URL, into folder: URL, named: String? = nil) -> URL? {
        let accessing = url.startAccessingSecurityScopedResource()
        defer { if accessing { url.stopAccessingSecurityScopedResource() } }
        var name = url.lastPathComponent
        if let named, !named.isEmpty, !named.contains("/") {
            name = (named as NSString).pathExtension.isEmpty && !url.pathExtension.isEmpty ? named + "." + url.pathExtension : named
        }
        let target = folder.appending(path: UUID().uuidString).appending(path: name)
        do {
            try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: url, to: target)
            return target
        } catch {
            return nil
        }
    }

    /// Send: the share written into the inbox (its files, then its description last, so the app never reads half of
    /// one), the app opened at its `share` URL without coming forward, and the sheet closed.
    func send() {
        guard canSend, let chosen, let group = ShareFiles.group, let root = ShareFiles.root(group: group),
              let scheme = ShareFiles.scheme else { return }
        let id = UUID().uuidString
        let share = ShareFiles.share(root, id: id)
        let manager = FileManager.default
        do {
            let filesFolder = share.appending(path: ShareFiles.files, directoryHint: .isDirectory)
            try manager.createDirectory(at: filesFolder, withIntermediateDirectories: true)
            var names: [String] = []
            for file in files {
                var name = file.lastPathComponent
                // Two files of the same name keep both, the second numbered.
                var number = 2
                while names.contains(name) {
                    name = "\(file.deletingPathExtension().lastPathComponent) \(number).\(file.pathExtension)"
                    number += 1
                }
                try manager.copyItem(at: file, to: filesFolder.appending(path: name))
                names.append(name)
            }
            let item = ShareItem(ref: chosen, text: ShareFiles.text(text), files: names)
            try JSONEncoder().encode(item).write(to: share.appending(path: ShareFiles.description), options: .atomic)
        } catch {
            try? manager.removeItem(at: share)
            failed = true
            return
        }
        try? manager.removeItem(at: folder)
        if let url = ShareFiles.url(scheme: scheme, id: id) {
            let configuration = NSWorkspace.OpenConfiguration()
            configuration.activates = false
            NSWorkspace.shared.open(url, configuration: configuration) { _, _ in }
        }
        context?.completeRequest(returningItems: nil)
    }

    func cancel() {
        try? FileManager.default.removeItem(at: folder)
        context?.cancelRequest(withError: NSError(domain: NSCocoaErrorDomain, code: NSUserCancelledError))
    }
}
