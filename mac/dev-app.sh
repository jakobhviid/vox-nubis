#!/usr/bin/env bash
# Vox Nubis Dev: the Debug build of the Mac app, signed with the developer's own team (Config/Local.xcconfig),
# installed as /Applications/Vox Nubis Dev.app and started. It has an identity of its own (dev.hviid.VoxNubis.Dev, its
# container, settings and Keychain items), so it lives beside an installed release.
#
#   mac/dev-app.sh            build, install and start
#   mac/dev-app.sh --build-only   build and sign only: the app stays in this checkout's build/DevData (for the test VMs,
#                             `lab/mac-vm/vm.sh install-mac <that path>`), nothing installed or started on this Mac
#   mac/dev-app.sh --remove   quit it, unregister it and delete it
#
# Signing needs the login keychain, which an SSH session cannot reach: from SSH, run mac/dev-app.command in the
# developer's session (`ci/mac.sh dev`, the mac-dev skill), and read mac/build/dev-app.log. Where Xcode has no account
# on the Mac, the git-ignored mac/.env.local names the App Store Connect API key (ASC_KEY_ID, ASC_ISSUER_ID; the key
# in ~/.appstoreconnect/private_keys/), through which xcodebuild provisions the App IDs and profiles.
set -euo pipefail
cd "$(dirname "$0")"
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
built="build/DevData/Build/Products/Debug/Vox Nubis Dev.app"
installed="/Applications/Vox Nubis Dev.app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
if [ "${1:-}" = "--remove" ]; then
  pkill -f "Vox Nubis Dev.app/Contents/" || true
  for app in "$installed" "$built"; do
    if [ -d "$app" ]; then "$lsregister" -u "$app"; fi
  done
  rm -rf "$installed" build/DevData
  echo "removed Vox Nubis Dev"
  exit 0
fi
authentication=()
if [ -f .env.local ]; then
  # shellcheck source=/dev/null
  . ./.env.local
  if [ -n "${ASC_KEY_ID:-}" ] && [ -n "${ASC_ISSUER_ID:-}" ]; then
    authentication=(-authenticationKeyPath "$HOME/.appstoreconnect/private_keys/AuthKey_$ASC_KEY_ID.p8"
      -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
  fi
fi
./build-rust.sh debug
xcodegen -q
xcodebuild -project VoxNubis.xcodeproj -scheme VoxNubis -configuration Debug -destination platform=macOS \
  -derivedDataPath build/DevData -allowProvisioningUpdates ${authentication[@]+"${authentication[@]}"} build -quiet
if [ "${1:-}" = "--build-only" ]; then
  echo "built $PWD/$built"
  exit 0
fi
# Only the Dev app stops, matched by its path; a release keeps running.
pkill -f "Vox Nubis Dev.app/Contents/" || true
ditto "$built" "$installed.new"
rm -rf "$installed"
mv "$installed.new" "$installed"
touch "$installed"  # macOS caches an app's icon by its path (the mac-dev skill)
open "$installed"
echo "installed and started $installed"
