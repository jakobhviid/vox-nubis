#!/bin/bash
# Build Vox Nubis's Flatpak (ARCHITECTURE.md, "Vox Nubis as a Flatpak") into OUT_DIR as vox-nubis-ARCH.flatpak, for the
# container's architecture (vox-nubis-x86_64.flatpak, vox-nubis-aarch64.flatpak), on a machine without
# flatpak-builder (an immutable host such as Silverblue): in a Fedora 44 container (podman, else docker) with
# flatpak-builder and cargo. It builds what git holds at HEAD: the container vendors the crates into the
# source archive (source-archive.sh), and flatpak-builder builds it offline. Run from the repository's root:
#
#   linux/packaging/flatpak/build.sh OUT_DIR
#
# The GNOME runtime and SDK, the Rust extension, cargo's downloads and flatpak-builder's state are kept between builds
# in VOX_NUBIS_FLATPAK_HOME (default ~/.cache/vox-nubis-flatpak); the container's image is made once as
# localhost/vox-nubis-flatpak-builder. flatpak-builder's sandbox needs the container privileged. In the container the
# script runs itself again: build.sh --inside OUT_DIR.
#
#   linux/packaging/flatpak/build.sh --from SOURCE_DIR OUT_DIR
#
# builds what source-archive.sh made already, the archive and the manifest with its checksum in SOURCE_DIR, rather
# than HEAD: a release's, made by `ci/release.sh build` and built by `ci/release.sh flatpak`.
#
# VOX_NUBIS_PLATFORM (linux/arm64) runs the container for another architecture, where the machine runs it through
# qemu-user's binfmt (lab/packaging/aarch64.sh); its image is the builder's with the architecture in its name. Adapted
# from Verso's (THIRD-PARTY-NOTICES.md).
set -euo pipefail
umask 022

platform=${VOX_NUBIS_PLATFORM:-}
image=localhost/vox-nubis-flatpak-builder${platform:+-${platform##*/}}
platform_option=()
[ -z "$platform" ] || platform_option=(--platform "$platform")
fedora_image=${VOX_NUBIS_FEDORA_IMAGE:-registry.fedoraproject.org/fedora:44}
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
app=dev.hviid.VoxNubis
# The container's architecture, which the bundle is for.
bundle=vox-nubis-$(uname -m).flatpak

die() {
    echo "build.sh: $*" >&2
    exit 1
}

# On the build machine: HEAD as an archive (or the source given), the image once, then one container for the build.
outside() {
    local source="" engine home version="" mounts=()
    if [ "${1:-}" = --from ]; then
        source=${2:?usage: linux/packaging/flatpak/build.sh --from SOURCE_DIR OUT_DIR}
        shift 2
        [ -f "$source/vox-nubis-source.tar.gz" ] && [ -f "$source/$app.yml" ] ||
            die "$source lacks vox-nubis-source.tar.gz or $app.yml (source-archive.sh makes them)"
        source=$(cd "$source" && pwd)
        mounts=(-v "$source:/source:ro")
    fi
    local out=${1:?usage: linux/packaging/flatpak/build.sh [--from SOURCE_DIR] OUT_DIR}
    engine=$(command -v podman || command -v docker) || die "podman or docker builds the Flatpak; neither is here"
    home=${VOX_NUBIS_FLATPAK_HOME:-$HOME/.cache/vox-nubis-flatpak}
    mkdir -p "$out" "$home"
    out=$(cd "$out" && pwd)
    if [ -z "$source" ]; then
        git archive --format=tar -o "$out/head.tar" HEAD
        # The tree's version, which the archive's tree cannot count without its history (source-archive.sh).
        version=${VOX_NUBIS_VERSION:-$(ci/version.sh 2>/dev/null || true)}
    fi
    if ! "$engine" image inspect "$image" >/dev/null 2>&1; then
        echo "The builder's image, once: $fedora_image with flatpak-builder and cargo"
        local context
        context=$(mktemp -d)
        printf 'FROM %s\nRUN dnf install -y -q flatpak flatpak-builder git cargo && dnf clean all\n' "$fedora_image" \
            | "$engine" build -q ${platform_option[@]+"${platform_option[@]}"} -t "$image" -f - "$context"
        rmdir "$context"
    fi
    echo "Vox Nubis's Flatpak, in $image"
    "$engine" run --rm --privileged --security-opt label=disable ${platform_option[@]+"${platform_option[@]}"} \
        -v "$PWD/linux/packaging:/packaging:ro" -v "$out:/out" -v "$home:/home/builder" ${mounts[@]+"${mounts[@]}"} \
        -e HOME=/home/builder -e CARGO_HOME=/home/builder/cargo -e VOX_NUBIS_VERSION="$version" \
        -e VOX_NUBIS_BUILD="${VOX_NUBIS_BUILD:-}" \
        "$image" bash /packaging/flatpak/build.sh --inside /out
    rm -f "$out/head.tar"
}

# In the container: the source with its crates (made here from HEAD, or given), the runtime from Flathub where it is
# missing, the build, the bundle. The manifest carries the archive's checksum, so the state kept between builds takes
# only an unchanged module from its cache.
inside() {
    local out=$1 work=/home/builder/work
    rm -rf "$work"
    mkdir -p "$work/tree"
    if [ -f /source/vox-nubis-source.tar.gz ]; then
        cp /source/vox-nubis-source.tar.gz /source/$app.yml "$work/"
    else
        tar -x -f "$out/head.tar" -C "$work/tree"
        (cd "$work/tree" && bash /packaging/flatpak/source-archive.sh "$work")
    fi
    cd "$work"
    flatpak remote-add --user --if-not-exists flathub "$flathub"
    flatpak-builder --user --install-deps-from=flathub --force-clean \
        --state-dir=/home/builder/state --repo=/home/builder/repo build $app.yml
    flatpak build-bundle /home/builder/repo "$out/$bundle" $app --runtime-repo="$flathub"
    rm -rf "$work"
    echo "built $out/$bundle"
}

if [ "${1:-}" = --inside ]; then
    inside "${2:?}"
else
    outside "$@"
fi
