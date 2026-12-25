#!/bin/bash
# The source a Flatpak is built from, into OUT_DIR: `vox-nubis-source.tar.gz`, what git holds at HEAD, so nothing the
# tree ignores (credentials, build output, pictures) goes in, with every crate vendored and a .cargo/config.toml that
# points cargo at them, so the build needs no network; and beside it the tree's manifest, dev.hviid.VoxNubis.yml, with
# the archive's sha256 under its path, so flatpak-builder's cache, kept between builds, takes a changed archive for a
# new one (it tells a local archive by its checksum, not its path). Needs git and cargo (the toolbox has both). Run
# from the repository's root, or from a tree `git archive` unpacked, which is then taken as it is:
#
#   linux/packaging/flatpak/source-archive.sh OUT_DIR
#
# VOX_NUBIS_METAINFO names an AppStream file to put in place of the tree's: a release's, with its `<releases>`
# (ci/release.sh build), which git does not hold.
# Adapted from Verso's (THIRD-PARTY-NOTICES.md).
set -euo pipefail
umask 022
out=${1:?usage: linux/packaging/flatpak/source-archive.sh OUT_DIR}
mkdir -p "$out"
out=$(cd "$out" && pwd)
# The version the Flatpak is built as (`vox_core::product::VERSION`): VOX_NUBIS_VERSION where given (build.sh passes
# the tree's), else the tree's from its tags (ci/version.sh), else none, and it builds as 0.0.0.
# VOX_NUBIS_BUILD, where given, is its build number (`vox_core::product::BUILD`).
version=${VOX_NUBIS_VERSION:-$( [ -x ci/version.sh ] && ci/version.sh 2>/dev/null || true)}
metainfo=${VOX_NUBIS_METAINFO:+$(realpath "$VOX_NUBIS_METAINFO")}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    git archive --format=tar --prefix=vox-nubis/ HEAD | tar -x -C "$stage"
else
    mkdir "$stage/vox-nubis"
    tar -c --exclude=./target --exclude=./vendor -C . . | tar -x -C "$stage/vox-nubis"
fi
cd "$stage/vox-nubis"
[ -z "$metainfo" ] || cp "$metainfo" linux/packaging/dev.hviid.VoxNubis.metainfo.xml
mkdir -p .cargo
# The configuration cargo prints goes in the file; its progress goes to stderr.
cargo vendor --locked vendor > .cargo/config.toml
printf '\n[net]\noffline = true\n' >> .cargo/config.toml
[ -z "$version" ] || printf '\n[env]\nVOX_NUBIS_VERSION = "%s"\n' "$version" >> .cargo/config.toml
# The build number beside it, where one is given (ci/release.sh build), as the tarball of the same build carries.
[ -z "$version" ] || [ -z "${VOX_NUBIS_BUILD:-}" ] || printf 'VOX_NUBIS_BUILD = "%s"\n' "$VOX_NUBIS_BUILD" >> .cargo/config.toml
tar -czf "$out/vox-nubis-source.tar.gz" -C "$stage" vox-nubis
sum=$(sha256sum "$out/vox-nubis-source.tar.gz" | cut -d' ' -f1)
sed "s|^\( *\)path: vox-nubis-source.tar.gz\$|&\n\1sha256: $sum|" linux/packaging/flatpak/dev.hviid.VoxNubis.yml \
    > "$out/dev.hviid.VoxNubis.yml"
grep -q "sha256: $sum" "$out/dev.hviid.VoxNubis.yml" ||
    { echo "source-archive.sh: the manifest names no vox-nubis-source.tar.gz" >&2; exit 1; }
echo "made $out/vox-nubis-source.tar.gz and $out/dev.hviid.VoxNubis.yml"
