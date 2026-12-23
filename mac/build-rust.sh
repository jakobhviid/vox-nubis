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

libraries=()
for target in "${targets[@]}"; do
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
