#!/usr/bin/env bash
# Vox Nubis's releases (AGENTS.md, "Versioning"; ARCHITECTURE.md, "Releases"): Verso's three stages, for Linux, each
# one command that ends in a line a step, ok or failed, with its log's path and a failed step's error lines; and the
# steps they are made of, which also run alone. A tag starts the release workflow (.github/workflows/release.yml),
# which runs `build`, `flatpak` and `publish` on GitHub's runners; run here, the same three steps are its backup.
#
#   ci/release.sh internal [--vm]  internal testing, no tag: the tarball from HEAD into target/dist/internal, after
#                                  clippy and the tests where Rust changed since the last internal build
#                                  (target/release-state), and with --vm installed in the GNOME lab VM as
#                                  /opt/vox-nubis
#   ci/release.sh beta             external testing: check, layout, push develop, tag the next beta (v0.1.0-beta.1),
#                                  then follow the release workflow the tag starts, which builds the tarball and the
#                                  Flatpak, publishes the pre-release with their checksums, and moves the
#                                  vox-nubis@beta cask to it
#   ci/release.sh stable           the release: the last published beta's commit (or develop's head, where only what
#                                  does not ship changed since it), checked, made main's, tagged, then the workflow,
#                                  which publishes it as GitHub's Latest and moves both casks to it
#
# The steps:
#   ci/release.sh                  the version the next release would take (ci/version.sh; 0.1.0 before the first
#                                  tag) and its notes
#   ci/release.sh check [REF]      check REF (HEAD when not given) from a clean worktree of it, as a release needs:
#                                  clippy and the tests in the toolbox; the portable crates for macOS in a container
#                                  with rustup; the chat's contract tests against the lab's Nextcloud on Erebus (the
#                                  lab-nextcloud-server skill). A commit that passes is noted in target/release-checks,
#                                  which `tag` asks for
#   ci/release.sh layout [BUNDLE]  the packaging check: the tarball's files laid out in the toolbox, building nothing,
#                                  against the Flatpak's manifest and the tap's casks (linux/packaging/layout-check.py),
#                                  and against the files of the Flatpak BUNDLE where one is given
#   ci/release.sh tag [VERSION [COMMIT]]
#                                  tag HEAD (or COMMIT), clean, checked and on origin/main (a beta's on
#                                  origin/develop), as vVERSION (for HEAD the suggested one when not given), signed,
#                                  and push the tag, which starts the release workflow
#   ci/release.sh build TAG        build the tarball from the tag, in a worktree of its own, into target/dist/TAG with
#                                  its checksum (SHA256SUMS), the release's `<releases>` written into the AppStream
#                                  metadata first, and make a draft release of them; and make the Flatpak's source
#                                  from the same tree into target/dist/TAG/flatpak
#   ci/release.sh flatpak TAG [BUNDLE]
#                                  the Flatpak of the tag: BUNDLE where given (the release workflow's), else built here
#                                  from target/dist/TAG/flatpak in a container (linux/packaging/flatpak/build.sh);
#                                  checked against the tarball, then attached to the draft, its line added to
#                                  SHA256SUMS
#   ci/release.sh publish TAG      publish the draft, which must hold the tarball and the Flatpak (a beta as a
#                                  pre-release), then move the tap's casks to it:
#                                  vox-nubis@beta for every release, vox-nubis too for a stable one
#   ci/release.sh watch TAG        follow the release workflow's run for the tag until it ends
#
# The stages' logs go into target/release-logs/STAGE-WHEN/, a file a step. Temporary files go into target/release-tmp
# unless TMPDIR says otherwise. The casks are changed in a clone of the tap (VOX_NUBIS_TAP_URL, by default
# git@github.com:jakobhviid/homebrew-tap.git), committed to its main and pushed; with VOX_NUBIS_NO_TAP set, `publish`
# leaves them, and says so.
#
# --dry-run, anywhere on the line, changes nothing outside this checkout: every tag, push, release and cask change is
# printed in place of being made. `internal`, `beta` and `stable` print each step's command and run none; `build` and
# `flatpak` still build, and where the tag is not there yet `build` builds HEAD as tagging it would number it, so a
# release can be rehearsed whole. Adapted from Verso's (THIRD-PARTY-NOTICES.md).
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD

repository=jakobhviid/vox-nubis
tap_url=${VOX_NUBIS_TAP_URL:-git@github.com:jakobhviid/homebrew-tap.git}
# The two channels' casks (AGENTS.md, "Versioning"): stable's from main's releases, beta's from develop's betas too.
cask=Casks/vox-nubis.rb
beta_cask=Casks/vox-nubis@beta.rb
tarball=vox-nubis-x86_64.tar.gz
# The Flatpak's bundle (linux/packaging/flatpak/build.sh and the release workflow name it alike), and its app.
bundle=vox-nubis-x86_64.flatpak
app_id=dev.hviid.VoxNubis
metainfo=linux/packaging/$app_id.metainfo.xml
sums=SHA256SUMS
version_pattern='^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$'
# The first release's version, before any tag: its first beta is v0.1.0-beta.1.
first_version=0.1.0
# Commits that passed `check`, one file each, named by the commit.
checked_dir=$root/target/release-checks
# What does not ship: no file of the tarball holds it. Only these may change between a beta and its release.
unshipped='^(AGENTS\.md|CLAUDE\.md|README\.md|WORKFLOWS\.md|SPEC\.md|ARCHITECTURE\.md|PRINCIPLES\.md|ROADMAP\.md|DESIGN\.md|CREDITS\.md|SECURITY\.md|\.claude/|\.github/|ci/|lab/|docs/)'
# The lab's Nextcloud a release's contract tests run against, with ports of its own beside the everyday lab server's.
contract_instance=ind-vox-nc-release-1
contract_port=8380

usage() {
  echo "usage: ci/release.sh [internal [--vm] | beta | stable | check [REF] | layout [BUNDLE] |" \
    "tag [VERSION [COMMIT]] | build TAG | flatpak TAG [BUNDLE] | publish TAG | watch TAG] [--dry-run]" >&2
  exit 2
}

dry_run=no
arguments=()
for argument in "$@"; do
  case "$argument" in
    --dry-run) dry_run=yes ;;
    -h | --help) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0"; exit 0 ;;
    --vm) arguments+=("$argument") ;;
    -*) usage ;;
    *) arguments+=("$argument") ;;
  esac
done
set -- ${arguments[@]+"${arguments[@]}"}

die() {
  echo "ci/release.sh: $*" >&2
  exit 1
}

# Stop at what a release must not go past; a dry run says so and goes on, to show the rest.
refuse() {
  [ "$dry_run" = yes ] || die "$*"
  echo "dry run: a real run stops here: $*"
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

is_prerelease() { [[ $1 == *-* ]]; }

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

# A tag's version, or stop: v, then MAJOR.MINOR.PATCH, perhaps with -PRERELEASE.
version_of() {
  local version=${1#v}
  [[ $1 == v* && $version =~ $version_pattern ]] || die "$1 is not a release tag (v0.1.0, or v0.1.0-beta.1)"
  echo "$version"
}

# The version the next release of HEAD takes: ci/version.sh's, or before the first tag the first release's.
next_version() {
  if git describe --tags --abbrev=0 --match 'v[0-9]*' HEAD >/dev/null 2>&1; then
    ci/version.sh
  else
    echo "$first_version"
  fi
}

# Whether version $1 comes after $2: by their numbers, and a release after its own pre-releases.
above() {
  local new=${1%%-*} old=${2%%-*}
  if [ "$new" = "$old" ]; then
    is_prerelease "$2" || return 1
    ! is_prerelease "$1" || [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$1" ]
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

# The last stable release before COMMIT whose release was published: a beta is a step towards its release, not a
# change of its own, so its notes hold all the release will since the last one, as its betas before it did.
previous_tag() {
  local commit=$1 exclude=(--exclude 'v*-*') tag
  while tag=$(git describe --tags --abbrev=0 --match 'v[0-9]*' ${exclude[@]+"${exclude[@]}"} "$commit^" 2>/dev/null); do
    published "$tag" && { echo "$tag"; return; }
    exclude+=(--exclude "$tag")
  done
}

# Where a release's notes count from: the last stable release, or before the first one the first published beta
# before COMMIT; none for the first beta itself, whose notes would be the whole history.
notes_base() {
  local commit=$1 tag
  tag=$(previous_tag "$commit")
  [ -z "$tag" ] || { echo "$tag"; return; }
  git rev-parse --quiet --verify "$commit^" >/dev/null || return 0
  for tag in $(git tag --list 'v[0-9]*' --sort=v:refname --merged "$commit^"); do
    published "$tag" && { echo "$tag"; return; }
  done
  # None published: no base. Said outright, as the loop's last test would otherwise be this function's failure.
  return 0
}

# A release ships its last published beta's program (AGENTS.md, "Versioning"): since that beta, only what does not ship
# (`unshipped`) may have changed. A fix that cannot wait, from main, has no beta of its version and is not held to one.
ships_its_beta() {
  local version=$1 commit=${2:-HEAD} beta candidate changed
  for candidate in $(git tag --list "v$version-*" --sort=-v:refname); do
    published "$candidate" && { beta=$candidate; break; }
  done
  [ -n "${beta:-}" ] || { echo "No published beta of $version: a release straight from main"; return; }
  changed=$(git diff --name-only "$beta" "$commit" | grep -v -E "$unshipped" || true)
  [ -z "$changed" ] || refuse "what ships has changed since $beta, which needs another beta first: $(echo $changed)"
  echo "Ships $beta's program: since it, only what does not ship has changed"
}

# The release's text: what it is and needs, how Homebrew takes it, and what changed for users since BASE.
release_text() {
  local version=$1 base=$2 end=$3 notes install
  install='Install it with `brew install --cask jakobhviid/tap/vox-nubis`, and upgrade with `brew upgrade vox-nubis`.'
  is_prerelease "$version" &&
    install='A beta, from the beta channel: `brew install --cask jakobhviid/tap/vox-nubis@beta` takes it, and every release after it.'
  printf 'Vox Nubis for x86_64 Linux. The tarball, which Homebrew installs, needs glibc 2.43 and GNOME 49'"'"'s '
  printf 'libraries or newer (libadwaita 1.8 and GTK 4.18): Fedora 44 and newer, Ubuntu 26.04 LTS and newer, Arch; '
  printf 'on an older system Vox Nubis says so as it starts, and the Flatpak runs there. %s\n\n' "$install"
  printf '`%s` unpacks anywhere as `vox-nubis/`, whose `bin/vox-nubis` starts it. ' "$tarball"
  printf '`%s` is the Flatpak: `flatpak install --user ./%s` installs it, ' "$bundle" "$bundle"
  printf 'with GNOME'"'"'s runtime from Flathub. `%s` holds their checksums.\n\n' "$sums"
  if [ -z "$base" ]; then
    printf 'The first release of Vox Nubis: [what it does](https://github.com/%s#status).\n' "$repository"
    return
  fi
  notes=$(ci/release-notes.sh --platform linux "$base" "$end")
  if [ -n "$notes" ]; then
    printf '## Since %s\n\n%s\n' "${base#v}" "$notes"
  else
    printf 'Since %s: nothing users see changed.\n' "${base#v}"
  fi
}

# A tag's date: the day it was made, or today for one not made yet (a rehearsal).
tag_date() {
  local date
  date=$(git for-each-ref --format='%(creatordate:short)' "refs/tags/$1")
  echo "${date:-$(date -u +%F)}"
}

# The release's `<releases>` in the AppStream metadata FILE (linux/packaging/metainfo-releases.py): TAG, described by
# its notes since BASE as its GitHub release is, then the published releases before it, each with its date and a link
# to its release: every stable one, and for a beta the betas of its version before it.
release_metainfo() {
  local tag=$1 base=$2 commit=$3 file=$4 notes earlier releases=()
  notes=$TMPDIR/metainfo-notes.md
  if [ -z "$base" ]; then
    echo "The first release of Vox Nubis." > "$notes"
  else
    ci/release-notes.sh --platform linux "$base" "$commit" > "$notes"
  fi
  releases+=("$tag=$(tag_date "$tag")")
  # Newest first, a pre-release before its release (versionsort.suffix).
  for earlier in $(git -c versionsort.suffix=- tag --list 'v[0-9]*' --sort=-v:refname --merged "$commit"); do
    [ "$earlier" != "$tag" ] || continue
    above "${tag#v}" "${earlier#v}" || continue
    if is_prerelease "$earlier"; then
      is_prerelease "$tag" && [ "${earlier%%-*}" = "${tag%%-*}" ] || continue
    fi
    published "$earlier" || continue
    releases+=("$earlier=$(tag_date "$earlier")")
  done
  python3 -I linux/packaging/metainfo-releases.py "$file" --notes "$notes" \
    --details "https://github.com/$repository/releases/tag/" "${releases[@]}"
  rm -f "$notes"
}

signed_in_to_github() {
  gh auth status >/dev/null 2>&1 || die "gh is not signed in to GitHub (gh auth login, or GH_TOKEN)"
}

# Run a build step in Fedora 44, against the libraries the tarball is made for: in the toolbox `vox-nubis` (AGENTS.md,
# "Development environment"; VOX_NUBIS_TOOLBOX names another), with the linker overrides a global zig linker needs, or
# directly where this already runs in a container (the toolbox itself, the release workflow's).
in_build_environment() {
  if [ -e /run/.containerenv ] || [ -e /.dockerenv ] || ! command -v toolbox >/dev/null; then
    "$@"
  else
    toolbox run --container "${VOX_NUBIS_TOOLBOX:-vox-nubis}" env \
      VOX_NUBIS_TARGET_ROOT="${VOX_NUBIS_TARGET_ROOT:-}" VOX_NUBIS_VERSION="${VOX_NUBIS_VERSION:-}" \
      VOX_NUBIS_LAYOUT_ONLY="${VOX_NUBIS_LAYOUT_ONLY:-}" VOX_NUBIS_METAINFO="${VOX_NUBIS_METAINFO:-}" \
      TMPDIR="${TMPDIR:-/tmp}" \
      CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc CC_x86_64_unknown_linux_gnu=cc \
      CXX_x86_64_unknown_linux_gnu=c++ AR_x86_64_unknown_linux_gnu=ar \
      bash -c 'cd "$1" && shift && exec "$@"' _ "$PWD" "$@" </dev/null
  fi
}

suggest() {
  [ $# -eq 0 ] || usage
  local version tag base notes
  version=$(next_version)
  if tag=$(git describe --tags --exact-match --match 'v[0-9]*' HEAD 2>/dev/null); then
    echo "HEAD is $tag already: its release workflow builds it (ci/release.sh watch $tag)"
    return
  fi
  echo "The next release: $version, from $(git log -1 --format='%h %s' HEAD)"
  echo "A beta of it: ci/release.sh beta. Tag it alone with ci/release.sh tag, or ci/release.sh tag VERSION."
  base=$(notes_base HEAD)
  [ -n "$base" ] || { echo; echo "The first release: its notes point to the README's Status."; return; }
  notes=$(ci/release-notes.sh --platform linux "$base" HEAD)
  echo
  echo "Its notes, since $base:"
  echo
  printf '%s\n' "${notes:-(nothing users see changed)}"
}

# One of check's steps, timed.
check_step() { printf '%6ss  %s\n' "$SECONDS" "$*"; }

# The chat's contract tests against the lab's Nextcloud on Erebus, warm from its snapshot where it is there, reached
# through a tunnel to this host; the server stays up, warm, for the next release (AGENTS.md, "Testing on Erebus"). The
# lab's scripts run from this checkout, which has Erebus beside it; the tests from the worktree.
check_contract() {
  local worktree=$1 env=$root/lab/nextcloud-server/.env.$contract_instance.local status=0
  check_step "the chat's contract tests, against $contract_instance on Erebus"
  NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/up.sh
  [ -f "$env" ] || NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/seed.sh
  NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/tunnel.sh open
  (cd "$worktree" && in_build_environment env CARGO_TARGET_DIR="$root/target/release-cache/check" bash -c \
    'set -a; . "$1"; set +a
     cargo test -q -p talk-api --test contract -- --ignored --test-threads=1 &&
     cargo test -q -p vox-core --test session_contract -- --ignored --test-threads=1' _ "$env") || status=$?
  NC_INSTANCE=$contract_instance NC_PORT=$contract_port lab/nextcloud-server/tunnel.sh close
  [ "$status" -eq 0 ] || die "the contract tests failed against $contract_instance"
}

# What a release is checked by, on this machine, from a clean worktree of the commit: AGENTS.md's green gate and CI's
# contract tests, made the release's.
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
  git -C "$root" worktree remove --force "$worktree" 2>/dev/null || true
  git -C "$root" worktree prune
  mkdir -p "$(dirname "$worktree")" "$root/target/release-cache/check-darwin" "$root/target/release-cache/check-registry"
  # Its paths written into the trap now: the trap runs after this returns, when its locals are gone.
  trap "git -C '$root' worktree remove --force '$worktree' 2>/dev/null || true" EXIT
  git worktree add --quiet --detach "$worktree" "$commit"
  SECONDS=0

  check_step "the gate: clippy (warnings are errors) and the tests, in the toolbox"
  (cd "$worktree" && in_build_environment env CARGO_TARGET_DIR="$root/target/release-cache/check" bash -c \
    'cargo clippy -q --workspace --all-targets -- -D warnings && cargo test -q --workspace') ||
    die "the gate failed"

  # Fedora's Rust has no rustup to add the target, so a container with rustup checks it.
  check_step "the portable crates build for macOS (aarch64-apple-darwin), in a container with rustup"
  local engine
  engine=$(command -v podman || command -v docker) || die "podman or docker checks the portable crates for macOS"
  "$engine" run --rm --security-opt label=disable -v "$worktree:/src:ro" -v "$root/target/release-cache/check-darwin:/target" \
    -v "$root/target/release-cache/check-registry:/usr/local/cargo/registry" -w /src docker.io/library/rust:1 bash -c \
    'rustup target add aarch64-apple-darwin >/dev/null 2>&1 && CARGO_TARGET_DIR=/target cargo check -q --locked \
       -p talk-api -p vox-core --no-default-features --target aarch64-apple-darwin' ||
    die "the portable crates do not build for macOS"

  check_contract "$worktree"

  mkdir -p "$checked_dir"
  date -u +%Y-%m-%dT%H:%M:%SZ > "$checked_dir/$commit"
  check_step "$(git log -1 --format=%h "$commit") passed: ci/release.sh tag takes it"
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

# The packaging check before a tag: the files the tarball lays out, with a stand-in for the window, in the toolbox,
# against the Flatpak's manifest and the tap's casks; and with BUNDLE, against a built Flatpak's files too.
layout() {
  [ $# -le 1 ] || usage
  local folder=$TMPDIR/layout casks bundle_file=${1:-}
  [ -z "$bundle_file" ] || [ -f "$bundle_file" ] || die "no bundle $bundle_file"
  rm -rf "$folder"
  mkdir -p "$folder"
  mapfile -t casks < <(tap_casks)
  [ ${#casks[@]} -gt 0 ] || echo "No clone of the tap beside this checkout (VOX_NUBIS_TAP_DIR): the casks are not checked"
  echo "Laying out the tarball's files, building nothing, in $folder"
  VOX_NUBIS_LAYOUT_ONLY=1 VOX_NUBIS_VERSION=$(next_version) \
    in_build_environment linux/packaging/vox-nubis-tarball.sh "$folder/tarball" > "$folder/layout.log" 2>&1 || {
    tail -n 15 "$folder/layout.log"
    die "the tarball's files could not be laid out"
  }
  python3 -I linux/packaging/layout-check.py linux/packaging/flatpak/dev.hviid.VoxNubis.yml "$folder/tarball/vox-nubis" \
    ${casks[@]+"${casks[@]}"} || die "the packaging check failed"
  [ -n "$bundle_file" ] || return 0
  echo "The bundle's files, against the tarball's"
  bundle_files "$bundle_file" "$folder/bundle"
  python3 -I linux/packaging/layout-check.py --bundle "$folder/bundle/app/files" "$folder/tarball/vox-nubis" ||
    die "the bundle does not agree with the tarball"
}

tag_head() {
  [ $# -le 2 ] || usage
  local suggested version tag last released branch head
  [ -z "$(git status --porcelain)" ] || refuse "the checkout has changes; a release is tagged on a clean HEAD"
  head=$(git rev-parse --verify --quiet "${2:-HEAD}^{commit}") || die "no commit ${2:-HEAD} here"
  # next_version numbers HEAD; another commit is tagged with the version given.
  suggested=""
  [ "$head" != "$(git rev-parse HEAD)" ] || suggested=$(next_version)
  version=${1:-$suggested}
  [ -n "$version" ] || die "a commit other than HEAD is tagged with a VERSION: ci/release.sh tag VERSION COMMIT"
  tag=v${version#v}
  version=$(version_of "$tag")
  # A release is tagged on what main holds, a beta on what develop holds (AGENTS.md, "Branches").
  branch=main
  is_prerelease "$version" && branch=develop
  git fetch --quiet origin "$branch"
  git merge-base --is-ancestor "$head" "origin/$branch" ||
    refuse "$(git rev-parse --short "$head") is not on origin/$branch; $tag is tagged on what $branch holds"
  [ -f "$checked_dir/$head" ] ||
    refuse "$(git rev-parse --short "$head") has not passed the release's checks: ci/release.sh check"
  ! git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null || refuse "$tag is there already"
  ! git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null || refuse "$tag is on origin already"
  released=$(git tag --points-at "$head" --list 'v[0-9]*' | grep -v -- - || true)
  [ -z "$released" ] || refuse "$(git rev-parse --short "$head") is released already, as $released"
  is_prerelease "$version" || ships_its_beta "$version" "$head"
  if last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' "$head" 2>/dev/null); then
    above "$version" "${last#v}" || refuse "$version does not come after ${last#v}, the last release's"
  fi
  echo "Tagging $(git log -1 --format='%h %s' "$head") as $tag"
  [ -z "$suggested" ] || [ "$version" = "$suggested" ] || echo "(the suggestion was $suggested)"
  change git tag --sign --message "Vox Nubis $version" "$tag" "$head"
  change git push origin "refs/tags/$tag"
  echo "The tag starts the release workflow: ci/release.sh watch $tag follows it"
}

build() {
  [ $# -eq 1 ] || usage
  # `work` is global: the trap that removes it runs after this returns.
  local tag=$1 version commit base out title prerelease=()
  version=$(version_of "$tag")
  signed_in_to_github
  need_space 10
  if commit=$(git rev-parse --quiet --verify "refs/tags/$tag^{commit}"); then
    echo "Building $tag ($(git log -1 --format='%h %s' "$commit"))"
  elif [ "$dry_run" = yes ]; then
    commit=$(git rev-parse HEAD)
    echo "No tag $tag yet: building HEAD ($(git log -1 --format='%h %s' HEAD)) as tagging it would number it"
  else
    die "no tag $tag here: fetch it (git fetch origin tag $tag), or make it (ci/release.sh tag)"
  fi
  if gh release view "$tag" --repo "$repository" >/dev/null 2>&1; then
    refuse "$repository has a release $tag already; delete its draft to build it again"
  fi

  # A worktree of the tag of its own, so the files are built from exactly what the tag holds; at the same path every
  # time, so Cargo takes Vox Nubis's own crates for the same ones from release to release.
  work=${XDG_CACHE_HOME:-$HOME/.cache}/vox-nubis-release
  git -C "$root" worktree remove --force "$work/vox-nubis" 2>/dev/null || true
  rm -rf "$work"
  git -C "$root" worktree prune
  mkdir -p "$work"
  trap 'git -C "$root" worktree remove --force "$work/vox-nubis" 2>/dev/null || true; rm -rf "$work"' EXIT
  git worktree add --quiet --detach "$work/vox-nubis" "$commit"
  # The build outside the worktree, kept between releases, so Cargo builds again only what changed (the release
  # workflow gives its cache's instead).
  export VOX_NUBIS_TARGET_ROOT=${VOX_NUBIS_TARGET_ROOT:-$root/target/release-cache}
  mkdir -p "$VOX_NUBIS_TARGET_ROOT"
  # The version the tarball is built as: the tag's, which the tree at the tag numbers itself.
  export VOX_NUBIS_VERSION=$version
  if [ "$commit" = "$(git rev-parse --quiet --verify "refs/tags/$tag^{commit}" || true)" ]; then
    local numbered
    numbered=$(cd "$work/vox-nubis" && ci/version.sh)
    [ "$numbered" = "$version" ] || die "the tree at $tag numbers itself $numbered, not $version"
  fi

  out=$root/target/dist/$tag
  rm -rf "$out"
  mkdir -p "$out"
  # The release's `<releases>` in the tree's AppStream metadata, which the tarball and the Flatpak both carry.
  base=$(notes_base "$commit")
  release_metainfo "$tag" "$base" "$commit" "$work/vox-nubis/$metainfo"
  (cd "$work/vox-nubis" && in_build_environment bash -c \
    'if command -v appstreamcli >/dev/null; then appstreamcli validate --no-net "$1"; else echo "no appstreamcli"; fi' \
    _ "$metainfo")
  (cd "$work/vox-nubis" && in_build_environment linux/packaging/vox-nubis-tarball.sh "$out")
  (cd "$out" && sha256sum "$tarball" > "$sums")
  # The Flatpak's source, from the same tree and metainfo, for `flatpak` (here, or the release workflow's job).
  (cd "$work/vox-nubis" && VOX_NUBIS_METAINFO=$work/vox-nubis/$metainfo \
    in_build_environment linux/packaging/flatpak/source-archive.sh "$out/flatpak")
  release_text "$version" "$base" "$commit" > "$out/notes.md"
  title="Vox Nubis $version (Linux)"
  is_prerelease "$version" && prerelease=(--prerelease)
  echo
  echo "Built into $out:"
  cat "$out/$sums"
  echo
  echo "The draft release, \"$title\":"
  echo
  cat "$out/notes.md"
  echo
  change gh release create "$tag" --repo "$repository" --draft --verify-tag --title "$title" \
    --notes-file "$out/notes.md" ${prerelease[@]+"${prerelease[@]}"} "$out/$tarball" "$out/$sums"
  echo
  echo "Next: ci/release.sh flatpak $tag, then publish $tag (the release workflow runs them after this)"
}

# The cask from stdin with version $2 and sha256 $3 in its `on_$1` part, and the placeholder's note in that part gone.
# Each part has a version of its own, as a release carries the Mac only when it was built for it: the Mac's disk image
# moves `on_macos` the same way, once there is one (ROADMAP.md, M3).
cask_at() {
  awk -v part="  on_$1 do" -v version="$2" -v sha="$3" '
    $0 == part { inside = 1 }
    inside && $0 == "  end" { inside = 0 }
    inside && /^    # Placeholder until / { next }
    inside && /^    version "[^"]*"$/ { $0 = "    version \"" version "\"" }
    inside && /^    sha256 "[0-9a-f]+"$/ { $0 = "    sha256 \"" sha "\"" }
    { print }'
}

# A cask released for the first time: the stable one waits disabled until the first stable release (its `disable!`
# and the two lines that say why), which takes that away; the blank lines left fold to one.
cask_released() {
  awk '/^  # Why disabled: / || /^  # The first stable release.s bump takes this away\.$/ || /^  disable! / { next } { print }' |
    cat -s
}

# Move one cask in the tap's clone FOLDER to version $3 with the tarball's sha256 $4; says whether it moved.
bump_cask() {
  local folder=$1 file=$2 version=$3 sha=$4 current at updated
  current=$(cat "$folder/$file") || die "the tap has no $file"
  at=$(printf '%s\n' "$current" | awk '$0 == "  on_linux do" { inside = 1 } inside && !found && /^    version / { gsub(/[^0-9a-z.~-]/, "", $2); print $2; found = 1 }')
  updated=$(printf '%s\n' "$current" | cask_at linux "$version" "$sha" | cask_released)
  if [ "$current" = "$updated" ]; then
    echo "$file is at $version already."
    return 1
  elif [ "$at" != "$version" ] && ! above "$version" "$at"; then
    echo "$file is at $at, after $version: it stays."
    return 1
  fi
  grep -q "^    sha256 \"$sha\"$" <<< "$updated" || die "the tap's $file has no on_linux sha256 line to set; move it by hand"
  echo "$file, moved:"
  diff -u --label "a/$file" --label "b/$file" <(printf '%s\n' "$current") <(printf '%s\n' "$updated") || true
  printf '%s\n' "$updated" > "$folder/$file"
}

# The casks a release moves, in a clone of the tap, committed to its main and pushed: a beta reaches the beta channel's
# alone, a stable release both, so the beta channel takes it too.
bump_casks() {
  local version=$1 sha=$2 clone files=("$beta_cask") file moved=()
  is_prerelease "$version" || files=("$cask" "$beta_cask")
  if [ -n "${VOX_NUBIS_NO_TAP:-}" ]; then
    echo "VOX_NUBIS_NO_TAP is set: the casks stay. Move them with ci/release.sh publish v$version where the tap is reached."
    return
  fi
  clone=$(mktemp -d)
  git clone --quiet --depth 1 "$tap_url" "$clone/tap"
  for file in "${files[@]}"; do
    if bump_cask "$clone/tap" "$file" "$version" "$sha"; then moved+=("$file"); fi
  done
  if [ ${#moved[@]} -eq 0 ]; then
    rm -rf "$clone"
    return
  fi
  # The tap's README lists every cask; its own script keeps the list (the tap's CI fails a change that leaves it behind).
  [ ! -f "$clone/tap/scripts/gen-readme.py" ] || (cd "$clone/tap" && python3 -I scripts/gen-readme.py >/dev/null)
  for file in "${moved[@]}"; do
    if [ "$dry_run" = yes ]; then
      echo "dry run, would commit $file to the tap's main as \"$(basename "$file" .rb) $version\" and push it"
      continue
    fi
    git -C "$clone/tap" add "$file" README.md
    git -C "$clone/tap" commit --quiet --message "$(basename "$file" .rb) $version"
  done
  change git -C "$clone/tap" push --quiet origin HEAD
  rm -rf "$clone"
}

# The tag's Flatpak, attached to its draft beside the tarball: BUNDLE where given (the release workflow's, from
# flatpak-builder's action), else built here from the source `build` made, in a container (build.sh --from). Before it
# is attached, its files are held to the tarball's, byte for byte but the window (layout-check.py --bundle), and its
# checksum joins the tarball's in SHA256SUMS.
flatpak_release() {
  [ $# -ge 1 ] && [ $# -le 2 ] || usage
  local tag=$1 given=${2:-} out
  version_of "$tag" >/dev/null
  out=$root/target/dist/$tag
  [ -f "$out/$tarball" ] && [ -f "$out/$sums" ] || die "no $tarball and $sums in $out (ci/release.sh build $tag)"
  if [ -z "$given" ]; then
    [ -f "$out/flatpak/vox-nubis-source.tar.gz" ] || die "no Flatpak source in $out/flatpak (ci/release.sh build $tag)"
    need_space 15
    linux/packaging/flatpak/build.sh --from "$out/flatpak" "$out"
  else
    [ -f "$given" ] || die "no bundle $given"
    [ "$(realpath "$given")" = "$(realpath -m "$out/$bundle")" ] || cp "$given" "$out/$bundle"
  fi
  echo "The bundle's files, against the tarball's"
  bundle_files "$out/$bundle" "$TMPDIR/flatpak-$tag"
  python3 -I linux/packaging/layout-check.py --bundle "$TMPDIR/flatpak-$tag/app/files" "$out/$tarball" ||
    die "the bundle does not agree with the tarball"
  rm -rf "$TMPDIR/flatpak-$tag"
  (cd "$out" && { grep -v "  $bundle\$" "$sums" || true; sha256sum "$bundle"; } > "$sums.new" && mv "$sums.new" "$sums")
  echo
  cat "$out/$sums"
  signed_in_to_github
  if [ "$dry_run" = no ]; then
    [ "$(gh release view "$tag" --repo "$repository" --json isDraft --jq .isDraft 2>/dev/null)" = true ] ||
      die "$repository has no draft $tag to attach it to (a release goes out whole: ci/release.sh build $tag)"
  fi
  change gh release upload "$tag" --repo "$repository" --clobber "$out/$bundle" "$out/$sums"
  echo
  echo "Next: ci/release.sh publish $tag (the release workflow runs it after this)"
}

publish() {
  [ $# -eq 1 ] || usage
  local tag=$1 version draft digest latest=(--latest)
  version=$(version_of "$tag")
  signed_in_to_github
  draft=$(gh release view "$tag" --repo "$repository" --json isDraft --jq .isDraft 2>/dev/null) ||
    die "$repository has no release $tag; build it first (ci/release.sh build $tag)"
  digest=$(gh release view "$tag" --repo "$repository" --json assets \
    --jq ".assets[] | select(.name == \"$tarball\") | .digest")
  [ -n "$digest" ] || die "$repository's $tag has no $tarball"
  grep -qx "$sums" <<<"$(gh release view "$tag" --repo "$repository" --json assets --jq '.assets[].name')" ||
    die "$repository's $tag has no $sums"
  # A release goes out whole: the Flatpak beside the tarball, and both in the checksums.
  grep -qx "$bundle" <<<"$(gh release view "$tag" --repo "$repository" --json assets --jq '.assets[].name')" ||
    die "$repository's $tag has no $bundle; attach it first (ci/release.sh flatpak $tag)"
  local listed
  listed=$(gh release download "$tag" --repo "$repository" --pattern "$sums" --output -)
  grep -q "  $tarball\$" <<<"$listed" && grep -q "  $bundle\$" <<<"$listed" ||
    die "$repository's $tag has a $sums without $tarball's or $bundle's line"
  echo "$tag: $([ "$draft" = true ] && echo a draft || echo published), $tarball $digest"
  is_prerelease "$version" && latest=(--prerelease --latest=false)
  [ "$draft" != true ] || change gh release edit "$tag" --repo "$repository" --draft=false "${latest[@]}"
  is_prerelease "$version" && echo "A beta: vox-nubis@beta takes it, and vox-nubis stays at the last stable release."
  bump_casks "$version" "${digest#sha256:}"
}

# The release workflow's run for a tag, followed until it ends: it appears a few seconds after the tag's push.
watch() {
  [ $# -eq 1 ] || usage
  local tag=$1 run=""
  version_of "$tag" >/dev/null
  signed_in_to_github
  if [ "$dry_run" = yes ]; then
    echo "dry run, would follow the release workflow's run for $tag"
    return
  fi
  # By the workflow's name, not its file: GitHub finds a workflow file only on the default branch (main), which a beta's
  # workflow may not be on yet.
  for _ in $(seq 1 30); do
    run=$(gh run list --repo "$repository" --branch "$tag" --limit 10 --json databaseId,workflowName \
      --jq '[.[] | select(.workflowName == "release")][0].databaseId // empty')
    [ -z "$run" ] || break
    sleep 10
  done
  [ -n "$run" ] || die "no run of the release workflow for $tag after five minutes: gh workflow run release.yml -f tag=$tag"
  echo "Following https://github.com/$repository/actions/runs/$run"
  gh run watch "$run" --repo "$repository" --exit-status --interval 30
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
  line=$(printf '  %-8s %-22s %8s  %s' "$state" "$name" "$(minutes "$took")" "$log")
  echo "$line"
  summary_lines+=("$line")
  if [ "$status" -ne 0 ]; then
    local reasons
    reasons=$(why "$log")
    [ -z "$reasons" ] || { echo "$reasons"; summary_lines+=("$reasons"); }
  fi
}

# step NAME COMMAND...: run it once every step before it passed, in a subshell of its own, so `set -e` holds in it and
# a `die` ends the step, not the stage. In a dry run, what it would run.
step() {
  local name=$1 start=$SECONDS status=0
  shift
  if [ "$dry_run" = yes ]; then
    printf '  would run  %-22s' "$name"
    printf ' %q' "$@"
    printf '\n'
    return 0
  fi
  if [ "$steps_failed" = yes ]; then
    printf '  skipped  %s\n' "$name"
    summary_lines+=("$(printf '  skipped  %s' "$name")")
    return 0
  fi
  ("$@") > "$step_logs/$name.log" 2>&1 &
  wait $! || status=$?
  record "$name" "$status" $((SECONDS - start))
}

# summarize WHAT: the summary, every step's line; fails where a step did.
summarize() {
  echo
  if [ "$dry_run" = yes ]; then
    echo "Dry run of $1: nothing was run."
    return 0
  fi
  echo "Summary of $1, $(minutes "$SECONDS"), its logs in $step_logs:"
  printf '%s\n' "${summary_lines[@]}"
  [ "$steps_failed" = no ]
}

begin_steps() {
  step_logs=$root/target/release-logs/$1
  mkdir -p "$step_logs"
  SECONDS=0
}

# Linux's last internal build: the commit it was made from, in target/release-state/internal-linux; where none was
# made here, the last tag's, or the first commit's before any tag.
state_file=$root/target/release-state/internal-linux
internal_base() {
  if [ -f "$state_file" ]; then
    head -n 1 "$state_file"
  else
    git describe --tags --abbrev=0 --match 'v[0-9]*' HEAD 2>/dev/null || git rev-list --max-parents=0 HEAD | tail -n 1
  fi
}

# The tarball from HEAD, and with `yes` unpacked into /opt/vox-nubis in the GNOME lab VM (the lab-desktop-vm skill).
internal_linux() {
  local out=$root/target/dist/internal vm=${GNOME_VM:-ind-vox-gnome-1} erebus
  export VOX_NUBIS_TARGET_ROOT=${VOX_NUBIS_TARGET_ROOT:-$root/target/release-cache}
  VOX_NUBIS_VERSION=$(next_version) in_build_environment linux/packaging/vox-nubis-tarball.sh "$out"
  [ "$1" = yes ] || return 0
  erebus=${EREBUS_DIR:-$(cd "$root/.." && pwd)/erebus}
  [ "$("$erebus/bin/incus" list --project lab --format csv --columns s "^$vm\$" </dev/null)" = RUNNING ] ||
    die "the GNOME lab VM $vm is not running: lab/gnome-vm/up.sh (the lab-desktop-vm skill)"
  "$erebus/bin/incus" file push --project lab "$out/$tarball" "$vm/root/$tarball" </dev/null
  "$erebus/bin/incus" exec --project lab "$vm" -- sh -c "rm -rf /opt/vox-nubis && tar -xzf /root/$tarball -C /opt" </dev/null
  echo "Installed in $vm as /opt/vox-nubis: /opt/vox-nubis/bin/vox-nubis starts it"
}

internal() {
  local vm=no base built changed
  for argument in "$@"; do
    case $argument in
      --vm) vm=yes ;;
      *) usage ;;
    esac
  done
  [ -z "$(git status --porcelain)" ] || refuse "the checkout has changes; an internal build is made from a commit"
  # The commit built, whatever is committed while the build runs.
  built=$(git rev-parse HEAD)
  base=$(internal_base)
  echo "Internal testing of $(git log -1 --format='%h %s' HEAD), Vox Nubis $(next_version), since $(git log -1 --format='%h' "$base")"
  changed=$(git diff --name-only "$base" HEAD | grep -v -E "$unshipped" || true)
  [ -n "$changed" ] || echo "  nothing that ships changed since: built anyway, as asked"
  begin_steps "internal-$(date +%Y%m%d-%H%M%S)"
  if grep -q -E '\.rs$|(^|/)Cargo\.(toml|lock)$' <<<"$changed"; then
    step rust-gate in_build_environment bash -c \
      'cargo clippy -q --workspace --all-targets -- -D warnings && cargo test -q --workspace'
  fi
  step linux internal_linux "$vm"
  if [ "$dry_run" = no ] && [ "$steps_failed" = no ]; then
    mkdir -p "$(dirname "$state_file")"
    printf '%s\n%s\n' "$built" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "$state_file"
  fi
  summarize "internal testing"
}

beta() {
  [ $# -eq 0 ] || usage
  local version number tag
  [ "$(git symbolic-ref --quiet --short HEAD)" = develop ] ||
    refuse "a beta is tagged on develop; this is $(git symbolic-ref --quiet --short HEAD || echo a detached HEAD)"
  [ -z "$(git status --porcelain)" ] || refuse "the checkout has changes; a beta is tagged on a clean HEAD"
  signed_in_to_github
  version=$(next_version)
  version=${version%%-*}
  # The first beta of a version has no earlier one: grep then finds nothing, which must not end the script.
  number=$(git tag --list "v$version-beta.*" | sed "s/^v$version-beta\\.//" | { grep -E '^[0-9]+$' || true; } | sort -n | tail -n 1)
  tag=v$version-beta.$((${number:-0} + 1))
  echo "External testing: $tag, from $(git log -1 --format='%h %s' HEAD)"
  [ -f "$state_file" ] && [ -z "$(git diff --name-only "$(internal_base)" HEAD | grep -v -E "$unshipped" || true)" ] ||
    echo "  linux: no internal build of what ships at this commit (ci/release.sh internal --vm)"
  begin_steps "beta-$tag"
  step check "$0" check
  step layout "$0" layout
  step push change git push origin develop
  step tag "$0" tag "${tag#v}"
  step workflow "$0" watch "$tag"
  summarize "the beta $tag"
}

stable() {
  [ $# -eq 0 ] || usage
  local beta="" candidate version target
  [ -z "$(git status --porcelain)" ] || refuse "the checkout has changes; a release is tagged on a clean HEAD"
  signed_in_to_github
  git fetch --quiet origin main develop
  for candidate in $(git tag --list 'v*-*' --sort=-v:refname); do
    published "$candidate" && { beta=$candidate; break; }
  done
  [ -n "$beta" ] || die "no published beta: a release ships what a beta tested (ci/release.sh beta)"
  version=${beta#v}
  version=${version%%-*}
  # The beta's commit, or develop's head where only what does not ship changed since it (AGENTS.md, "Versioning").
  target=$(git rev-parse "$beta^{commit}")
  if git merge-base --is-ancestor "$target" origin/develop &&
    [ -z "$(git diff --name-only "$target" origin/develop | grep -v -E "$unshipped" || true)" ]; then
    target=$(git rev-parse origin/develop)
  fi
  # main moves only forward to develop's commits; before the first release it may not be on GitHub yet.
  if git rev-parse --quiet --verify origin/main >/dev/null; then
    git merge-base --is-ancestor origin/main "$target" ||
      refuse "main has commits $(git log -1 --format=%h "$target") lacks: it moves only forward to develop's"
  fi
  echo "The release: v$version, from $(git log -1 --format='%h %s' "$target"), which $beta tested"
  begin_steps "stable-v$version"
  # The beta checked its commit; a later one differs only in what does not ship, and is checked again only for the
  # record `tag` asks for.
  if [ -f "$checked_dir/$target" ]; then
    echo "  $(git rev-parse --short "$target") passed the release's checks already"
  else
    step check "$0" check "$target"
  fi
  step main change git push origin "$target:refs/heads/main"
  # A release stopped after its tag goes on from it.
  if [ "$(git rev-parse --quiet --verify "refs/tags/v$version^{commit}")" = "$target" ] &&
    git ls-remote --exit-code --tags origin "refs/tags/v$version" >/dev/null; then
    echo "  v$version is on $(git rev-parse --short "$target") already: the release goes on from it"
  else
    step tag "$0" tag "$version" "$target"
  fi
  step workflow "$0" watch "v$version"
  summarize "the release v$version"
}

case "${1:-}" in
  "") suggest ;;
  internal) shift; internal "$@" ;;
  beta) shift; beta "$@" ;;
  stable) shift; stable "$@" ;;
  check) shift; check "$@" ;;
  layout) shift; layout "$@" ;;
  flatpak) shift; flatpak_release "$@" ;;
  tag) shift; tag_head "$@" ;;
  build) shift; build "$@" ;;
  publish) shift; publish "$@" ;;
  watch) shift; watch "$@" ;;
  *) usage ;;
esac
