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

## The loop

```sh
lab/gnome-vm/up.sh && lab/gnome-vm/session.sh                     # warm: seconds; built: about two minutes
lab/gnome-vm/run-in-session.sh -d /opt/vox-nubis/vox-nubis        # -d: a GUI app, detached
lab/gnome-vm/shot.sh /tmp/vox-nubis.png                           # then look at it with the Read tool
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

Until packaging exists (ROADMAP.md, "First release"): build the release binary in the toolbox, push it, and run it.
The VM has GTK 4 and libadwaita, so the binary alone runs.

```sh
toolbox run -c vox-nubis cargo build --release -p vox-nubis
"$EREBUS_DIR/bin/incus" exec --project lab ind-vox-gnome-1 -- mkdir -p /opt/vox-nubis </dev/null
"$EREBUS_DIR/bin/incus" file push --project lab target/release/vox-nubis \
  ind-vox-gnome-1/opt/vox-nubis/vox-nubis --mode 0755 </dev/null
lab/gnome-vm/run-in-session.sh -d /opt/vox-nubis/vox-nubis
```

- **A missing library:** `ldd /opt/vox-nubis/vox-nubis | grep 'not found'` in the VM.
- **Pushing over a running program** fails with "text file busy": `pkill -x vox-nubis` first.

## Driving GNOME

`exp/input.sh` runs as root in the VM (`"$EREBUS_DIR/bin/incus" exec --project lab ind-vox-gnome-1 --
/opt/exp/input.sh key Return`), not through `run-in-session.sh`, and reaches the session by itself. It has `click`,
`rclick`, `drag`, `type`, `key`, `repeat`, `scroll` and `swipe`; its header says each one's arguments. It often drops
the first event it sends, so check typed text on a screenshot. `exp/windows.sh` lists the windows as
`<wm_class>|<title>`.

## Audio for calls

PipeWire runs in tester's user manager. A call needs a microphone and speakers, which a VM has not: make a null sink
and a virtual source in the session (`pw-cli` or `pactl load-module module-null-sink`), and play a known sound into
the source to check what the other side hears. This is not built into the scripts yet; write what works here when
calls start (ROADMAP.md, M4).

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
  `Exec` appends `%u` to a file, and `gio mime x-scheme-handler/http <entry>.desktop` (and `https`).
- **Notifications:** GNOME drops a notification whose `desktop-entry` hint names an app it did not come from, and
  shows no banner for the app that has focus; its message list (click the clock) shows what arrived.
- **`pkill -f <name>` inside `in-session sh -c`** kills its own shell, whose command line holds the name; match the
  process name instead: `pkill -x vox-nubis`.
- **`run-in-session.sh` without `-d` lacks the user manager's environment,** so `xdg-open` there does not know the
  desktop. Open links as an app of the session would: `run-in-session.sh -d xdg-open <link>`.
- **A dialog opened from a menu may show late,** and a picture taken at once misses it. Activate the window's action
  instead: `gdbus call --session --dest dev.hviid.VoxNubis --object-path /dev/hviid/VoxNubis --method
  org.gtk.Actions.Activate about '[]' '{}'`.
- **The VM runs under `LANG=C.UTF-8`,** where gettext's rules ignore `LANGUAGE`. To see another language, install its
  langpack (`glibc-langpack-da`) and start the app with `LANG=da_DK.UTF-8`.
- **The light and dark style need the portal,** which does not start there: start it by hand in the session,
  `run-in-session.sh -d /usr/libexec/xdg-desktop-portal-gnome` then `run-in-session.sh -d
  /usr/libexec/xdg-desktop-portal --replace`, before the app; a window started earlier keeps its style.
- **Harmless noise:** "Error registering session with GDM", and `xdg-desktop-portal` failing because
  `graphical-session.target` is inactive.

## Screenshots

Take the whole session with `shot.sh` and cut the window out with `lab/crop-png.py` at a fixed box, so a retaken
picture keeps its size. Put the window in place first with the shell's Eval (`gdbus call --session --dest
org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval
"global.display.focus_window.move_resize_frame(false, x, y, width, height)"`). Every name, avatar and message in a
picture is lab data, never a real account's.

## Recording the result

A check's outcome goes where its claim lives: a design reason in ARCHITECTURE.md, observable behaviour in SPEC.md,
a quirk in the code comment that handles it, as the fact it shows, not the run that showed it (AGENTS.md, "The docs
are not a log"): the run goes in the commit message. Logs and screenshots of a run stay out of git. New Incus traps
go to the Erebus repository's `docs/traps.md`, and new lab traps into this skill.
