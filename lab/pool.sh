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
# Kinds: gnome (Fedora 44, GNOME), ubuntu (Ubuntu 26.04), arch (Arch Linux), kde (Plasma), mac (the two macOS test
# VMs: mac-test-vm through /tmp/vox-mac-lock, mac-test-vm-2 through /tmp/vox-mac-lock-2; a lease prints which, and
# `MAC_VM=1` or `MAC_VM=2` before lab/mac-vm/vm.sh picks it; one that does not answer is skipped). A holder may hold
# POOL_CAP machines besides the Macs (default 2); more is asked of the coordinator, who raises POOL_CAP in the
# holder's brief.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
state=${XDG_STATE_HOME:-$HOME/.local/state}/vox-lab-pool
cap=${POOL_CAP:-2}

declare -A members=(
  [gnome]="ind-vox-gnome-p1 ind-vox-gnome-p2 ind-vox-gnome-p3 ind-vox-gnome-p4"
  [ubuntu]="ind-vox-ubuntu-p1"
  [arch]="ind-vox-arch-p1"
  [kde]="ind-vox-kde-p1"
  [mac]="mac-test-vm mac-test-vm-2"
)
declare -A distro=([gnome]=fedora/44 [ubuntu]=ubuntu/26.04 [arch]=archlinux)

die() { echo "pool: $*" >&2; exit 1; }
# The Mac test VMs: each one's lock (shared with Verso's agents for the first) and its number for vm.sh.
mac_lock() { case $1 in mac-test-vm) echo /tmp/vox-mac-lock ;; mac-test-vm-2) echo /tmp/vox-mac-lock-2 ;; esac; }
mac_number() { case $1 in mac-test-vm) echo 1 ;; mac-test-vm-2) echo 2 ;; esac; }
answers() { MAC_VM=$(mac_number "$1") "$here/mac-vm/vm.sh" sh true >/dev/null 2>&1; }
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
  for m in ${members[$kind]}; do
    [ -f "$state/$m" ] && continue
    if [ "$kind" = mac ]; then
      [ -d "$(mac_lock "$m")" ] && continue
      answers "$m" || { echo "pool: $m does not answer, skipped" >&2; continue; }
      mkdir "$(mac_lock "$m")" 2>/dev/null || continue
      echo "$holder" >"$(mac_lock "$m")/owner"
    fi
    name=$m; break
  done
  [ -n "$name" ] || die "no $kind machine is free (lab/pool.sh status); ask the coordinator"
  printf '%s\t%s\t%s\n' "$holder" "$(date -u +%FT%TZ)" "$why" >"$state/$name"
  flock -u 9
  case $kind in
    gnome|ubuntu|arch)
      GNOME_VM=$name GNOME_DISTRO=${distro[$kind]} "$here/gnome-vm/up.sh" >&2 || { rm -f "$state/$name"; die "up.sh failed for $name"; } ;;
    kde)
      KDE_VM=$name "$here/kde-vm/up.sh" >&2 || { rm -f "$state/$name"; die "up.sh failed for $name"; } ;;
  esac
  [ "$kind" = mac ] && echo "pool: use MAC_VM=$(mac_number "$name") with lab/mac-vm/vm.sh" >&2
  echo "$name"
  ;;
return)
  name=${2:-}; holder=${3:-}
  kind=$(kind_of "$name"); [ -n "$kind" ] || die "no machine '$name' in the pool"
  [ "$(held_by "$name")" = "$holder" ] || die "$name is not held by $holder (held by: $(held_by "$name" || echo nobody))"
  if [ "$kind" = mac ]; then
    lock=$(mac_lock "$name"); [ "$(cat "$lock/owner" 2>/dev/null)" = "$holder" ] && rm -r "$lock"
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
      elif [ "$kind" = mac ] && [ -d "$(mac_lock "$m")" ]; then
        printf '%-18s %-7s %-14s %s\n' "$m" "$kind" "$(cat "$(mac_lock "$m")/owner" 2>/dev/null)" "(lock taken outside the pool)"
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
