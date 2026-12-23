#!/bin/bash
# Build Vox Nubis's release tarball for this machine's Linux (x86_64 or aarch64) into OUT_DIR, as
# OUT_DIR/vox-nubis-ARCH.tar.gz (vox-nubis-x86_64.tar.gz, vox-nubis-aarch64.tar.gz), which Homebrew's casks install
# (ARCHITECTURE.md, "Packaging"). It is laid out as a prefix, `vox-nubis/`:
#
#   bin/vox-nubis                 the launcher (vox-nubis-launcher.sh), which says why on a system too old for the window
#   libexec/vox-nubis             the window, whose run path, $ORIGIN/lib, finds the libraries it carries
#   libexec/lib/                  the libraries a desktop may lack or carry under another version (libvpx)
#   share/applications/           the desktop entry, `Exec=vox-nubis`, which the cask writes its own path into
#   share/metainfo/               the AppStream metadata
#   share/icons/hicolor/          the app icon and the symbolic one, for the icon theme
#   share/vox-nubis/icons/        the app's own icons, which the window looks for beside its folder (`add_icon_folders`),
#                                 and the top bar icon's
#   share/doc/vox-nubis/          the license, and every crate the window links with its license
#
# The sound theme is the system's (SPEC.md, "Sounds"), so none is carried. Run in the Fedora 44 toolbox, from the
# repository's root: linux/packaging/vox-nubis-tarball.sh OUT_DIR
#
# Its version is the tree's (ci/version.sh), or VOX_NUBIS_VERSION where that is given (ci/release.sh build, rehearsing a
# tag not made yet), built into the window (`vox_core::product::VERSION`). With VOX_NUBIS_LAYOUT_ONLY set, it lays the
# files out in OUT_DIR/vox-nubis and builds nothing: the window is an empty stand-in, and nothing is stripped, checked
# or packed (ci/release.sh layout, the packaging check). Adapted from Verso's (THIRD-PARTY-NOTICES.md).
set -euo pipefail
# A step that fails says which, where set -e alone would end the script without a word.
trap 'echo "vox-nubis-tarball.sh: line $LINENO failed: $BASH_COMMAND" >&2' ERR
out=${1:?usage: linux/packaging/vox-nubis-tarball.sh OUT_DIR}
mkdir -p "$out"
out=$(cd "$out" && pwd)
# Built where it runs, as the release workflow builds each on a runner of its own: no cross-compiling.
arch=$(uname -m)
case $arch in
    x86_64 | aarch64) ;;
    *) echo "vox-nubis-tarball.sh: no tarball for $arch, only x86_64 and aarch64" >&2; exit 1 ;;
esac
VOX_NUBIS_VERSION=${VOX_NUBIS_VERSION:-$(ci/version.sh)}
export VOX_NUBIS_VERSION
# A fixed place for the build where one is given (VOX_NUBIS_TARGET_ROOT, the release workflow's cache), else the tree's:
# a folder of its own, as the run path below makes every crate build again.
target=${VOX_NUBIS_TARGET_ROOT:-$PWD/target}/package
layout_only=${VOX_NUBIS_LAYOUT_ONLY:-}
# The libraries the tarball carries, by the start of their names.
carried=(libvpx.so)
if [ -n "$layout_only" ]; then
    programs=$(mktemp -d)
    touch "$programs/vox-nubis"
else
    CARGO_TARGET_DIR=$target RUSTFLAGS='-C link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib' \
        cargo build --release --locked -p vox-nubis
    programs=$target/release
fi
stage=$out/vox-nubis
rm -rf "$stage"
mkdir -p "$stage/bin" "$stage/libexec/lib"
install -m 0755 linux/packaging/vox-nubis-launcher.sh "$stage/bin/vox-nubis"
install -m 0755 "$programs/vox-nubis" "$stage/libexec/vox-nubis"
if [ -z "$layout_only" ]; then
    strip "$stage/libexec/vox-nubis"
    for name in "${carried[@]}"; do
        # awk reads all of ldd's lines: one that stopped at the first match would leave ldd to die of SIGPIPE, which
        # pipefail turns into a silent failure, as it did on GitHub's runner.
        library=$(ldd "$programs/vox-nubis" | awk -v name="$name" '!found && index($1, name) == 1 { print $3; found = 1 }')
        [ -n "$library" ] || { echo "the window links no $name" >&2; exit 1; }
        # Under the name the window asks for (libvpx.so.9), the file itself rather than the link.
        cp -L "$library" "$stage/libexec/lib/$(ldd "$programs/vox-nubis" | awk -v name="$name" '!found && index($1, name) == 1 { print $1; found = 1 }')"
    done
else
    touch "$stage/libexec/lib/libvpx.so.9"
fi
install -D -m 0644 linux/packaging/dev.hviid.VoxNubis.desktop "$stage/share/applications/dev.hviid.VoxNubis.desktop"
grep -qx 'Exec=vox-nubis' "$stage/share/applications/dev.hviid.VoxNubis.desktop"
install -D -m 0644 linux/packaging/dev.hviid.VoxNubis.metainfo.xml "$stage/share/metainfo/dev.hviid.VoxNubis.metainfo.xml"
install -D -m 0644 linux/packaging/icons/dev.hviid.VoxNubis.svg "$stage/share/icons/hicolor/scalable/apps/dev.hviid.VoxNubis.svg"
install -D -m 0644 linux/packaging/icons/dev.hviid.VoxNubis-symbolic.svg \
    "$stage/share/icons/hicolor/symbolic/apps/dev.hviid.VoxNubis-symbolic.svg"
for look in cloud night cloud-night; do
    install -D -m 0644 "linux/packaging/icons/dev.hviid.VoxNubis-$look.svg" "$stage/share/vox-nubis/icons/dev.hviid.VoxNubis-$look.svg"
done
# The top bar icon's (`tray.rs`), symbolic and in colour, in the app's own folder, which the icon names to the desktop:
# the desktop looks for an item's icons there as files, not as an icon theme.
for icon in symbolic unread-symbolic call-symbolic ringing-symbolic tray tray-unread tray-call tray-ringing; do
    install -D -m 0644 "linux/packaging/icons/dev.hviid.VoxNubis-$icon.svg" "$stage/share/vox-nubis/icons/dev.hviid.VoxNubis-$icon.svg"
done
# Symbolic icons Adwaita does not ship (or keeps only in its legacy folder), from GNOME's Icon Development Kit (CC0).
# And the app's own: the send button's plane, the read mark's two ticks, and a call's raised hand (the kit's hand) and
# speaker view.
for icon in vox-send-symbolic system-users-symbolic web-browser-symbolic preferences-system-notifications-symbolic \
    preferences-desktop-appearance-symbolic preferences-system-privacy-symbolic vox-read-symbolic vox-raise-hand-symbolic \
    vox-speaker-view-symbolic; do
    install -D -m 0644 "linux/packaging/icons/$icon.svg" "$stage/share/vox-nubis/icons/$icon.svg"
done
install -D -m 0644 LICENSE "$stage/share/doc/vox-nubis/LICENSE"
# Our notices for code taken from others, then every crate the window links, with its license (CREDITS.md), then the
# libraries it carries, with theirs as Fedora ships them.
python3 linux/packaging/third-party-licenses.py "$stage/share/doc/vox-nubis/THIRD-PARTY-LICENSES.md" vox-nubis \
    --library libvpx=/usr/share/licenses/libvpx/LICENSE
if [ -n "$layout_only" ]; then
    rm -rf "$programs"
    echo "Laid out in $stage"
    exit 0
fi
# The window finds every library, the carried ones beside it, and says the version it was built as.
if ldd "$stage/libexec/vox-nubis" | grep -E 'not found'; then
    exit 1
fi
grep -q "=> $stage/libexec/lib/libvpx.so" <<<"$(ldd "$stage/libexec/vox-nubis")" ||
    { echo "the window does not take the libvpx it carries" >&2; exit 1; }
built=$("$stage/bin/vox-nubis" --version)
[ "$built" = "Vox Nubis $VOX_NUBIS_VERSION" ] || { echo "the window says \"$built\", not Vox Nubis $VOX_NUBIS_VERSION" >&2; exit 1; }
cd "$out"
tar --owner=0 --group=0 --numeric-owner -czf "vox-nubis-$arch.tar.gz" vox-nubis
echo "$built"
sha256sum "vox-nubis-$arch.tar.gz"
