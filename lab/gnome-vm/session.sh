#!/usr/bin/env bash
# Start a headless GNOME Shell for tester, with one virtual monitor, on tester's
# lingering systemd --user manager. Its session bus (/run/user/<uid>/bus) is the
# one run-in-session.sh and shot.sh talk to. Idempotent: restarts the shell.
#
#   lab/gnome-vm/session.sh [WIDTHxHEIGHT]      (default 1280x800)
#   logs:  lab/gnome-vm/run-in-session.sh journalctl --user -u gnome-headless
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
size=${1:-1280x800}
uid=$(vm id -u "$TESTER")
is() { vm /usr/local/bin/in-session "$@"; }

step "session settings (no lock, no blanking, no animations, no welcome dialog)"
is gsettings set org.gnome.desktop.session idle-delay 0
is gsettings set org.gnome.desktop.screensaver lock-enabled false
is gsettings set org.gnome.desktop.interface enable-animations false
# A new virtual pointer (exp/input.sh) can trip the top-left hot corner.
is gsettings set org.gnome.desktop.interface enable-hot-corners false
# Otherwise a "Welcome to Fedora Linux 44 / Take Tour" dialog covers the screen.
is gsettings set org.gnome.shell welcome-dialog-last-shown-version "'9999'"

# A transient unit, so the shell lives in the user manager rather than in this
# `incus exec`, and its log lands in tester's journal.
is systemctl --user stop gnome-headless.service 2>/dev/null || true
is systemctl --user reset-failed gnome-headless.service 2>/dev/null || true
# Ubuntu's session is GNOME in its own mode (its dock and its AppIndicator extension on), as its login starts it.
mode=() desktop=GNOME
if vm test -f /usr/share/gnome-shell/modes/ubuntu.json; then mode=(--mode=ubuntu) desktop=ubuntu:GNOME; fi
step "starting gnome-shell --headless --unsafe-mode ${mode[*]} --virtual-monitor $size"
is systemd-run --user --unit=gnome-headless --collect -E XDG_SESSION_TYPE=wayland -E XDG_CURRENT_DESKTOP=$desktop \
  gnome-shell --headless --unsafe-mode ${mode[@]+"${mode[@]}"} --virtual-monitor "$size"

wait_for "$P" "$VM" "the Wayland socket" test -S "/run/user/$uid/wayland-0"
wait_for "$P" "$VM" "org.gnome.Shell on the session bus" /usr/local/bin/in-session \
  gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
  --method org.freedesktop.DBus.Properties.Get org.gnome.Shell ShellVersion

# D-Bus/systemd-activated apps (Nautilus, portals, PipeWire) take their
# environment from the user manager, not from us: hand them the display.
# XDG_SESSION_CLASS=user is what a real logind login would provide; without it
# localsearch-3.service is skipped (ConditionEnvironment=XDG_SESSION_CLASS=user).
is systemctl --user set-environment WAYLAND_DISPLAY=wayland-0 XDG_SESSION_TYPE=wayland \
  XDG_SESSION_CLASS=user XDG_CURRENT_DESKTOP=$desktop

# The portals (xdg-desktop-portal, its GNOME and GTK backends, the document portal) are Requisite= and PartOf=
# graphical-session.target, which only a real login's gnome-session brings up: the target refuses a manual start
# and stops when nothing needs it. A target of the lab's own binds it, so the portals start on demand as after a
# login (the light and dark style, the Background, Camera, Documents and file chooser portals, a Flatpak's Secret
# portal). Restarting the shell restarts the portals already running, so they reach the new display.
step "the graphical session's target, for the portals"
inc exec --project "$P" "$VM" -- sh -c 'mkdir -p /etc/systemd/user && cat > /etc/systemd/user/lab-session.target' <<'EOF'
[Unit]
Description=The lab's headless GNOME session (lab/gnome-vm/session.sh)
BindsTo=graphical-session.target
Before=graphical-session.target
EOF
is systemctl --user daemon-reload
is systemctl --user start lab-session.target
is systemctl --user try-restart xdg-desktop-portal.service xdg-desktop-portal-gnome.service \
  xdg-desktop-portal-gtk.service xdg-document-portal.service
wait_for "$P" "$VM" "xdg-desktop-portal on the session bus" /usr/local/bin/in-session \
  gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.DBus.Properties.Get org.freedesktop.portal.Settings version

# GNOME starts in the overview; leave it so windows are visible. Eval is only
# allowed with --unsafe-mode. Arch's GNOME 51, without a display manager, posts "Screen Lock disabled" from System at
# its start, which stays over the top of every screenshot: the shell's own notices go.
out=$(is gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
  --method org.gnome.Shell.Eval 'Main.overview.hide();
    Main.messageTray.getSources().filter(source => source.title === "System").forEach(source => source.destroy()); true')
[ "$out" = "(true, 'true')" ] || die "Eval failed (is --unsafe-mode on?): $out"

step "session up: $(is gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
  --method org.freedesktop.DBus.Properties.Get org.gnome.Shell ShellVersion)"
