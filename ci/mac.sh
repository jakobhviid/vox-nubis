#!/usr/bin/env bash
# The maintainer's Mac, from the workstation (the mac-dev skill): copies this checkout there and runs commands in the
# copy. The Mac is the maintainer's everyday laptop: builds, checks and logs only, inside the checkout.
#
#   ci/mac.sh sync                    this checkout to the Mac, work not yet committed included, without --delete;
#                                     then the files the Mac's copy has that this checkout has not (git deleted them
#                                     here), neither tracked nor ignored there, removed, each named
#   ci/mac.sh dev [--build-only | --remove]   mac/dev-app.sh in a Terminal window of the maintainer's session, where
#                                     signing reaches the login keychain: Vox Nubis Dev built signed, installed in
#                                     /Applications and started; waits for its end and prints its log's last lines.
#                                     --build-only signs it and leaves it in the checkout's mac/build/DevData, for a
#                                     test VM (lab/mac-vm/vm.sh install-mac <path>), nothing installed or started
#   ci/mac.sh release VERSION BUILD [--not-notarized | --unsigned]
#                                     mac/release.sh in a Terminal window of the maintainer's session
#                                     (mac/release.command), as VERSION and build BUILD: the disk image signed with
#                                     Developer ID and notarized, in mac/build/release/ there; waits for its end and
#                                     prints its log's last lines
#   ci/mac.sh get PATH DIRECTORY      a file of the Mac's checkout, copied into DIRECTORY here
#   ci/mac.sh put FILE DIRECTORY      a file from here into DIRECTORY of the Mac's checkout
#   ci/mac.sh sh COMMAND              a command in the Mac's checkout, in a login shell
#
# Reads from the environment, else from the git-ignored ci/.env.local (KEY=value lines): MAC_HOST, user@address of the
# Mac; MAC_SSH_OPTIONS, the ssh options that reach it (-i KEY -o IdentitiesOnly=yes); MAC_CHECKOUT, the checkout there
# (default Developer/Private/vox-nubis, under the home folder); MAC_RUN_MINUTES, how long a run may take (default 30,
# 60 for `release`); MAC_SYNC_SOURCE, the tree `sync` copies (default this checkout; ci/release.sh build gives its
# worktree of the commit); APP_PROFILE and LOGIN_ITEM_PROFILE, the provisioning profiles' UUIDs (or names) `release`
# hands mac/release.sh.
# --dry-run, anywhere on the line, prints what would change on the Mac instead.
set -euo pipefail
cd "$(dirname "$0")/.."

dry_run=no
arguments=()
for argument in "$@"; do
  case $argument in
    --dry-run) dry_run=yes ;;
    *) arguments+=("$argument") ;;
  esac
done
set -- ${arguments[@]+"${arguments[@]}"}

if [ -f ci/.env.local ]; then
  set -a
  # shellcheck source=/dev/null
  . ci/.env.local
  set +a
fi
: "${MAC_HOST:?MAC_HOST (user@address of the Mac) is not set: put it in ci/.env.local}"
checkout=${MAC_CHECKOUT:-Developer/Private/vox-nubis}
# One connection, kept for ten minutes, so each call costs a round trip and not a handshake.
# shellcheck disable=SC2206 # the options are words
ssh_options=(${MAC_SSH_OPTIONS:-} -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=30
  -o ControlMaster=auto -o "ControlPath=$HOME/.ssh/cm-vox-mac-%C" -o ControlPersist=10m)

die() {
  echo "ci/mac.sh: $*" >&2
  exit 1
}

# remote COMMAND: run it in a login zsh in the Mac's checkout (Homebrew's tools and rustup are found only there).
remote() {
  # shellcheck disable=SC2029 # expanded here, on purpose
  ssh "${ssh_options[@]}" "$MAC_HOST" "zsh -lc $(printf '%q' "cd $checkout && $1")" </dev/null
}

sync_checkout() {
  [ $# -eq 0 ] || die "usage: ci/mac.sh sync"
  local stale git_dir common_dir branch head
  # What only the Mac has stays: its signing team (mac/Config/Local.xcconfig), its key IDs (mac/.env.local), its
  # builds. The lab's credentials never go, nor agents' worktrees, nor the workstation's own builds.
  local rsync_command=(rsync -a --exclude /target/ --exclude /mac/build/ --exclude '/mac/*.xcodeproj/'
    --exclude '.env*.local' --exclude __pycache__ --exclude /.claude/worktrees/ --exclude /.git)
  if [ "$dry_run" = yes ]; then
    echo "dry run, would copy this checkout to $MAC_HOST:$checkout/ with rsync, then remove what git deleted here"
    return
  fi
  cd "${MAC_SYNC_SOURCE:-.}" || die "no tree $MAC_SYNC_SOURCE to copy"
  ssh "${ssh_options[@]}" "$MAC_HOST" "mkdir -p $checkout" </dev/null
  "${rsync_command[@]}" -e "ssh ${ssh_options[*]}" ./ "$MAC_HOST:$checkout/"
  # The history with its tags (ci/version.sh, which mac/build-rust.sh runs, reads them), as a repository of its own on
  # the Mac: a worktree's .git is a file naming the main checkout's, so its shared part goes, with this worktree's
  # index and branch.
  git_dir=$(git rev-parse --absolute-git-dir)
  common_dir=$(cd "$(git rev-parse --git-common-dir)" && pwd)
  rsync -a --delete --exclude /worktrees/ --exclude /index --exclude /HEAD -e "ssh ${ssh_options[*]}" \
    "$common_dir/" "$MAC_HOST:$checkout/.git/"
  rsync -a -e "ssh ${ssh_options[*]}" "$git_dir/index" "$MAC_HOST:$checkout/.git/index"
  if branch=$(git symbolic-ref -q HEAD); then head="ref: $branch"; else head=$(git rev-parse HEAD); fi
  printf '%s\n' "$head" | ssh "${ssh_options[@]}" "$MAC_HOST" "cat > $checkout/.git/HEAD"
  # A file deleted here stays on the Mac after a copy without --delete: there it is neither tracked nor ignored, and
  # here it is not at all. Untracked work copied from here is in both lists, and stays.
  stale=$(comm -13 <(git ls-files --others --exclude-standard | sort) \
    <(remote 'git ls-files --others --exclude-standard' | sort))
  stale=$(printf '%s\n%s\n' "$stale" "$(git ls-files --deleted)" | sed '/^$/d' | sort -u)
  if [ -n "$stale" ]; then
    echo "Removed on the Mac, as git deleted them here:"
    printf '%s\n' "$stale" | sed 's/^/  /'
    # shellcheck disable=SC2029
    printf '%s\n' "$stale" | tr '\n' '\0' | ssh "${ssh_options[@]}" "$MAC_HOST" "cd $checkout && xargs -0 rm -f --"
  fi
  echo "The Mac's checkout is this one: $(git log -1 --format='%h %s')"
}

dev_app() {
  local log=mac/build/dev-app.log seen=0 lines status
  if [ "$dry_run" = yes ]; then
    echo "dry run, would run mac/dev-app.sh $* on the Mac"
    return
  fi
  # Removing signs nothing, so it runs over SSH.
  if [ "${1:-}" = --remove ]; then
    remote "mac/dev-app.sh --remove"
    return
  fi
  remote "rm -f $log"
  case ${1:-} in
    "") remote "rm -f mac/build/dev-app.args" ;;
    --build-only) remote "mkdir -p mac/build && echo --build-only > mac/build/dev-app.args" ;;
    *) die "usage: ci/mac.sh dev [--build-only | --remove]" ;;
  esac
  # -g leaves the window behind whatever the maintainer has in front.
  remote "open -g -a Terminal mac/dev-app.command"
  echo "Running mac/dev-app.sh $* on the Mac, in a Terminal window; its log there is $checkout/$log"
  local deadline=$((SECONDS + ${MAC_RUN_MINUTES:-30} * 60))
  while :; do
    lines=$(remote "[ -f $log ] && sed -n '$((seen + 1)),\$p' $log || true")
    if [ -n "$lines" ]; then
      seen=$((seen + $(printf '%s\n' "$lines" | wc -l)))
      if status=$(printf '%s\n' "$lines" | sed -n 's/^exit \([0-9][0-9]*\)$/\1/p' | tail -n 1) && [ -n "$status" ]; then
        break
      fi
    fi
    [ "$SECONDS" -lt "$deadline" ] || die "the build on the Mac has not ended after ${MAC_RUN_MINUTES:-30} minutes; its log there is $checkout/$log"
    sleep 10
  done
  remote "tail -n 15 $log"
  return "$status"
}

# mac/release.sh in the maintainer's session, as dev_app runs dev-app.sh: VERSION and BUILD through build/release.env,
# which mac/release.command reads. A keychain dialog would wait for the maintainer, so one that opens is said at once.
release_app() {
  local usage="usage: ci/mac.sh release VERSION BUILD [--not-notarized | --unsigned]"
  local version=${1:?$usage} build=${2:?$usage} option=${3:-}
  local log=mac/build/release.log seen=0 lines status asked=no
  case $option in "" | --not-notarized | --unsigned) ;; *) die "$usage" ;; esac
  if [ "$dry_run" = yes ]; then
    echo "dry run, would run mac/release.sh $option on the Mac as $version, build $build"
    return
  fi
  local values
  values=$(printf 'VOX_NUBIS_VERSION=%q\nVOX_NUBIS_BUILD=%q\nVOX_RELEASE_OPTION=%q\n' "$version" "$build" "$option")
  # The profiles, where named here: exported, as release.command passes on only what release.env exports.
  [ -z "${APP_PROFILE:-}" ] || values+=$'\n'$(printf 'export APP_PROFILE=%q' "$APP_PROFILE")
  [ -z "${LOGIN_ITEM_PROFILE:-}" ] || values+=$'\n'$(printf 'export LOGIN_ITEM_PROFILE=%q' "$LOGIN_ITEM_PROFILE")
  remote "mkdir -p mac/build && rm -f $log && printf '%s\n' $(printf '%q' "$values") > mac/build/release.env"
  remote "open -g -a Terminal mac/release.command"
  echo "Running mac/release.sh $option on the Mac as $version (build $build), in a Terminal window"
  echo "  its log there is $checkout/$log"
  local deadline=$((SECONDS + ${MAC_RUN_MINUTES:-60} * 60))
  while :; do
    lines=$(remote "[ -f $log ] && sed -n '$((seen + 1)),\$p' $log || true")
    if [ -n "$lines" ]; then
      seen=$((seen + $(printf '%s\n' "$lines" | wc -l)))
      printf '%s\n' "$lines" | grep -E '^(notarization of|built |Vox Nubis\.app )' | sed 's/^/  /' || true
      if status=$(printf '%s\n' "$lines" | sed -n 's/^exit \([0-9][0-9]*\)$/\1/p' | tail -n 1) && [ -n "$status" ]; then
        break
      fi
    fi
    if [ "$asked" = no ] && remote "pgrep -x SecurityAgent >/dev/null"; then
      echo "  a keychain dialog is open on the Mac and waits for the maintainer"
      asked=yes
    fi
    [ "$SECONDS" -lt "$deadline" ] ||
      die "the release build on the Mac has not ended after ${MAC_RUN_MINUTES:-60} minutes; its log: $checkout/$log"
    sleep 15
  done
  remote "tail -n 12 $log"
  return "$status"
}

get_file() {
  local path=${1:?usage: ci/mac.sh get PATH DIRECTORY} directory=${2:?usage: ci/mac.sh get PATH DIRECTORY}
  mkdir -p "$directory"
  scp -q "${ssh_options[@]}" "$MAC_HOST:$checkout/$path" "$directory/"
  echo "$directory/$(basename "$path")"
}

put_file() {
  local file=${1:?usage: ci/mac.sh put FILE DIRECTORY} directory=${2:?usage: ci/mac.sh put FILE DIRECTORY}
  if [ "$dry_run" = yes ]; then
    echo "dry run, would copy $file to the Mac's $directory/"
    return
  fi
  remote "mkdir -p $(printf '%q' "$directory")"
  scp -q "${ssh_options[@]}" "$file" "$MAC_HOST:$checkout/$directory/"
}

case ${1:-} in
  sync) shift; sync_checkout "$@" ;;
  dev) shift; dev_app "$@" ;;
  release) shift; release_app "$@" ;;
  get) shift; get_file "$@" ;;
  put) shift; put_file "$@" ;;
  sh) shift; remote "$*" ;;
  *) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 2 ;;
esac
