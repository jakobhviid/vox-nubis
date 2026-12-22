#!/usr/bin/env bash
# Delete the KDE VM and its copy of the base disk. The base volume (build-image.sh) stays.
#
#   KDE_VM=ind-vox-kde-1 lab/kde-vm/down.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
case "$VM" in *-base | *-build) die "refusing to delete '$VM': the base disk's or the builder's name" ;; esac
case "$VM" in ind-vox-kde-*) ;; *) die "refusing to delete '$VM': not an ind-vox-kde-* instance" ;; esac
if [ -n "$(state "$P" "$VM")" ]; then
  inc delete --project "$P" -f "$VM" </dev/null
  step "deleted $VM"
else
  step "$VM does not exist"
fi
if [ -n "$(inc storage volume list "$POOL" --project "$P" -f csv -c n "^$VM\$" </dev/null)" ]; then
  inc storage volume delete "$POOL" "$VM" --project "$P" </dev/null
  step "deleted its disk, volume $VM"
fi
