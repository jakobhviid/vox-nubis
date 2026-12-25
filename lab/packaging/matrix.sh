#!/usr/bin/env bash
# Install Vox Nubis's tarball on several distributions at once as a user would, each in a throwaway container on
# Erebus, and its Flatpak on an older system, and print one row per distribution (install-test.sh decides what fits
# where and what is checked). Adapted from Verso's (THIRD-PARTY-NOTICES.md).
#
#   lab/packaging/matrix.sh [TAG] [ROW ...]          a release's files (default: the latest release, a beta too)
#   lab/packaging/matrix.sh --dist DIR [ROW ...]     a build's files: its x86_64 tarball and Flatpak
#                                                    (target/builds/VERSION-BUILD, ci/release.sh build), held to its
#                                                    manifest's version
#
# Rows: fedora/44, ubuntu/26.04 and archlinux take the tarball with README.md's lines; ubuntu/24.04, too old, must have
# its launcher say why; flatpak:ubuntu/24.04 installs the Flatpak there. README.md is this checkout's. Instances are
# named ind-vox-pkg-<row><LAB_SUFFIX>, in the lab project, ephemeral, with a user.expires, and stopped (so deleted) at
# the end.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
EREBUS_DIR=${EREBUS_DIR:-$(cd "$here/../../.." && pwd)/erebus}
[ -f "$EREBUS_DIR/lib/erebus.sh" ] || { echo "no lib/erebus.sh in EREBUS_DIR=$EREBUS_DIR" >&2; exit 1; }
. "$EREBUS_DIR/lib/erebus.sh"
P=lab
WARM_HOURS=${WARM_HOURS:-3}
. "$here/../warm.sh"

packages=$(mktemp -d "${TMPDIR:-/tmp}/vox-packages.XXXX")
# The files go; the logs in $out stay for reading.
trap 'rm -rf "$packages"' EXIT
if [ "${1:-}" = --dist ]; then
  source_dir=${2:?usage: lab/packaging/matrix.sh --dist DIR [ROW ...]}
  shift 2
  cp "$source_dir"/vox-nubis-*x86_64.tar.gz "$source_dir"/vox-nubis-*x86_64.flatpak "$packages/" 2>/dev/null || true
  # The build's version, which --version must say (`2.0.0 (build ...)`: its first word).
  [ ! -f "$source_dir/manifest.json" ] ||
    python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["version"])' "$source_dir/manifest.json" >"$packages/VERSION"
  what="the files in $source_dir"
else
  tag=${1:-$(gh release list -R jakobhviid/vox-nubis --limit 1 --json tagName -q '.[0].tagName' </dev/null)}
  shift || true
  step "downloading $tag"
  # gh can hang after the last asset; the files are complete by then, so a timeout is safe.
  (cd "$packages" && timeout 300 gh release download "$tag" -R jakobhviid/vox-nubis --pattern SHA256SUMS \
    --pattern 'vox-nubis-*x86_64.tar.gz' --pattern 'vox-nubis-*x86_64.flatpak' </dev/null) || true
  (cd "$packages" && sha256sum --check --ignore-missing --quiet SHA256SUMS) || die "$tag's files do not match its SHA256SUMS"
  # A beta's tag carries the build (v2.0.0-build.202612251530); its files say the version alone.
  version=${tag#v}
  echo "${version%-build.*}" >"$packages/VERSION"
  what=$tag
fi
ls "$packages"/vox-nubis-* >/dev/null 2>&1 || die "no tarball or Flatpak in $what"
cp "$repo/README.md" "$packages/"
rows=("$@")
[ ${#rows[@]} -gt 0 ] || rows=(fedora/44 ubuntu/26.04 archlinux ubuntu/24.04 flatpak:ubuntu/24.04)
out=$(mktemp -d "${TMPDIR:-/tmp}/vox-matrix.XXXX")

# Runs in the background, so errexit is off here: a failing step must still stop the instance and leave a row.
run_one() {
  set +e
  local row=$1 name log verdict launched= image=$1 mode=tarball nesting=()
  # `flatpak:ubuntu/24.04` installs the Flatpak on Ubuntu 24.04, whose sandbox needs user namespaces in the container.
  case $row in flatpak:*) image=${row#flatpak:} mode=flatpak nesting=(-c security.nesting=true) ;; esac
  name="ind-vox-pkg-$(tr '/.:' '---' <<<"$row")${LAB_SUFFIX:-}"; log="$out/$name.log"
  {
    # Images downloaded for the first time at once can fail one launch: it is tried twice.
    for attempt in 1 2; do
      if inc launch "images:$image" "$name" --project "$P" --ephemeral -c user.expires="$(expires_at)" \
        "${nesting[@]}" -q </dev/null; then
        launched=yes
        break
      fi
      sleep 5
    done
    if [ -n "$launched" ]; then
      if wait_for "$P" "$name" "network" sh -c 'getent hosts github.com >/dev/null' >/dev/null 2>&1; then
        for file in "$packages"/*; do
          inc file push --project "$P" --create-dirs "$file" "$name/root/packages/$(basename "$file")" </dev/null
        done
        inc file push --project "$P" "$here/install-test.sh" "$name/root/install-test.sh" --mode 0755 </dev/null
        inc exec --project "$P" "$name" -- /root/install-test.sh "$mode" </dev/null
      else
        echo "FAIL: no network"
      fi
      inc stop --project "$P" "$name" -q </dev/null
    else
      echo "FAIL: launch"
    fi
  } >"$log" 2>&1
  verdict=$(tail -1 "$log")
  case $verdict in
    ok:*) ;;
    FAIL:*) verdict="$verdict (log: $log)" ;;
    *) verdict="FAIL: ${verdict:-no verdict} (log: $log)" ;;
  esac
  printf '%-22s %s\n' "$row" "$verdict" >"$out/$name.row"
}
step "testing $what on ${rows[*]}"
for row in "${rows[@]}"; do run_one "$row" & done
wait
cat "$out"/*.row
count=$(ls "$out"/*.row 2>/dev/null | wc -l)
[ "$count" -eq ${#rows[@]} ] || die "$count rows for ${#rows[@]} distributions"
! grep -q "FAIL" "$out"/*.row
