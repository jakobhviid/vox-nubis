// People's statuses as the app shows them (check.py, `statuses`): the core's words, dots and the line beneath one's
// own name (`vox_core::statuses`, through the bridge), which the sidebar's foot, the rows, the header and Participants
// take in place of copies of their own.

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
struct StatusChecks {
    static func main() {
        let words: [(Status, String)] = [(.online, "Online"), (.away, "Away"), (.busy, "Busy"), (.doNotDisturb, "Do Not Disturb"),
                                         (.invisible, "Invisible"), (.offline, "Offline"), (.other, "Another status")]
        for (status, said) in words {
            expect(statusWords(status: status) == said, "\(status) says \(said): \(statusWords(status: status))")
        }

        // Someone else's dot: busy orange apart from do not disturb's red; none where others see no one.
        expect(statusDot(status: .online) == .online, "online has a green dot")
        expect(statusDot(status: .away) == .away, "away has a yellow dot")
        expect(statusDot(status: .busy) == .busy, "busy has its own dot")
        expect(statusDot(status: .doNotDisturb) == .doNotDisturb, "do not disturb has its own dot")
        expect(statusDot(status: .busy) != statusDot(status: .doNotDisturb), "busy and do not disturb differ")
        for status in [Status.invisible, .offline, .other] {
            expect(statusDot(status: status) == nil, "\(status) has no dot on someone else")
        }

        // One's own: nothing claimed before the server said it; invisible grey, as only one sees it.
        expect(ownStatusDot(connected: false, status: .online) == nil, "no dot while connecting")
        expect(ownStatusDot(connected: true, status: nil) == nil, "no dot before the status is known")
        expect(ownStatusDot(connected: true, status: .invisible) == .invisible, "one's own invisible is a grey dot")
        expect(ownStatusDot(connected: true, status: .busy) == .busy, "one's own busy")
        expect(ownStatusDot(connected: true, status: .offline) == nil, "one's own offline has no dot")

        expect(ownStatusLine(connected: false, offered: true, status: .online, message: nil) == "Connecting…", "Connecting… before the first connection")
        expect(ownStatusLine(connected: true, offered: true, status: nil, message: "Lunch") == "No status yet", "No status yet until the server tells")
        expect(ownStatusLine(connected: true, offered: false, status: nil, message: nil) == "No statuses on this server", "a server without statuses says so")
        expect(ownStatusLine(connected: true, offered: true, status: .away, message: nil) == "Away", "the status alone")
        expect(ownStatusLine(connected: true, offered: true, status: .away, message: " ") == "Away", "a blank message is none")
        expect(ownStatusLine(connected: true, offered: true, status: .doNotDisturb, message: "Focus") == "Do Not Disturb · Focus", "the status and its message")
        expect(ownStatusLine(connected: true, offered: true, status: .offline, message: nil) == "Offline", "offline as the core says")

        print(failures == 0 ? "statuses: all checks passed" : "statuses: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
