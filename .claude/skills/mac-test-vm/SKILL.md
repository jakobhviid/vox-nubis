---
name: mac-test-vm
description: Use to check that a Mac build of Vox Nubis runs as intended - installed, started, clicked through, screenshotted, rebooted for a login - on the throwaway macOS test VM, where agents may do anything (sudo, settings, screen capture, synthetic input, reboots). Nothing is built there: builds come from the maintainer's Mac (the mac-dev skill) and are copied over. Covers reaching it, what is set up, getting a build onto it, driving and looking at it, and its traps.
---

# The macOS test VM

A macOS 27 virtual machine on the maintainer's Apple hardware, `verso-mac-vm1` (with a second, `verso-mac-vm2`), kept for agents to **run and check**
Mac apps on. It is Verso's (its `mac-test-vm` skill set it up), and Vox Nubis uses it the same way. It is throwaway
and holds nothing personal: anything on it may be changed, installed, removed or rebooted, the screen captured and
input made. It is off most of the time.

**It never builds.** No Apple ID and no Xcode are on it, on purpose. Builds are made on the maintainer's Mac (the
`mac-dev` skill) and copied to the VM to be run.

## Reaching it

The address, the account and its password are in the git-ignored `lab/mac-vm/.env.local` (`MAC_VM_HOST`,
`MAC_VM_KEY`, `MAC_VM_PASSWORD`; the same file as Verso's `lab/mac-vm/.env.local`, copied; the repository is public,
so they are never written into it). The workstation reaches it as `ssh verso-mac-vm` or `ssh verso-mac-vm1` (its `~/.ssh/config`, with a
key of its own, `~/.ssh/id_ed25519_verso_mac_vm`).

If SSH times out, the VM is off: ask the maintainer to start it. It needs nothing at its screen after starting.

**Two VMs, one agent on each:** each VM has one screen and one session. Lease one from the pool
(`lab/pool.sh lease mac <holder> "why"`, AGENTS.md, "The pool"): it takes the VM's lock (`/tmp/vox-mac-lock` for the
first, which Verso's agents share; `/tmp/vox-mac-lock-2` for the second), skips one that does not answer, and says
which with `MAC_VM=1` or `MAC_VM=2`, which goes before every `lab/mac-vm/vm.sh` command (the second's address is
`MAC_VM_2_HOST` in `lab/mac-vm/.env.local`; Kairos reaches it as `ssh verso-mac-vm2` or `ssh mac-test-vm-2`; the pool's names `mac-test-vm` and `mac-test-vm-2` are labels, not SSH hosts). Return it with
`lab/pool.sh return <name> <holder>` once the rows on it are done. Start with `MAC_VM=N lab/mac-vm/vm.sh status`, which
names a Verso app that runs; if one runs that you did not start, another agent may be checking: ask before taking the
VM over, and never quit or reset Verso's apps. **Put your own build on it:** `ci/mac.sh dev --build-only` signs the
app in your slot's Mac checkout without touching the build Mac's `/Applications`, and
`MAC_VM=N lab/mac-vm/vm.sh install-mac '~/Developer/Private/vox-nubis-slot-<letter>/mac/build/DevData/Build/Products/Debug/Vox Nubis Dev.app'`
copies it over (in single quotes: `~` is the build Mac's home), so two agents never install over each other.

**The second VM** is a UTM clone of the first (same `developer` account, SSH key, and the permissions sshd holds),
with its own MAC address, a static `192.168.1.8` set in the guest and its own computer name (stacks repo,
`hosts/network/ip-allocation.md`). A clone starts with the first's static address: start it while the first is off,
set the address with `sudo networksetup -setmanual Ethernet 192.168.1.8 255.255.255.0 192.168.1.1` and the name with
`sudo scutil --set ComputerName verso-mac-vm2` (and `LocalHostName`, `HostName`), then start the first again. A Dev
build runs only on Macs in the team's development profile: compare `system_profiler SPHardwareDataType`'s
Provisioning UDID with the first VM's; a new one must be registered with the team before Dev builds start there (an
App Store Connect API `POST /v1/devices`, platform `MAC_OS`, with the key `mac/release-profile.py` reads); the next
Dev build's `-allowProvisioningUpdates` then adds it to the profile. The clone also starts with the first's MAC
address: give it a random one in UTM's Network settings while it is off.

## What is set up

Verso's setup, unchanged: passwordless `sudo` for `developer`; a session that logs in by itself after a reboot;
never sleeps or locks; `sshd-keygen-wrapper` allowed Screen Recording, Accessibility, Full Disk Access and to control
System Events, so `screencapture`, `cliclick` and System Events' accessibility tree work from SSH; Developer mode;
Remote Login and Screen Sharing; the Command Line Tools, Homebrew, `cliclick`, `jq`, `rsync`.

## The helper: `lab/mac-vm/vm.sh`

Everything below goes through it from Linux; `lab/mac-vm/vm.sh help` lists its commands. It keeps one SSH connection
open for ten minutes, so each step is quick. `shot` makes pictures at half the screen's points, `ui` prints elements'
centres in the same coordinates, and `click` and its kin take them.

```sh
V=lab/mac-vm/vm.sh
$V status                                  # reachable, Vox Nubis apps installed and running (and a Verso one, named)
$V install-mac                             # /Applications/Vox Nubis Dev.app from the Mac that builds
$V judge vox-nubis-1.2.0.dmg               # a disk image as downloaded: Gatekeeper's verdicts, installed, opened
$V install-release v1.2.0-beta.1           # the release's disk image from GitHub, through judge
$V start -- -serverAddress cloud.nextcloud.com   # the app installed (Dev, else the release), quitting a running one first; launch arguments reach a Dev build alone
$V allow-notifications                     # let the app notify: its prompt answered Allow, or System Settings' switch turned on
$V shot [name]                             # prints the picture's path (~/.cache/vox-vmshot/<name>.jpg); read it
$V ui                                      # role "label" @x,y for each element of Vox Nubis Dev's windows (about 30 s)
$V click 590 167; $V type cloud.example.com; $V key return; $V combo cmd q
$V log 5                                   # 5 minutes of Vox Nubis's log, info level
$V sh 'any command'                        # in a login shell there
$V reset                                   # each Vox Nubis app's Open at Login off and Keychain item gone, then the apps and what they keep deleted
lab/mcp/call.sh mac get_state              # the app's MCP server, as an agent calls it (AGENTS.md, "Checking the apps through MCP")
```

Take a screenshot right after each action and look at it before the next.

## Getting a build onto it

`install-mac` copies Vox Nubis Dev from the laptop through Linux with `ditto`, which keeps the bundle's signature
whole. A copy carries no quarantine, so Gatekeeper does not stop it. The Dev build is signed with Apple Development
and carries the team's development profile for its Keychain access group (the `mac-dev` skill), which lists the VM:
it is registered among the team's devices (as "Verso test VM 1" and "Verso test VM 2", for Verso Dev's profiles too).

**A release's disk image** goes through `judge` (or `install-release TAG`, which fetches it from GitHub first): the
VM gets the quarantine a browser sets, Gatekeeper's verdict on the disk image and on its app is printed (a release
says "Notarized Developer ID" for both), the app is copied into `/Applications`, its quarantine cleared once both
were accepted ("accepted: its quarantine cleared"), and opened. A shell's copy lacks the mark of Finder's move, so
with the quarantine kept macOS would run it translocated, from `/private/var/folders/.../AppTranslocation/<id>/d/`:
Sparkle's Check for Updates greyed, and a second `open` starting another instance. Cleared, it runs from
`/Applications` as a person's Finder copy does, and macOS's first-open question does not come. `quit` and `start`
match a translocated copy too (one opened by hand with its quarantine). One that is not notarized
(`mac/release.sh --unsigned` or `--not-notarized`) is refused: the verdict says `rejected`, and macOS's dialog is on
the screen (`shot`); close it with `key esc`. A release build is `Vox Nubis.app`, beside Vox Nubis Dev; `reset`
removes it too.

**An update through Sparkle** (before a stable release, once the build is on beta; done for 2.1.0): `install-release`
the last stable tag, turn the beta channel on with `sh 'defaults write dev.hviid.VoxNubis updates.getBetaVersions
-bool true'`, `open` the app, then click the app menu's Check for Updates… (System Events over `sh`, menu bar item 2),
Install Update, and Install and Relaunch. The new version's Info.plist (`CFBundleVersion` is the build number), its
process, and `codesign --verify --deep --strict` prove it. A shot of each window. After relaunching, Sparkle asks
whether to check automatically; `reset` and `defaults delete dev.hviid.VoxNubis` leave it clean.

**Leave it clean:** `reset`, so the next check starts from a fresh Mac; stop any server a check started. A login item
stays registered after its app is deleted, and the data-protection Keychain outlives the app's folders, `security`
cannot reach it, and Verso's items share its file, so it is never deleted whole: each app undoes both itself before
`reset` deletes it. Vox Nubis Dev is started with `-loginItem off`, then with `-forgetKeychain YES`, which deletes its
own Keychain items and quits. A release takes no launch arguments, so `lab/mac-vm/forget.js` goes through its Settings
as a person would: General's Open at Login turned off, and Accounts' Sign Out (−, then Sign Out), which revokes its
app password on the server and forgets its Keychain item (about 10 s). `reset` prints what each app did.

## Notifications

`allow-notifications [APP]` lets the app post banners. macOS keeps the answer by bundle ID, across `reset`, so an
app asks once on a VM: with the app started, the command waits 10 s (or `[SECONDS]`) for its prompt, "“Vox Nubis”
Notifications", and performs its Allow through NotificationCenter (`lab/mac-vm/allow.js`); with no prompt (asked
before, perhaps answered Don't Allow), it opens System Settings' pane for the app
(`x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=BUNDLE_ID`) and turns Allow notifications
on. The app shows in System Settings only once it has asked. A banner then comes for a message while the app is in the
background (`open -a Finder` brings another app forward), and goes after a few seconds: take the shot as the app's
log says `notifications: posted`.

## Signing in against the lab server

The lab server (`lab-nextcloud-server` skill) answers on the workstation's loopback; a reverse forward makes it the
VM's loopback too, at the same address Talk hands out (`http://127.0.0.1:8280`, Client Push at `:8282`):

```sh
ssh -f -N -o ExitOnForwardFailure=yes -o ServerAliveInterval=15 -R 8280:127.0.0.1:8280 -R 8282:127.0.0.1:8282 verso-mac-vm
```

Stop it by its process when done; a reboot of the VM ends it, and it is opened again after. Sign in as a lab user made
for the check (the OCS provisioning API as admin, with a random password kept in a private file and never printed),
deleted after, which takes its app passwords with it; `occ user:auth-tokens:list <user>` in the instance shows them
(their names and types: Vox Nubis's is `Vox Nubis (macOS)`, type 1). Login Flow opens in Safari: Log in, the user
and password, Safari's Save Password? (Never for This Website), Grant access.

- **A certificate the system does not trust:** the lab has no HTTPS. A TLS proxy on the workstation with a
  self-signed certificate for `localhost` (a trusted domain), forwarded the same way, shows the sheet:
  `socat OPENSSL-LISTEN:8443,reuseaddr,fork,cert=<cert and key>,verify=0 TCP:127.0.0.1:8280`, then
  `https://localhost:8443` in the app. Nextcloud sees plain HTTP behind it and names its Login Flow page `http://`, so
  the browser half of that sign-in cannot finish.
- **The network cut:** the VM is reached over `en0`, so cutting it cuts SSH too. One detached command on the VM cuts
  it, captures the screen during and after, and brings it back; fetch the pictures once SSH answers again:
  `nohup sh -c "sudo ifconfig en0 down; sleep 4; screencapture -x /tmp/cut-1.png; sleep 40; screencapture -x
  /tmp/cut-2.png; sudo ifconfig en0 up; ..." >/tmp/cut.log 2>&1 &`. `NWPathMonitor` reports the network gone at once.

## Checks that need a login

A login item or a launch at login is checked with a restart that goes through loginwindow, as a person's does:

```sh
$V sh 'osascript -e "tell application \"System Events\" to restart"'
```

then wait for SSH, and read `$V sh '/usr/bin/log show --last boot --info --predicate "subsystem == \"dev.hviid.VoxNubis\""'`.
Who started a process: `log show --last boot --predicate 'process == "runningboardd" AND eventMessage CONTAINS
"VoxNubis" AND eventMessage CONTAINS "LaunchRole"'` names the launch's role (`LaunchRoleLaunchTAL` for loginwindow's
relaunch and login items, `LaunchRoleUserInteractiveNonFocal` for an app opened without activating it).

## Traps

Seen on macOS 27.2.1:
- **An app behind Safari cannot come forward by itself:** `NSApp.activate()` after the browser's sign-in only
  bounces its Dock icon (cooperative activation); click the icon, as a person would.
- **`sudo shutdown -r now` skips the logout,** so loginwindow reopens apps from its last saved list, which may hold an
  app quit since: Vox Nubis Dev came back at login after a clean ⌘Q, with no login item registered, through
  `LaunchRoleLaunchTAL`. Restart through System Events for a check of a login.
- **A reboot empties `/tmp`:** a feed or a file a check served from there is gone after it.
- **Registering a login item starts it at once,** and macOS posts "App Background Activity" in the corner. An item
  unregistered stays listed in `sudo sfltool dumpbtm`, disabled.
- **The VM's clock is its own** (hours from the workstation's): read log times relative to each other.
- **`cliclick` loses its last events when it exits at once:** `vm.sh` ends each input with a short wait (`w:300`); a
  `cliclick` called by hand needs one too.
- **SwiftUI's icon buttons keep their accessibility label from System Events** (Settings, Accounts' − has "Sign
  Out…" only as its tooltip, `help`); `ui` shows the tooltip, and `forget.js` matches it.
- **SwiftUI's prominent buttons have no label System Events can read:** `ui` lists them as `Button "(no label)"` with
  their centre, to be clicked by coordinates.
- **A permission prompt on the VM's screen waits for an answer,** and the command that raised it waits with it.
  `shot` shows it, and `click` on its button answers it.
- **`screencapture` may stop working after days up** ("could not create image from display"): `sudo shutdown -r now`
  brings it back.
- **`vm.sh type` of an "e" opens the emoji Character Viewer** in a native text field (cliclick's typing; TextEdit
  too), and `combo cmd k` may do nothing. Type and press keys with modifiers through System Events instead:
  `$V sh 'osascript -e "tell application \"System Events\" to keystroke \"k\" using command down"'` (on the VM only;
  never `osascript` over SSH on the maintainer's Mac).
- **Typing an "f" into the people picker's field can send the window full screen,** after which `shot` shows stale
  frames. Paste rather than type: `printf %s "text" | ssh verso-mac-vm1 pbcopy` puts it on the session's clipboard
  (also a password, read from a file and never printed), then System Events' `keystroke "v" using command down`
  pastes it; `vm.sh combo cmd v` pastes nothing in Safari's sign-in page. Put something else on the clipboard after
  a password.
- **System Events sees no further than a list's cells:** a SwiftUI `List` row's label and its custom actions are not
  in `ui`'s tree. A small Swift tool on the VM reads them through `AXUIElementCopyAttributeValue` (the Command Line
  Tools have `swiftc`; the SSH session is trusted for accessibility).
- **A synthetic drag in a list may hang at the drop:** `drag` leaves the row under the pointer until the pointer
  moves again; a `move` a few points away ends it.
- **A drag from Finder needs cliclick's drag moves:** `drag` moves with `m:`, which Finder does not take as a drag.
  `dd:`, several `dm:` steps (a few points first, then larger), `du:`, all in one `$V sh "cliclick ..."` (in the
  screen's points, twice a shot's coordinates); a `screencapture` between the last `dm:` and `du:` shows the drop
  highlight while the file is held.
- **The clipboard for a paste check:** `osascript -e 'set the clipboard to (POSIX file "/Users/developer/f.png")'` puts
  a file as Finder's Copy does; `set the clipboard to (read (POSIX file "...") as «class PNGf»)` a picture with no file.
- **A context menu's item may miss a click** sent at once: `move` onto it first, then `click`.
- **The lab's sign-in page throttles:** after several Login Flow runs in a session, Nextcloud's page says "Too many
  failed login attempts ... Try again in 30 seconds" before anything was typed. Wait the 30 seconds, then type.
- **⌘Space opens Spotlight's first-run panel** on this VM, once; Escape does not close it, its Continue button does.
- **A video or sound file's first play asks for the microphone:** the VM's one audio device ("Apple Virtual Sound
  Device") records and plays, so starting playback raises the microphone prompt. Don't Allow; playback goes on.
- **`AVPlayerView`'s timeline takes no click:** a seek needs a drag from the knob (`dd:`, a few `dm:`, `du:` in one
  `cliclick`) while the controls show; move the pointer over the video first to bring them up.
- **QuickTime Player claims WebM** in Launch Services but cannot open it; the app leaves it out of Open With… for
  WebM, MKV and Ogg, so the VM lists "No Apps" there.
- **Voice processing will not start on the VM's sound device:** `AVAudioEngine` fails at its start (error -10875)
  once voice processing is on, so calls there run AEC3 (the log says `audio: trying again without voice processing`).
  The microphone records silence: start the app with `-testTone 1000` for a call whose microphone sends a tone (the
  browser peer then reports `frequencyHz` 1001), which also brings up "You are muted" when muted.
- **The first call asks for Local Network access** (and, the first time a call is started, the microphone): `click`
  Allow, or the call's media to LAN addresses fails with "No route to host" until it is answered.
- **A ring's banner goes after a few seconds** (the default banner style). Its actions are in Notification Center:
  `click` the clock, then `rclick` the notification for a menu with its actions, or read them with `osascript -e 'tell
  application "System Events" to tell process "NotificationCenter" to get description of actions of group 2 of
  group 1 of scroll area 1 of group 1 of group 1 of window 1'`. A ring not answered becomes a missed call after
  about 45 s.
- **A one-to-one conversation made through the API** has the other person only once a message is posted: before
  that the browser peer gets 404 for it.
- **The notification permission prompt's buttons** do not show in a screenshot when hovered. `allow-notifications`
  answers it; by hand, press them through System Events: `osascript -e 'tell application "System Events" to tell process "NotificationCenter" to perform
  (first action of group 2 of group 1 of scroll area 1 of group 1 of group 1 of window 1 whose description is
  "Allow")'` (the group's index is the prompt's place in the stack; `get description of actions of ...` lists them).
- **The VM has no camera:** start the app with `-testCamera YES` (`vm.sh start -- -testCamera YES`) for the colour
  bars; without it, the sheet before joining says the camera stopped. Its VideoToolbox runs on the host's media
  engine, so H.264 is encoded and decoded in hardware there, as on a Mac.
- **The incoming call panel's buttons take a plain `click`** (Decline and Answer with Video did, the panel not key
  and the app in the background); an earlier round saw a click missed, so if one does, `move` onto the button first,
  then `click`, as for a context menu's item. The panel sits at the top centre, over the conversation's call bar.
- **A call that rings the Mac without a browser peer:** a lab user joins the conversation
  (`POST .../room/<token>/participants/active`) and its call (`POST .../call/<token>`) with curl, then pulls the
  internal signaling (`GET .../signaling/<token>`) to keep the session. curl needs a cookie jar (`-c` and `-b`) for
  all of these: Talk ties the session to the PHP session's cookie, and without the jar the call's join answers 404.
- **A browser peer's large test camera lags behind:** a 1920x1080 camera over TURN on TCP, through the tunnel and the
  SSH forward, builds a queue, so its pictures (and a share started after) arrive minutes late, even after it left.
  Give peers `--camera 640x360@15`.
- **ScreenCaptureKit's picker** is the system's: Share Entire Screen at the top right of the screen shares the display;
  the menu bar's sharing item shows while it runs.
- **The Dock shows recent apps and no running dots,** so a tile does not say whether the app is in the Dock: `lsappinfo
  list` names its type, `Foreground` in the Dock, `UIElement` out of it (`.accessory`).
- **A restart with the app running** brings it back from loginwindow (Reopen windows when logging back in), with its
  windows, before any login item: quit the app first to check a launch by the login item helper.
- **⌘Q closes the windows for good** (System Settings' "Close windows when quitting an application" is on, the
  default); ⌥⌘Q keeps them for the next launch, and so does a kill.
- **A share extension registers only once its app runs,** and a build copied with `install-mac` replaces the last
  one's registration: `pluginkit -m -p com.apple.share-services` lists it, and `lsregister -f` on the app (in
  `/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/`) then
  `pluginkit -a` on its `.appex` registers it without starting the app. macOS lists a new share extension turned off:
  the share menu's Edit Extensions… (More… in a File > Share submenu) turns it on, and the choice is kept. An app
  whose share menu was open before keeps its old list until it is quit and opened again (TextEdit).
- **The menu bar's items are small in a shot:** `screencapture -x -R<x>,<y>,<w>,<h>` on the VM, in the screen's points
  (twice a shot's coordinates), gives them at full size; fetch the file with `scp`.
- **A tooltip shown by hovering stalls:** after the first, the next `move` onto another view shows nothing until a
  click somewhere neutral (the window's empty title bar) resets the hover.
- **A `List` row ignores a synthetic two-finger swipe** (scroll events from a CGEvent tool), while a message's swipe
  to reply takes it with a negative DX. Check a row's swipe actions through its `AXCell`'s custom actions instead
  (`AXPerformAction` with the action's name), and say in the doc that the gesture itself was not checked.
- **A call does not ring while its conversation is open** in the main window (the conversation's call bar shows it
  instead): open another conversation before starting the ring.
- **A CGEvent with the fn flag leaves fn held:** later keys come as fn keys (F-keys, Globe shortcuts) until a
  `flagsChanged` event with no flags is posted. Post one after any key event that set modifiers by hand.
- **Killing the app in a call leaves its session in the call on the server:** `notification-state` then answers 404
  and later rings stop at once as "answered elsewhere", until Talk drops the session. Leave with ⌘Q, which asks
  "Leave the call and quit?" and leaves cleanly.
- **Client Push needs the lab's name:** its websocket is `ws://ind-vox-nc-1.incus:8282/ws`, so the VM needs
  `127.0.0.1 ind-vox-nc-1.incus` in `/etc/hosts` (marked with a comment, removed at the end) and the reverse tunnel
  on 8282 as well as 8280. Port 8290 is the HPB lab's; do not take it.
- **The app's own sign-in is its own app password,** "Vox Nubis (macOS)" in `occ user:auth-tokens:list`, not one
  made for curl; revoke that one to check "signed out by the server" (`occ user:auth-tokens:delete <user> <id>`).
- **Full screen is Globe-F on macOS 27** (the View menu's Enter Full Screen shows it); ⌃⌘F does nothing. The
  window's AXFullScreen attribute (System Events) says whether it took.
- **`vm.sh combo` takes cliclick's modifier names,** `alt`, `cmd`, `ctrl`, `fn`, `shift`; `opt` fails.
- **Screenshots:** `vm.sh` writes its pictures to `~/.cache/vox-vmshot/`; delete them once read. Where a round changes
  how the app looks, keep a few that show the result in `/tmp/vox-mac-shots/` (named in order, `01-...png`) and list
  them in the report, so they can be looked at before the work is merged. Not every screenshot, and not for rounds
  that change no look.
- **`vm.sh reset` with two accounts:** `lab/mac-vm/forget.js` stops at "no Sign Out button in Settings, Accounts"
  when more than one account is signed in, and the app's Keychain items stay. Remove the other accounts in the app
  first (Settings, Accounts, Remove Account…), or delete the `dev.hviid.VoxNubis` Keychain items by hand
  (`security delete-generic-password`), until `forget.js` handles several accounts.

## Record

As in the `mac-dev` skill: a check that settles a claim changes the doc where the claim lives, and the run goes in
the commit message. A new setup step or trap of the VM goes here.
