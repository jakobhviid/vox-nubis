#!/usr/bin/env bash
# Boot the Fedora Kinoite VM on Erebus from a copy of the base disk (build-image.sh): a stock Kinoite with KDE Plasma,
# Homebrew installed by tester as a user on Kinoite installs it, Flathub with the GNOME runtime the Flatpak needs,
# and nothing of Vox Nubis. The user `tester` (uid 1000, home /var/home/tester as Kinoite makes it) has linger.
#
#   KDE_VM=ind-vox-kde-1 lab/kde-vm/up.sh [--fresh]
#
# A warm VM gets its disk back from the snapshot taken once it was set up (about 30 s); --fresh, or none, copies the
# base again and sets it up (a few minutes, most of it Homebrew and the GNOME runtime).
#
# Next: lab/kde-vm/session.sh starts the headless Plasma session.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
case "$VM" in ind-vox-kde-*) ;; *) die "'$VM' is not an ind-vox-kde-* name" ;; esac
case "$VM" in *-base | *-build) die "'$VM' is the base disk's or the builder's name" ;; esac
build=false; [ "${1:-}" = --fresh ] && build=true
. "$here/../warm.sh"
sweep_expired
sweep_expired_volumes

booted() {
  wait_for "$P" "$VM" "the Incus agent" true
  wait_for "$P" "$VM" "the boot to finish" sh -c \
    'case $(systemctl is-system-running) in running|degraded) exit 0 ;; *) exit 1 ;; esac'
}

# Incus' stop presses the power button, which Kinoite's login screen (SDDM, Plasma's power management) keeps for
# itself, and the stop waits forever: the system is told to power off instead.
power_off() {
  local deadline
  vm systemctl poweroff || true
  deadline=$(( $(date +%s) + 120 ))
  until [ "$(state "$P" "$VM")" = STOPPED ]; do
    [ "$(date +%s)" -lt "$deadline" ] || { inc stop --project "$P" -f "$VM" </dev/null; break; }
    sleep 2
  done
}

if ! $build && [ -n "$(state "$P" "$VM")" ] && has_fresh_volume "$VM"; then
  step "restoring $VM's disk to its fresh snapshot"
  inc stop --project "$P" -f "$VM" </dev/null 2>/dev/null || true
  restore_fresh_volume "$VM"
  renew "$VM"
  inc start --project "$P" "$VM" </dev/null
  booted
else
  if [ -n "$(state "$P" "$VM")" ]; then
    step "deleting $VM to build it again"
    inc delete --project "$P" -f "$VM" </dev/null
  fi
  if [ -n "$(inc storage volume list "$POOL" --project "$P" -f csv -c n "^$VM\$" </dev/null)" ]; then
    inc storage volume delete "$POOL" "$VM" --project "$P" </dev/null
  fi
  built=$(inc storage volume get "$POOL" "$BASE" --project "$P" user.kinoite.version </dev/null 2>/dev/null) \
    || die "no $BASE volume: run lab/kde-vm/build-image.sh"

  # The VM's disk is a copy of the base (a btrfs snapshot, instant), named like the VM, and not kept: down.sh deletes
  # it. The instance's own root disk stays empty; the firmware boots Kinoite's disk first.
  step "launching $VM: Fedora Kinoite $built, 4 vCPU, 8 GiB"
  inc storage volume copy "$POOL/$BASE" "$POOL/$VM" --project "$P" </dev/null >/dev/null
  inc storage volume unset "$POOL" "$VM" user.keep --project "$P" </dev/null
  renew_volume "$VM"
  inc init --empty --vm "$VM" --project "$P" -c limits.cpu=4 -c limits.memory=8GiB -c user.expires="$(expires_at)" \
    -c security.secureboot=false -d root,size=1GiB </dev/null >/dev/null
  inc config device add --project "$P" "$VM" kinoite disk pool="$POOL" source="$VM" boot.priority=10 </dev/null >/dev/null
  inc start --project "$P" "$VM" </dev/null
  booted
  step "booted: $(vm sh -c '. /etc/os-release; echo $PRETTY_NAME') $(vm uname -r)"

  # As Fedora's installer makes the first user: uid 1000, in wheel, its home under /var/home (Kinoite's useradd).
  vm sh -c "id $TESTER >/dev/null 2>&1 || useradd -m -G wheel $TESTER; loginctl enable-linger $TESTER"
  uid=$(vm id -u "$TESTER")
  wait_for "$P" "$VM" "user@$uid.service" systemctl is-active -q "user@$uid.service"

  # Homebrew as a Kinoite user installs it: its installer, as tester, into /home/linuxbrew/.linuxbrew (made for it,
  # as the installer would with sudo), and its shellenv in tester's .bashrc, as the installer tells one to.
  step "installing Homebrew as $TESTER"
  vm sh -c "mkdir -p /var/home/linuxbrew/.linuxbrew && chown -R $TESTER: /var/home/linuxbrew"
  vm runuser -u "$TESTER" -- sh -c 'cd && export NONINTERACTIVE=1 &&
    curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh -o /tmp/brew-install.sh &&
    /bin/bash /tmp/brew-install.sh >/tmp/brew-install.log 2>&1 &&
    echo '\''eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv)"'\'' >> ~/.bashrc' \
    || die "Homebrew's installer failed (/tmp/brew-install.log in $VM)"

  # Flathub, and the runtime the Flatpak runs on, system-wide as Kinoite's Discover would put them.
  step "adding Flathub and org.gnome.Platform//51"
  vm sh -c 'flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo &&
    flatpak install -y --noninteractive flathub org.gnome.Platform//51 >/var/log/flatpak-runtime.log 2>&1' \
    || die "the GNOME runtime did not install (/var/log/flatpak-runtime.log in $VM)"

  step "taking its disk's fresh snapshot"
  power_off
  snapshot_fresh_volume "$VM"
  inc start --project "$P" "$VM" </dev/null
  booted
fi
# Nothing updates the system or the Flatpaks during a check.
vm sh -c 'for timer in rpm-ostreed-automatic.timer flatpak-system-update.timer; do systemctl stop "$timer" 2>/dev/null || true; done'

uid=$(vm id -u "$TESTER")
wait_for "$P" "$VM" "user@$uid.service" systemctl is-active -q "user@$uid.service"
wait_for "$P" "$VM" "tester's session bus" test -S "/run/user/$uid/bus"
# The in-VM helpers, pushed on every start so a warm VM never runs old copies. /usr/local is a link into /var on
# Kinoite, so it is writable.
inc file push --project "$P" "$here/in-session" "$VM/usr/local/bin/in-session" --mode 0755 </dev/null
for helper in act.py input.py; do
  inc file push --project "$P" "$here/$helper" "$VM/usr/local/bin/$helper" --mode 0755 </dev/null
done
step "ready: $VM ($(vm sh -c '. /etc/os-release; echo $PRETTY_NAME'), Plasma $(vm rpm -q --qf '%{VERSION}' plasma-workspace))"
