#!/usr/bin/env bash
# Build the bridge (shared/vox-bridge) for the Xcode project: a static library for both Mac architectures, its Swift
# bindings, an xcframework that wraps them (ARCHITECTURE.md, "The Mac"), and the version for Xcode. Runs on a Mac with
# the Rust targets added (`rustup target add aarch64-apple-darwin x86_64-apple-darwin`); xcodegen reads the results
# from mac/build/.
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
# The release line's version (ci/version.sh), built into the core as Linux's builds have it
# (`vox_core::product::VERSION`): the window shows it, and the bridge's user agent is the core's.
version=$(ci/version.sh)
export VOX_NUBIS_VERSION=$version
# The oldest macOS the app runs on (project.yml's deploymentTarget): rustc and the C compiler behind ring both read
# it. Without it the C parts are built for the SDK's own version, newer than the app's.
export MACOSX_DEPLOYMENT_TARGET=26.0

# Where Homebrew's `rust` formula is installed beside Homebrew's rustup, its cargo comes first on the PATH and has only
# the host's standard library; rustup's own cargo has both targets. Put it first, for this script only.
if command -v brew >/dev/null && [ -x "$(brew --prefix rustup 2>/dev/null)/bin/cargo" ]; then
  PATH="$(brew --prefix rustup)/bin:$PATH"
fi
targets=(aarch64-apple-darwin x86_64-apple-darwin)

# The call's C and C++ parts are built from source (ARCHITECTURE.md, "The Mac's build"): libopus with cmake, AEC3
# (webrtc-audio-processing) with meson and ninja. Where the Mac lacks them they are kept in mac/build/tools, a Python
# environment of this checkout's own, never installed on the Mac.
tools=$PWD/$out/tools
tools_path=
for tool in cmake meson ninja; do command -v "$tool" >/dev/null || tools_path=$tools/bin; done
if [ -n "$tools_path" ] && [ ! -x "$tools/bin/meson" ]; then
  echo "cmake, meson or ninja missing: kept in $out/tools"
  python3 -m venv "$tools"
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
# meson runs as the machine it builds for, or it leaves the other architecture's sources out: for x86_64, the
# system's universal Python under Rosetta, in an environment of its own.
if [ ! -x "$tools/x86/bin/python3" ]; then
  /usr/bin/arch -x86_64 /usr/bin/python3 -m venv "$tools/x86"
  /usr/bin/arch -x86_64 "$tools/x86/bin/python3" -m pip install -q meson==1.7.0 ninja==1.11.1.4
fi
mkdir -p "$tools/x86-meson" "$tools/no-pkgconfig"
printf '#!/bin/sh\nexec /usr/bin/arch -x86_64 "%s" -m mesonbuild.mesonmain "$@"\n' "$tools/x86/bin/python3" > "$tools/x86-meson/meson"
chmod +x "$tools/x86-meson/meson"

# Homebrew stays out of the build from here on (its abseil, found through pkg-config or cmake, is a library the app
# cannot carry): AEC3 builds its own, and the bridge links nothing outside the system.
export PATH="$(dirname "$(command -v cargo)"):${tools_path:+$tools_path:}/usr/bin:/bin:/usr/sbin:/sbin"
export PKG_CONFIG_LIBDIR=$tools/no-pkgconfig PKG_CONFIG_PATH=

libraries=()
for target in "${targets[@]}"; do
  arch=${target%%-*}
  meson_path=
  case "$arch" in
    aarch64) arch=arm64 ;;
    x86_64) meson_path=$tools/x86-meson: ;;
  esac
  PATH="$meson_path$PATH" CFLAGS="-arch $arch" CXXFLAGS="-arch $arch" LDFLAGS="-arch $arch" \
    cargo build -p vox-bridge --lib "${cargo_profile[@]}" --target "$target"
  libraries+=("target/$target/$profile/libvox_bridge.a")
done

rm -rf "$out/VoxBridge.xcframework" "$out/Generated" "$out/headers" "$out/universal"
mkdir -p "$out/Generated" "$out/headers" "$out/universal"
lipo -create "${libraries[@]}" -output "$out/universal/libvox_bridge.a"

# The bindings come from the library's own metadata, so they always match what was built.
cargo run -q -p vox-bridge --features bindgen --bin uniffi-bindgen -- generate \
  --library "target/${targets[0]}/$profile/libvox_bridge.dylib" --language swift --out-dir "$out/Generated"
mv "$out/Generated/vox_bridgeFFI.h" "$out/headers/"
mv "$out/Generated/vox_bridgeFFI.modulemap" "$out/headers/module.modulemap"

xcodebuild -create-xcframework -library "$out/universal/libvox_bridge.a" -headers "$out/headers" \
  -output "$out/VoxBridge.xcframework" >/dev/null
# Xcode copies the xcframework's library and headers into each build folder once and, with Xcode 27.3, does not copy
# them again when the bridge changes: the build then fails at the bindings' checksums ("cannot find
# 'uniffi_vox_bridge_checksum_...' in scope"). Forgetting each build folder's build database (mac/build/*Data) makes
# the next build copy them again, and costs seconds.
for database in "$out"/*/Build/Intermediates.noindex/XCBuildData; do
  if [ -d "$database" ]; then rm -rf "$database"; fi
done

# The release line's version, the same as Linux's packages', and the build number, the build's UTC time to the minute
# (20261223.1435), which rises with every build as Sparkle needs, also between two builds of one version;
# Config/Base.xcconfig reads them. A beta's version without its suffix (0.2.0 for 0.2.0-beta.1): Apple's version
# strings are numbers alone, and Sparkle's beta channel, not the number, is what makes a build a beta.
marketing=${version%%-*}
channel=stable
[ "$version" = "$marketing" ] || channel=beta
printf 'MARKETING_VERSION = %s\nCURRENT_PROJECT_VERSION = %s\nVOX_CHANNEL = %s\n' "$marketing" "$(date -u +%Y%m%d.%H%M)" "$channel" \
  > "$out/Version.xcconfig"
echo "built $out/VoxBridge.xcframework and $out/Generated/vox_bridge.swift ($profile, $version)"
