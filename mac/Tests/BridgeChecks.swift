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
            expect(error.localizedDescription.hasPrefix("This is not a server address"), "the error is worded: \(error.localizedDescription)")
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

        print(failures == 0 ? "bridge: all checks passed" : "bridge: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
