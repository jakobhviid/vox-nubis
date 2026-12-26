#!/usr/bin/env bash
# Vox Nubis's releases (AGENTS.md, "Versioning"; ARCHITECTURE.md, "Releases", written for another project to follow).
# The pattern: a build is made once, on the maintainer's own machines, and the same files are then published to the beta
# channel, and later to the stable one, nothing built again. A build has a version (the release it is a candidate for,
# from the tags) and a build number (its UTC time to the minute, 202612251530), and nothing names a channel: not the
# files, the apps, the tags or the release names. Most builds are never published; they are what the lab runs. Each
# command ends in a line a step, ok or failed, with its time, its log's path and a failed step's error lines. What is
# Vox Nubis's own: Linux x86_64's tarball and Flatpak, built in the Fedora 44 toolbox; the Mac's disk image, built and
# notarized on the maintainer's Mac; the Homebrew tap jakobhviid/homebrew-tap; Sparkle's feed on the project's page.
#
#   ci/release.sh                the version the next build takes (ci/version.sh) and its notes since the last stable
#                                release
#   ci/release.sh build [REF] [--version X.Y.Z] [--vm] [--no-mac] [--no-gate]
#                                a build of REF (default develop), from a clean worktree of its commit: the green gate
#                                there (clippy, the tests, the catalogs, the portable crates for macOS); Linux
#                                x86_64's tarball and Flatpak in the toolbox, the Flatpak held to the tarball; and
#                                meanwhile the Mac's disk image, signed with Developer ID and notarized, on the
#                                maintainer's Mac in a Terminal window there (ci/mac.sh release), copied back. The
#                                version is ci/version.sh's, or --version for one the commits do not ask for; the
#                                build number is the build's UTC time. Both are built into the files ("2.0.0 (build
#                                202612251530)") and name them (vox-nubis-2.0.0-202612251530-x86_64.tar.gz). The
#                                files, SHA256SUMS of Linux's and a manifest (the commit, the version, the build
#                                number, the toolchains, every file's sha256) go into target/builds/VERSION-BUILD/,
#                                the steps' logs into its logs/. --vm then unpacks the tarball in the GNOME lab VM as
#                                tester would (`vm`); --no-mac and --no-gate make a build for the lab alone, which
#                                `publish` refuses
#   ci/release.sh publish BUILD beta|stable [--notes FILE] [--straight]
#                                the build's files, unchanged (their sha256s held to its manifest) and under the same
#                                names on both channels. BUILD is a build number, VERSION-BUILD, a folder, or
#                                `latest`. beta: the signed tag vX.Y.Z-build.BUILD on its commit (a pre-release, which
#                                sorts before vX.Y.Z; the commit must be on origin/develop), a GitHub pre-release "Vox
#                                Nubis X.Y.Z (build BUILD)" with notes from the commits, the vox-nubis@beta cask
#                                (version "X.Y.Z,BUILD"), and the appcast's item on Sparkle's beta channel
#                                (sparkle:version BUILD, shortVersionString X.Y.Z). stable: the signed tag vX.Y.Z on
#                                the same commit, a release of its own, "Vox Nubis X.Y.Z", with the same files as
#                                GitHub's Latest, the notes the maintainer approved (docs/releases/X.Y.Z.md, committed
#                                on develop; --notes FILE for another file), both casks, the appcast's item on no
#                                channel, and main moved to the commit; a build that was not on beta first only with
#                                --straight. Both sign the disk image for Sparkle here (ci/sign-mac-update.sh,
#                                VOX_NUBIS_SPARKLE_KEY, default ~/.config/vox-release/sparkle-ed25519.pem) and push
#                                to the gh-pages branch, which GitHub Pages serves: a beta the feed alone, a stable
#                                release the page with the feed
#   ci/release.sh page [--dry-run]
#                                the page and Sparkle's feed built again from the releases on GitHub and pushed to
#                                gh-pages, for a change to site/ that should not wait for a release
#   ci/release.sh vm [BUILD]     the build's tarball (default the latest) unpacked in the GNOME lab VM (GNOME_VM,
#                                default ind-vox-gnome-1) as tester would, into ~/.local/opt/vox-nubis
#   ci/release.sh builds         the builds in target/builds, oldest first, and where each was published
#   ci/release.sh check [REF]    check REF (HEAD when not given) from a clean worktree of it: the green gate, and the
#                                chat's contract tests against the lab's Nextcloud on Erebus (the lab-nextcloud-server
#                                skill)
#   ci/release.sh layout [BUNDLE]
#                                the packaging check: the tarball's files laid out in the toolbox, building nothing,
#                                against the Flatpak's manifest and the tap's casks as `publish` writes them
#                                (linux/packaging/layout-check.py), the casks' Mac part (and the one `publish` writes
#                                into a cask without one) against what mac/release.sh builds, and against the files of
#                                the Flatpak BUNDLE where one is given
#
# --dry-run, anywhere on the line, changes nothing outside this checkout: `publish` prints every tag, push, release,
# cask change (as a diff), commit and page it would make, and the appcast's item, in place of making them; `build`
# prints its steps. The Mac is reached with ci/mac.sh (MAC_HOST, from ci/.env.local) in a checkout of its own there
# (VOX_NUBIS_MAC_CHECKOUT, default Developer/Private/vox-nubis-release). Temporary files go into target/release-tmp
# unless TMPDIR says otherwise. The casks are changed in a clone of the tap (VOX_NUBIS_TAP_URL, by default
# git@github.com:jakobhviid/homebrew-tap.git), committed to its main and pushed; VOX_NUBIS_TAP_DIR names a copy of the
# tap for a rehearsal (--dry-run alone), changed in place. Adapted from Verso's (THIRD-PARTY-NOTICES.md).
set -euo pipefail
here=$PWD
cd "$(dirname "$0")/.."
root=$PWD

repository=jakobhviid/vox-nubis
tap_url=${VOX_NUBIS_TAP_URL:-git@github.com:jakobhviid/homebrew-tap.git}
# The two channels' casks (AGENTS.md, "Versioning"): stable's takes the releases, beta's the betas and the releases.
cask=Casks/vox-nubis.rb
beta_cask=Casks/vox-nubis@beta.rb
# A build's files, named by its version and build number, so two builds of one version never share a name, and a
# stable release carries its beta's files under the same names: Linux's x86_64 alone since 2.0.0 (ROADMAP.md; ARM
# desktops running Linux are few), the Mac's disk image (mac/release.sh names it so), and Sparkle's update file.
tarball_of() { echo "vox-nubis-$1-$2-x86_64.tar.gz"; }
bundle_of() { echo "vox-nubis-$1-$2-x86_64.flatpak"; }
disk_image_of() { echo "vox-nubis-$1-$2.dmg"; }
app_id=dev.hviid.VoxNubis
metainfo=linux/packaging/$app_id.metainfo.xml
sums=SHA256SUMS
builds_dir=$root/target/builds
# The lab's Nextcloud a release's contract tests run against, with ports of its own beside the everyday lab server's.
contract_instance=ind-vox-nc-release-1
contract_port=8380

usage() {
  echo "usage: ci/release.sh [build [REF] [--version X.Y.Z] [--vm] [--no-mac] [--no-gate] |" \
    "publish BUILD beta|stable [--notes FILE] [--straight] | vm [BUILD] | builds | check [REF] | layout [BUNDLE]]" \
    "[--dry-run]" >&2
  exit 2
}

dry_run=no
to_vm=no
with_mac=yes
with_gate=yes
straight=no
given_version=""
notes_file=""
arguments=()
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry_run=yes ;;
    -h | --help) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0"; exit 0 ;;
    --vm) to_vm=yes ;;
    --no-mac) with_mac=no ;;
    --no-gate) with_gate=no ;;
    --straight) straight=yes ;;
    --version) given_version=${2:-}; [ -n "$given_version" ] || usage; shift ;;
    --notes) [ -n "${2:-}" ] || usage; notes_file=$(cd "$here" && realpath -m -- "$2"); shift ;;
    -*) usage ;;
    *) arguments+=("$1") ;;
  esac
  shift
done
set -- ${arguments[@]+"${arguments[@]}"}

die() {
  echo "ci/release.sh: $*" >&2
  exit 1
}

# Make a change outside this checkout, or with --dry-run print it.
change() {
  if [ "$dry_run" = yes ]; then
    printf 'dry run, would run:'
    printf ' %q' "$@"
    printf '\n'
  else
    "$@"
  fi
}

# Temporary files go into the checkout's own folder unless TMPDIR says otherwise: the workstation's /tmp is small and
# shared.
export TMPDIR=${TMPDIR:-$root/target/release-tmp}
mkdir -p "$TMPDIR"

# Room for a step that builds, before it starts rather than halfway through: GIGABYTES free where TMPDIR is and where
# the files go.
need_space() {
  local gigabytes=$1 folder free
  for folder in "$TMPDIR" "$root/target"; do
    free=$(df -Pk "$folder" | awk 'NR == 2 { print int($4 / 1048576) }')
    [ "$free" -ge "$gigabytes" ] || die "$free GB free in $folder; this step needs $gigabytes GB"
  done
}

# Whether version $1 comes after $2: by their numbers, and a release after its own pre-releases.
above() {
  local new=${1%%-*} old=${2%%-*}
  if [ "$new" = "$old" ]; then
    [[ $2 == *-* ]] || return 1
    [[ $1 != *-* ]] || [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$1" ]
  else
    [ "$(printf '%s\n%s\n' "$new" "$old" | sort -V | tail -n 1)" = "$new" ]
  fi
}

# Whether the tag's release is published; where GitHub cannot be asked, it is taken as published.
published() {
  local answer
  answer=$(gh release view "$1" --repo "$repository" --json isDraft --jq .isDraft 2>&1) || {
    [[ $answer == *"not found"* ]] && return 1
    return 0
  }
  [ "$answer" = false ]
}

# The last stable release before COMMIT (or at it, with `at`) whose release was published: a beta is a step towards
# its release, so a build's notes hold all the release will since the last one.
previous_stable() {
  local commit=$1 exclude=(--exclude 'v*-*') tag start="$1^"
  [ "${2:-}" != at ] || start=$commit
  while tag=$(git describe --tags --abbrev=0 --match 'v[0-9]*' ${exclude[@]+"${exclude[@]}"} "$start" 2>/dev/null); do
    published "$tag" && { echo "$tag"; return; }
    exclude+=(--exclude "$tag")
  done
}

# Where a build's notes count from: the last stable release, or before the first one the first published beta before
# COMMIT; none where there is neither, whose notes would be the whole history.
notes_base() {
  local commit=$1 tag
  tag=$(previous_stable "$commit")
  [ -z "$tag" ] || { echo "$tag"; return; }
  git rev-parse --quiet --verify "$commit^" >/dev/null || return 0
  for tag in $(git tag --list 'v[0-9]*' --sort=v:refname --merged "$commit^"); do
    published "$tag" && { echo "$tag"; return; }
  done
  return 0
}

signed_in_to_github() {
  gh auth status >/dev/null 2>&1 || die "gh is not signed in to GitHub (gh auth login, or GH_TOKEN)"
}

# Run a build step in Fedora 44, against the libraries the tarball is made for: in the toolbox `vox-nubis` (AGENTS.md,
# "Development environment"; VOX_NUBIS_TOOLBOX names another), with the linker overrides a global zig linker needs, or
# directly where this already runs in a container (the toolbox itself).
in_build_environment() {
  if [ -e /run/.containerenv ] || [ -e /.dockerenv ] || ! command -v toolbox >/dev/null; then
    "$@"
  else
    toolbox run --container "${VOX_NUBIS_TOOLBOX:-vox-nubis}" env \
      VOX_NUBIS_TARGET_ROOT="${VOX_NUBIS_TARGET_ROOT:-}" VOX_NUBIS_VERSION="${VOX_NUBIS_VERSION:-}" \
      VOX_NUBIS_BUILD="${VOX_NUBIS_BUILD:-}" VOX_NUBIS_LAYOUT_ONLY="${VOX_NUBIS_LAYOUT_ONLY:-}" \
      VOX_NUBIS_METAINFO="${VOX_NUBIS_METAINFO:-}" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-}" TMPDIR="${TMPDIR:-/tmp}" \
      CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc CC_x86_64_unknown_linux_gnu=cc \
      CXX_x86_64_unknown_linux_gnu=c++ AR_x86_64_unknown_linux_gnu=ar \
      bash -c 'cd "$1" || exit 1; shift; [ -n "$CARGO_TARGET_DIR" ] || unset CARGO_TARGET_DIR; exec "$@"' _ "$PWD" "$@" </dev/null
  fi
}

suggest() {
  [ $# -eq 0 ] || usage
  local version base notes
  version=$(ci/version.sh)
  echo "The next build of $(git log -1 --format='%h %s' HEAD): $version (ci/release.sh build)"
  base=$(notes_base HEAD)
  [ -n "$base" ] || { echo; echo "The first release: its notes point to the README's Status."; return; }
  notes=$(ci/release-notes.sh --platform linux "$base" HEAD)
  echo
  echo "Its notes, since $base:"
  echo
  printf '%s\n' "${notes:-(nothing users see changed)}"
}

# The stages' steps: each with a log of its own in step_logs, a line when it ends, and a line in the summary.
step_logs=""
steps_failed=no
summary_lines=()

minutes() { printf '%dm %02ds' $(($1 / 60)) $(($1 % 60)); }

# The lines of a log that say why a step failed, quoted: the compilers', the tools', the scripts' own.
why() {
  [ -f "$1" ] || return 0
  grep -E 'error(:|\[)|^error|[Ee]rror:|FAILED|failed|Traceback|fatal|refused|denied|^ci/[a-z]+\.sh: |panicked' "$1" |
    grep -v -E ' 0 failed|^  +(ok|skipped) ' | tail -n 8 | sed 's/^/            > /'
}

# record NAME STATUS SECONDS: a step's line, and for a failed one the lines that say why.
record() {
  local name=$1 status=$2 took=$3 log=$step_logs/$1.log line state=ok
  [ "$status" -eq 0 ] || { state=failed; steps_failed=yes; }
  line=$(printf '  %-8s %-10s %8s  %s' "$state" "$name" "$(minutes "$took")" "$log")
  echo "$line"
  summary_lines+=("$line")
  if [ "$status" -ne 0 ]; then
    local reasons
    reasons=$(why "$log")
    [ -z "$reasons" ] || { echo "$reasons"; summary_lines+=("$reasons"); }
  fi
}

# step NAME COMMAND...: run it once every step before it passed, in a subshell of its own, so `set -e` holds in it and
# a `die` ends the step, not the command.
step() {
  local name=$1 start=$SECONDS status=0
  shift
  if [ "$steps_failed" = yes ]; then
    printf '  skipped  %s\n' "$name"
    summary_lines+=("$(printf '  skipped  %s' "$name")")
    return 0
  fi
  ("$@") > "$step_logs/$name.log" 2>&1 &
  wait $! || status=$?
  record "$name" "$status" $((SECONDS - start))
}

# A step that runs beside the others (the Mac's), started here and waited for with `wait_background`.
background_pid=""
background_name=""
background_start=0
start_background() {
  background_name=$1
  shift
  background_start=$SECONDS
  ("$@") > "$step_logs/$background_name.log" 2>&1 &
  background_pid=$!
  printf '  started  %-10s beside the others, its log %s\n' "$background_name" "$step_logs/$background_name.log"
}
wait_background() {
  local status=0
  [ -n "$background_pid" ] || return 0
  wait "$background_pid" || status=$?
  background_pid=""
  record "$background_name" "$status" $((SECONDS - background_start))
}

summarize() {
  echo
  echo "Summary of $1, $(minutes "$SECONDS"), its logs in $step_logs:"
  printf '%s\n' "${summary_lines[@]}"
  [ "$steps_failed" = no ]
}

# A clean worktree of COMMIT at PATH, made again each time at the same path, so Cargo takes Vox Nubis's own crates for
# the same ones from build to build.
fresh_worktree() {
  local path=$1 commit=$2
  git -C "$root" worktree remove --force "$path" 2>/dev/null || true
  rm -rf "$path"
  git -C "$root" worktree prune
  mkdir -p "$(dirname "$path")"
  git -C "$root" worktree add --quiet --detach "$path" "$commit"
}

# AGENTS.md's green gate in the worktree WORK: clippy (warnings are errors), the tests and the translations' catalogs
# in the toolbox, then the portable crates for macOS in a container with rustup (Fedora's Rust has no rustup).
gate_in() {
  local work=$1 engine
  echo "clippy, the tests and the catalogs, in the toolbox"
  (cd "$work" && CARGO_TARGET_DIR="$root/target/release-cache/check" in_build_environment bash -c \
    'cargo clippy -q --workspace --all-targets -- -D warnings && cargo test -q --workspace && python3 -I po/i18n.py check && python3 -I ci/docs-check.py') ||
    die "the gate failed"
  echo "the portable crates for macOS (aarch64-apple-darwin), in a container with rustup"
  engine=$(command -v podman || command -v docker) || die "podman or docker checks the portable crates for macOS"
  mkdir -p "$root/target/release-cache/check-darwin" "$root/target/release-cache/check-registry"
  "$engine" run --rm --security-opt label=disable -v "$work:/src:ro" -v "$root/target/release-cache/check-darwin:/target" \
    -v "$root/target/release-cache/check-registry:/usr/local/cargo/registry" -w /src docker.io/library/rust:1 bash -c \
    'rustup target add aarch64-apple-darwin >/dev/null 2>&1 && CARGO_TARGET_DIR=/target cargo check -q --locked \
       -p talk-api -p vox-core --no-default-features --target aarch64-apple-darwin' ||
    die "the portable crates do not build for macOS"
  echo "the gate passed"
}

# The chat's contract tests against the lab's Nextcloud on Erebus, warm from its snapshot where it is there, reached
# through a tunnel to this host; the server stays up, warm, for the next release (AGENTS.md, "Testing on Erebus"). The
# lab's scripts run from this checkout, which has Erebus beside it; the tests from the worktree.
check_contract() {
  local worktree=$1 env=$root/lab/nextcloud-server/.env.$contract_instance.local status=0
  NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/up.sh
  [ -f "$env" ] || NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/seed.sh
  NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/tunnel.sh open
  (cd "$worktree" && CARGO_TARGET_DIR="$root/target/release-cache/check" in_build_environment bash -c \
    'set -a; . "$1"; set +a
     cargo test -q -p talk-api --test contract -- --ignored --test-threads=1 &&
     cargo test -q -p vox-core --test session_contract -- --ignored --test-threads=1' _ "$env") || status=$?
  NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/tunnel.sh close
  [ "$status" -eq 0 ] || die "the contract tests failed against $contract_instance"
}

check() {
  [ $# -le 1 ] || usage
  local commit worktree=${XDG_CACHE_HOME:-$HOME/.cache}/vox-nubis-check/vox-nubis
  commit=$(git rev-parse --verify --quiet "${1:-HEAD}^{commit}") || die "no commit ${1:-HEAD} here"
  need_space 10
  echo "Checking $(git log -1 --format='%h %s' "$commit")"
  # A `feat` or `fix` with no platform in its scope reaches every platform's notes (AGENTS.md, "Versioning"): those
  # since the last tag are listed, to be sure each is for every platform.
  local last unscoped
  if last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' "$commit" 2>/dev/null); then
    unscoped=$(git log --no-merges --format='  %h %s' "$last..$commit" | grep -E '^  [0-9a-f]+ (feat|fix)(\([^)]*\))?!?: ' |
      grep -v -E '^  [0-9a-f]+ [a-z]+\([^)]*(linux|mac)[^)]*\)' || true)
    [ -z "$unscoped" ] || printf 'For every platform, as their scope names none; scope those that are not:\n%s\n' "$unscoped"
  fi
  # Its paths written into the trap now: the trap runs after this returns, when its locals are gone.
  trap "git -C '$root' worktree remove --force '$worktree' 2>/dev/null || true" EXIT
  fresh_worktree "$worktree" "$commit"
  SECONDS=0
  step_logs=$root/target/release-logs/check-$(date +%Y%m%d-%H%M%S)
  mkdir -p "$step_logs"
  step gate gate_in "$worktree"
  step contract check_contract "$worktree"
  summarize "the checks of $(git rev-parse --short "$commit")"
}

# The casks in a clone of the tap, if there is one beside this checkout: the layout holds the tarball to them.
tap_casks() {
  local folder=${VOX_NUBIS_TAP_DIR:-$root/../homebrew-tap}
  [ ! -f "$folder/$cask" ] || echo "$folder/$cask"
  [ ! -f "$folder/$beta_cask" ] || echo "$folder/$beta_cask"
}

# A Flatpak bundle's files, the app's /app, checked out into FOLDER/app/files with ostree alone: a bundle is an OSTree
# static delta from nothing, which brings its one commit into a repository of its own.
bundle_files() {
  local bundle_file=$1 folder=$2 commit
  command -v ostree >/dev/null || die "ostree reads a bundle's files"
  rm -rf "$folder"
  mkdir -p "$folder"
  ostree init --repo="$folder/repo" --mode=bare-user-only
  ostree static-delta apply-offline --repo="$folder/repo" "$bundle_file"
  commit=$(cd "$folder/repo/objects" && find . -name '*.commit' | sed -E 's|^\./([0-9a-f]{2})/([0-9a-f]{62})\.commit$|\1\2|')
  [ "$(wc -w <<<"$commit")" -eq 1 ] || die "$bundle_file is not a Flatpak bundle of one commit"
  ostree checkout --repo="$folder/repo" --user-mode "$commit" "$folder/app"
  rm -rf "$folder/repo"
}

# The packaging check: the files the tarball lays out, with a stand-in for the window, in the toolbox, against the
# Flatpak's manifest and the tap's casks; and with BUNDLE, against a built Flatpak's files too.
layout() {
  [ $# -le 1 ] || usage
  local folder=$TMPDIR/layout casks bundle_file=${1:-}
  [ -z "$bundle_file" ] || [ -f "$bundle_file" ] || die "no bundle $bundle_file"
  rm -rf "$folder"
  mkdir -p "$folder"
  mapfile -t casks < <(tap_casks)
  [ ${#casks[@]} -gt 0 ] || echo "No clone of the tap beside this checkout (VOX_NUBIS_TAP_DIR): the casks are not checked"
  echo "Laying out the tarball's files, building nothing, in $folder"
  VOX_NUBIS_LAYOUT_ONLY=1 VOX_NUBIS_VERSION=$(ci/version.sh) \
    in_build_environment linux/packaging/vox-nubis-tarball.sh "$folder/tarball" > "$folder/layout.log" 2>&1 || {
    tail -n 15 "$folder/layout.log"
    die "the tarball's files could not be laid out"
  }
  # The casks as the next `publish` writes them (ci/cask.py, the URLs and the restart steps; the tap's own artifacts as
  # they are), and the Mac's part it writes into a cask that has none, held to what mac/release.sh builds.
  local file moved=() placeholder
  placeholder=$(printf '0%.0s' {1..64})
  mkdir -p "$folder/casks"
  for file in ${casks[@]+"${casks[@]}"}; do
    python3 -I ci/cask.py "$file" --version 0.0.0 000000000000 --channel beta --linux "$placeholder" \
      --mac "$placeholder" > "$folder/casks/$(basename "$file")" || die "ci/cask.py could not move $file"
    moved+=("$folder/casks/$(basename "$file")")
  done
  python3 -I ci/cask.py --mac-part > "$folder/mac-part.rb"
  python3 -I linux/packaging/layout-check.py linux/packaging/flatpak/dev.hviid.VoxNubis.yml "$folder/tarball/vox-nubis" \
    ${moved[@]+"${moved[@]}"} "$folder/mac-part.rb" || die "the packaging check failed"
  [ -n "$bundle_file" ] || return 0
  echo "The bundle's files, against the tarball's"
  bundle_files "$bundle_file" "$folder/bundle"
  python3 -I linux/packaging/layout-check.py --bundle "$folder/bundle/app/files" "$folder/tarball/vox-nubis" ||
    die "the bundle does not agree with the tarball"
}

# The build's `<releases>` in the AppStream metadata FILE (linux/packaging/metainfo-releases.py): its own version,
# dated the build's day and described by its notes since BASE, then the published stable releases before it, each
# with its date and a link to its release. No beta is named: the files are the same on beta and on stable.
release_metainfo() {
  local version=$1 base=$2 commit=$3 file=$4 notes earlier date releases=()
  notes=$TMPDIR/metainfo-notes.md
  if [ -z "$base" ]; then
    echo "The first release of Vox Nubis." > "$notes"
  else
    ci/release-notes.sh --platform linux "$base" "$commit" > "$notes"
  fi
  releases+=("v$version=$(date -u +%F)")
  for earlier in $(git tag --list 'v[0-9]*' --exclude 'v*-*' --sort=-v:refname --merged "$commit"); do
    [ "$earlier" != "v$version" ] || continue
    above "$version" "${earlier#v}" || continue
    published "$earlier" || continue
    date=$(git for-each-ref --format='%(creatordate:short)' "refs/tags/$earlier")
    releases+=("$earlier=$date")
  done
  python3 -I linux/packaging/metainfo-releases.py "$file" --notes "$notes" \
    --details "https://github.com/$repository/releases/tag/" --unpublished "${releases[@]}"
  rm -f "$notes"
}

# Linux's tarball of the worktree WORK into OUT, the build's `<releases>` written into its AppStream metadata first,
# named by the version and build number; and the Flatpak's source from the same tree and metadata into SOURCE.
linux_tarball() {
  local work=$1 version=$2 build=$3 commit=$4 out=$5 source=$6 base
  base=$(notes_base "$commit")
  echo "Notes since ${base:-the start}; the AppStream metadata's <releases>"
  release_metainfo "$version" "$base" "$commit" "$work/$metainfo"
  (cd "$work" && in_build_environment bash -c \
    'if command -v appstreamcli >/dev/null; then appstreamcli validate --no-net "$1"; else echo "no appstreamcli"; fi' \
    _ "$metainfo")
  (cd "$work" && in_build_environment linux/packaging/vox-nubis-tarball.sh "$out")
  mv "$out/vox-nubis-x86_64.tar.gz" "$out/$(tarball_of "$version" "$build")"
  # The tree the script packed stays out of the build's files.
  rm -rf "$out/vox-nubis" "$source"
  (cd "$work" && VOX_NUBIS_METAINFO=$work/$metainfo in_build_environment linux/packaging/flatpak/source-archive.sh "$source")
}

# The Flatpak from SOURCE in a container (build.sh --from), its files held to the tarball's, byte for byte but the
# window (layout-check.py --bundle), then SHA256SUMS of Linux's two files.
linux_flatpak() {
  local work=$1 version=$2 build=$3 source=$4 out=$5 tarball bundle
  tarball=$(tarball_of "$version" "$build")
  bundle=$(bundle_of "$version" "$build")
  (cd "$work" && linux/packaging/flatpak/build.sh --from "$source" "$out")
  mv "$out/vox-nubis-x86_64.flatpak" "$out/$bundle"
  echo "The bundle's files, against the tarball's"
  bundle_files "$out/$bundle" "$TMPDIR/flatpak-files"
  (cd "$work" && python3 -I linux/packaging/layout-check.py --bundle "$TMPDIR/flatpak-files/app/files" "$out/$tarball") ||
    die "the bundle does not agree with the tarball"
  rm -rf "$TMPDIR/flatpak-files" "$source"
  (cd "$out" && sha256sum "$tarball" "$bundle" > "$sums")
  cat "$out/$sums"
}

# The Mac's settings, from ci/.env.local: MAC_HOST and MAC_SSH_OPTIONS, and the build's own checkout there.
mac_environment() {
  if [ -z "${MAC_HOST:-}" ] && [ -f "$root/ci/.env.local" ]; then
    set -a
    # shellcheck source=/dev/null
    . "$root/ci/.env.local"
    set +a
  fi
  [ -n "${MAC_HOST:-}" ] || die "MAC_HOST is not set (ci/.env.local, the mac-dev skill)"
  export MAC_HOST MAC_SSH_OPTIONS="${MAC_SSH_OPTIONS:-}" MAC_CHECKOUT=${VOX_NUBIS_MAC_CHECKOUT:-Developer/Private/vox-nubis-release}
}

# The Mac's disk image of the worktree WORK, as VERSION and build BUILD, into OUT: the worktree copied to the build's
# own checkout on the Mac (never the everyday one), the signing team and the API key's IDs copied there on the Mac from
# Verso's checkout where it has none (the mac-dev skill), mac/release.sh in a Terminal window (ci/mac.sh release), and
# the disk image copied back, its sha256 held to the Mac's.
mac_disk_image() {
  local work=$1 version=$2 build=$3 out=$4 image there here
  image=$(disk_image_of "$version" "$build")
  mac_environment
  echo "The Mac's checkout: $MAC_CHECKOUT"
  "$root/ci/mac.sh" sh true >/dev/null || die "the Mac is not reached ($MAC_HOST): asleep or away?"
  MAC_SYNC_SOURCE=$work "$root/ci/mac.sh" sync
  "$root/ci/mac.sh" sh 'mkdir -p mac/Config
    [ -f mac/.env.local ] || cp ~/Developer/Private/verso/mac/.env.local mac/.env.local
    [ -f mac/Config/Local.xcconfig ] || cp ~/Developer/Private/verso/mac/Config/Local.xcconfig mac/Config/Local.xcconfig'
  "$root/ci/mac.sh" sh 'echo "macOS $(sw_vers -productVersion)"; DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcodebuild -version | head -n 1
    PATH="$(brew --prefix rustup 2>/dev/null)/bin:$PATH" rustc --version' > "$out/logs/mac-toolchain.txt"
  "$root/ci/mac.sh" release "$version" "$build"
  "$root/ci/mac.sh" get "mac/build/release/$image" "$out" >/dev/null
  "$root/ci/mac.sh" get mac/build/release.log "$TMPDIR" >/dev/null
  mv "$TMPDIR/release.log" "$out/logs/mac-release.log"
  there=$("$root/ci/mac.sh" sh "shasum -a 256 mac/build/release/$image" | cut -d' ' -f1)
  here=$(sha256sum "$out/$image" | cut -d' ' -f1)
  [ "$there" = "$here" ] || die "the disk image copied back is not the Mac's ($here, there $there)"
  grep -q 'built .* (signed and notarized)$' "$out/logs/mac-release.log" || die "the Mac's log does not say signed and notarized"
  echo "$image, signed and notarized: $here"
}

# What the build is: its commit, version, build number, toolchains, gate, and every file's sha256 and size, as JSON.
write_manifest() {
  local out=$1 commit=$2 ref=$3 version=$4 build=$5 gate=$6 rust fedora runtime
  rust=$(in_build_environment rustc --version 2>/dev/null || echo unknown)
  fedora=$(in_build_environment sh -c '. /etc/os-release && echo "$PRETTY_NAME"' 2>/dev/null || echo unknown)
  runtime=$(sed -n 's/^runtime-version: *//p' linux/packaging/flatpak/dev.hviid.VoxNubis.yml | tr -d "'\"")
  python3 -I - "$out" "$commit" "$ref" "$version" "$build" "$gate" "$rust" "$fedora" "GNOME $runtime" <<'PYTHON'
import hashlib, json, sys
from datetime import datetime, timezone
from pathlib import Path
out, commit, ref, version, build, gate, rust, fedora, runtime = sys.argv[1:]
folder = Path(out)
files = {}
for path in sorted(folder.iterdir()):
    if path.is_file() and path.name != "manifest.json":
        files[path.name] = {"sha256": hashlib.sha256(path.read_bytes()).hexdigest(), "size": path.stat().st_size}
toolchains = {"linux": {"rust": rust, "system": fedora, "flatpak_runtime": runtime}}
mac = folder / "logs" / "mac-toolchain.txt"
if mac.exists():
    toolchains["mac"] = [line for line in mac.read_text().splitlines() if line.strip()]
signing = []
log = folder / "logs" / "mac-release.log"
if log.exists():
    signing = [line.strip() for line in log.read_text().splitlines()
               if line.startswith(("notarization of", "built ", "Vox Nubis.app ")) or "source=Notarized" in line or ": accepted" in line]
manifest = {"commit": commit, "ref": ref, "version": version, "build": build,
            "made": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"), "gate": gate,
            "toolchains": toolchains, "mac_signing": signing, "files": files}
(folder / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
print(json.dumps(manifest, indent=2))
PYTHON
}

# A build's folder by its name (VERSION-BUILD), its path, or `latest`.
build_folder() {
  local name=${1:-latest} folder
  if [ "$name" = latest ]; then
    folder=$(find "$builds_dir" -mindepth 2 -maxdepth 2 -name manifest.json -printf '%h\n' 2>/dev/null | sort -V | tail -n 1)
  elif [ -d "$here/$name" ] || [ -d "$name" ]; then
    folder=$(cd "$here" && cd "$name" && pwd)
  elif [[ $name =~ ^[0-9]{12}$ ]]; then
    folder=$(find "$builds_dir" -mindepth 1 -maxdepth 1 -type d -name "*-$name" 2>/dev/null | head -n 1)
  else
    folder=$builds_dir/$name
  fi
  [ -n "$folder" ] && [ -f "$folder/manifest.json" ] || die "no build ${name} (ci/release.sh builds lists them)"
  echo "$folder"
}

# A value of a build's manifest: `ci/release.sh` reads it with python, as jq may not be there.
manifest_value() {
  python3 -I -c 'import json, sys
value = json.load(open(sys.argv[1]))
for key in sys.argv[2:]:
    value = value.get(key, "") if isinstance(value, dict) else ""
print(value if not isinstance(value, (dict, list)) else json.dumps(value))' "$1/manifest.json" "${@:2}"
}

# The build's tarball unpacked as tester would, into ~/.local/opt/vox-nubis in the GNOME lab VM (the lab-desktop-vm
# skill). That leaves deploy.sh's /opt/vox-nubis and launcher entry alone, which other checks may run.
to_vm() {
  local out=$1 vm=${GNOME_VM:-ind-vox-gnome-1} erebus home=/home/tester tarball
  erebus=${EREBUS_DIR:-$(cd "$root/.." && pwd)/erebus}
  tarball=$(cd "$out" && ls vox-nubis-*-x86_64.tar.gz 2>/dev/null | head -n 1)
  [ -n "$tarball" ] || die "no tarball in $out"
  [ "$("$erebus/bin/incus" list --project lab --format csv --columns s "^$vm\$" </dev/null)" = RUNNING ] ||
    die "the GNOME lab VM $vm is not running: lab/gnome-vm/up.sh (the lab-desktop-vm skill)"
  "$erebus/bin/incus" file push --project lab "$out/$tarball" "$vm/tmp/$tarball" --mode 0644 </dev/null
  "$erebus/bin/incus" exec --project lab "$vm" -- su - tester -c \
    "mkdir -p ~/.local/opt && rm -rf ~/.local/opt/vox-nubis && tar -xzf /tmp/$tarball -C ~/.local/opt" </dev/null
  "$erebus/bin/incus" exec --project lab "$vm" -- rm -f "/tmp/$tarball" </dev/null
  echo "Installed in $vm as $home/.local/opt/vox-nubis: lab/gnome-vm/run-in-session.sh -d $home/.local/opt/vox-nubis/bin/vox-nubis"
}

vm() {
  [ $# -le 1 ] || usage
  to_vm "$(build_folder "${1:-latest}")"
}

build() {
  [ $# -le 1 ] || usage
  local ref=${1:-develop} commit version build id out work source gate=passed
  [ "$with_gate" = yes ] || gate=skipped
  if [ "$dry_run" = yes ]; then
    echo "dry run, would build $ref: the gate$([ "$with_gate" = yes ] || echo ' (skipped)'), Linux's tarball and Flatpak," \
      "$([ "$with_mac" = yes ] && echo "the Mac's disk image on the Mac" || echo 'no disk image')," \
      "the manifest$([ "$to_vm" = yes ] && echo ', then the tarball on the GNOME VM') into $builds_dir/VERSION-BUILD"
    return
  fi
  need_space 15
  git fetch --quiet --tags origin 2>/dev/null || echo "origin not reached: the tags here number the build"
  commit=$(git rev-parse --verify --quiet "$ref^{commit}") || die "no commit $ref here"
  work=${XDG_CACHE_HOME:-$HOME/.cache}/vox-nubis-release/vox-nubis
  source=$TMPDIR/flatpak-source
  # Its paths written into the trap now; it also stops the Mac's step where this ends early.
  trap "[ -z \"\${background_pid:-}\" ] || kill \"\$background_pid\" 2>/dev/null || true
    git -C '$root' worktree remove --force '$work' 2>/dev/null || true" EXIT
  fresh_worktree "$work" "$commit"
  # The commit's own rules number it; a version given (a major the commits do not ask for) holds instead.
  version=${given_version:-$(cd "$work" && ci/version.sh)}
  version=${version%%-*}
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "$version is not a version (X.Y.Z)"
  if git rev-parse --quiet --verify "refs/tags/v$version" >/dev/null &&
    [ "$(git rev-parse "v$version^{commit}")" != "$commit" ]; then
    die "$version is released already (v$version): a build of a later commit is a later version (--version)"
  fi
  # The build number, the UTC minute (202612251530); a second build in one minute waits for the next.
  while :; do
    build=$(date -u +%Y%m%d%H%M)
    id=$version-$build
    out=$builds_dir/$id
    [ -e "$out" ] || break
    sleep 5
  done
  mkdir -p "$out/logs"
  step_logs=$out/logs
  export VOX_NUBIS_VERSION=$version VOX_NUBIS_BUILD=$build
  export VOX_NUBIS_TARGET_ROOT=${VOX_NUBIS_TARGET_ROOT:-$root/target/release-cache}
  mkdir -p "$VOX_NUBIS_TARGET_ROOT"
  echo "Building $(git log -1 --format='%h %s' "$commit") as Vox Nubis $version (build $build), into $out"
  SECONDS=0
  [ "$with_mac" = no ] || start_background mac mac_disk_image "$work" "$version" "$build" "$out"
  [ "$with_gate" = no ] || step gate gate_in "$work"
  step tarball linux_tarball "$work" "$version" "$build" "$commit" "$out" "$source"
  step flatpak linux_flatpak "$work" "$version" "$build" "$source" "$out"
  wait_background
  if [ "$steps_failed" = no ]; then
    step manifest write_manifest "$out" "$commit" "$ref" "$version" "$build" "$gate"
  else
    echo "  not a build: a step failed, so no manifest; its files and logs stay in $out"
  fi
  [ "$to_vm" = no ] || step vm to_vm "$out"
  summarize "the build $id"
}

builds() {
  [ $# -eq 0 ] || usage
  local folder
  for folder in $(find "$builds_dir" -mindepth 2 -maxdepth 2 -name manifest.json -printf '%h\n' 2>/dev/null | sort -V); do
    printf '%-24s %s  gate %-7s %s\n' "$(basename "$folder")" "$(manifest_value "$folder" commit | cut -c1-10)" \
      "$(manifest_value "$folder" gate)" "$( [ -f "$folder/published" ] && tr '\n' ' ' < "$folder/published" || echo 'not published')"
  done
}

# The files of a build that a release carries, in the order they are uploaded: the same names on beta and on stable.
release_files() {
  local version=$1 build=$2
  echo "$(tarball_of "$version" "$build")" "$(bundle_of "$version" "$build")" "$sums" "$(disk_image_of "$version" "$build")" \
    "$(disk_image_of "$version" "$build").update"
}

# Each file of the build as its manifest says it was made: no file changed since.
held_to_manifest() {
  local out=$1 version=$2 build=$3 file expected actual
  for file in $(release_files "$version" "$build"); do
    [[ $file != *.update ]] || continue
    [ -f "$out/$file" ] || die "the build has no $file"
    expected=$(manifest_value "$out" files "$file" | python3 -I -c 'import json, sys; print(json.loads(sys.stdin.read() or "{}").get("sha256", ""))')
    actual=$(sha256sum "$out/$file" | cut -d' ' -f1)
    [ -n "$expected" ] && [ "$expected" = "$actual" ] || die "$file is not the file the build made ($actual, the manifest $expected)"
  done
  (cd "$out" && sha256sum --check --quiet "$sums") || die "the build's $sums does not match its files"
}

# The disk image signed for Sparkle: an Ed25519 signature over the whole file and the build number, beside it as
# DMG.update (ci/sign-mac-update.sh). The signature is the same each time, so a stable release made from a beta's build
# carries the beta's update file as it was.
sparkle_update() {
  local out=$1 version=$2 build=$3 key dmg fresh
  key=${VOX_NUBIS_SPARKLE_KEY:-$HOME/.config/vox-release/sparkle-ed25519.pem}
  [ -f "$key" ] || die "no Sparkle key at $key (VOX_NUBIS_SPARKLE_KEY)"
  dmg=$out/$(disk_image_of "$version" "$build")
  fresh=$TMPDIR/$(basename "$dmg")
  rm -f "$fresh" "$fresh.update"
  ln -s "$dmg" "$fresh"
  ci/sign-mac-update.sh "$fresh" "$key" "$build" >/dev/null
  rm -f "$fresh"
  if [ -f "$dmg.update" ] && ! cmp -s "$dmg.update" "$fresh.update"; then
    rm -f "$fresh.update"
    die "the build's $(basename "$dmg").update differs from the signature made now"
  fi
  mv "$fresh.update" "$dmg.update"
  echo "Signed for Sparkle: $(basename "$dmg").update (build $build)"
}

# A build's beta tag: its version as a pre-release with its build number, v2.0.0-build.202612251530, which sorts
# before v2.0.0 and which ci/version.sh reads as leading to 2.0.0.
beta_tag_of() { echo "v$1-build.$2"; }

# The Mac's notes of a beta: the Mac's changes since the last Mac release before it, beta or stable, so each beta says
# what it brings (ci/release-notes.sh --platform mac).
mac_notes_since() {
  local tag=$1 commit=$2 stable_only=$3 previous notes filter='select(.isPrerelease | not) |'
  [ "$stable_only" = yes ] || filter=''
  previous=$(gh release list --repo "$repository" --limit 50 --json tagName,isDraft,isPrerelease \
    --jq ".[] | select(.isDraft | not) | $filter select(.tagName != \"$tag\") | .tagName" | while read -r earlier; do
      if gh release view "$earlier" --repo "$repository" --json assets --jq '.assets[].name' |
        grep -E '^vox-nubis-.*\.dmg$' >/dev/null; then
        echo "$earlier"
        break
      fi
    done) || true
  if [ -n "$previous" ]; then
    notes=$(ci/release-notes.sh --platform mac "$previous" "$commit")
    printf '%s\n' "${notes:-Since ${previous#v}: nothing on the Mac changed.}"
  else
    echo "The first release of Vox Nubis for the Mac: [what it does](https://github.com/$repository#status)."
  fi
}

# A release's text: for a beta, each platform's way to install it and its changes from the commits (the Mac's since
# the last Mac release, Linux's since the last stable one); for a stable release, the maintainer's notes, then how
# to install it under "Installing" (site/build.py takes the update window's notes from either). The build's number and
# commit end both.
release_text() {
  local channel=$1 tag=$2 version=$3 build=$4 commit=$5 notes=${6:-} base mac_install linux_install linux_notes
  local tarball bundle
  tarball=$(tarball_of "$version" "$build")
  bundle=$(bundle_of "$version" "$build")
  mac_install="\`$(disk_image_of "$version" "$build")\`, for macOS 26 or later on Apple silicon, signed and notarized: open it and drag Vox Nubis into Applications."
  linux_install="\`$tarball\`, which Homebrew installs, needs glibc 2.43 and GNOME 49's libraries or newer (libadwaita 1.8 and GTK 4.18): Fedora 44 and newer, Ubuntu 26.04 LTS and newer, Arch; on an older system Vox Nubis says so as it starts, and the Flatpak runs there. It unpacks anywhere as \`vox-nubis/\`, whose \`bin/vox-nubis\` starts it. The Flatpak, \`$bundle\`, installs with \`flatpak install --user ./$bundle\` (and GNOME's runtime from Flathub). \`$sums\` holds their checksums. Both are for x86_64."
  if [ "$channel" = beta ]; then
    printf '## macOS\n\n%s A beta, from the beta channel: `brew install --cask jakobhviid/tap/vox-nubis@beta` takes it too, and Vox Nubis offers each beta and release after it in Check for Updates… where Settings, General, Get Beta Versions is on.\n\n' "$mac_install"
    mac_notes_since "$tag" "$commit" no
    printf '\n## Linux\n\n%s A beta, from the beta channel: `brew install --cask jakobhviid/tap/vox-nubis@beta` takes it, and every release after it.\n\n' "$linux_install"
    base=$(notes_base "$commit")
    if [ -z "$base" ]; then
      printf 'The first release of Vox Nubis: [what it does](https://github.com/%s#status).\n' "$repository"
    else
      linux_notes=$(ci/release-notes.sh --platform linux "$base" "$commit")
      if [ -n "$linux_notes" ]; then printf '## Since %s\n\n%s\n' "${base#v}" "$linux_notes"
      else printf 'Since %s: nothing users see changed.\n' "${base#v}"; fi
    fi
  else
    # A title of the notes' own ("# Vox Nubis 2.0.0") is the release's title already.
    sed '1{/^# /d}' "$notes" | sed '/./,$!d'
    printf '\n## Installing\n\n### macOS\n\n%s Or `brew install --cask jakobhviid/tap/vox-nubis`. Vox Nubis offers each release after it in Check for Updates….\n\n' "$mac_install"
    printf '### Linux\n\n%s Install it with `brew install --cask jakobhviid/tap/vox-nubis`, and upgrade with `brew upgrade vox-nubis`.\n' "$linux_install"
  fi
  printf '\nVox Nubis %s (build %s), from %s.\n' "$version" "$build" "$(git rev-parse --short "$commit")"
}

# Whether the cask version NEW (VERSION,BUILD) comes after OLD: by the versions, then by the build numbers. An older
# cask's version has no build (2.0.0-beta.2), and any build of its release comes after it.
cask_above() {
  local new_version=${1%%,*} new_build=${1#*,} old_version=${2%%,*} old_build=${2#*,}
  [ "$old_build" != "$2" ] || old_build=""
  [ "$new_version" = "$old_version" ] || { above "$new_version" "$old_version"; return; }
  [ -n "$old_build" ] || return 1
  [[ $new_build =~ ^[0-9]+$ && $old_build =~ ^[0-9]+$ ]] && [ "$new_build" -gt "$old_build" ]
}

# Move one cask in the folder TAP to the build on CHANNEL: both parts to `version "VERSION,BUILD"`, its files' URLs
# made from it, with their sha256s (ci/cask.py); says whether it moved.
bump_cask() {
  local tap=$1 file=$2 channel=$3 version=$4 build=$5 linux_sha=$6 mac_sha=$7 current at updated released=()
  current=$(cat "$tap/$file") || die "the tap has no $file"
  at=$(printf '%s\n' "$current" | awk '$0 == "  on_linux do" { inside = 1 } inside && !found && /^    version / { gsub(/[^0-9a-z.,~-]/, "", $2); print $2; found = 1 }')
  [ "$file" != "$cask" ] || released=(--released)
  updated=$(python3 -I ci/cask.py "$tap/$file" --version "$version" "$build" --channel "$channel" --linux "$linux_sha" \
    --mac "$mac_sha" ${released[@]+"${released[@]}"}) || die "the tap's $file could not be moved; move it by hand"
  if [ "$current" = "$updated" ]; then
    echo "$file is at $version,$build already."
    return 1
  elif [ -n "$at" ] && [ "$at" != "$version,$build" ] && ! cask_above "$version,$build" "$at"; then
    echo "$file is at $at, after $version,$build: it stays."
    return 1
  fi
  echo "$file, moved:"
  diff -u --label "a/$file" --label "b/$file" <(printf '%s\n' "$current") <(printf '%s\n' "$updated") || true
  printf '%s\n' "$updated" > "$tap/$file"
}

# The casks a publish moves, in a clone of the tap, committed to its main and pushed: a beta the beta channel's alone,
# a stable release both, so the beta channel takes it too. With VOX_NUBIS_TAP_DIR (a rehearsal, --dry-run alone) that
# copy of the tap is changed in place and nothing is committed; a dry run without it changes a clone and drops it.
bump_casks() {
  local channel=$1 version=$2 build=$3 linux_sha=$4 mac_sha=$5 tap clone="" files=("$beta_cask") file moved=()
  [ "$channel" = beta ] || files=("$cask" "$beta_cask")
  if [ -n "${VOX_NUBIS_TAP_DIR:-}" ]; then
    tap=$VOX_NUBIS_TAP_DIR
    echo "VOX_NUBIS_TAP_DIR is set: the casks in $tap are changed in place, and nothing is committed."
  else
    clone=$(mktemp -d)
    git clone --quiet --depth 1 "$tap_url" "$clone/tap"
    tap=$clone/tap
  fi
  for file in "${files[@]}"; do
    if bump_cask "$tap" "$file" "$channel" "$version" "$build" "$linux_sha" "$mac_sha"; then moved+=("$file"); fi
  done
  if [ -n "${VOX_NUBIS_TAP_DIR:-}" ] || [ ${#moved[@]} -eq 0 ]; then
    [ -z "$clone" ] || rm -rf "$clone"
    return
  fi
  # The tap's README lists every cask; its own script keeps the list (the tap's CI fails a change that leaves it behind).
  [ ! -f "$tap/scripts/gen-readme.py" ] || (cd "$tap" && python3 -I scripts/gen-readme.py >/dev/null)
  for file in "${moved[@]}"; do
    if [ "$dry_run" = yes ]; then
      echo "dry run, would commit $file to the tap's main as \"$(basename "$file" .rb) $version (build $build)\""
      continue
    fi
    git -C "$tap" add "$file" README.md
    git -C "$tap" commit --quiet --message "$(basename "$file" .rb) $version (build $build)"
  done
  change git -C "$tap" push --quiet origin HEAD
  rm -rf "$clone"
}

# Vox Nubis's page and Sparkle's feed (site/build.py) from the published releases, pushed to the gh-pages branch, which
# GitHub Pages serves (Settings, Pages, from a branch). A dry run builds them with the release it would publish added
# (its update file read from the build), prints the feed's item for it, and pushes nothing.
publish_pages() {
  local tag=$1 out=$2 version=$3 build=$4 channel=$5 notes=$6 title=$7 site=$TMPDIR/site releases=$TMPDIR/releases.json
  local image
  image=$(disk_image_of "$version" "$build")
  gh api "repos/$repository/releases?per_page=30" > "$releases"
  if [ "$dry_run" = yes ]; then
    python3 -I - "$releases" "$tag" "$out" "$channel" "$notes" "$title" "$repository" $(release_files "$version" "$build") <<'PYTHON'
import json, sys
from datetime import datetime, timezone
from pathlib import Path
releases_file, tag, out, channel, notes, title, repository, *names = sys.argv[1:]
releases = [release for release in json.loads(Path(releases_file).read_text()) if release["tag_name"] != tag]
download = f"https://github.com/{repository}/releases/download/{tag}/"
assets = []
for name in names:
    path = Path(out) / name
    # The update file is read from the build, as it is not on GitHub yet.
    url = path.as_uri() if name.endswith(".update") else download + name
    assets.append({"name": name, "size": path.stat().st_size, "browser_download_url": url})
releases.insert(0, {"tag_name": tag, "name": title, "draft": False, "prerelease": channel == "beta",
                    "published_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
                    "html_url": f"https://github.com/{repository}/releases/tag/{tag}",
                    "body": Path(notes).read_text(), "assets": assets})
Path(releases_file).write_text(json.dumps(releases))
PYTHON
  fi
  python3 -I site/build.py "$releases" "$site"
  echo "Sparkle's feed, the build's item:"
  python3 -I - "$site/appcast.xml" "$tag" "$image" <<'PYTHON'
import re, sys
from pathlib import Path
text = Path(sys.argv[1]).read_text()
items = re.findall(r"    <item>.*?</item>\n", text, re.S)
mine = [item for item in items if f"/{sys.argv[2]}/{sys.argv[3]}" in item]
for item in mine:
    print(re.sub(r"<description><!\[CDATA\[.*?\]\]></description>", "<description>(the update window's notes)</description>", item, flags=re.S), end="")
if not mine:
    sys.exit("the feed has no item for the release")
print(f"({len(items)} item(s) in the feed)")
PYTHON
  # A beta changes the feed alone: the page shows stable releases, and site/ may hold a page meant for the next one.
  if [ "$channel" = beta ]; then
    push_pages "$site" "The feed for $tag" appcast.xml
  else
    push_pages "$site" "The page for $tag"
  fi
}

# The built page in SITE committed to the gh-pages branch as MESSAGE and pushed (`publish`, `page`); with ONLY, that
# file of it alone, the rest of the branch kept. A dry run shows what would change and pushes nothing.
push_pages() {
  local site=$1 message=$2 only=${3:-} pages remote
  remote=$(git remote get-url origin)
  pages=$(mktemp -d)
  if git ls-remote --exit-code --heads origin gh-pages >/dev/null 2>&1; then
    git clone --quiet --depth 1 --branch gh-pages "$remote" "$pages/site"
  else
    echo "No gh-pages branch on origin yet: this publish makes it."
    git init --quiet --initial-branch gh-pages "$pages/site"
    git -C "$pages/site" remote add origin "$remote"
  fi
  if [ -n "$only" ]; then
    cp "$site/$only" "$pages/site/$only"
  else
    find "$pages/site" -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +
    cp -R "$site/." "$pages/site/"
  fi
  # Served as it is, with no Jekyll in between.
  touch "$pages/site/.nojekyll"
  git -C "$pages/site" add -A
  if git -C "$pages/site" diff --cached --quiet; then
    echo "The page is as it was."
  elif [ "$dry_run" = yes ]; then
    echo "dry run, would commit the page as \"$message\" to gh-pages:"
    git -C "$pages/site" diff --cached --stat | sed 's/^/  /'
    echo "dry run, would run: git push origin gh-pages"
  else
    git -C "$pages/site" commit --quiet --message "$message"
    git -C "$pages/site" push --quiet origin gh-pages
    echo "The page is on gh-pages: $message."
  fi
  rm -rf "$pages"
}

# The page and the feed built again from the releases as they are on GitHub, and pushed: for a change to site/ that
# should not wait for the next release (a fix to the update window's notes, say).
page() {
  local site=$TMPDIR/site releases=$TMPDIR/releases.json
  gh api "repos/$repository/releases?per_page=30" > "$releases"
  python3 -I site/build.py "$releases" "$site"
  push_pages "$site" "The page, built again at $(git rev-parse --short HEAD)"
}

publish() {
  [ $# -eq 2 ] || usage
  local name=$1 channel=$2 out version build commit tag beta_tag latest title text dmg_sha linux_sha file assets
  case $channel in beta | stable) ;; *) usage ;; esac
  out=$(build_folder "$name")
  version=$(manifest_value "$out" version)
  build=$(manifest_value "$out" build)
  commit=$(manifest_value "$out" commit)
  signed_in_to_github
  [ -z "${VOX_NUBIS_TAP_DIR:-}" ] || [ "$dry_run" = yes ] ||
    die "VOX_NUBIS_TAP_DIR names a copy of the tap, for a rehearsal (--dry-run): unset it to publish"
  [ "$(manifest_value "$out" gate)" = passed ] || die "the build $(basename "$out") did not pass the gate (built with --no-gate)"
  [ -f "$out/$(disk_image_of "$version" "$build")" ] || die "the build $(basename "$out") has no disk image (built with --no-mac)"
  held_to_manifest "$out" "$version" "$build"
  git fetch --quiet --tags origin develop main
  git cat-file -e "$commit^{commit}" 2>/dev/null || die "no commit $commit here"
  if ! git merge-base --is-ancestor "$commit" origin/develop; then
    [ "$dry_run" = yes ] || die "$(git rev-parse --short "$commit") is not on origin/develop: push develop first"
    echo "dry run: $(git rev-parse --short "$commit") is not on origin/develop, where a real publish stops"
  fi
  if git ls-remote --exit-code --tags origin "refs/tags/v$version" >/dev/null 2>&1; then
    die "$version is released already (v$version)"
  fi
  dmg_sha=$(sha256sum "$out/$(disk_image_of "$version" "$build")" | cut -d' ' -f1)
  linux_sha=$(sha256sum "$out/$(tarball_of "$version" "$build")" | cut -d' ' -f1)
  beta_tag=$(beta_tag_of "$version" "$build")
  if [ "$channel" = beta ]; then
    ! git ls-remote --exit-code --tags origin "refs/tags/$beta_tag" >/dev/null 2>&1 ||
      die "the build $(basename "$out") is on beta already, as $beta_tag"
    tag=$beta_tag
    title="Vox Nubis $version (build $build)"
    latest=(--prerelease --latest=false)
    echo "Publishing the build $(basename "$out") ($(git log -1 --format='%h %s' "$commit")) to beta, as $tag"
  else
    # The notes the maintainer approved: docs/releases/VERSION.md, here or on origin/develop (they may come after the
    # build's commit), unless --notes names another file.
    if [ -z "$notes_file" ]; then
      notes_file=$TMPDIR/notes-approved-$version.md
      if [ -f "$root/docs/releases/$version.md" ]; then
        cp "$root/docs/releases/$version.md" "$notes_file"
      elif ! git show "origin/develop:docs/releases/$version.md" > "$notes_file" 2>/dev/null; then
        rm -f "$notes_file"
        die "a stable release takes the notes the maintainer approved: docs/releases/$version.md (or --notes FILE)"
      fi
      echo "Its notes: docs/releases/$version.md"
    fi
    [ -f "$notes_file" ] || die "no notes file $notes_file"
    if git ls-remote --exit-code --tags origin "refs/tags/$beta_tag" >/dev/null 2>&1 && published "$beta_tag"; then
      echo "The build was on beta as $beta_tag."
    elif [ "$straight" = yes ]; then
      echo "The build was never on beta: straight to stable, as asked (--straight)."
    else
      die "the build $(basename "$out") was never on beta: publish it there first, or say --straight"
    fi
    # main moves only forward to develop's commits.
    if git rev-parse --quiet --verify origin/main >/dev/null; then
      git merge-base --is-ancestor origin/main "$commit" ||
        die "main has commits $(git rev-parse --short "$commit") lacks: it moves only forward to develop's"
    fi
    tag=v$version
    title="Vox Nubis $version"
    latest=(--latest)
    echo "Publishing the build $(basename "$out") ($(git log -1 --format='%h %s' "$commit")) to stable, as $tag"
  fi
  sparkle_update "$out" "$version" "$build"
  text=$TMPDIR/notes-$tag.md
  release_text "$channel" "$tag" "$version" "$build" "$commit" "$notes_file" > "$text"
  echo
  echo "The release, \"$title\", its notes:"
  echo
  sed 's/^/  | /' "$text"
  echo
  echo "Its files, as the build made them:"
  local files=()
  for file in $(release_files "$version" "$build"); do
    files+=("$out/$file")
    printf '  %s  %s\n' "$(sha256sum "$out/$file" | cut -d' ' -f1)" "$file"
  done
  echo
  change git tag --sign --message "Vox Nubis $version (build $build)" "$tag" "$commit"
  change git push origin "refs/tags/$tag"
  # A draft first, its files' sha256s held to the build's, then published.
  change gh release create "$tag" --repo "$repository" --verify-tag --draft --title "$title" --notes-file "$text" \
    "${files[@]}"
  if [ "$dry_run" = no ]; then
    assets=$(gh release view "$tag" --repo "$repository" --json assets --jq '.assets[] | .name + " " + .digest')
    for file in $(release_files "$version" "$build"); do
      grep -q -x "$file sha256:$(sha256sum "$out/$file" | cut -d' ' -f1)" <<<"$assets" ||
        die "$tag's draft has a $file that is not the build's; the draft stays, unpublished"
    done
  fi
  change gh release edit "$tag" --repo "$repository" --draft=false "${latest[@]}"
  [ "$channel" = beta ] || change git push origin "$commit:refs/heads/main"
  echo
  bump_casks "$channel" "$version" "$build" "$linux_sha" "$dmg_sha"
  echo
  publish_pages "$tag" "$out" "$version" "$build" "$channel" "$text" "$title"
  [ "$dry_run" = yes ] || printf '%s %s %s\n' "$channel" "$tag" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >> "$out/published"
  echo
  echo "$([ "$dry_run" = yes ] && echo 'Dry run: nothing was published. ')The build $(basename "$out") on $channel as $tag."
}

case "${1:-}" in
  "") suggest ;;
  build) shift; build "$@" ;;
  publish) shift; publish "$@" ;;
  vm) shift; vm "$@" ;;
  builds) shift; builds "$@" ;;
  check) shift; check "$@" ;;
  layout) shift; layout "$@" ;;
  page) shift; page "$@" ;;
  *) usage ;;
esac
