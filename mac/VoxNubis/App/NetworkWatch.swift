import Foundation
import Network

/// Whether the Mac has a network, from `NWPathMonitor` (ARCHITECTURE.md, "The account's driver": the network is the
/// driver's input). Only changes are told, on the monitor's own queue: the account takes them from any thread.
final class NetworkWatch: @unchecked Sendable {
    private let monitor = NWPathMonitor()
    private let queue = DispatchQueue(label: "dev.hviid.VoxNubis.network")
    /// The last state told; touched on `queue` only.
    private var available: Bool?

    func start(_ changed: @escaping @Sendable (Bool) -> Void) {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let available = path.status == .satisfied
            guard available != self.available else { return }
            self.available = available
            Log.app.info("network: \(available ? "available" : "gone", privacy: .public)")
            changed(available)
        }
        monitor.start(queue: queue)
    }
}
