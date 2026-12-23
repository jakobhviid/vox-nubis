// The bridge as the app calls it (check.py, `bridge`): the core's answers through the generated bindings and VoxCore's
// wrapper, linked from what mac/build-rust.sh built.

import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct BridgeChecks {
    static func main() async {
        let product = VoxCore.product()
        expect(product.name == "Vox Nubis", "the product's name is the core's: \(product.name)")
        expect(product.appId == "dev.hviid.VoxNubis", "the app's identifier is the core's: \(product.appId)")
        expect(!product.version.isEmpty, "the version is set")
        expect(product.userAgent == "Vox Nubis (macOS)", "the user agent names the Mac: \(product.userAgent)")
        expect(product.notice.contains("unofficial"), "the notice says unofficial")

        expect((try? serverAddress(typed: "cloud.example.com")) == "https://cloud.example.com/", "https is assumed")
        expect((try? serverAddress(typed: " http://example.com/nc?x=1 ")) == "http://example.com/nc/", "a path is kept, the query dropped")
        do {
            _ = try serverAddress(typed: "ftp://example.com")
            expect(false, "ftp is refused")
        } catch let error as BridgeError {
            if case .NotAnAddress = error {} else { expect(false, "ftp is not an address: \(error)") }
            expect(error.localizedDescription == "That is not a server address.", "the error is the core's words: \(error.localizedDescription)")
        } catch {
            expect(false, "the error is the bridge's: \(error)")
        }

        // Port 9 (discard) on loopback: nothing listens there, so the core's async call comes back unreachable.
        do {
            _ = try await serverStatus(typed: "http://127.0.0.1:9")
            expect(false, "nothing answers on port 9")
        } catch let error as BridgeError {
            if case .Unreachable = error {} else { expect(false, "port 9 is unreachable: \(error)") }
        } catch {
            expect(false, "the error is the bridge's: \(error)")
        }

        // Failures in the core's words (SPEC.md, "Errors in words"), what was tried naming what failed.
        let offline = BridgeError.Unreachable(reason: "connection refused")
        expect(offline.saying(.remind) == "Cannot set the reminder: the server cannot be reached. Try again when the connection is back.",
               "a reminder offline: \(offline.saying(.remind))")
        expect(offline.saying(.download, on: "a.pdf") == "Cannot download “a.pdf”: the server cannot be reached. Try again when the connection is back.",
               "a file named: \(offline.saying(.download, on: "a.pdf"))")
        expect(BridgeError.Failed(reason: "", kind: .forbidden).saying(.leave) == "Only moderators can change this.", "a refusal says it alone")
        let denied = CocoaError(.fileWriteNoPermission)
        expect(denied.saying(.saveFile, on: "a.pdf") == "Cannot save “a.pdf”: that folder cannot be written to. Choose another folder.",
               "the Mac's own failure by its kind: \(denied.saying(.saveFile, on: "a.pdf"))")
        expect(failureBecause(attempt: .edit, why: "you cannot edit this message") == "The edit was not saved: you cannot edit this message.",
               "a reason in words follows what failed")
        expect(BridgeError.Cancelled.errorDescription == nil, "a cancelled call says nothing")
        expect(bannerWords(banner: .unreachable) == "Cannot reach the server", "the banner's words are the core's")
        expect(failureFound(.react, .forbidden) == "You cannot react in this conversation.", "a chip that does not toggle says why")

        // What may be done, as the views read the core's offers.
        let lobby = Offer.notNow(reason: "You are waiting in the lobby until a moderator opens the conversation.")
        expect(lobby.shown && !lobby.usable && lobby.reason?.contains("lobby") == true, "the lobby's call shows, disabled, with why")
        expect(!Offer.no.shown && Offer.no.reason == nil, "what can never be done here is not shown")
        expect(Offer.yes.shown && Offer.yes.usable && Offer.yes.reason == nil, "what can be done shows and works")

        print(failures == 0 ? "bridge: all checks passed" : "bridge: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
