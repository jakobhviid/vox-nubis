#!/usr/bin/env bash
# A slot: one agent's lasting place to work, kept warm between rounds, so a round starts in seconds and builds
# incrementally (AGENTS.md, "Slots"). Each slot has a git worktree beside this checkout with its own target folder,
# a Mac checkout of the same name, and a GNOME VM (`ind-vox-gnome-<slot>`) that keeps its `fresh` snapshot.
#
#   lab/slot.sh start <slot> <branch>   the slot's worktree on a new <branch> from origin/develop, the git-ignored env
#                                       files linked in; prints the names to use (worktree, GNOME_VM, MAC_CHECKOUT)
#   lab/slot.sh end <slot>              after a round: the env links removed, caches of Python dropped; the target
#                                       folder, the VM, the Mac checkout and the slot's lab users stay
#   lab/slot.sh retire <slot>           the slot gone: its regular env files shredded, the worktree removed (its VM,
#                                       Mac checkout and lab users are removed by hand, as the output says)
#   lab/slot.sh status                  each slot's branch and whether its tree is clean
#
# <slot> is a single lowercase letter (a, b, ...). The env files are linked, never copied: ci/.env.local from
# $SLOT_CI_ENV (default Verso's checkout beside this one), lab/*/.env.local from this checkout.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
main=$(cd "$here/.." && pwd)
parent=$(dirname "$main")
ci_env=${SLOT_CI_ENV:-$parent/verso/ci/.env.local}
links=(ci/.env.local lab/nextcloud-server/.env.local lab/mac-vm/.env.local)

die() { echo "slot: $*" >&2; exit 1; }
path_of() { printf '%s/vox-nubis-slot-%s' "$parent" "$1"; }
check_slot() { [[ ${1:-} =~ ^[a-z]$ ]] || die "a slot is one lowercase letter, not '${1:-}'"; }

link_env() {
  local wt=$1 rel source
  for rel in "${links[@]}"; do
    if [ "$rel" = ci/.env.local ]; then source=$ci_env; else source=$main/$rel; fi
    [ -e "$source" ] || continue
    [ -e "$wt/$rel" ] && [ ! -L "$wt/$rel" ] && die "$wt/$rel is a regular file: shred it first, never link over it"
    ln -sfn "$source" "$wt/$rel"
  done
}

unlink_env() {
  local wt=$1
  find "$wt" -maxdepth 4 -name '.env*' -not -path '*/target/*' -type l -delete
}

case ${1:-} in
start)
  check_slot "${2:-}"; branch=${3:-}; [ -n "$branch" ] || die "start <slot> <branch>"
  wt=$(path_of "$2")
  git -C "$main" fetch -q origin
  if [ ! -d "$wt" ]; then
    git -C "$main" worktree add -q --detach "$wt" origin/develop
  fi
  [ -z "$(git -C "$wt" status --porcelain --untracked-files=no)" ] || die "$wt has uncommitted changes: look before starting"
  git -C "$wt" switch -q -C "$branch" origin/develop
  link_env "$wt"
  cat <<EOF
slot $2 on $branch at $(git -C "$wt" rev-parse --short HEAD)
  worktree      $wt   (target/ kept: the gate builds incrementally)
  GNOME_VM      ind-vox-gnome-$2   (lab/gnome-vm/up.sh restores its fresh snapshot; never delete it)
  MAC_CHECKOUT  Developer/Private/vox-nubis-slot-$2   (keep mac/build and target there)
EOF
  ;;
end)
  check_slot "${2:-}"; wt=$(path_of "$2"); [ -d "$wt" ] || die "no slot $2"
  unlink_env "$wt"
  find "$wt" -name __pycache__ -not -path '*/target/*' -type d -prune -exec rm -r {} +
  dirty=$(git -C "$wt" status --porcelain --untracked-files=no)
  echo "slot $2 ended on $(git -C "$wt" branch --show-current)$([ -n "$dirty" ] && echo ', with uncommitted changes')"
  ;;
retire)
  check_slot "${2:-}"; wt=$(path_of "$2"); [ -d "$wt" ] || die "no slot $2"
  unlink_env "$wt"
  find "$wt" -maxdepth 4 -name '.env*local' -not -path '*/target/*' -type f -exec shred -u {} \; -print
  git -C "$main" worktree remove --force "$wt"
  cat <<EOF
slot $2 retired. By hand: drop its lab users (lab-nextcloud-server), delete ind-vox-gnome-$2, and remove
Developer/Private/vox-nubis-slot-$2 on the Mac.
EOF
  ;;
status)
  for wt in "$parent"/vox-nubis-slot-?; do
    [ -d "$wt" ] || continue
    echo "${wt##*-}: $(git -C "$wt" branch --show-current) $([ -z "$(git -C "$wt" status --porcelain --untracked-files=no)" ] && echo clean || echo dirty)"
  done
  ;;
*) sed -n '2,17p' "$0"; exit 2 ;;
esac
