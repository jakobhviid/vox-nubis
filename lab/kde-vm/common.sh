# Shared settings for the kde-vm scripts. Sourced, not run.
#
#   KDE_VM     the test VM (default ind-vox-kde-1)
#   EREBUS_DIR path to the erebus repo (default: an erebus checkout next to this repository)
#
# The lab's projects share the default project's image store, where the lab key may add an image but not remove it,
# so Fedora Kinoite is kept as a custom block volume in the lab project instead of an Incus image: build-image.sh
# writes ind-vox-kde-base, and up.sh boots a copy of it (as Verso's Bazzite VMs do).
EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
[ -f "$EREBUS_DIR/lib/erebus.sh" ] || { echo "no lib/erebus.sh in EREBUS_DIR=$EREBUS_DIR" >&2; exit 1; }
export EREBUS_DIR
# lib/erebus.sh gives us inc (the bin/incus wrapper), step, die, state, wait_for.
. "$EREBUS_DIR/lib/erebus.sh"
P=lab
POOL=local
VM=${KDE_VM:-ind-vox-kde-1}
BASE=ind-vox-kde-base
# Fedora's published bootc image of Kinoite, the KDE Plasma atomic desktop.
UPSTREAM=${KDE_IMAGE:-quay.io/fedora/fedora-kinoite:45}
TESTER=tester
# vm <cmd …>: run a command as root in the VM, never reading our stdin.
vm() { inc exec --project "$P" "$VM" -- "$@" </dev/null; }
