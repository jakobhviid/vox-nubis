---
name: lab-desktop-vm
description: Use to check Vox Nubis on a real GNOME desktop - its window, sign-in in a browser, the keyring, notifications, a call's audio through PipeWire - or to take screenshots. Brings up a disposable Fedora 44 VM with a headless GNOME 50 session on the Incus lab host (lab/gnome-vm/), and covers putting Vox Nubis in, driving it, looking at it, and recording the result.
---

# The GNOME VM

Read AGENTS.md, "Testing on Erebus", first: its rules apply to everything here. Adapted from Verso's skill of the same
name; its traps were found there, on the same VM.

What you get: a Fedora 44 VM (`GNOME_VM`, default `ind-vox-gnome-1`) with GNOME Shell 50, Files, PipeWire and
WirePlumber, the portals, GNOME Keyring and GTK 4 with libadwaita, the user `tester` with linger, and nothing of
Vox Nubis's. The session is `session.sh [WxH]`, 1280x800 by default; input is `exp/input.sh`, synthetic clicks,
keys, drags and touchpad scrolls by coordinates.

**One VM per agent.** Vox Nubis is single-instance (a second launch activates the first), so two agents in one VM
stop each other's checks. Agents working in parallel each take a VM of their own (`GNOME_VM=ind-vox-gnome-2
lab/gnome-vm/up.sh`, then `session.sh` with the same `GNOME_VM`): it builds in about 140 s, and Erebus has room for
several at 8 GiB each. Sharing one VM through a lock was tried and cost more in waiting and mistakes than a VM costs.

**Other distributions:** `GNOME_DISTRO=ubuntu/26.04` (Ubuntu's own session, `ubuntu-desktop-minimal`, GNOME 50, with
its dock and AppIndicator) or `GNOME_DISTRO=archlinux` (GNOME 51, without AppIndicator) with a VM name of its own
(`GNOME_VM=ind-vox-ubuntu2604-1`, `ind-vox-arch-1`) build those instead; the rest is the same. They check the release
tarball as a user installs it (README.md, "Install"; the `lab-packaging-matrix` skill checks it without a desktop).
The pool's `ubuntu` and `arch` machines are these (`lab/pool.sh lease ubuntu|arch`): Ubuntu builds in about 7 minutes,
Arch in about 2. Ubuntu 26.04's image restarts once in its first seconds, which `up.sh` waits out (Incus says
STOPPED in between); `apt` and `pacman` get three tries, 30 s apart, for a slow mirror. `session.sh` closes the
"Screen Lock disabled" notice Arch's shell posts at its start without a display manager.

## The loop

```sh
lab/gnome-vm/up.sh && lab/gnome-vm/session.sh                     # warm: seconds; built: about two minutes
lab/gnome-vm/run-in-session.sh -d /opt/vox-nubis/vox-nubis        # -d: a GUI app, detached
lab/gnome-vm/shot.sh /tmp/vox-nubis.png                           # then look at it with the Read tool
lab/mcp/call.sh gnome get_state + screenshot                      # the app's MCP server (AGENTS.md, "Checking the apps through MCP")
lab/gnome-vm/down.sh                                              # when the VM is stale or its resources are wanted
```

**Warm VMs** (AGENTS.md, "Testing on Erebus"): `up.sh` restores a VM that has its `fresh` snapshot, taken once it
was built and stopped, so each check starts clean; without one, or with `--fresh`, it builds the VM and takes the
snapshot. Each start renews `user.expires` and deletes the project's expired `ind-` instances (`lab/warm.sh`). Run
`up.sh` before every check, not only the first. Helpers (`exp/` at `/opt/exp`, `in-session`) are pushed on every
start.

`run-in-session.sh` runs as `tester` with the session's bus and Wayland display; single-quote `~` and `$HOME` so they
expand inside the VM.

## Putting Vox Nubis in

Build the release binary in the toolbox, then `deploy.sh` puts it in `/opt/vox-nubis` and gives tester the launcher
entry (with its `Exec` pointing there) and the app icon, as an install would. GNOME needs the entry for the app's
notifications and its name in the screen share dialog. The VM has GTK 4 and libadwaita, so the binary alone runs.

```sh
toolbox run -c vox-nubis cargo build --release -p vox-nubis
GNOME_VM=ind-vox-gnome-1 lab/gnome-vm/deploy.sh        # or deploy.sh <binary>, from another target folder
lab/gnome-vm/run-in-session.sh -d /opt/vox-nubis/vox-nubis
```

- **The layout is the release tarball's:** the program in `/opt/vox-nubis/libexec/vox-nubis` (with
  `/opt/vox-nubis/vox-nubis` a link to it) and the app's own icons in `/opt/vox-nubis/share/vox-nubis/icons`, where
  the program looks for the top bar icon's drawings (unread, call, ringing). A build put there alone shows the plain
  icon whatever happens.
- **The search provider:** `deploy.sh` also puts the provider's file in `/usr/local/share/gnome-shell/search-providers`
  (GNOME reads system folders only) and its D-Bus service in tester's `~/.local/share/dbus-1/services` (`Exec` pointing
  here), then makes the bus and the shell read them again. A search started by the bus runs with the user manager's
  environment: give it `VOX_NUBIS_CREDENTIAL_FILE` with `systemctl --user set-environment` (a path, no secret), and
  `unset-environment` it afterwards.
- **A missing library:** `ldd /opt/vox-nubis/libexec/vox-nubis | grep 'not found'` in the VM.
- **Pushing over a running program** fails with "text file busy": stop it first, by its PID
  (`ps -u tester -o pid,args | grep vox-nubis`, then `kill <pid>`), as another agent's build may run there too.

## Putting the Flatpak in

The bundle (WORKFLOWS.md, "The Flatpak") installs for tester once the VM has flatpak and the GNOME runtime:

```sh
"$EREBUS_DIR/bin/incus" exec --project lab "$GNOME_VM" -- sh -c 'dnf -y install flatpak &&
  flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo &&
  flatpak install -y --noninteractive flathub org.gnome.Platform//51' </dev/null
"$EREBUS_DIR/bin/incus" file push --project lab vox-nubis-x86_64.flatpak "$GNOME_VM/home/tester/" </dev/null
lab/gnome-vm/run-in-session.sh flatpak install --user -y --noninteractive '~/vox-nubis-x86_64.flatpak'
lab/gnome-vm/run-in-session.sh -d flatpak run dev.hviid.VoxNubis
lab/gnome-vm/run-in-session.sh flatpak kill dev.hviid.VoxNubis     # never pkill: another build is vox-nubis too
```

**An update of the Flatpak, for its restart** (SPEC.md, "A new version installed"): a newer bundle is the same files
under a new commit, made in the VM (`dnf -y install ostree`): `ostree --repo=repo init --mode=archive`, `flatpak
build-import-bundle repo v1.flatpak`, then for each newer one `flatpak build-commit-from --force
--src-ref=app/dev.hviid.VoxNubis/x86_64/master repo app/dev.hviid.VoxNubis/x86_64/master` and `flatpak build-bundle
repo v2.flatpak dev.hviid.VoxNubis --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo`; `flatpak install
--user` of it over the running app is the update. The portal looks every 30 minutes: a drop-in for tester's
`flatpak-portal.service` (`ExecStart=` emptied, then `ExecStart=/usr/libexec/flatpak-portal --poll-timeout=20
--verbose`, `systemctl --user daemon-reload` and `stop flatpak-portal`) makes it 20 seconds and logs each look. `flatpak
ps --columns=pid,application,commit` says which commit runs; the app's lines after a restart are in the journal under
`flatpak-portal`, as the portal started it.

Start the portals and unlock the keyring first (Traps): the Flatpak keeps its credential through the Secret portal,
which needs GNOME Keyring unlocked. It starts at the sign-in page (its folders are its own); sign in with the browser
(Traps, "There is no browser") at `http://ind-vox-nc-1.incus:8280`, as a lab user other than the one the contract
tests use. A Flatpak signed in that way has its own app password, so its Sign Out revokes only that one.

## Driving GNOME

`exp/input.sh` runs as root in the VM (`"$EREBUS_DIR/bin/incus" exec --project lab ind-vox-gnome-1 --
/opt/exp/input.sh key Return`), not through `run-in-session.sh`, and reaches the session by itself. It has `click`,
`rclick`, `move` (the pointer only, for hover), `drag`, `type`, `key`, `combo` (a modifier held around a key: `combo Control_L v`), `repeat`, `down` and
`up` (a key held until let go, for push to talk: `down space`, a screenshot, `up space`), `scroll` and `swipe`; its
header says each one's arguments. It often drops
the first event it sends, so check typed text on a screenshot. `exp/windows.sh` lists the windows as
`<wm_class>|<title>`.

## Audio for calls

PipeWire runs in tester's user manager. A call needs a microphone and speakers, which a VM has not. The quick way is
the environment (`VOX_NUBIS_MICROPHONE`, `VOX_NUBIS_SPEAKER`, SPEC.md), which skips the devices. To go through the
devices (the sound server, a Flatpak's sandbox), make them, in the session:

```sh
pactl load-module module-null-sink sink_name=mic_feed
pactl load-module module-remap-source master=mic_feed.monitor source_name=lab_mic   # the microphone
pactl load-module module-null-sink sink_name=lab_speakers                           # the speakers
pactl set-default-source lab_mic; pactl set-default-sink lab_speakers
lab/gnome-vm/run-in-session.sh -d gst-launch-1.0 -q audiotestsrc freq=440 volume=0.3 is-live=true ! pulsesink device=mic_feed
```

`exp/devices.sh` does the same, in the session (`/opt/exp/devices.sh setup`, `tone [HZ]`), and also gives a camera
(`camera`, a test picture through PipeWire, as a webcam would be; `camera mjpeg`, one that offers MJPEG alone at
720p, as a webcam with no raw format does) and says the tone the app plays (`heard [SECONDS]`:
the frequency on `lab_speakers`, for a call's audio from the other side). Start `tone` and `camera` with
`run-in-session.sh -d`. The first null sink becomes the default sink, which would loop the call into the microphone: set
the defaults after making both. `pactl list source-outputs` and `sink-inputs` show the app's streams; `parec -d
lab_speakers.monitor` records what it plays. The `peer` example (WORKFLOWS.md) runs in the VM as the other participant:
build it in the toolbox (Fedora 44, as the VM), push it, and give it `VOX_SERVER=http://ind-vox-nc-1.incus:8280`; on one
machine the two connect over their host candidates, without TURN.

## Traps

- **Never Sign Out in the VM while it uses the lab's shared app password:** Vox Nubis's Sign Out deletes the app
  password on the server, and every contract test using that user then gets 401. To try the sign-in page, back up
  `~/.config/vox-nubis` and sign in with a fresh app password (`core/getapppassword` with the user's password), or
  make a new shared one afterwards and update `.env.local`.

- **A second Vox Nubis beside another agent's** (the VM is shared): a second start only activates the running one
  (GApplication is single-instance on the session bus). Run it with a bus that does not exist and folders of its own:
  `env DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/none XDG_CONFIG_HOME=... XDG_CACHE_HOME=... XDG_DATA_HOME=...
  VOX_NUBIS_CREDENTIAL_FILE=...` with a copy of `~/.config/vox-nubis`; its window's class is `vox-nubis`, not the app
  id, and it has no D-Bus actions, so drive it by keys and clicks. The other agent's `pkill -x vox-nubis` stops it
  too, and input goes to whichever window has the focus: check both before typing.

- **`run-in-session.sh -d` writes the whole command line to the journal:** it starts the app through `systemd-run`,
  which logs the command with its environment's values in the user's journal. Never pass a password in the
  environment there (`VOX_NUBIS_APP_PASSWORD`): use `VOX_NUBIS_CREDENTIAL_FILE` with a file made beforehand, and do not
  print the journal of a run that had one.
- **Fedora cloud VMs hang after their first kernel update** unless the boot entry is fixed. The image has no
  `grubby`, so `up.sh` fixes `/etc/kernel/cmdline` with `sed`.
- **`incus file push` takes `<instance>/<path>`,** with `--project lab` as a flag.
- **The user manager's environment must be set,** because D-Bus-activated apps inherit it: the session scripts set
  `WAYLAND_DISPLAY`, `XDG_SESSION_TYPE`, `XDG_CURRENT_DESKTOP` and `XDG_SESSION_CLASS=user`.
- **Nothing a login starts runs** (no display manager, no PAM): no keyring unlocked at login, no XDG autostart. Unlock
  the keyring by hand when a check needs it: `printf <password> | gnome-keyring-daemon --replace --unlock
  --components=secrets`, in the session.
- **GNOME's Eval** (`exp/input.sh`) has no `Clutter` global (use `imports.gi`), and drops clicks unless they use
  `Clutter.CURRENT_TIME`, one Eval per event, with hot corners off.
- **A key combination by Eval** takes one Eval per press and per release, and each Eval is slow enough for the key to
  repeat: turn repeat off first (`gsettings set org.gnome.desktop.peripherals.keyboard repeat false` in the session).
- **Hovers need real pointer motion:** a tooltip shows only after the pointer moves there. `click` moves it before it
  clicks.
- **There is no browser:** to see the address something opens (the sign-in page), make a `.desktop` entry whose
  `Exec` appends `%u` to a file, and `gio mime x-scheme-handler/http <entry>.desktop` (and `https`). For a whole
  Login Flow, install one (`dnf install firefox`) and make it the default (`gio mime x-scheme-handler/http
  org.mozilla.firefox.desktop`, and `https`); type the user and password with `input.sh` (its first event may be
  dropped: check the user's name on a screenshot before typing the password, as a wrong one slows the lab server for
  everyone, lab-nextcloud-server's Traps).
- **A Flatpak beside another build of Vox Nubis** in the same session only activates that one: both are
  `dev.hviid.VoxNubis` on the session bus, and a sandbox's app ID cannot be changed with the environment. Where
  another agent runs its build in `ind-vox-gnome-1`, check the Flatpak in a VM of its own (`GNOME_VM=ind-vox-gnome-flatpak
  lab/gnome-vm/up.sh`, then `session.sh` with the same `GNOME_VM`).
- **Notifications:** GNOME drops a notification whose `desktop-entry` hint names an app it did not come from, and
  shows no banner for the app that has focus; its message list (click the clock) shows what arrived. A build sends
  none at all until the session has `dev.hviid.VoxNubis.desktop` (in `~tester/.local/share/applications`, owned by
  tester): GNOME looks the app up by its ID. `deploy.sh` puts it there.
- **The top bar icon needs the AppIndicator extension,** which the VM lacks: `dnf -y install
  gnome-shell-extension-appindicator` as root, then in the session `gsettings set org.gnome.shell enabled-extensions
  "['appindicatorsupport@rgcjonas.gmail.com']"`, and `session.sh` again (the shell loads a newly installed
  extension only when it starts; stop the app first, as the restart takes its display). Its log lines (`journalctl
  --user | grep appindicator`) say when it cannot find an item's icon. The `fresh` snapshot does not have it.
- **A group conversation notifies only on mentions** (Talk's default for a group room), so a test message there needs
  `@user` to show a notification; a one-to-one conversation notifies on every message.
- **The lab camera through PipeWire stalls after the camera is turned off and on in a call:** a dozen or so frames
  reach the others, then none (`pw-top` shows its node and the app's without a driver). Its first start in a call
  works. For a call that turns the camera off and on, send a picture with `VOX_NUBIS_CAMERA="videotestsrc
  is-live=true pattern=smpte"`.
- **The lab camera dies with a consumer it cannot serve:** a `pipewiresink mode=provide` gets the consumer's
  negotiation error too ("no more input formats") and exits, so `devices.sh camera mjpeg` is gone after something
  asks it for raw pictures (`gst-launch-1.0 pipewiresrc ! videoconvert`, an old build). A real camera's node stays.
  Start it again before the next check. A provider started twice gives two cameras of one name.
- **GNOME 51 has no `Clutter.get_default_backend`:** `exp/input.sh` takes the backend from the stage's context
  there.
- **`session.sh` turns animations off,** which hides bugs that live in a dialog's closing animation (an `AdwDialog`
  keeps its parent while it animates out, so code that asks "is it showing?" then sees yes). For a dialog that closes
  and opens again, turn them on: `run-in-session.sh gsettings set org.gnome.desktop.interface enable-animations
  true` (the next `session.sh` turns them off again).
- **The GlobalShortcuts portal asks in GNOME's own dialog** ("Add Keyboard Shortcuts", GNOME 48 and later) the first
  time an app binds a shortcut: click its row, press the key (Allow Inhibit first if it asks), Set, then Add. GNOME
  remembers the choice per app, so the next bind has no dialog; the portal's version is in `busctl --user
  get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.GlobalShortcuts
  version`.
- **A tray menu's item raises a window on GNOME only with the item's activation token:** the AppIndicator extension
  (64 in the VM) calls `ProvideXdgActivationToken` before each menu item's click, and Vox Nubis raises the window with
  it; without one, `present()` gets "'…' is ready". To raise a window for a test without the menu, use the shell's
  Eval: `w.activate(global.get_current_time())` on the window found by its title.
- **`exp/input.sh combo` holds one modifier:** for Ctrl+Shift+K send `combo Control_L K` (the capital takes Shift).
- **A banner GNOME is showing stays up** without pointer activity, and a newer notification waits behind it, even an
  urgent one: open the message list (click the clock) to see what arrived.
- **`pkill -f <name>` inside `in-session sh -c`** kills its own shell, whose command line holds the name; match the
  process name instead: `pkill -x vox-nubis`.
- **`run-in-session.sh` without `-d` lacks the user manager's environment,** so `xdg-open` there does not know the
  desktop. Open links as an app of the session would: `run-in-session.sh -d xdg-open <link>`.
- **A dialog opened from a menu may show late,** and a picture taken at once misses it. Activate the window's action
  instead: `gdbus call --session --dest dev.hviid.VoxNubis --object-path /dev/hviid/VoxNubis --method
  org.gtk.Actions.Activate about '[]' '{}'`.
- **The VM runs under `LANG=C.UTF-8`,** where gettext's rules ignore `LANGUAGE`. To see another language, install its
  langpack (`glibc-langpack-da`) and start the app with `LANG=da_DK.UTF-8`. The image installs only English
  catalogs (`%_install_langs en_US` in `/etc/rpm/macros.image-language-conf`), so GTK's and libadwaita's own texts stay
  English until the language is added there and `gtk4 libadwaita glib2` are reinstalled.
- **The portals are bound to `graphical-session.target`,** which nothing starts in a session without a login (and
  which refuses a manual start): `session.sh` starts `lab-session.target`, which binds it, and then the portals. A
  window started before them keeps its style.
- **The overview's search by Eval:** `Main.overview.searchEntry.set_text('...')` right after `Main.overview.show()`
  starts no search (an empty overview, not even "No results"); give the entry the focus first, in the same Eval:
  `Main.overview.searchEntry.grab_key_focus(); Main.overview.searchEntry.set_text('')`, then set the words. Typing with
  `input.sh type` there drops and doubles letters. A result's row is clicked with `input.sh click`.
- **Harmless noise:** "Error registering session with GDM".
- **Install flatpak before the shell starts, or run `session.sh` again after:** the shell reads `XDG_DATA_DIRS` as it
  starts, and without Flatpak's exports in it a Flatpak's notifications are named by its app ID and its icons are
  missing.
- **GNOME 50's Background portal gives the leave without asking,** so there is no dialog to see. Refuse it with
  `flatpak permission-set background background dev.hviid.VoxNubis no` (and `yes` to give it back), then start the
  app again; `flatpak permission-show dev.hviid.VoxNubis` shows it.
- **A camera for the Camera portal:** a `pipewiresink mode=provide` with `media.class=Video/Source` and
  `media.role=Camera` in its `stream-properties` is one (a `videotestsrc is-live=true` before it); start it from a
  script with `run-in-session.sh -d`, as the quoting does not survive the command line. `wpctl status` lists it under
  Video, Sources. GNOME asks for the camera once per app; `flatpak permission-remove devices camera
  dev.hviid.VoxNubis` forgets the answer (`permission-reset` forgets the Background portal's too).
- **Drags from Firefox carry no data in the VM:** the drag starts and the target is offered the types, but reading
  them gets nothing (Files makes an empty "Dropped Text.txt"). Epiphany's drags work: use it for links and pictures
  from a browser (`dnf install epiphany`), on a page served from the VM (`python3 -m http.server`). Firefox's long
  press also opens its link preview, which `browser.ml.linkPreview.enabled` false in `user.js` turns off.
- **A lab server of one's own** for what the shared ones lack (federation, SIP dial-out, push or the HPB behind TLS
  on another host): `NC_INSTANCE=ind-vox-nc-<name> NC_PORT=<free port> lab/nextcloud-server/up.sh --hpb`, then
  `seed.sh --hpb` with the same environment (a few minutes), and `down.sh --hpb` after. Its signaling server takes
  only the backend `http://127.0.0.1:<port>`, so in the VM forward that port to the instance (`socat`) and sign in
  there.
- **A drag left half done** (the pointer released where nothing took it) keeps the target's highlight and eats the
  next drag: press Escape first.
- **Orca's debug log (`orca --debug-file`) is written through a buffer Orca never flushes** (`orca/debug.py`), so its
  last few kilobytes show only once more is logged, which looks like Orca having stopped. Flush it before reading,
  as root in the VM: `gdb -p <orca's pid> -batch -ex "call (int)PyGILState_Ensure()" -ex "call
  (int)PyRun_SimpleString(\"import orca.debug as d; d.debugFile and d.debugFile.flush()\")" -ex "call (void)PyGILState_Release(\$1)"`.
  Its `SPEECH OUTPUT:` lines are what it said.
- **`orca --replace` kills the running Orca with SIGKILL,** and GNOME Shell 50 crashed with it once (a segfault in
  libmutter), taking the apps; `session.sh` brings the shell back. Once Orca's speech connection is broken, SIGTERM
  does not end it either: stop it by its PID with SIGKILL and start the new one without `--replace`.

## Screenshots

Take the whole session with `shot.sh` and cut the window out with `lab/crop-png.py` at a fixed box, so a retaken
picture keeps its size. Put the window in place first with the shell's Eval (`gdbus call --session --dest
org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval
"global.display.focus_window.move_resize_frame(false, x, y, width, height)"`). Every name, avatar and message in a
picture is lab data, never a real account's.

**Check an action where it happens.** After clicking something that changes what the window shows (a reaction, a
send, an edit, a pin, a switch), take the screenshot at once, in the same view: never after opening the conversation
again or restarting the app, which shows the server's state and hides a view that did not follow. Then look again
once the server's own update has had time to come (about 40 seconds), to see it did not undo the change, and try the
reverse (take the reaction back, unpin). A picked reaction that showed only after reopening the conversation went
out in a beta because its check looked after a reload.

## Recording the result

A check's outcome goes where its claim lives: a design reason in ARCHITECTURE.md, observable behaviour in SPEC.md,
a quirk in the code comment that handles it, as the fact it shows, not the run that showed it (AGENTS.md, "The docs
are not a log"): the run goes in the commit message. Logs and screenshots of a run stay out of git. New Incus traps
go to the Erebus repository's `docs/traps.md`, and new lab traps into this skill.
