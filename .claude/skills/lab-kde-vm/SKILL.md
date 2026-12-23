---
name: lab-kde-vm
description: Use to check Vox Nubis on KDE Plasma - notifications and their buttons, the ringtone, the system tray icon, running in the background, start at login, the style, file choosers and Dolphin, the clock format - from the Homebrew cask or the Flatpak, or to take screenshots of it there. Brings up a disposable Fedora Kinoite VM with a headless Plasma 6 session on the Incus lab host (lab/kde-vm/), and covers putting Vox Nubis in, driving it, looking at it, and recording the result.
---

# The KDE VM

Read AGENTS.md, "Testing on Erebus", first: its rules apply to everything here. The GNOME VM's skill
(`lab-desktop-vm`) has the parts that are the same on both desktops (audio for calls, the camera stand-in, the
browser peer, checking an action where it happens, recording the result); this one has what differs. Adapted from
Verso's `lab/bazzite-vm/` and Immich Mount's `lab/plasma-vm/`.

What you get: Fedora Kinoite (`KDE_VM`, default `ind-vox-kde-1`), the published bootc image (`UPSTREAM` in
`common.sh`) as it is, plus the Incus agent and the Wayland bindings `input.py` needs; Plasma 6 (KWin, plasmashell,
its notification server, its system tray), Dolphin, Spectacle, the portals with KDE's backend, KWallet's Secret
Service, PipeWire. The user `tester` (home `/var/home/tester`) has linger, Homebrew (`/var/home/linuxbrew/.linuxbrew`,
installed as a Kinoite user installs it) and Flathub with `org.gnome.Platform//51`. Nothing of Vox Nubis. `up.sh`
prints the versions the base was built from (`user.kinoite.*` on the `ind-vox-kde-base` volume).

**One VM per agent,** as with GNOME: Vox Nubis is single-instance on the session bus.

## The loop

```sh
export EREBUS_DIR=~/developer/Private/erebus        # from a worktree: common.sh's default is relative to the checkout
lab/kde-vm/up.sh && lab/kde-vm/session.sh           # warm: about 30 s; built from the base: about 90 s
lab/kde-vm/run-in-session.sh -d /home/linuxbrew/.linuxbrew/bin/vox-nubis
lab/kde-vm/shot.sh /tmp/plasma.png                  # then look at it with the Read tool; crop with lab/crop-png.py
lab/kde-vm/down.sh                                  # the VM and its disk; never the base
```

- `up.sh` restores the `fresh` volume snapshot when there is one (`--fresh` copies the base again), renews
  `user.expires`, deletes the project's expired `ind-` instances, and pushes `in-session`, `input.py` and `act.py`
  to `/usr/local/bin` (which is `/var/usrlocal` on Kinoite, writable).
- `session.sh [WxH]` (1440x900 by default) starts `kwin_wayland --virtual` with plasmashell in it as the unit
  `plasma-headless` of tester's user manager, sets the user manager's environment as a Plasma login does
  (`XDG_CURRENT_DESKTOP=KDE`), starts `lab-session.target` (binding `graphical-session.target`) and the portals. Run
  it again to restart the session.
- `build-image.sh` builds the base (about 7 minutes, on a disposable Fedora VM that runs `bootc install`); only for
  a newer Kinoite. Then `up.sh --fresh`.

## Putting Vox Nubis in

**The Homebrew cask,** as a Kinoite user would: `run-in-session.sh bash -ic 'brew install --cask
jakobhviid/tap/vox-nubis@beta'` (`-i`: Homebrew's PATH is in `~/.bashrc`).

**A build of the tree** as a cask, to check what a user would get from the next release: make the tarball in the
toolbox (`VOX_NUBIS_TARGET_ROOT=$PWD/target/release-cache VOX_NUBIS_VERSION=0.1.0-lab.1
linux/packaging/vox-nubis-tarball.sh target/dist/lab`), push it to `/var/home/tester/`, and install a copy of the
tap's cask whose `url` is `file:///var/home/tester/vox-nubis-x86_64.tar.gz`, with its own name and `sha256`, from a
local tap: `/var/home/linuxbrew/.linuxbrew/Homebrew/Library/Taps/lab/homebrew-local/Casks/vox-nubis-lab.rb` (made by
tester; `conflicts_with cask: "vox-nubis@beta"`), then `brew install --cask lab/local/vox-nubis-lab`. Uninstall the
beta first: both install the same desktop entry.

**The Flatpak:** push the bundle (WORKFLOWS.md, "The Flatpak") and `run-in-session.sh flatpak install --user -y
--noninteractive '~/vox-nubis-x86_64.flatpak'`, then `run-in-session.sh -d flatpak run dev.hviid.VoxNubis`. The
runtime is in the `fresh` snapshot. Stop it with `flatpak kill dev.hviid.VoxNubis`.

**Signing in without a browser:** make `~/.lab-signin.env` (mode 0600, `VOX_NUBIS_SERVER`, `VOX_NUBIS_LOGIN`,
`VOX_NUBIS_APP_PASSWORD` of a lab user from `lab/nextcloud-server/.env.local`), and start the app once in the
foreground, not with `-d`: `run-in-session.sh sh -c '. ~/.lab-signin.env; export VOX_NUBIS_SERVER VOX_NUBIS_LOGIN
VOX_NUBIS_APP_PASSWORD; VOX_NUBIS_CREDENTIAL_FILE=$HOME/.vox-credential timeout 20 <vox-nubis>'`. It keeps the
credential in that file; then `run-in-session.sh systemctl --user set-environment
VOX_NUBIS_CREDENTIAL_FILE=/var/home/tester/.vox-credential`, and later starts (`-d`, autostart) find it. The Flatpak
signs in the same way (`flatpak run` passes the three variables into the sandbox; run it in the background of that
`sh -c` with `timeout 45`, as KWallet's first dialog has to be answered meanwhile), and keeps its credential through
the Secret portal in KWallet (Traps).

## Driving Plasma

- **`input.py`** (run with `run-in-session.sh input.py ...`): clicks, right clicks, drags, the wheel, keys and key
  combinations through KWin's fake input, by screen coordinates; its docstring lists them. `combo Super Left` and
  `combo Super Right` tile the focused window, which puts the app and Dolphin side by side for drags.
- **`act.py`**: the accessibility tree of an app by its name (`act.py apps`, `act.py tree vox-nubis`), and clicks on
  what it finds; GTK apps are in it as Qt ones are.
- **The tray icon** is in the panel's right end, left of the volume icon (about 1196,872 at 1440x900): a right click
  opens its menu. Plasma's own popups (the tray's menus, notifications) are not in the accessibility tree; read them
  on a screenshot.
- **The style:** `run-in-session.sh plasma-apply-colorscheme BreezeDark` (or `BreezeLight`); the portal's
  `color-scheme` follows, and the app with it.
- **Notifications as they go over the bus:** `run-in-session.sh -d sh -c 'dbus-monitor
  "interface=org.freedesktop.Notifications" > /tmp/notify-monitor.txt'`, then read the file. It shows each `Notify`
  (app name, icon, actions, hints: `urgency`, `desktop-entry`, `image-path`), `ActionInvoked`, `ActivationToken` and
  `CloseNotification`. Stop it with `pkill -x dbus-monitor`.
- **What plays:** `run-in-session.sh pactl list sink-inputs`; the files a process has open are in `/proc/<pid>/fd`.
- **A call that rings:** the browser peer (`lab/nextcloud-server/browser-peer.sh`, its skill) as another lab user,
  in a one-to-one with the user the app signed in as. Stop every peer you start. A new one-to-one lists the other
  user as a participant only after its first message: send one first.

## Traps

- **`incus stop` hangs on Kinoite:** Incus presses the power button, which SDDM and Plasma's power management keep for
  themselves. `up.sh` and `down.sh` power the guest off from inside (`systemctl poweroff`); do the same by hand.
- **`EREBUS_DIR` from a worktree:** `common.sh` defaults to `../../../erebus` from the script, which is right for the
  main checkout only. Export it.
- **`run-in-session.sh -d` logs the whole command line** (it goes through `systemd-run`): never an app password in
  its environment. Sign in as above, with the credential file.
- **`gtk-launch` does nothing** in the headless session: start the binary (Homebrew's `bin/vox-nubis` or the
  Caskroom's) with `-d`.
- **Plasma's clock and GNOME's `clock-format` disagree by locale:** the VM runs under `LANG=en_US.UTF-8` in the user
  manager, where Plasma's clock is 12-hour and GSettings' translated default of `clock-format` is `12h`;
  `run-in-session.sh` without `-d` has `LANG=C.UTF-8`, where that default is `24h`. To see a 24-hour Plasma, set
  `LC_TIME=en_DK.UTF-8` (or `da_DK.UTF-8`) in the user manager's environment and run `session.sh` again. Or set the
  clock's own choice, which the app (outside the Flatpak) follows at once: right click the clock, Configure Digital
  Clock, Time display (`use24hFormat` in `~/.config/plasma-org.kde.plasma.desktop-appletsrc`: 0 12-hour, 1 the
  region's, 2 24-hour).
- **The tray icon follows a style switch** only through KDE's `current-color-scheme` stylesheet in its SVG (DESIGN.md,
  "The icon"); a fixed fill stays as drawn. Plasma prefers an icon theme's copy of the name over the item's
  `IconThemePath`, so with the Flatpak installed its exported icons
  (`~/.local/share/flatpak/exports/share/icons/hicolor/symbolic/apps/dev.hviid.VoxNubis-*`) stand in for a cask's:
  to check a newer cask's icons beside an older Flatpak, move those aside and back after.
- **The credential file's variable reaches a Flatpak too:** `flatpak run` passes the user manager's environment
  into the sandbox, where `/var/home/tester/.vox-credential` cannot be read, so a Flatpak started with `-d` shows the
  sign-in page. `run-in-session.sh systemctl --user unset-environment VOX_NUBIS_CREDENTIAL_FILE` before the Flatpak,
  and set it again for the cask.
- **KWallet asks to make a wallet** the first time the Flatpak keeps its credential (no login made one): pick
  Blowfish, Finish, and give it a password twice (`input.py type`, `Tab`, `type`, then OK). The Secret portal waits
  for it. After each `session.sh` the wallet is locked again (no PAM unlocks it) and its password prompt opens
  behind the app's window, which stays on "Connecting": click the KDE Wallet button in the task manager and type the
  password it was made with. A wallet whose password is lost: move
  `~/.local/share/kwalletd/` and the Flatpak's `~/.var/app/dev.hviid.VoxNubis/data/keyrings/` aside, and sign in
  again.
- **Start at Login in the Flatpak** writes `~/.config/autostart/dev.hviid.VoxNubis.desktop` through the Background
  portal. No login runs it in the lab; `run-in-session.sh systemctl --user daemon-reload` and `run-in-session.sh
  systemctl --user start app-dev.hviid.VoxNubis@autostart.service` do as a login would (systemd's
  xdg-autostart-generator).
- **The Flatpak's notifications do not pass `org.freedesktop.Notifications`,** but a ringing call's: Plasma's portal
  backend (`plasmanotify`) is plasmashell itself, so watch `interface=org.freedesktop.impl.portal.Notification` for
  the rest. Their popups hide after a few seconds: take the screenshot at once, or open the history (the bell in
  the tray). A ringing call's goes to `org.freedesktop.Notifications` as critical and stays.
- **No sound device but PipeWire's `auto_null`:** the VM has none, and once the app's ring hung its window as it
  stopped (ROADMAP.md, KDE Plasma). Make the lab's null sinks first: push `lab/gnome-vm/exp/devices.sh` to
  `/var/home/tester/` and run it with `setup` in the session (`devices.sh camera`, detached, gives a camera for the
  Camera portal). `up.sh` restores the `fresh` snapshot, which drops them and everything else put in since.
- **The portals cannot name an app started with `run-in-session.sh -d`** (its unit is `run-*.service`, not
  `app-<id>@*.service`): the ScreenCast dialog then asks for "an unidentifiable application". Start it from the
  launcher as a person would (click the launcher at 34,869, `input.py type vox`, `input.py key Return`): Plasma runs it
  as `app-dev.hviid.VoxNubis@*.service`, and the dialog names Vox Nubis.
- **Screen sharing has frames** in the session as `session.sh` starts it, although KWin's journal fills with `KMS:
  DRM_IOCTL_MODE_CREATE_DUMB failed: Permission denied` (its virtual output asks the VM's GPU for buffers it may not
  have): the ScreenCast dialog's previews and the task manager's thumbnails move, and a browser peer receives the
  shared screen (1152 by 720). Do not start KWin with `KWIN_RENDER_NODES=` (software rendering, with tester given
  `/dev/udmabuf`): its previews move too, but a peer then received no video at all. The portal's stream is for the
  app alone: `gst-launch-1.0 pipewiresrc path=<node>` says "target not found".
- **Fedora KDE Plasma Desktop (the rpm edition)** has no script of its own. Made by hand once (2026-12-23): Incus's
  `images:fedora/45/cloud` as a VM (4 vCPU, 8 GiB, 30 GiB, `user.expires`), then `dnf -y install
  @kde-desktop-environment xdg-desktop-portal-kde xdg-desktop-portal-gtk pipewire-gstreamer flatpak spectacle
  python3-pywayland python3-gobject` (about 2000 packages, 10 minutes), `useradd -m -G wheel tester`, `loginctl
  enable-linger tester`, the helpers pushed to `/usr/local/bin`, and a link `/var/home/tester` to `/home/tester`
  (the scripts take Kinoite's paths). Then `KDE_VM=<it> session.sh` works as here. A long `incus exec` into it may
  drop (`write vsock ... i/o timeout`) while the command goes on inside: run long installs with `systemd-run`.
- **Icons Breeze lacks show as missing** in GTK apps (the session's icon theme is Breeze): an "image-missing" square
  in the app is a name only Adwaita has (ROADMAP.md, KDE Plasma).
- **`pkill -f <pattern>`** in a command line that itself holds the pattern kills its own shell: match the process
  name (`pkill -x vox-nubis`).
- **An activation token Plasma gave for a notification's button** shows as a launching task in the task manager for
  a few seconds when no window takes it (Decline): harmless.
- **The lab server's Client Push is on 127.0.0.1,** so the app polls: a call rings within the list's 30 s timer.
- **The tunnel to the lab server** may not be open on this machine; reach it from inside the VM
  (`http://ind-vox-nc-1.incus:8280`) with `curl` there.
- **Never Sign Out in the VM** while it uses the lab's shared app password (the GNOME skill's Traps).
