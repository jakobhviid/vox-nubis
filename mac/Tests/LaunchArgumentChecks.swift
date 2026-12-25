// The launch arguments a script gives a Dev build (check.py, `launch-arguments`; LaunchArguments.swift).

import Foundation

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct LaunchArgumentChecks {
    static func main() {
        let program = "/Applications/Vox Nubis Dev.app/Contents/MacOS/Vox Nubis Dev"
        let scripted = LaunchArguments([program, "-serverAddress", "cloud.example.com", "-loginItem", "helper",
                                        "-updateFeed", "http://127.0.0.1:8000/appcast.xml", "-checkForUpdates", "YES"])
        expect(scripted.serverAddress == "cloud.example.com", "the server address is read")
        expect(scripted.loginItem == .helper, "the login item is read")
        expect(scripted.updateFeed?.absoluteString == "http://127.0.0.1:8000/appcast.xml", "the feed is read")
        expect(scripted.checkForUpdates, "YES is yes")
        expect(!scripted.checkInBackground, "YES is Check for Updates…, not the background's check")
        let background = LaunchArguments([program, "-checkForUpdates", "background"])
        expect(background.checkInBackground && !background.checkForUpdates, "background is the background's check")
        expect(!scripted.forgetKeychain, "the Keychain is kept unless asked")
        expect(LaunchArguments([program, "-forgetKeychain", "YES"]).forgetKeychain, "forgetting the Keychain is read")
        expect(LaunchArguments([program]) == LaunchArguments([]), "no arguments, nothing asked")
        expect(LaunchArguments([program, "-audioDump", "dumps"]).audioDump == "dumps", "the audio dump's folder is read")
        expect(LaunchArguments([program, "-testTone", "1000"]).testTone == 1000, "the test tone is read")
        expect(LaunchArguments([program, "-testTone", "loud"]).testTone == nil, "a test tone is a number")
        expect(LaunchArguments([program, "-testTone", "0"]).testTone == nil, "a test tone is audible")
        expect(LaunchArguments([program, "-testCamera", "YES"]).testCamera, "the test camera is read")
        expect(!LaunchArguments([program]).testCamera, "the real camera unless asked")
        expect(LaunchArguments([program, "-codecs", "h264,vp8"]).codecs == "h264,vp8", "the codecs are read")
        expect(LaunchArguments([program, "-codecs", ""]).codecs == nil, "no codecs, the chosen ones")

        let odd = LaunchArguments([program, "-loginItem", "sometimes", "-updateFeed", "file:///etc/passwd", "-serverAddress"])
        expect(odd.loginItem == nil, "an unknown login item is none")
        expect(odd.updateFeed == nil, "a feed is http or https")
        expect(odd.serverAddress == nil, "an argument without a value is none")

        print(failures == 0 ? "launch-arguments: all checks passed" : "launch-arguments: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
