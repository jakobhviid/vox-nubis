#!/usr/bin/env bash
# Build the bridge (shared/vox-bridge) for the Xcode project: a static library for Apple silicon (the Mac app is arm64
# alone; ARCHITECTURE.md, "The Mac's build"), its Swift bindings, an xcframework that wraps them, the texts' tables
# and the version for Xcode. Runs on an Apple silicon Mac with the Rust target added (`rustup target add aarch64-apple-darwin`); xcodegen
# reads the results from mac/build/.
#
#   mac/build-rust.sh [debug|release]      (release when not given)
set -euo pipefail
cd "$(dirname "$0")/.."

usage="usage: mac/build-rust.sh [debug|release]"
profile=release
for argument in "$@"; do
  case "$argument" in
    release | debug) profile=$argument ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
done
# Never an empty array: macOS's bash 3.2 calls one unbound under `set -u`.
case "$profile" in
  release) cargo_profile=(--release) ;;
  debug) cargo_profile=(--profile dev) ;;
esac
out=mac/build
# The release line's version (ci/version.sh, or VOX_NUBIS_VERSION where ci/release.sh build gives it), built into the
# core as Linux's builds have it (`vox_core::product::VERSION`): the window shows it, and the bridge's user agent is the
# core's. The build number is VOX_NUBIS_BUILD where given (a release build's, the same as its Linux files'), else this
# build's UTC time to the minute; only a given one goes into the core, so a Debug build's core is not built again each
# minute.
version=${VOX_NUBIS_VERSION:-$(ci/version.sh)}
export VOX_NUBIS_VERSION=$version
build=${VOX_NUBIS_BUILD:-$(date -u +%Y%m%d%H%M)}
# The oldest macOS the app runs on (project.yml's deploymentTarget): rustc and the C compiler behind ring both read
# it. Without it the C parts are built for the SDK's own version, newer than the app's.
export MACOSX_DEPLOYMENT_TARGET=26.0

# Where Homebrew's `rust` formula is installed beside Homebrew's rustup, its cargo comes first on the PATH and has only
# the host's standard library; rustup's own cargo has the target. Put it first, for this script only.
if command -v brew >/dev/null && [ -x "$(brew --prefix rustup 2>/dev/null)/bin/cargo" ]; then
  PATH="$(brew --prefix rustup)/bin:$PATH"
fi
target=aarch64-apple-darwin

# The call's C and C++ parts are built from source (ARCHITECTURE.md, "The Mac's build"): libopus with cmake, AEC3
# (webrtc-audio-processing) with meson and ninja. Where the Mac lacks them they are kept in mac/build/tools, a Python
# environment of this checkout's own, never installed on the Mac. One that no longer runs (its scripts name the folder
# it was made in, so a mac/build copied from another checkout has them point elsewhere) is made again.
tools=$PWD/$out/tools
tools_path=
for tool in cmake meson ninja; do command -v "$tool" >/dev/null || tools_path=$tools/bin; done
if [ -n "$tools_path" ] && ! "$tools/bin/meson" --version >/dev/null 2>&1; then
  echo "cmake, meson or ninja missing: kept in $out/tools"
  python3 -m venv --clear "$tools"
  "$tools/bin/python3" -m pip install -q cmake==3.31.6 meson==1.7.0 ninja==1.11.1.4
fi
# AEC3's build renames its symbols with rust-objcopy, which rustup's llvm-tools has. Without it, LLVM's llvm-objcopy
# (Homebrew's llvm) takes its place: the build asks rustc for its sysroot, and a wrapper answers that one question with
# a folder holding it.
host=$(rustc -vV | sed -n 's/^host: //p')
if [ ! -x "$(rustc --print sysroot)/lib/rustlib/$host/bin/rust-objcopy" ]; then
  objcopy=$(command -v llvm-objcopy || true)
  if [ -z "$objcopy" ] && command -v brew >/dev/null; then
    for found in "$(brew --prefix)"/opt/llvm*/bin/llvm-objcopy; do [ -x "$found" ] && objcopy=$found; done
  fi
  [ -n "$objcopy" ] || { echo "AEC3 needs rust-objcopy (rustup component add llvm-tools) or llvm-objcopy" >&2; exit 1; }
  mkdir -p "$tools/sysroot/lib/rustlib/$host/bin" "$tools/rustc"
  ln -sf "$objcopy" "$tools/sysroot/lib/rustlib/$host/bin/rust-objcopy"
  printf '#!/bin/sh\nif [ $# -eq 2 ] && [ "$1" = --print ] && [ "$2" = sysroot ]; then echo "%s"; exit 0; fi\nexec "%s" "$@"\n' \
    "$tools/sysroot" "$(command -v rustc)" > "$tools/rustc/rustc"
  chmod +x "$tools/rustc/rustc"
  export RUSTC=$tools/rustc/rustc
fi
mkdir -p "$tools/no-pkgconfig"

# Homebrew stays out of the build from here on (its abseil, found through pkg-config or cmake, is a library the app
# cannot carry): AEC3 builds its own, and the bridge links nothing outside the system.
export PATH="$(dirname "$(command -v cargo)"):${tools_path:+$tools_path:}/usr/bin:/bin:/usr/sbin:/sbin"
export PKG_CONFIG_LIBDIR=$tools/no-pkgconfig PKG_CONFIG_PATH=

# libvpx, VP8 and VP9 for the call's video (vox-call's `video`), built from source at a pinned commit as the Linux
# tarball's is (linux/packaging/vox-nubis-tarball.sh): a static library for Apple silicon and the app's oldest macOS,
# kept in mac/build, which libvpx-native-sys links through VPX_LIB_DIR (its bindings for this version are its own).
libvpx_version=1.17.0
libvpx_commit=6df3ec34557879fff673706f4a1d9fbd0f3a6f0e
libvpx=$PWD/$out/libvpx-$libvpx_version
if [ ! -f "$libvpx/lib/libvpx.a" ]; then
  echo "libvpx $libvpx_version: built in $out (once)"
  rm -rf "$libvpx" "$libvpx-source"
  git -c advice.detachedHead=false clone -q --depth 1 --branch "v$libvpx_version" \
    https://chromium.googlesource.com/webm/libvpx "$libvpx-source"
  [ "$(git -C "$libvpx-source" rev-parse HEAD)" = "$libvpx_commit" ] ||
    { echo "libvpx's v$libvpx_version is not commit $libvpx_commit" >&2; exit 1; }
  (
    cd "$libvpx-source"
    ./configure --target=arm64-darwin23-gcc --prefix="$libvpx" --enable-pic --enable-static --disable-shared \
      --enable-vp8 --enable-vp9 --disable-examples --disable-tools --disable-docs --disable-unit-tests \
      --extra-cflags="-mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET" >configure.log 2>&1 ||
      { cat configure.log >&2; exit 1; }
    make -s -j"$(sysctl -n hw.ncpu)" >/dev/null
    make -s install >/dev/null
  )
fi

# Both cargo runs below (the library, and the bindings' generator, which builds the bridge for the host) link it.
export VPX_LIB_DIR="$libvpx/lib" VPX_INCLUDE_DIR="$libvpx/include" VPX_VERSION=$libvpx_version VPX_STATIC=1

CFLAGS="-arch arm64" CXXFLAGS="-arch arm64" LDFLAGS="-arch arm64" \
  cargo build -p vox-bridge --lib "${cargo_profile[@]}" --target "$target"

rm -rf "$out/VoxBridge.xcframework" "$out/Generated" "$out/headers" "$out/universal"
mkdir -p "$out/Generated" "$out/headers"

# The bindings come from the library's own metadata, so they always match what was built.
cargo run -q -p vox-bridge --features bindgen --bin uniffi-bindgen -- generate \
  --library "target/$target/$profile/libvox_bridge.dylib" --language swift --out-dir "$out/Generated"
mv "$out/Generated/vox_bridgeFFI.h" "$out/headers/"
mv "$out/Generated/vox_bridgeFFI.modulemap" "$out/headers/module.modulemap"

xcodebuild -create-xcframework -library "target/$target/$profile/libvox_bridge.a" -headers "$out/headers" \
  -output "$out/VoxBridge.xcframework" >/dev/null
# Xcode copies the xcframework's library and headers into each build folder once and, with Xcode 27.3, does not copy
# them again when the bridge changes: the build then fails at the bindings' checksums ("cannot find
# 'uniffi_vox_bridge_checksum_...' in scope"). Forgetting each build folder's build database (mac/build/*Data) makes
# the next build copy them again, and costs seconds.
for database in "$out"/*/Build/Intermediates.noindex/XCBuildData; do
  if [ -d "$database" ]; then rm -rf "$database"; fi
done

# The app's texts in each language offered, from the catalogs Linux reads too (ARCHITECTURE.md, "Translations"):
# tr()'s tables, which project.yml carries whole as the app's resources. Their .lproj folders are the app's
# localizations, the languages macOS offers for it.
rm -rf "$out/Localization"
python3 -I po/i18n.py apple "$out/Localization"

# The release line's version, the same as Linux's packages', and the build number (202612231435), which rises with
# every build as Sparkle needs, also between two builds of one version; Config/Base.xcconfig reads them. The version
# has no channel in it (ARCHITECTURE.md, "Releases"): one build goes to beta and then to stable unchanged, and the
# person's Settings choose Sparkle's channel (Updates.swift). It goes into the Info.plist's VoxFullVersion too, which
# About and Sparkle's window show with the build number beside it (AppVersion.swift).
marketing=${version%%-*}
printf 'MARKETING_VERSION = %s\nCURRENT_PROJECT_VERSION = %s\nVOX_FULL_VERSION = %s\n' \
  "$marketing" "$build" "$version" > "$out/Version.xcconfig"
echo "built $out/VoxBridge.xcframework and $out/Generated/vox_bridge.swift ($profile, $version, build $build)"
