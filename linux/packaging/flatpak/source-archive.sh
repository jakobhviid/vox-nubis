#!/bin/bash
# The source a Flatpak is built from (`vox-nubis-source.tar.gz` beside dev.hviid.VoxNubis.yml): what git holds at
# HEAD, so nothing the tree ignores (credentials, build output, pictures) goes in, with every crate vendored and a
# .cargo/config.toml that points cargo at them, so the build needs no network. Needs git and cargo (the toolbox has
# both). Run from the repository's root, or from a tree `git archive` unpacked, which is then taken as it is:
#
#   linux/packaging/flatpak/source-archive.sh OUT_DIR
#
# Adapted from Verso's (THIRD-PARTY-NOTICES.md).
set -euo pipefail
umask 022
out=${1:?usage: linux/packaging/flatpak/source-archive.sh OUT_DIR}
mkdir -p "$out"
out=$(cd "$out" && pwd)
# The version the Flatpak is built as (`vox_core::product::VERSION`): VOX_NUBIS_VERSION where given (build.sh passes
# the tree's), else the tree's from its tags (ci/version.sh), else none, and it builds as 0.0.0.
version=${VOX_NUBIS_VERSION:-$( [ -x ci/version.sh ] && ci/version.sh 2>/dev/null || true)}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    git archive --format=tar --prefix=vox-nubis/ HEAD | tar -x -C "$stage"
else
    mkdir "$stage/vox-nubis"
    tar -c --exclude=./target --exclude=./vendor -C . . | tar -x -C "$stage/vox-nubis"
fi
cd "$stage/vox-nubis"
mkdir -p .cargo
# The configuration cargo prints goes in the file; its progress goes to stderr.
cargo vendor --locked vendor > .cargo/config.toml
printf '\n[net]\noffline = true\n' >> .cargo/config.toml
[ -z "$version" ] || printf '\n[env]\nVOX_NUBIS_VERSION = "%s"\n' "$version" >> .cargo/config.toml
tar -czf "$out/vox-nubis-source.tar.gz" -C "$stage" vox-nubis
echo "made $out/vox-nubis-source.tar.gz"
