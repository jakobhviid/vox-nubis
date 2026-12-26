#!/usr/bin/env bash
# The lab's pool of test machines, leased to agents (AGENTS.md, "The pool"). A lease restores the machine to its
# `fresh` snapshot (building it the first time), so what the last holder changed is gone; while it holds one, an agent
# may change anything on it to get its work done. A fix every holder needs goes into the machine's recipe (up.sh), not
# into one machine.
#
#   lab/pool.sh lease <kind> <holder> [why]   a free machine of <kind>, restored and started; prints its name last
#   lab/pool.sh return <name> <holder>        give it back: a VM is stopped (its next lease restores it)
#   lab/pool.sh status                        every machine: who holds it, since when and why, or free
#   lab/pool.sh kinds                         the kinds and their machines
#
# Kinds: gnome (Fedora 44, GNOME), ubuntu (Ubuntu 26.04), arch (Arch Linux), kde (Plasma), mac (the macOS test VM,
# through the Mac's lock, /tmp/vox-mac-lock). A holder may hold POOL_CAP machines besides the Mac (default 2); more is
# asked of the coordinator, who raises POOL_CAP in the holder's brief.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
state=${XDG_STATE_HOME:-$HOME/.local/state}/vox-lab-pool
mac_lock=/tmp/vox-mac-lock
cap=${POOL_CAP:-2}

declare -A members=(
  [gnome]="ind-vox-gnome-p1 ind-vox-gnome-p2 ind-vox-gnome-p3 ind-vox-gnome-p4"
  [ubuntu]="ind-vox-ubuntu-p1"
  [arch]="ind-vox-arch-p1"
  [kde]="ind-vox-kde-p1"
  [mac]="mac-test-vm"
)
declare -A distro=([gnome]=fedora/44 [ubuntu]=ubuntu/26.04 [arch]=archlinux)

die() { echo "pool: $*" >&2; exit 1; }
kind_of() { local k; for k in "${!members[@]}"; do [[ " ${members[$k]} " == *" $1 "* ]] && { echo "$k"; return; }; done; }
held_by() { [ -f "$state/$1" ] && cut -f1 "$state/$1"; }
mkdir -p "$state"

case ${1:-} in
lease)
  kind=${2:-}; holder=${3:-}; why=${4:-}
  [ -n "${members[$kind]:-}" ] || die "no kind '$kind' (lab/pool.sh kinds)"
  [[ $holder =~ ^[a-z0-9-]+$ ]] || die "a holder is a short name of lowercase letters, digits and dashes"
  exec 9>"$state/.lock"; flock 9
  if [ "$kind" != mac ]; then
    count=$(for f in "$state"/ind-*; do [ -f "$f" ] && cut -f1 "$f"; done | grep -cx "$holder" || true)
    [ "$count" -lt "$cap" ] || die "$holder holds $count machines already (POOL_CAP=$cap): ask the coordinator for more"
  fi
  name=
  for m in ${members[$kind]}; do [ -f "$state/$m" ] || { name=$m; break; }; done
  [ -n "$name" ] || die "every $kind machine is leased (lab/pool.sh status); ask the coordinator"
  if [ "$kind" = mac ]; then
    mkdir "$mac_lock" 2>/dev/null || die "the Mac's lock is taken by $(cat "$mac_lock/owner" 2>/dev/null || echo someone) outside the pool"
    echo "$holder" >"$mac_lock/owner"
  fi
  printf '%s\t%s\t%s\n' "$holder" "$(date -u +%FT%TZ)" "$why" >"$state/$name"
  flock -u 9
  case $kind in
    gnome|ubuntu|arch)
      GNOME_VM=$name GNOME_DISTRO=${distro[$kind]} "$here/gnome-vm/up.sh" >&2 || { rm -f "$state/$name"; die "up.sh failed for $name"; } ;;
    kde)
      KDE_VM=$name "$here/kde-vm/up.sh" >&2 || { rm -f "$state/$name"; die "up.sh failed for $name"; } ;;
  esac
  echo "$name"
  ;;
return)
  name=${2:-}; holder=${3:-}
  kind=$(kind_of "$name"); [ -n "$kind" ] || die "no machine '$name' in the pool"
  [ "$(held_by "$name")" = "$holder" ] || die "$name is not held by $holder (held by: $(held_by "$name" || echo nobody))"
  if [ "$kind" = mac ]; then
    [ "$(cat "$mac_lock/owner" 2>/dev/null)" = "$holder" ] && rm -r "$mac_lock"
  else
    . "${EREBUS_DIR:-$(cd "$here/../.." && pwd)/erebus}/lib/erebus.sh"
    inc stop --project lab -f "$name" </dev/null 2>/dev/null || true
  fi
  rm -f "$state/$name"
  echo "returned $name"
  ;;
status)
  for kind in gnome ubuntu arch kde mac; do
    for m in ${members[$kind]}; do
      if [ -f "$state/$m" ]; then
        IFS=$'\t' read -r h since why <"$state/$m"; printf '%-18s %-7s %-14s %s  %s\n' "$m" "$kind" "$h" "$since" "$why"
      elif [ "$kind" = mac ] && [ -d "$mac_lock" ]; then
        printf '%-18s %-7s %-14s %s\n' "$m" "$kind" "$(cat "$mac_lock/owner" 2>/dev/null)" "(lock taken outside the pool)"
      else
        printf '%-18s %-7s free\n' "$m" "$kind"
      fi
    done
  done
  ;;
kinds)
  for kind in gnome ubuntu arch kde mac; do echo "$kind: ${members[$kind]}"; done
  ;;
*) sed -n '2,16p' "$0"; exit 2 ;;
esac
