#!/usr/bin/env bash
# Put a Vox Nubis build in the VM as an installed app: the program in /opt/vox-nubis, and for tester the launcher
# entry (its Exec pointing there) and the app icon, the search provider's D-Bus service (the same) and, in
# /usr/local/share, where GNOME Shell looks for it, the search provider's file. GNOME shows the app's notifications only when the session has its
# entry, and names the app in its dialogs (the screen share's) from it. Does not start the app: run-in-session.sh does.
#
# /opt/vox-nubis is laid out as the release tarball is: the program in libexec/, the app's own icons in
# share/vox-nubis/icons, which the program looks for beside its folder (`app_icon::icon_folders`) and names to the
# desktop for the top bar icon (its unread, call and ringing drawings, which no icon theme has). /opt/vox-nubis/vox-nubis
# links to the program, so the commands that start it from there stay as they were.
#
#   lab/gnome-vm/deploy.sh [binary]      default target/release/vox-nubis
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
repo=$(cd "$here/../.." && pwd)
binary=${1:-$repo/target/release/vox-nubis}
[ -x "$binary" ] || die "no program at $binary (build it first: cargo build --release -p vox-nubis)"
home=/home/$TESTER

vm mkdir -p /opt/vox-nubis/libexec /opt/vox-nubis/share/vox-nubis/icons
inc file push --project "$P" "$binary" "$VM/opt/vox-nubis/libexec/vox-nubis" --mode 0755 </dev/null
vm ln -sfn libexec/vox-nubis /opt/vox-nubis/vox-nubis
step "program -> /opt/vox-nubis/libexec/vox-nubis (and /opt/vox-nubis/vox-nubis)"
# Every drawing the tarball carries in share/vox-nubis/icons is among these: the top bar icon's, the app icon's looks
# and the interface's symbolic icons.
for icon in "$repo"/linux/packaging/icons/*.svg; do
  inc file push --project "$P" "$icon" "$VM/opt/vox-nubis/share/vox-nubis/icons/" --mode 0644 </dev/null
done
step "the app's own icons -> /opt/vox-nubis/share/vox-nubis/icons"

entry=$(mktemp)
trap 'rm -f "$entry"' EXIT
sed 's|^Exec=vox-nubis|Exec=/opt/vox-nubis/vox-nubis|' "$repo/linux/packaging/dev.hviid.VoxNubis.desktop" >"$entry"
vm install -d -o "$TESTER" -g "$TESTER" "$home/.local" "$home/.local/share" "$home/.local/share/applications" \
  "$home/.local/share/icons" "$home/.local/share/icons/hicolor" "$home/.local/share/icons/hicolor/scalable" \
  "$home/.local/share/icons/hicolor/scalable/apps" "$home/.local/share/icons/hicolor/symbolic" \
  "$home/.local/share/icons/hicolor/symbolic/apps"
push() { inc file push --project "$P" "$1" "$VM$2" --uid 1001 --gid 1001 --mode 0644 </dev/null; }
uid=$(vm id -u "$TESTER")
[ "$uid" = 1001 ] || die "tester is uid $uid here, not 1001: fix push() in $0"
push "$entry" "$home/.local/share/applications/dev.hviid.VoxNubis.desktop"
push "$repo/linux/packaging/icons/dev.hviid.VoxNubis.svg" "$home/.local/share/icons/hicolor/scalable/apps/dev.hviid.VoxNubis.svg"
push "$repo/linux/packaging/icons/dev.hviid.VoxNubis-symbolic.svg" \
  "$home/.local/share/icons/hicolor/symbolic/apps/dev.hviid.VoxNubis-symbolic.svg"
step "launcher entry and icons -> $home/.local/share"

# GNOME Shell reads search providers from the system's data folders only; the D-Bus service that starts the app for a
# search is tester's, its Exec pointing at the program here.
vm install -d /usr/local/share/gnome-shell/search-providers
inc file push --project "$P" "$repo/linux/packaging/dev.hviid.VoxNubis.search-provider.ini" \
  "$VM/usr/local/share/gnome-shell/search-providers/dev.hviid.VoxNubis.search-provider.ini" --mode 0644 </dev/null
service=$(mktemp)
trap 'rm -f "$entry" "$service"' EXIT
sed 's|^Exec=vox-nubis|Exec=/opt/vox-nubis/vox-nubis|' "$repo/linux/packaging/dev.hviid.VoxNubis.service" >"$service"
vm install -d -o "$TESTER" -g "$TESTER" "$home/.local/share/dbus-1" "$home/.local/share/dbus-1/services"
push "$service" "$home/.local/share/dbus-1/services/dev.hviid.VoxNubis.service"
# The bus reads its services again; the shell reads its providers again when a search setting changes.
vm /usr/local/bin/in-session busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig \
  >/dev/null 2>&1 || true
vm /usr/local/bin/in-session gsettings set org.gnome.desktop.search-providers disable-external true || true
vm /usr/local/bin/in-session gsettings set org.gnome.desktop.search-providers disable-external false || true
step "search provider -> /usr/local/share/gnome-shell, its D-Bus service -> $home/.local/share/dbus-1"
