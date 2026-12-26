---
name: mac-dev
description: Use to build, test or debug Vox Nubis on the Mac (mac/ - the app, its login item helper and its checks - and the bridge, shared/vox-bridge) on the maintainer's Mac over SSH from Linux - copying the checkout over with rsync, building the bridge and the Xcode project, the offline checks (check.py), Vox Nubis Dev built signed in the maintainer's session and driven with launch arguments, reading the unified log, and cleaning up. The Mac is the maintainer's everyday laptop; the rules here keep it that way.
---

# The Mac: building and testing Vox Nubis

ARCHITECTURE.md, "The Mac", has the design; ROADMAP.md, M3, the steps; `docs/mac-design.md` the app's design. This
skill is the maintainer's laptop, available in sessions: Vox Nubis's Mac builds are made here. To check that a build
runs as intended, copy it to the throwaway macOS test VM (the `mac-test-vm` skill), where it may be started, clicked
through and screenshotted without these rules. It is Verso's `mac-dev` skill, adapted: the same Mac, the same rules.

## Rules

The Mac is a personal laptop the maintainer carries and uses every day, not a lab machine:
- **Only build, test and debug there.** Never change its settings or state: no System Settings, no `sudo`, no
  `xcode-select -s`, no edits to shell profiles, no global installs or uninstalls, no `defaults write` outside our
  own app. Anything like that is the maintainer's to do, after asking. A tool that is missing is reported, not
  installed.
- **Stay inside the checkout** (`~/Developer/Private/vox-nubis` there) and its git-ignored `mac/build/`.
- **Signed release builds are allowed** (the maintainer, 2026-12-25), through `ci/release.sh build` alone: it uses a
  checkout of its own (`~/Developer/Private/vox-nubis-release`), runs `mac/release.sh` in a Terminal window of the
  maintainer's session (`ci/mac.sh release`), and uses the signing identity and notary key the maintainer installed,
  read-only: never import a certificate or key. Provisioning profiles are ours: copied into
  `~/Library/Developer/Xcode/UserData/Provisioning Profiles` and named by UUID (the `release` skill).
- **Do on Linux what Linux can do:** Rust builds and tests (the bridge's too), docs. The Mac is for the bridge's Mac
  build, Xcode builds, `check.py`, and running the app. No CI builds the Swift side, so a change to `mac/` is built
  and checked on the Mac.
- **It may be asleep or away:** start with a short SSH command, and never assume it is there.
- **Test with Vox Nubis Dev, never a release build:** the Debug build has an identity of its own
  (`dev.hviid.VoxNubis.Dev`, its container, settings and Keychain items), so it leaves an installed Vox Nubis alone.
  Quit only what runs from `Vox Nubis Dev.app`, by its path: `pkill -f "Vox Nubis Dev.app/Contents/"`.
- **No `osascript` over SSH, ever** (Traps), and **never write the Mac's address or the signing team into the
  repository.**
- **Verso shares the Mac:** its checkout (`~/Developer/Private/verso`), Verso Dev and their builds are another
  agent's. Read from Verso's checkout what this skill says to (its `Local.xcconfig` and `mac/.env.local`, once),
  never write there.
- **Clean up what a check leaves:** quit Vox Nubis Dev if a build started it on the maintainer's screen, and delete
  measurement builds from `mac/build/`.

## Reaching it

`MAC_HOST` (`user@address`; private, never written into the repository) and `MAC_SSH_OPTIONS`, in the git-ignored
`ci/.env.local`: the same two lines as Verso's `ci/.env.local`. Homebrew's tools are on the PATH only in a login
shell, so every command goes through zsh; `ci/mac.sh sh` does that, in the checkout:

```sh
ci/mac.sh sh 'git status --short'
```

**The checkout comes from Linux,** work not yet committed included (GitHub refuses the Mac's SSH key): `ci/mac.sh sync`
copies the working tree over with rsync, without `--delete`, so what only the Mac has stays (`mac/Config/Local.xcconfig`,
`mac/.env.local`, `mac/build/`); then it removes on the Mac the files git deleted on Linux. It never copies
`.env*.local`, `target/`, `mac/build/`, the generated project or agents' worktrees. The history goes too, as a
repository of its own on the Mac (`ci/version.sh`, which `mac/build-rust.sh` runs, reads the tags): from a git
worktree, whose `.git` is a file naming the main checkout's, `sync` copies the shared `.git` with this worktree's
index and branch.

**Signing, once per checkout on the Mac:** the team is Verso's, in the git-ignored `mac/Config/Local.xcconfig`
(`DEVELOPMENT_TEAM = <team>`), and the App Store Connect API key's IDs in the git-ignored `mac/.env.local`
(`ASC_KEY_ID`, `ASC_ISSUER_ID`; the key itself in `~/.appstoreconnect/private_keys/`). Both are copied on the Mac from
Verso's checkout, never through Linux:

```sh
ci/mac.sh sh 'cp ~/Developer/Private/verso/mac/Config/Local.xcconfig mac/Config/ && cp ~/Developer/Private/verso/mac/.env.local mac/'
```

## Build

Through `ci/mac.sh sh`, in the checkout, with `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer` (Traps):

```sh
mac/build-rust.sh debug        # the bridge for Apple silicon, its Swift bindings, the xcframework, the version
cd mac && xcodegen             # VoxNubis.xcodeproj, git-ignored
xcodebuild -project VoxNubis.xcodeproj -scheme VoxNubis -configuration Debug -destination platform=macOS \
  -derivedDataPath build/UnsignedData CODE_SIGNING_ALLOWED=NO build
python3 mac/check.py           # the offline checks, seconds; those that call the core link it from the bridge above
```

All of it runs over SSH, unsigned. `-derivedDataPath` keeps the build inside the checkout, and a path of its own keeps
it from replacing the signed app in `build/DevData`.

**Vox Nubis Dev, signed, in the maintainer's session.** Signing cannot happen over SSH: there the login keychain is
locked ("User interaction is not allowed"). `ci/mac.sh dev` runs `mac/dev-app.command` in a Terminal window of the
maintainer's session (`open -g -a Terminal`, behind whatever is in front), waits for it and prints the end of
`mac/build/dev-app.log`. `mac/dev-app.sh` builds the bridge and the project with `-allowProvisioningUpdates` through
the API key (Xcode has no account on the Mac), installs `/Applications/Vox Nubis Dev.app` and starts it: on the
maintainer's screen, so quit it (`pkill -f "Vox Nubis Dev.app/Contents/MacOS"`) once a check is done. `ci/mac.sh dev
--remove` quits it, unregisters it and deletes it. The Terminal window stays open; the maintainer closes it.
**For a test VM, `ci/mac.sh dev --build-only`:** the same signed build, left in the checkout's `mac/build/DevData`,
with nothing installed or started on the maintainer's Mac; `lab/mac-vm/vm.sh install-mac <that app's path>` copies it
to the VM (the mac-test-vm skill). Agents in slots use this, so two of them never install over each other in
`/Applications`. Unsigned builds and `mac/check.py` need no lease and run whenever they are wanted (AGENTS.md, "The
Mac: building needs no lease, the test VM does").

The Dev build is signed with Apple Development and carries a provisioning profile for its Keychain access group (the
app password, ARCHITECTURE.md, "The Keychain"): `-allowProvisioningUpdates` with the API key makes or renews the
team's wildcard development profile ("Mac Team Provisioning Profile: *") without anyone at the Mac. It lists the
team's registered Macs, the test VM among them, and the build runs on those alone: `security cms -D -i "<app>/Contents/embedded.provisionprofile"`
shows the profile, and a Mac missing from it kills the app at launch. A signed build of another kind (a measurement with other build settings) goes the same way: a command file of its
own in `mac/build/` (git-ignored), started with `ci/mac.sh sh 'open -g -a Terminal mac/build/<name>.command'`, its log
written beside it, and deleted after.

## Run and drive

Vox Nubis Dev takes launch arguments (`LaunchArguments.swift`, Debug only), so a script drives it without typing into
its window; each outcome is logged (`category == "app"`, at info level). `open -n` starts another instance beside one
that runs: quit the running one first.

```sh
app="/Applications/Vox Nubis Dev.app"
pkill -f "Vox Nubis Dev.app/Contents/MacOS"                    # quit it; no Apple events, so no Automation prompt
open -n "$app" --args -serverAddress cloud.example.com          # the address filled in and the server's status read
open -n "$app" --args -loginItem helper                         # the login item: helper, main (the app itself) or off
open -n "$app" --args -updateFeed http://127.0.0.1:8765/appcast.xml -checkForUpdates YES   # Sparkle, from that feed
open -W -n "$app" --args -forgetKeychain YES                    # forget its Keychain items (the app password) and quit
/usr/bin/log show --last 5m --info --predicate 'subsystem == "dev.hviid.VoxNubis"'
```

Running it on the laptop shows its window on the maintainer's screen; checks that need the window, clicks or a
reboot go to the test VM (`lab/mac-vm/vm.sh install-mac` copies `/Applications/Vox Nubis Dev.app` there).

## Look

- **Our log:** `/usr/bin/log show --last 10m --info --predicate 'subsystem == "dev.hviid.VoxNubis"'`, by category:
  `app` (the app), `player` (the video and sound window and its resource loader), `loginItem` (the helper) and the
  bridge's own lines through `oslog`, whose category is the module's path (`vox_bridge::playing` for a player's
  range requests; `category BEGINSWITH "vox_bridge"` for all).
- **The sandbox:** `codesign -d --entitlements - --xml "<app>" | plutil -p -` lists what the build carries; the app's
  container is `~/Library/Containers/dev.hviid.VoxNubis.Dev`.
- **The bridge's symbols** are in `Contents/MacOS/Vox Nubis Dev.debug.dylib` in a Debug build (Traps).

## Traps

Verified on macOS 27.2.1 with Xcode 27.3, unless a line says otherwise; most are Verso's, seen on the same Mac:
- **`xcode-select` may point at the Command Line Tools,** where `xcodebuild` refuses to run. Set
  `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer` on our own commands (`dev-app.sh` and `check.py` set it
  themselves); never change `xcode-select`.
- **Homebrew's `rust` formula beside rustup** puts its own cargo, without rustup's targets, first on the PATH.
  `mac/build-rust.sh` puts rustup's first for itself; other cargo commands need
  `PATH=$(brew --prefix rustup)/bin:$PATH`.
- **The build Mac has no cmake, meson, ninja or `rust-objcopy`,** which the call's libopus and AEC3 need, and nothing
  may be installed on it. `mac/build-rust.sh` makes them for this checkout alone in `mac/build/tools` (from PyPI;
  `llvm-objcopy` is Homebrew's `llvm`, already there), about a minute the first time. The first build with AEC3 takes
  several minutes (abseil and AEC3); deleting `mac/build/tools` costs only that minute again.
- **In zsh, `log` is a builtin:** call `/usr/bin/log`. **zsh aborts a command whose glob matches nothing** ("no
  matches found"), and the rest of the line with it: add `(N)` to the glob, or run it through `bash -s`.
- **A Debug build's code is in `<name>.debug.dylib`,** beside a stub executable in `Contents/MacOS`, so `nm` on the
  executable finds none of the bridge's symbols.
- **A conformance alone in a static library's object file is left out of the link:** `BridgeError`'s
  `LocalizedError` (in `VoxCore/BridgeErrors.swift`) vanished from a check that used nothing else of that file, and
  its errors read "The operation couldn't be completed". The app and `check.py` load VoxCore whole (`-force_load`).
- **uniffi writes its bindings for Swift 5's checking:** VoxCore builds in Swift 5 mode, the app in Swift 6.
- **macOS caches an app's icon by its path.** A build at a path macOS saw without an icon keeps showing the blank
  placeholder; `touch` the built `.app` and start it again, as `dev-app.sh` does.
- **A keychain dialog left open waits for the maintainer,** and what waits behind it with it. `pgrep -x
  SecurityAgent` shows one is open. The signing key's "Always Allow" was given for Verso Dev, and Vox Nubis Dev's
  builds have asked nothing since.
- **The command line's `xcodebuild` may say "No Accounts"** (Xcode has no account on the Mac): `dev-app.sh` passes the
  App Store Connect API key (`mac/.env.local`), through which provisioning works without anyone at the Mac.
- **A changed bridge breaks a build folder made before it** ("cannot find 'uniffi_vox_bridge_checksum_...' in
  scope"): Xcode 27.3 keeps its first copy of the xcframework's headers. `mac/build-rust.sh` deletes each build
  folder's `XCBuildData`, after which Xcode copies them again; deleting the copied headers alone does not.
- **`dev-app.sh` starts the app on the maintainer's screen,** where a signed-in Vox Nubis Dev asks macOS to notify
  (the Dock badge's permission). To build a signed app only for the test VM, run a command file of its own in
  `mac/build/` that runs `dev-app.sh` without its last `open` (and with its `cd` pointed at `mac/`), as for a
  measurement build.
- **No `osascript` over SSH, ever.** Apple events from an SSH session make macOS ask the maintainer whether
  `sshd-keygen-wrapper` may control that app, and accepting widens what every SSH session may do. Quit Vox Nubis Dev
  with `pkill -f` (a signal needs no permission; macOS cuts process names at 15 characters, so `pkill -x` misses it).

## Record

A check that settles a claim changes the doc where the claim lives, as the fact it shows (AGENTS.md, "No lab notes
in git"): ARCHITECTURE.md, "The Mac", for a reason; SPEC.md for behaviour; a finished step in ROADMAP.md, M3, shrinks
to a line. The run itself goes in the commit message. New traps of the Mac go here.
