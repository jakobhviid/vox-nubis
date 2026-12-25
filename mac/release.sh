#!/usr/bin/env bash
# Build Vox Nubis for the Mac as it is released (ARCHITECTURE.md, "Releases", "Signing for release"): the bridge for
# Apple silicon (the app is arm64 alone), the app archived and signed with Developer ID under the hardened runtime,
# the login item helper inside it, notarized with an App Store Connect API key and stapled, in a disk image that is
# signed, notarized and stapled in turn, and checked as Gatekeeper will judge a downloaded copy. The release workflow's
# `macos` job runs it on GitHub's macOS runner; on the maintainer's Mac it runs in a Terminal window, where the login
# keychain is open (the mac-dev skill). Adapted from Verso's.
#
#   mac/release.sh [--unsigned | --not-notarized]
#
# The version is the release line's (ci/version.sh, which build-rust.sh hands to Xcode), the same as Linux's tarball:
# a beta's disk image carries the beta's whole version in its name, its app the version without the suffix and the
# beta channel, and the whole version in VoxFullVersion, which About and Sparkle's window show (build-rust.sh). --unsigned builds the same disk image without signing or notarizing it (a check of the
# build where no Developer ID certificate is reachable, as over SSH); --not-notarized signs it but skips the notary
# service, to check the signing on the Mac that built it.
#
# Signed, it reads from the environment:
#   TEAM_ID                  the Apple Developer Program team
#   APP_PROFILE              the name (or UUID) of the app's Developer ID provisioning profile, installed, as the
#                            release workflow installs it: the Keychain's access group is an entitlement only a profile
#                            grants, and it grants the App Group too. Without it, Xcode signs automatically and makes
#                            the profile itself, which needs a Mac whose Xcode is signed in to the team (an individual
#                            membership's export stops at "No Accounts").
#   LOGIN_ITEM_PROFILE       optional, with APP_PROFILE: the name (or UUID) of the login item helper's Developer ID
#                            profile, installed; without it the helper, whose one entitlement is the sandbox, is
#                            signed with the certificate alone.
#   NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER   an App Store Connect API key (.p8 path) and its IDs, or
#   NOTARY_PROFILE           a notarytool keychain profile (`xcrun notarytool store-credentials`)
#
# The result: mac/build/release/vox-nubis-VERSION.dmg
set -euo pipefail
cd "$(dirname "$0")"
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}

usage() { echo "usage: mac/release.sh [--unsigned | --not-notarized]" >&2; exit 2; }
[ $# -le 1 ] || usage
version=$(../ci/version.sh)
signed=yes
notarized=yes
case "${1:-}" in
  "") ;;
  --unsigned) signed=no; notarized=no ;;
  --not-notarized) notarized=no ;;
  *) usage ;;
esac

identity_id=dev.hviid.VoxNubis
out=build/release
archive="$out/VoxNubis.xcarchive"
app_name="Vox Nubis.app"
helper="Contents/Library/LoginItems/VoxNubisLoginItem.app"
helper_id=$identity_id.LoginItem
dmg="$out/vox-nubis-$version.dmg"
rm -rf "$out"
mkdir -p "$out"

if [ "$signed" = yes ]; then
  : "${TEAM_ID:?TEAM_ID is the Apple Developer Program team}"
  if [ -n "${APP_PROFILE:-}" ]; then
    style=manual
    provisioning=()
  else
    style=automatic
    provisioning=(-allowProvisioningUpdates)
  fi
  # The certificate by its fingerprint, so a Mac that also holds development certificates signs with the right one.
  identity=$(security find-identity -v -p codesigning | awk -v team="($TEAM_ID)" \
    '/"Developer ID Application: / && index($0, team) { print $2; exit }')
  [ -n "$identity" ] || { echo "no Developer ID Application certificate of team $TEAM_ID in the keychain" >&2; exit 1; }
fi
if [ "$notarized" = yes ]; then
  if [ -n "${NOTARY_KEY:-}" ]; then
    notary=(--key "$NOTARY_KEY" --key-id "${NOTARY_KEY_ID:?}" --issuer "${NOTARY_ISSUER:?}")
  else
    notary=(--keychain-profile "${NOTARY_PROFILE:?NOTARY_PROFILE or NOTARY_KEY is needed to notarize}")
  fi
fi

# Send a file to Apple's notary service and wait; on a refusal, print the service's log, which names each problem.
notarize() {
  local result status submission
  result=$(xcrun notarytool submit "$1" "${notary[@]}" --wait --output-format json)
  status=$(plutil -extract status raw -o - - <<<"$result")
  submission=$(plutil -extract id raw -o - - <<<"$result")
  echo "notarization of $(basename "$1"): $status ($submission)"
  if [ "$status" != Accepted ]; then
    xcrun notarytool log "$submission" "${notary[@]}" >&2 || true
    exit 1
  fi
}

# A value of the built app's Info.plist.
info() { plutil -extract "$1" raw -o - "$app/Contents/Info.plist" 2>/dev/null || true; }

./build-rust.sh release
xcodegen --quiet
# The app's offline checks first, as a release is checked on the machines it is built on (ci/release.sh check has
# Linux's side).
python3 check.py

# The archive is arm64 alone (project.yml's ARCHS), as the bridge is.
settings=()
if [ "$signed" = no ]; then
  settings+=(CODE_SIGNING_ALLOWED=NO)
elif [ "$style" = manual ]; then
  settings+=(DEVELOPMENT_TEAM="$TEAM_ID" CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY="Developer ID Application"
    APP_PROFILE="$APP_PROFILE" OTHER_CODE_SIGN_FLAGS=--timestamp)
  # project.yml names the helper's profile LOGIN_ITEM_PROFILE; left empty, the helper is signed without one.
  [ -z "${LOGIN_ITEM_PROFILE:-}" ] || settings+=(LOGIN_ITEM_PROFILE="$LOGIN_ITEM_PROFILE")
else
  # Signed for development here; the export below signs it again with Developer ID.
  settings+=(DEVELOPMENT_TEAM="$TEAM_ID")
fi
# ${array[@]+...}: macOS's bash 3.2 calls an empty array unbound under `set -u`.
xcodebuild archive -quiet -project VoxNubis.xcodeproj -scheme VoxNubis -configuration Release \
  -destination 'generic/platform=macOS' -archivePath "$archive" ${provisioning[@]+"${provisioning[@]}"} "${settings[@]}"

if [ "$signed" = yes ]; then
  # Export signs the app again for distribution with its Developer ID profile, and the helper with its own where
  # LOGIN_ITEM_PROFILE names one (else with the certificate alone), all with a secure timestamp and the hardened runtime.
  if [ "$style" = manual ]; then
    profiles="<key>$identity_id</key><string>$APP_PROFILE</string>"
    [ -z "${LOGIN_ITEM_PROFILE:-}" ] || profiles="$profiles<key>$helper_id</key><string>$LOGIN_ITEM_PROFILE</string>"
    profiles="<key>provisioningProfiles</key><dict>$profiles</dict>"
  else
    profiles=""
  fi
  cat >"$out/export.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>developer-id</string>
  <key>signingStyle</key><string>$style</string>
  <key>teamID</key><string>$TEAM_ID</string>
  <key>signingCertificate</key><string>Developer ID Application</string>
  $profiles
</dict>
</plist>
EOF
  xcodebuild -exportArchive -quiet -archivePath "$archive" -exportPath "$out/export" \
    -exportOptionsPlist "$out/export.plist" ${provisioning[@]+"${provisioning[@]}"}
  app="$out/export/$app_name"
else
  app="$archive/Products/Applications/$app_name"
fi

# What a release must carry, before anything is sent to Apple: the login item helper where SMAppService looks for it,
# Sparkle's feed and key, the channel its version says, and its whole version for About and Sparkle's window.
[ -d "$app" ] || { echo "no $app_name in the build" >&2; exit 1; }
[ -d "$app/$helper" ] || { echo "$app_name lacks its login item helper ($helper)" >&2; exit 1; }
[ "$(info CFBundleIdentifier)" = "$identity_id" ] || { echo "$app_name is $(info CFBundleIdentifier), not $identity_id" >&2; exit 1; }
[ -n "$(info SUFeedURL)" ] || { echo "$app_name has no SUFeedURL" >&2; exit 1; }
[ -n "$(info SUPublicEDKey)" ] || { echo "$app_name has no SUPublicEDKey" >&2; exit 1; }
channel=stable
case $version in *-*) channel=beta ;; esac
[ "$(info VoxUpdateChannel)" = "$channel" ] || { echo "$app_name updates on $(info VoxUpdateChannel), not $channel" >&2; exit 1; }
[ "$(info VoxFullVersion)" = "$version" ] || { echo "$app_name says it is $(info VoxFullVersion), not $version" >&2; exit 1; }
architectures=$(lipo -archs "$app/Contents/MacOS/$(info CFBundleExecutable)")
[ "$architectures" = arm64 ] || { echo "$app_name is built for $architectures, not arm64 alone" >&2; exit 1; }
echo "$app_name $(info VoxFullVersion) (build $(info CFBundleVersion)), arm64, the $channel channel"

if [ "$signed" = yes ]; then
  codesign --verify --deep --strict --verbose=2 "$app"
  # The hardened runtime on the app and the helper, which notarization demands; the app's profile inside it, and the
  # helper's inside the helper where one was named.
  for code in "$app" "$app/$helper"; do
    codesign --display --verbose=2 "$code" 2>&1 | grep -q 'flags=.*runtime' ||
      { echo "$(basename "$code") is not signed with the hardened runtime" >&2; exit 1; }
  done
  [ -f "$app/Contents/embedded.provisionprofile" ] || { echo "$app_name carries no provisioning profile" >&2; exit 1; }
  if [ -n "${LOGIN_ITEM_PROFILE:-}" ] && [ ! -f "$app/$helper/Contents/embedded.provisionprofile" ]; then
    echo "the login item helper carries no provisioning profile, though LOGIN_ITEM_PROFILE names one" >&2; exit 1
  fi
  if [ "$notarized" = yes ]; then
    # The app is notarized and stapled first, so a copy taken out of the disk image passes Gatekeeper offline too.
    ditto -c -k --keepParent "$app" "$out/app.zip"
    notarize "$out/app.zip"
    xcrun stapler staple -q "$app"
    xcrun stapler validate -q "$app"
  fi
fi

# The disk image: the app beside a link to Applications, to drag it onto.
stage="$out/disk"
mkdir -p "$stage"
ditto "$app" "$stage/$app_name"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "Vox Nubis" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"

if [ "$signed" = yes ]; then
  codesign --sign "$identity" --timestamp "$dmg"
  codesign --verify --strict --verbose=2 "$dmg"
fi
if [ "$notarized" = yes ]; then
  notarize "$dmg"
  xcrun stapler staple -q "$dmg"
  xcrun stapler validate "$dmg"
  # What Gatekeeper decides on a downloaded copy: both must say "Notarized Developer ID".
  spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
  spctl --assess --type execute --verbose=2 "$app"
fi
if [ "$notarized" = yes ]; then state="signed and notarized"; elif [ "$signed" = yes ]; then state="signed, not notarized"
else state=unsigned; fi
echo "built $dmg ($state)"
