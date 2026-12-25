#!/bin/bash
# Build Vox Nubis's release tarball for this machine's Linux (x86_64 or aarch64) into OUT_DIR, as
# OUT_DIR/vox-nubis-ARCH.tar.gz (vox-nubis-x86_64.tar.gz, vox-nubis-aarch64.tar.gz), which Homebrew's casks install
# (ARCHITECTURE.md, "Packaging"). It is laid out as a prefix, `vox-nubis/`:
#
#   bin/vox-nubis                 the launcher (vox-nubis-launcher.sh), which says why on a system too old for the window
#   libexec/vox-nubis             the window, with libvpx and Google's audio processing module built in (below)
#   share/applications/           the desktop entry, `Exec=vox-nubis`, which the cask writes its own path into, its
#                                 Comment and Keywords in every language (po/i18n.py desktop)
#   share/metainfo/               the AppStream metadata
#   share/gnome-shell/, dbus-1/   GNOME Shell's search provider, and the D-Bus service that starts the app for it
#   share/krunner/                KRunner's D-Bus runner (the same answers), its Comment in every language
#   share/icons/hicolor/          the app icon and the symbolic one, for the icon theme
#   share/vox-nubis/icons/        the app's own icons, which the window looks for beside its folder (`add_icon_folders`),
#                                 and the top bar icon's
#   share/locale/                 the translations, vox-nubis.mo for each language (po/i18n.py mo), where the window
#                                 looks for them beside its folder (`vox_linux::i18n::locale_directory`)
#   share/doc/vox-nubis/          the license, and every crate the window links with its license
#
# The sound theme is the system's (SPEC.md, "Sounds"), so none is carried. Run in the Fedora 44 toolbox, from the
# repository's root: linux/packaging/vox-nubis-tarball.sh OUT_DIR. On x86_64 libvpx's build needs nasm on the PATH; the
# audio processing module's needs meson, ninja, clang (bindgen) and the network (abseil's wrap).
#
# libvpx is built here from its source, at a pinned commit, as a static library linked into the window, whose table of
# exported symbols then has none of it (ARCHITECTURE.md, "Packaging"): a libvpx.so beside the window would be in the
# process's global scope, where GStreamer's vpx plugin, linked to the system's own libvpx, binds to it and fails ("abi
# mismatch"). It is built once into the target folder, and again only when its version changes.
#
# Google's audio processing module (echo cancellation, ARCHITECTURE.md, "Audio") is built in too, from the source the
# webrtc-audio-processing-sys crate ships (`apm-bundled`), with meson and ninja: Fedora's Atomic desktops, for one, do
# not have the library. Its build takes abseil from meson's wrap, verified by its checksum and built static, because the
# system's abseil (Fedora's has a new soname each release) would make the window need that one's .so. Its symbols stay
# its own: the crate renames them, and the window exports none.
#
# Its version is the tree's (ci/version.sh), or VOX_NUBIS_VERSION where that is given (ci/release.sh build), and its build
# number VOX_NUBIS_BUILD where given (none for a tarball of one's own), both built into the window
# (`vox_core::product::VERSION` and `BUILD`, which About and `--version` show). With VOX_NUBIS_LAYOUT_ONLY set, it lays
# the files out in OUT_DIR/vox-nubis and builds nothing: the window is an empty stand-in, and nothing is stripped,
# checked or packed (ci/release.sh layout, the packaging check). Adapted from Verso's (THIRD-PARTY-NOTICES.md).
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
VOX_NUBIS_BUILD=${VOX_NUBIS_BUILD:-}
export VOX_NUBIS_BUILD
# A fixed place for the build where one is given (VOX_NUBIS_TARGET_ROOT, the release workflow's cache), else the tree's:
# a folder of its own, as libvpx built in makes the call's crates build again.
target=${VOX_NUBIS_TARGET_ROOT:-$PWD/target}/package
layout_only=${VOX_NUBIS_LAYOUT_ONLY:-}
# libvpx's release, and its commit, which the clone must be.
libvpx_version=1.17.0
libvpx_commit=6df3ec34557879fff673706f4a1d9fbd0f3a6f0e
libvpx=$target/libvpx-$libvpx_version
if [ -n "$layout_only" ]; then
    programs=$(mktemp -d)
    touch "$programs/vox-nubis"
    libvpx_license=/usr/share/licenses/libvpx/LICENSE
    abseil_license=/usr/share/licenses/abseil-cpp/LICENSE
else
    if [ ! -f "$libvpx/lib/pkgconfig/vpx.pc" ]; then
        rm -rf "$libvpx" "$libvpx-source"
        git -c advice.detachedHead=false clone -q --depth 1 --branch "v$libvpx_version" \
            https://chromium.googlesource.com/webm/libvpx "$libvpx-source"
        [ "$(git -C "$libvpx-source" rev-parse HEAD)" = "$libvpx_commit" ] ||
            { echo "libvpx's v$libvpx_version is not commit $libvpx_commit" >&2; exit 1; }
        # Position independent, for the window's; VP8 and VP9 both ways, the codecs vox-call takes from it.
        (
            cd "$libvpx-source"
            ./configure --prefix="$libvpx" --enable-pic --enable-static --disable-shared --enable-vp8 --enable-vp9 \
                --disable-examples --disable-tools --disable-docs --disable-unit-tests >configure.log 2>&1 ||
                { cat configure.log >&2; exit 1; }
            make -s -j"$(nproc)" >/dev/null
            make -s install >/dev/null
        )
    fi
    libvpx_license=$libvpx-source/LICENSE
    # The audio processing module's build (webrtc-audio-processing-sys, `bundled`) needs two things a plain Fedora
    # toolchain lacks. A pkg-config that does not see the system's abseil, so meson builds abseil from its wrap (cmake,
    # meson's other way to find it, does not know it by the names meson asks for).
    tools=$target/apm-tools
    mkdir -p "$tools"
    printf '#!/bin/sh\nfor argument; do case $argument in absl_*) exit 1 ;; esac; done\nexec %s "$@"\n' \
        "$(command -v pkg-config)" >"$tools/pkg-config"
    chmod +x "$tools/pkg-config"
    # And rust-objcopy, which the crate renames the module's symbols with, looked for in rustc's sysroot: rustup's
    # llvm-tools has it, Fedora's Rust does not. Where it is missing, rustc is asked through a wrapper that names a
    # sysroot whose rust-objcopy is binutils' objcopy (the same options); rustc is otherwise the same.
    host=$(rustc -vV | sed -n 's/^host: //p')
    if [ ! -x "$(rustc --print sysroot)/lib/rustlib/$host/bin/rust-objcopy" ]; then
        mkdir -p "$tools/sysroot/lib/rustlib/$host/bin"
        ln -sf "$(command -v objcopy)" "$tools/sysroot/lib/rustlib/$host/bin/rust-objcopy"
        printf '#!/bin/sh\n[ "$#" = 2 ] && [ "$1" = --print ] && [ "$2" = sysroot ] && { echo %s; exit 0; }\nexec %s "$@"\n' \
            "$tools/sysroot" "$(command -v rustc)" >"$tools/rustc"
        chmod +x "$tools/rustc"
        export RUSTC=$tools/rustc
    fi
    # libvpx-native-sys takes the static library through pkg-config (VPX_STATIC), and builds again when either changes.
    CARGO_TARGET_DIR=$target PKG_CONFIG=$tools/pkg-config PKG_CONFIG_PATH=$libvpx/lib/pkgconfig VPX_STATIC=1 \
        cargo build --release --locked -p vox-nubis --features apm-bundled
    programs=$target/release
    # abseil's license, from the source meson fetched into the module's build (the newest build's, should there be
    # more than one).
    abseil_license=$(find "$target/release/build" -path '*/webrtc-audio-processing/subprojects/abseil-cpp-*/LICENSE' \
        -printf '%T@ %p\n' | sort -n | tail -1 | cut -d' ' -f2-)
    [ -f "$abseil_license" ] || { echo "abseil's license is not in the audio processing module's build" >&2; exit 1; }
fi
stage=$out/vox-nubis
rm -rf "$stage"
mkdir -p "$stage/bin" "$stage/libexec"
install -m 0755 linux/packaging/vox-nubis-launcher.sh "$stage/bin/vox-nubis"
install -m 0755 "$programs/vox-nubis" "$stage/libexec/vox-nubis"
if [ -z "$layout_only" ]; then
    strip "$stage/libexec/vox-nubis"
fi
# The launcher entry, its description and keywords in every language.
python3 -I po/i18n.py desktop linux/packaging/dev.hviid.VoxNubis.desktop "$stage/share/applications/dev.hviid.VoxNubis.desktop"
grep -qx 'Exec=vox-nubis' "$stage/share/applications/dev.hviid.VoxNubis.desktop"
# The texts in the person's language: the catalogs compiled where the window looks for them, `share/locale` beside its
# folder (`vox_linux::i18n::locale_directory`).
python3 -I po/i18n.py mo "$stage/share/locale"
test -f "$stage/share/locale/da/LC_MESSAGES/vox-nubis.mo"
install -D -m 0644 linux/packaging/dev.hviid.VoxNubis.metainfo.xml "$stage/share/metainfo/dev.hviid.VoxNubis.metainfo.xml"
# GNOME Shell's search provider (`search_provider.rs`), and the D-Bus service that starts the app for a search, its
# `Exec=vox-nubis` as the launcher entry's. GNOME reads providers from the system's data folders only (/usr/share,
# /usr/local/share), not from a user's.
install -D -m 0644 linux/packaging/dev.hviid.VoxNubis.search-provider.ini \
    "$stage/share/gnome-shell/search-providers/dev.hviid.VoxNubis.search-provider.ini"
install -D -m 0644 linux/packaging/dev.hviid.VoxNubis.service "$stage/share/dbus-1/services/dev.hviid.VoxNubis.service"
# KRunner's D-Bus runner, the same answers, its description in every language; KRunner reads the user's data folder
# too.
python3 -I po/i18n.py desktop linux/packaging/dev.hviid.VoxNubis.krunner.desktop "$stage/share/krunner/dbusplugins/dev.hviid.VoxNubis.desktop"
grep -q '^Comment\[da\]=' "$stage/share/krunner/dbusplugins/dev.hviid.VoxNubis.desktop"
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
# And the app's own: the send button's plane, the read mark's two ticks, and a call's raised hand (the kit's hand),
# speaker view and chat panel's bubble. Then the kit's drawings of icons Breeze lacks, under names of the app's own (`vox-`), so they show on Plasma.
for icon in vox-send-symbolic system-users-symbolic web-browser-symbolic preferences-system-notifications-symbolic \
    preferences-desktop-appearance-symbolic preferences-system-privacy-symbolic vox-read-symbolic vox-raise-hand-symbolic \
    vox-speaker-view-symbolic vox-chat-symbolic vox-sidebar-right-symbolic vox-camera-off-symbolic vox-microphone-off-symbolic \
    vox-display-symbolic vox-chat-new-symbolic vox-list-symbolic vox-pin-symbolic vox-calendar-symbolic vox-filter-symbolic; do
    install -D -m 0644 "linux/packaging/icons/$icon.svg" "$stage/share/vox-nubis/icons/$icon.svg"
done
install -D -m 0644 LICENSE "$stage/share/doc/vox-nubis/LICENSE"
# Our notices for code taken from others, then every crate the window links, with its license (CREDITS.md; the audio
# processing module's crate carries the module's), then libvpx and abseil, built in, with their sources' (the laid-out
# stand-in takes Fedora's copies of the same).
python3 linux/packaging/third-party-licenses.py "$stage/share/doc/vox-nubis/THIRD-PARTY-LICENSES.md" vox-nubis \
    --library libvpx="$libvpx_license" --library abseil-cpp="$abseil_license"
if [ -n "$layout_only" ]; then
    rm -rf "$programs"
    echo "Laid out in $stage"
    exit 0
fi
# The window finds every library, links no libvpx.so, exports none of libvpx's symbols, and says the version it was
# built as.
libraries=$(ldd "$stage/libexec/vox-nubis")
if grep -E 'not found' <<<"$libraries"; then
    exit 1
fi
if grep -E 'libvpx' <<<"$libraries"; then
    echo "the window links a libvpx.so, where libvpx is to be built in" >&2
    exit 1
fi
if nm -D --defined-only "$stage/libexec/vox-nubis" | grep -E ' vpx_'; then
    echo "the window exports libvpx's symbols, which GStreamer's vpx plugin would bind to" >&2
    exit 1
fi
# The audio processing module and abseil are in the window, not .so files a system may lack.
if grep -E 'libwebrtc-audio-processing|libabsl' <<<"$libraries"; then
    echo "the window links the audio processing module or abseil as a .so, where both are to be built in" >&2
    exit 1
fi
if nm -D --defined-only "$stage/libexec/vox-nubis" | grep -E 'webrtc|absl'; then
    echo "the window exports the audio processing module's symbols" >&2
    exit 1
fi
built=$("$stage/bin/vox-nubis" --version)
expected="Vox Nubis $VOX_NUBIS_VERSION${VOX_NUBIS_BUILD:+ (build $VOX_NUBIS_BUILD)}"
[ "$built" = "$expected" ] || { echo "the window says \"$built\", not $expected" >&2; exit 1; }
cd "$out"
tar --owner=0 --group=0 --numeric-owner -czf "vox-nubis-$arch.tar.gz" vox-nubis
echo "$built"
sha256sum "vox-nubis-$arch.tar.gz"
