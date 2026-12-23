#!/usr/bin/env bash
# Start a headless Plasma session for tester: KWin's virtual backend with one output, and plasmashell in it (the
# panel, the system tray and the notification server), on tester's lingering systemd --user manager, then the
# portals with KDE's backend. Every app has accessibility on (act.py drives them through it), and KWin takes
# screenshots without asking (shot.sh). Idempotent: restarts the session.
#
#   lab/kde-vm/session.sh [WIDTHxHEIGHT]      (default 1440x900)
#   SCREENCAST=1 lab/kde-vm/session.sh        KWin renders in software, so screen sharing gets frames
#   logs:  lab/kde-vm/run-in-session.sh journalctl --user -u plasma-headless
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
size=${1:-1440x900}
uid=$(vm id -u "$TESTER")
is() { vm /usr/local/bin/in-session "$@"; }
# What a Plasma login provides, for the session and for every app D-Bus or systemd starts later (the portals, kded,
# Dolphin, an app started with run-in-session.sh -d), which take their environment from the user manager.
environment=(XDG_CURRENT_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6 XDG_SESSION_TYPE=wayland
             XDG_SESSION_DESKTOP=KDE XDG_SESSION_CLASS=user WAYLAND_DISPLAY=wayland-0
             QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1)
step "session settings (no screen locking)"
is kwriteconfig6 --file kscreenlockerrc --group Daemon --key Autolock false
# Plasma Welcome opens over everything in a first session unless it has seen this Plasma.
plasma_version=$(vm rpm -q --qf '%{VERSION}' plasma-workspace)
is kwriteconfig6 --file plasma-welcomerc --group General --key LastSeenVersion "$plasma_version"
is systemctl --user set-environment "${environment[@]}"
is systemctl --user stop plasma-headless.service 2>/dev/null || true
is systemctl --user reset-failed plasma-headless.service 2>/dev/null || true
unit_environment=()
for variable in "${environment[@]}"; do unit_environment+=(-E "$variable"); done
# The virtual output cannot allocate its buffers on the VM's GPU, so a ScreenCast stream stays empty. With no
# hardware render node (KWIN_RENDER_NODES set and empty), KWin renders in software into buffers from /dev/udmabuf,
# which tester is given; screen sharing then has frames, and the screen repaints more slowly.
if [ "${SCREENCAST:-}" = 1 ]; then
  vm setfacl -m "u:$TESTER:rw" /dev/udmabuf
  unit_environment+=(-E KWIN_RENDER_NODES=)
fi
step "starting kwin_wayland --virtual $size, with plasmashell"
is systemd-run --user --unit=plasma-headless --collect "${unit_environment[@]}" \
  kwin_wayland --virtual --width "${size%x*}" --height "${size#*x}" --no-lockscreen --xwayland \
  --exit-with-session plasmashell
wait_for "$P" "$VM" "the Wayland socket" test -S "/run/user/$uid/wayland-0"
wait_for "$P" "$VM" "plasmashell on the session bus" /usr/local/bin/in-session busctl --user status org.kde.plasmashell
wait_for "$P" "$VM" "the notification server" /usr/local/bin/in-session busctl --user status org.freedesktop.Notifications

# The portals are bound to graphical-session.target, which only a real login brings up (it refuses a manual start):
# a target of the lab's own binds it, as lab/gnome-vm/session.sh does. Restarting the session restarts the portals
# already running, so they reach the new display.
step "the graphical session's target, for the portals"
inc exec --project "$P" "$VM" -- sh -c 'mkdir -p /etc/systemd/user && cat > /etc/systemd/user/lab-session.target' <<'UNIT'
[Unit]
Description=The lab's headless Plasma session (lab/kde-vm/session.sh)
BindsTo=graphical-session.target
Before=graphical-session.target
UNIT
is systemctl --user daemon-reload
is systemctl --user start lab-session.target
is systemctl --user try-restart xdg-desktop-portal.service plasma-xdg-desktop-portal-kde.service \
  xdg-document-portal.service xdg-permission-store.service
wait_for "$P" "$VM" "xdg-desktop-portal on the session bus" /usr/local/bin/in-session \
  gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.DBus.Properties.Get org.freedesktop.portal.Settings version
step "session up: $(is plasmashell --version 2>/dev/null)"
