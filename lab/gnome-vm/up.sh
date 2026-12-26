#!/usr/bin/env bash
# Launch a VM on Erebus with a GNOME session (the shell, Files, the portals, PipeWire for a call's audio, the keyring)
# and an unprivileged user `tester` with linger enabled. Prints timings.
#
#   GNOME_VM=ind-vox-gnome-1 lab/gnome-vm/up.sh [--fresh]
#   GNOME_VM=ind-vox-ubuntu2604-1 GNOME_DISTRO=ubuntu/26.04 lab/gnome-vm/up.sh
#   GNOME_VM=ind-vox-arch-1 GNOME_DISTRO=archlinux lab/gnome-vm/up.sh
#
# GNOME_DISTRO (default fedora/44) picks the system: Fedora 44 with a minimal GNOME, for checking builds; Ubuntu 26.04
# or Arch with the distribution's own GNOME desktop as a user installs it (ubuntu-desktop-minimal, Arch's gnome group),
# its display manager off, for checking the release tarball on what such a desktop has. It matters only when a VM is
# built: a warm one is restored as it was built.
#
# A warm VM (one with its fresh snapshot) is restored to it, in about 15 s; --fresh, or no snapshot, builds it.
#
# Next: lab/gnome-vm/session.sh starts the headless GNOME Shell.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"

. "$here/../warm.sh"
build=false; [ "${1:-}" = --fresh ] && build=true
sweep_expired
if ! $build && has_fresh "$VM"; then
  step "restoring $VM to its fresh snapshot"
  restore_fresh "$VM"
else
if [ -n "$(state "$P" "$VM")" ]; then
  step "deleting $VM to build it again"
  inc delete --project "$P" -f "$VM" </dev/null
fi

# Trap (erebus docs/traps.md): the fedora/44/cloud image has root=/dev/loop0p2 in
# /etc/kernel/cmdline, which kernel-install (20-grub.install) copies into the boot
# entry of every NEW kernel, so the first kernel update leaves an unbootable
# default entry. The image ships no grubby, so fix the file with
# sed, plus any BLS entry that spells root= out (the shipped one uses $kernelopts).
userdata=$(cat <<'EOF'
#cloud-config
bootcmd:
  - [sh, -c, 'u=$(findmnt -no UUID /) && sed -i -E "s#root=[^ ]+#root=UUID=$u#" /etc/kernel/cmdline /boot/loader/entries/*.conf']
EOF
)
[ "$DISTRO" = fedora/44 ] || userdata='#cloud-config'
# Arch's image is not signed for Secure Boot, which Incus's VMs have on.
secureboot=()
[ "$DISTRO" != archlinux ] || secureboot=(-c security.secureboot=false)

step "launching $VM ($DISTRO/cloud VM, 4 vCPU, 8 GiB, 30 GiB)"
inc launch "images:$DISTRO/cloud" "$VM" --vm --project "$P" -c user.expires="$(expires_at)" \
  -c limits.cpu=4 -c limits.memory=8GiB -d root,size=30GiB \
  -c cloud-init.user-data="$userdata" ${secureboot[@]+"${secureboot[@]}"} </dev/null
# Ubuntu 26.04's image restarts once in its first seconds (its first boot lasts about 3 s), and Incus says STOPPED in
# between, which wait_for takes for a failure: a VM that is running again within a minute is waited for again.
for try in 1 2 3; do
  wait_cloud_init "$P" "$VM" && break
  [ "$try" -lt 3 ] || die "cloud-init did not finish on $VM"
  for _ in $(seq 30); do [ "$(state "$P" "$VM")" = RUNNING ] && break; sleep 2; done
  step "$VM restarted during its first boot: waiting for cloud-init again"
done
step "cloud-init done"
case $DISTRO in
fedora/44)
vm sh -c 'grep -q "root=UUID=" /etc/kernel/cmdline && ! grep -rq loop0p2 /etc/kernel/cmdline /boot/loader/entries' \
  || die "the root= trap fix did not apply (see /etc/kernel/cmdline)"

# Packages. Weak deps stay on, as on a real Fedora Workstation.
#   gnome-shell, nautilus     the session, and Files for attachments and shared files
#   mesa-dri-drivers          llvmpipe software rendering (no GPU in the VM)
#   gtk4, libadwaita          what Vox Nubis's window links (the VM runs a build, never builds)
#   adwaita-*-fonts           so text renders in screenshots
#   google-noto-color-emoji-fonts   emoji (Note to self's avatar, reactions, status) render, not boxes
#   pipewire, wireplumber, pipewire-pulseaudio   a call's audio: a null sink and source stand in for a headset
#   gnome-keyring             the Secret Service, where the app password is kept
#   xdg-desktop-portal(-gnome)   notifications, the camera, screen sharing and the file chooser go through them
#   gstreamer1-plugins-good   videotestsrc and friends, a camera stand-in for calls
#   strace, dbus-tools, glib2 tracing and poking at D-Bus
PKGS=(gnome-shell nautilus mesa-dri-drivers gtk4 libadwaita adwaita-sans-fonts adwaita-mono-fonts
      google-noto-color-emoji-fonts
      pipewire wireplumber pipewire-pulseaudio pipewire-utils gnome-keyring
      xdg-desktop-portal xdg-desktop-portal-gnome gstreamer1-plugins-good
      strace glib2 dbus-tools xdg-user-dirs)
step "dnf install (${#PKGS[@]} packages + deps)"
vm sh -c 'dnf -y install "$@" >/var/log/gnome-vm-dnf.log 2>&1 || { tail -20 /var/log/gnome-vm-dnf.log; exit 1; }' _ "${PKGS[@]}" \
  || die "dnf install failed (log: /var/log/gnome-vm-dnf.log in the VM)"
;;
ubuntu/*)
# Ubuntu's own GNOME desktop with its recommends, as an install from its image has them (GStreamer's plugins, the
# AppIndicator extension, the apps files open in), but Firefox, a snap that needs snapd running; and what the lab's
# helpers use. GDM stays off: session.sh starts the shell headless.
step "apt install ubuntu-desktop-minimal (a few minutes)"
vm sh -c 'export DEBIAN_FRONTEND=noninteractive; for try in 1 2 3; do
    apt-get -q update >>/var/log/gnome-vm-apt.log 2>&1 &&
    apt-get -y install ubuntu-desktop-minimal firefox- strace pulseaudio-utils xdg-user-dirs \
      >>/var/log/gnome-vm-apt.log 2>&1 && exit 0
    echo "apt: try $try failed, again in 30 s" >&2; sleep 30
  done; tail -20 /var/log/gnome-vm-apt.log; exit 1' \
  || die "apt install failed (log: /var/log/gnome-vm-apt.log in the VM)"
vm sh -c 'systemctl disable --now gdm3.service gdm.service 2>/dev/null; systemctl set-default multi-user.target' || true
;;
archlinux)
# Arch's gnome group, as an Arch user installs GNOME, with PipeWire's sound server (the group leaves the choice to the
# user); GDM stays off.
step "pacman -S gnome (a few minutes)"
vm sh -c 'for try in 1 2 3; do
    pacman -Syu --noconfirm --needed gnome pipewire-pulse wireplumber libpulse strace xdg-user-dirs \
      >>/var/log/gnome-vm-pacman.log 2>&1 && exit 0
    echo "pacman: try $try failed, again in 30 s" >&2; sleep 30
  done; tail -20 /var/log/gnome-vm-pacman.log; exit 1' \
  || die "pacman failed (log: /var/log/gnome-vm-pacman.log in the VM)"
vm sh -c 'systemctl disable --now gdm.service 2>/dev/null; systemctl set-default multi-user.target' || true
;;
*) die "no recipe for GNOME_DISTRO=$DISTRO (fedora/44, ubuntu/26.04 or archlinux)" ;;
esac
step "packages installed"

# The test user. Linger starts its systemd --user manager (and session bus at
# /run/user/<uid>/bus) at boot, with no login needed.
vm sh -c "id $TESTER >/dev/null 2>&1 || useradd -m $TESTER; loginctl enable-linger $TESTER"
step "taking its fresh snapshot"
snapshot_fresh "$VM"
fi
wait_for "$P" "$VM" "the VM agent" true
uid=$(vm id -u "$TESTER")
wait_for "$P" "$VM" "user@$uid.service" systemctl is-active -q "user@$uid.service"
wait_for "$P" "$VM" "tester's session bus" test -S "/run/user/$uid/bus"
# The in-VM helper that run-in-session.sh, session.sh and shot.sh use, and the
# input and window helpers (exp/) at /opt/exp. -m: the VM clock may lag ours.
# Pushed on every start, so a warm VM never runs old copies.
inc file push --project "$P" "$here/in-session" "$VM/usr/local/bin/in-session" --mode 0755 </dev/null
tar -C "$here/exp" -cf - . | inc exec --project "$P" "$VM" -- sh -c 'mkdir -p /opt/exp && tar -xmf - -C /opt/exp && chmod +x /opt/exp/*'
step "ready: $VM ($(vm sh -c '. /etc/os-release; echo $PRETTY_NAME') $(vm uname -r))"
