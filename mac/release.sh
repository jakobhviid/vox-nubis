#!/usr/bin/env bash
# Build Vox Nubis for the Mac as it is released (ARCHITECTURE.md, "Releases", "Signing for release"): the bridge for
# Apple silicon (the app is arm64 alone), the app archived and signed with Developer ID under the hardened runtime,
# the login item helper inside it, notarized with an App Store Connect API key and stapled, in a disk image that is
# signed, notarized and stapled in turn, and checked as Gatekeeper will judge a downloaded copy. `ci/release.sh build`
# runs it on the maintainer's Mac in a Terminal window (mac/release.command, `ci/mac.sh release`), where the login
# keychain is open (the mac-dev skill), and copies the disk image back. Adapted from Verso's.
#
#   mac/release.sh [--unsigned | --not-notarized | --profiles]
#
# The version is VOX_NUBIS_VERSION where given (ci/release.sh build's), else the release line's (ci/version.sh), and the
# build number VOX_NUBIS_BUILD where given, else the build's UTC time (build-rust.sh hands both to Xcode): the same as
# the Linux files of the build. Neither has a channel in it: the same disk image goes to beta and to stable, and the
# person's Settings choose Sparkle's channel. --unsigned builds the same disk image without signing or notarizing it (a
# check of the build where no Developer ID certificate is reachable, as over SSH); --not-notarized signs it but skips
# the notary service, to check the signing on the Mac that built it. --profiles stops after choosing the provisioning
# profiles and says which it chose, building nothing.
#
# Signed, it reads from the environment, each with a default on the maintainer's Mac:
#   TEAM_ID                  the Apple Developer Program team; default Config/Local.xcconfig's DEVELOPMENT_TEAM
#   APP_PROFILE              the name (or UUID) of the app's Developer ID provisioning profile, installed: the
#                            Keychain's access group is an entitlement only a profile grants, and it grants the App
#                            Group too. Default "Vox Nubis Provisioning Profile" where TEAM_ID came from
#                            Local.xcconfig. Without it, Xcode signs automatically and makes the profile itself, which
#                            needs a Mac whose Xcode is signed in to the team (an individual membership's export stops
#                            at "No Accounts"). Where several installed profiles have the name (a profile made again
#                            beside the old one), the newest still valid that grants the app's App ID to TEAM_ID is
#                            taken, and printed; a UUID is taken as it is, the override.
#   LOGIN_ITEM_PROFILE       optional, with APP_PROFILE: the name (or UUID) of the login item helper's Developer ID
#                            profile, installed, chosen the same way; without it the helper, whose one entitlement is
#                            the sandbox, is signed with the certificate alone.
#   NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER   an App Store Connect API key (.p8 path) and its IDs; default the git-
#                            ignored mac/.env.local's ASC_KEY_ID and ASC_ISSUER_ID, with the key in
#                            ~/.appstoreconnect/private_keys/AuthKey_<ASC_KEY_ID>.p8 (Verso's, the same team); or
#   NOTARY_PROFILE           a notarytool keychain profile (`xcrun notarytool store-credentials`)
#
# The result: mac/build/release/vox-nubis-VERSION-BUILD.dmg (vox-nubis-2.0.0-202612251530.dmg)
set -euo pipefail
cd "$(dirname "$0")"
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}

usage() { echo "usage: mac/release.sh [--unsigned | --not-notarized | --profiles]" >&2; exit 2; }
[ $# -le 1 ] || usage
version=${VOX_NUBIS_VERSION:-$(../ci/version.sh)}
export VOX_NUBIS_VERSION=$version
# The build number, given or now's; build-rust.sh writes it into the app, and the disk image is named by it.
build=${VOX_NUBIS_BUILD:-$(date -u +%Y%m%d%H%M)}
export VOX_NUBIS_BUILD=$build
signed=yes
notarized=yes
profiles_only=no
case "${1:-}" in
  "") ;;
  --unsigned) signed=no; notarized=no ;;
  --not-notarized) notarized=no ;;
  --profiles) notarized=no; profiles_only=yes ;;
  *) usage ;;
esac

identity_id=dev.hviid.VoxNubis
out=build/release
archive="$out/VoxNubis.xcarchive"
app_name="Vox Nubis.app"
helper="Contents/Library/LoginItems/VoxNubisLoginItem.app"
helper_id=$identity_id.LoginItem
dmg="$out/vox-nubis-$version-$build.dmg"
[ "$profiles_only" = yes ] || { rm -rf "$out"; mkdir -p "$out"; }

# The maintainer's Mac's defaults: the team of Config/Local.xcconfig, Vox Nubis's Developer ID profile, the API key
# that mac/.env.local names.
if [ "$signed" = yes ] && [ -z "${TEAM_ID:-}" ] && [ -f Config/Local.xcconfig ]; then
  TEAM_ID=$(sed -n 's/^DEVELOPMENT_TEAM *= *//p' Config/Local.xcconfig | tr -d ' ')
  APP_PROFILE=${APP_PROFILE:-Vox Nubis Provisioning Profile}
fi
if [ "$notarized" = yes ] && [ -z "${NOTARY_KEY:-}" ] && [ -z "${NOTARY_PROFILE:-}" ] && [ -f .env.local ]; then
  # shellcheck source=/dev/null
  . ./.env.local
  NOTARY_KEY=$HOME/.appstoreconnect/private_keys/AuthKey_${ASC_KEY_ID:-none}.p8
  NOTARY_KEY_ID=${ASC_KEY_ID:-}
  NOTARY_ISSUER=${ASC_ISSUER_ID:-}
  [ -f "$NOTARY_KEY" ] || { echo "no App Store Connect API key at ~/.appstoreconnect/private_keys/ for mac/.env.local's ASC_KEY_ID" >&2; exit 1; }
fi
# profile_uuid WANTED APP_ID: the UUID of an installed provisioning profile. A UUID is taken as it is: the override,
# APP_PROFILE=UUID. A name picks among the installed profiles of that name the newest (by its creation date) that is
# still valid and grants APP_ID to TEAM_ID, as a profile made again leaves the old one beside it under the same name;
# it says which it picked and why it left each other one.
profile_uuid() {
  local wanted=$1 app_id=$2 plist file name uuid created expires team granted now picked="" picked_created="" seen=" " why
  now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  plist=$(mktemp)
  for file in "$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"/*.provisionprofile \
    "$HOME/Library/MobileDevice/Provisioning Profiles"/*.provisionprofile; do
    [ -f "$file" ] || continue
    security cms -D -i "$file" >"$plist" 2>/dev/null || continue
    name=$(plutil -extract Name raw -o - "$plist" 2>/dev/null) || continue
    uuid=$(plutil -extract UUID raw -o - "$plist" 2>/dev/null) || continue
    [ "$wanted" = "$name" ] || [ "$wanted" = "$uuid" ] || continue
    case $seen in *" $uuid "*) continue ;; esac
    seen="$seen$uuid "
    if [ "$wanted" = "$uuid" ]; then picked=$uuid; why="named by its UUID"; break; fi
    created=$(plutil -extract CreationDate raw -o - "$plist" 2>/dev/null || true)
    expires=$(plutil -extract ExpirationDate raw -o - "$plist" 2>/dev/null || true)
    team=$(plutil -extract TeamIdentifier.0 raw -o - "$plist" 2>/dev/null || true)
    # The key has dots, which plutil's key paths cannot hold; PlistBuddy's are separated by colons.
    granted=$(/usr/libexec/PlistBuddy -c 'Print :Entitlements:com.apple.application-identifier' "$plist" 2>/dev/null || true)
    if [[ ! $expires > $now ]]; then
      echo "  left $uuid: expired $expires" >&2
    elif [ "$team" != "$TEAM_ID" ] || [ "$granted" != "$TEAM_ID.$app_id" ]; then
      echo "  left $uuid: for ${granted:-no App ID}, not $app_id of the team" >&2
    elif [ -z "$picked" ] || [[ $created > $picked_created ]]; then
      [ -z "$picked" ] || echo "  left $picked: made $picked_created, older" >&2
      picked=$uuid picked_created=$created why="the newest valid one named \"$wanted\" for $app_id, made $created, valid until $expires"
    else
      echo "  left $uuid: made $created, older" >&2
    fi
  done
  rm -f "$plist"
  if [ -z "$picked" ]; then
    echo "no installed provisioning profile named or with the UUID \"$wanted\" that is valid and grants $app_id" >&2
    return 1
  fi
  echo "  picked $picked: $why" >&2
  echo "$picked"
}

if [ "$signed" = yes ]; then
  : "${TEAM_ID:?TEAM_ID is the Apple Developer Program team}"
  if [ -n "${APP_PROFILE:-}" ]; then
    style=manual
    provisioning=()
    echo "the app's provisioning profile, \"$APP_PROFILE\":"
    APP_PROFILE=$(profile_uuid "$APP_PROFILE" "$identity_id") || exit 1
    if [ -n "${LOGIN_ITEM_PROFILE:-}" ]; then
      echo "the login item's provisioning profile, \"$LOGIN_ITEM_PROFILE\":"
      LOGIN_ITEM_PROFILE=$(profile_uuid "$LOGIN_ITEM_PROFILE" "$helper_id") || exit 1
    fi
    echo "provisioning profile $APP_PROFILE${LOGIN_ITEM_PROFILE:+, for the login item $LOGIN_ITEM_PROFILE}"
    [ "$profiles_only" = no ] || exit 0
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
# the share extension where macOS finds it, Sparkle's feed and key, no channel of its own, and the version and build
# number it was asked for.
[ -d "$app" ] || { echo "no $app_name in the build" >&2; exit 1; }
[ -d "$app/$helper" ] || { echo "$app_name lacks its login item helper ($helper)" >&2; exit 1; }
[ -d "$app/Contents/PlugIns/VoxNubisShare.appex" ] || { echo "$app_name lacks its share extension" >&2; exit 1; }
[ "$(info CFBundleIdentifier)" = "$identity_id" ] || { echo "$app_name is $(info CFBundleIdentifier), not $identity_id" >&2; exit 1; }
[ -n "$(info SUFeedURL)" ] || { echo "$app_name has no SUFeedURL" >&2; exit 1; }
[ -n "$(info SUPublicEDKey)" ] || { echo "$app_name has no SUPublicEDKey" >&2; exit 1; }
[ -z "$(info VoxUpdateChannel)" ] || { echo "$app_name has a channel of its own (VoxUpdateChannel)" >&2; exit 1; }
[ "$(info VoxFullVersion)" = "$version" ] || { echo "$app_name says it is $(info VoxFullVersion), not $version" >&2; exit 1; }
[ "$(info CFBundleVersion)" = "$build" ] || { echo "$app_name is build $(info CFBundleVersion), not $build" >&2; exit 1; }
architectures=$(lipo -archs "$app/Contents/MacOS/$(info CFBundleExecutable)")
[ "$architectures" = arm64 ] || { echo "$app_name is built for $architectures, not arm64 alone" >&2; exit 1; }
echo "$app_name $(info VoxFullVersion) (build $(info CFBundleVersion)), arm64"

if [ "$signed" = yes ]; then
  codesign --verify --deep --strict --verbose=2 "$app"
  # The sandbox's temporary exceptions as signed: each AI agent's file, its backup and its new text, exactly as the
  # entitlements file lists them (SECURITY.md, "The Mac's entitlements"; mcp_clients.rs holds that list to the core's).
  python3 - "$app" Config/VoxNubis.entitlements <<'EOF'
import plistlib, subprocess, sys
key = 'com.apple.security.temporary-exception.files.home-relative-path.read-write'
signed = plistlib.loads(subprocess.run(['codesign', '-d', '--entitlements', '-', '--xml', sys.argv[1]], capture_output=True, check=True).stdout)
with open(sys.argv[2], 'rb') as listed:
    wanted = plistlib.load(listed)[key]
if signed.get(key) != wanted:
    sys.exit(f'the app is signed with {len(signed.get(key, []))} home-relative paths, not the {len(wanted)} in {sys.argv[2]}')
print(f'the app may change {len(wanted)} files of AI agents, as listed')
EOF
  # The hardened runtime on the app and the helper, which notarization demands; the app's profile inside it, and the
  # helper's inside the helper where one was named.
  for code in "$app" "$app/$helper"; do
    # Read whole before matching: `grep -q` ending the pipe early fails it under pipefail, runtime or not.
    signature=$(codesign --display --verbose=2 "$code" 2>&1)
    case $signature in
      *flags=*runtime*) ;;
      *) echo "$(basename "$code") is not signed with the hardened runtime" >&2; exit 1 ;;
    esac
  done
  [ -f "$app/Contents/embedded.provisionprofile" ] || { echo "$app_name carries no provisioning profile" >&2; exit 1; }
  if [ "$style" = manual ]; then
    embedded=$(security cms -D -i "$app/Contents/embedded.provisionprofile" 2>/dev/null | plutil -extract UUID raw - 2>/dev/null || true)
    [ "$embedded" = "$APP_PROFILE" ] ||
      { echo "$app_name carries the profile ${embedded:-none}, not $APP_PROFILE" >&2; exit 1; }
    echo "$app_name carries the profile $embedded"
  fi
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
