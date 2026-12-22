#!/usr/bin/env bash
# Build the Fedora Kinoite disk that up.sh boots: Fedora's published bootc image (UPSTREAM in common.sh) with the
# Incus agent's units and the lab's input tools added, installed by its own bootc onto a custom block volume,
# ind-vox-kde-base, in the lab project. Slow and rarely needed: run it for a newer Kinoite.
#
#   lab/kde-vm/build-image.sh
#
# Nothing of Kinoite runs on this machine. A disposable Fedora 44 VM on Erebus (ind-vox-kde-build, ephemeral) pulls
# the image, builds and installs it, and is deleted at the end (KDE_KEEP_BUILDER=1 keeps it, to debug). The volume
# carries user.keep=true, and what was found in the stock image (Kinoite and Fedora versions, Plasma, GTK,
# libadwaita, GLib, the portals) as user.kinoite.* keys, which up.sh prints.
#
# What is added to the stock image, and why:
#   the Incus agent's units          so `incus exec` works (Incus' own images ship them)
#   python3-pywayland, plasma-wayland-protocols-devel, wayland-devel
#                                    input.py's clicks and keys through KWin's fake input (the headless KWin reads
#                                    no input device)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
BUILDER=${KDE_BUILDER:-ind-vox-kde-build}
case "$BUILDER" in ind-vox-*) ;; *) die "'$BUILDER' is not an ind-vox-* name" ;; esac
TARGET_DISK=/dev/disk/by-id/scsi-0QEMU_QEMU_HARDDISK_incus_target
builder() { inc exec --project "$P" "$BUILDER" -- "$@" </dev/null; }

remove_builder() {
  [ "${KDE_KEEP_BUILDER:-}" = 1 ] && { echo "kept $BUILDER (ephemeral: stopping it deletes it)" >&2; return; }
  [ -z "$(state "$P" "$BUILDER")" ] || { inc delete --project "$P" -f "$BUILDER" </dev/null && step "deleted $BUILDER"; }
}
trap remove_builder EXIT

if [ -z "$(state "$P" "$BUILDER")" ]; then
  step "launching $BUILDER (fedora/44/cloud VM, ephemeral, 8 vCPU, 16 GiB, 120 GiB)"
  inc launch images:fedora/44/cloud "$BUILDER" --vm --ephemeral --project "$P" \
    -c limits.cpu=8 -c limits.memory=16GiB -d root,size=120GiB </dev/null
fi
wait_cloud_init "$P" "$BUILDER"
# Incus' Fedora image runs SELinux in the kernel with no policy loaded, where bootc's install cannot parse the
# context (the Erebus repository's docs/traps.md). With the module off, bootc labels the files from Kinoite's own
# policy. grub reads kernelopts from the ESP's grub.cfg here, and a reboot keeps the ephemeral VM.
if builder grep -q selinux /sys/kernel/security/lsm; then
  step "rebooting $BUILDER with selinux=0"
  builder sed -i -E '/^  set kernelopts=/ s/"$/ selinux=0"/' /boot/efi/EFI/fedora/grub.cfg
  builder systemctl reboot || true
  wait_for "$P" "$BUILDER" "the reboot with selinux=0" sh -c '! grep -q selinux /sys/kernel/security/lsm'
fi
builder sh -c 'command -v podman >/dev/null || dnf -y install podman >/var/log/build-dnf.log 2>&1' \
  || die "dnf install podman failed (/var/log/build-dnf.log in $BUILDER)"

# The derived image. Incus' own images ship the agent's three files, and the agent itself arrives on a drive at boot.
# Kinoite enforces SELinux: the agent, copied to /run, is var_run_t and may not listen on vsock as init_t; labelled
# as a program (bin_t), systemd runs it as unconfined_service_t.
builder sh -c 'set -e; mkdir -p /root/lab-image && cd /root/lab-image
  cp /usr/lib/systemd/system/incus-agent.service /usr/lib/systemd/incus-agent-setup \
     /usr/lib/udev/rules.d/99-incus-agent.rules .
  printf "[Service]\nExecStartPre=/usr/bin/chcon -t bin_t /run/incus_agent/incus-agent\n" > 10-selinux.conf
  cat > Containerfile <<EOT
ARG BASE
FROM \${BASE}
COPY incus-agent.service /usr/lib/systemd/system/incus-agent.service
COPY 10-selinux.conf /usr/lib/systemd/system/incus-agent.service.d/10-selinux.conf
COPY incus-agent-setup /usr/lib/systemd/incus-agent-setup
COPY 99-incus-agent.rules /usr/lib/udev/rules.d/99-incus-agent.rules
RUN dnf -y install --setopt=install_weak_deps=False python3-pywayland plasma-wayland-protocols-devel wayland-devel \
      && dnf clean all && rm -rf /var/cache/* /var/lib/dnf /var/log/*
EOT'

# What the stock image holds, as key=value lines: what a check on Plasma depends on.
inspect_image() {
  builder podman run --rm --entrypoint /bin/sh "$1" -c '
    . /usr/lib/os-release
    echo "version=$VERSION"
    echo "fedora=$(rpm -E %fedora)"
    for package in plasma-workspace kwin gtk4 libadwaita glib2 qt6-qtbase xdg-desktop-portal xdg-desktop-portal-kde \
                   xdg-desktop-portal-gtk pipewire wireplumber gstreamer1-plugins-good pipewire-gstreamer flatpak \
                   spectacle dolphin git-core sound-theme-freedesktop ocean-sound-theme gsettings-desktop-schemas \
                   kde-gtk-config python3-gobject pulseaudio-utils; do
      echo "$package=$(rpm -q --qf "%{VERSION}\\n" "$package" 2>/dev/null | head -1 | grep -v "not installed" || echo none)"
    done'
}

step "pulling $UPSTREAM in $BUILDER"
builder sh -c "podman pull -q $UPSTREAM >/var/log/pull.log 2>&1" || die "pull failed: $(builder tail -3 /var/log/pull.log)"
digest=$(builder podman image inspect --format '{{.Digest}}' "$UPSTREAM")
facts=$(inspect_image "$UPSTREAM")
printf '%s\n' "$facts" | sed 's/^/         /'
local_image=localhost/vox-kinoite-lab
step "building $local_image ($digest)"
builder sh -c "podman build -q --build-arg BASE=$UPSTREAM -t $local_image /root/lab-image >/var/log/build.log 2>&1" \
  || die "build failed: $(builder tail -5 /var/log/build.log)"

# A run that failed half-way leaves the volume attached to a kept builder.
inc config device remove --project "$P" "$BUILDER" target </dev/null >/dev/null 2>&1 || true
if [ -n "$(inc storage volume list "$POOL" --project "$P" -f csv -c n "^$BASE\$" </dev/null)" ]; then
  step "replacing $BASE"
  inc storage volume delete "$POOL" "$BASE" --project "$P" </dev/null
fi
inc storage volume create "$POOL" "$BASE" --project "$P" --type=block size=50GiB </dev/null >/dev/null
inc config device add --project "$P" "$BUILDER" target disk pool="$POOL" source="$BASE" </dev/null >/dev/null
wait_for "$P" "$BUILDER" "the $BASE disk" test -b "$TARGET_DISK"
# Kinoite's own bootc installs it, as `bootc install to-disk` documents: btrfs, as Fedora's installer uses, and the
# serial console, so `incus console --show-log` shows a boot that hangs.
step "bootc install to-disk onto $BASE"
builder sh -c "podman run --rm --privileged --pid=host --security-opt label=type:unconfined_t \
    -e BOOTC_SETENFORCE0_FALLBACK=1 -v /dev:/dev -v /var/lib/containers:/var/lib/containers $local_image \
    bootc install to-disk --wipe --generic-image --filesystem btrfs --karg console=tty0 --karg console=ttyS0 \
    $TARGET_DISK >/var/log/install.log 2>&1" \
  || die "bootc install failed: $(builder tail -5 /var/log/install.log)"
inc config device remove --project "$P" "$BUILDER" target </dev/null >/dev/null

settings=(user.keep=true "user.kinoite.upstream=$UPSTREAM" "user.kinoite.digest=$digest"
          "user.kinoite.built=$(date -u +%Y-%m-%dT%H:%MZ)")
while IFS='=' read -r key value; do settings+=("user.kinoite.$key=$value"); done <<<"$facts"
inc storage volume set "$POOL" "$BASE" --project "$P" "${settings[@]}" </dev/null
step "$BASE ready"
