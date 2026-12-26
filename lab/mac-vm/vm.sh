#!/usr/bin/env bash
# Run and check a Mac build of Vox Nubis on the macOS test VM (the mac-test-vm skill): put a build on it, start it,
# look at it and drive it, from Linux. Coordinates are those of `shot`'s pictures, which are the screen's points halved,
# and `ui` prints elements' centres in the same ones, so a point read off either is what `click` takes.
#
#   lab/mac-vm/vm.sh status                       reachable, which Vox Nubis apps are installed and running
#   lab/mac-vm/vm.sh install-mac [APP]            an app from the maintainer's Mac (default /Applications/Vox Nubis Dev.app;
#                                                 a slot's own: '~/Developer/Private/vox-nubis-slot-a/mac/build/DevData/
#                                                 Build/Products/Debug/Vox Nubis Dev.app', quoted so ~ is the Mac's,
#                                                 from `ci/mac.sh dev --build-only`)
#   lab/mac-vm/vm.sh install FILE                 a local .app, .zip of one, or .dmg
#   lab/mac-vm/vm.sh judge DMG                    a disk image as a person downloads it: marked as from the internet,
#                                                 judged by Gatekeeper, its app copied to /Applications, judged, its
#                                                 quarantine cleared once both were accepted, opened
#   lab/mac-vm/vm.sh install-release TAG          the release TAG's disk image from GitHub, through `judge`
#   lab/mac-vm/vm.sh start [APP] [-- ARGS...]     open it in the session (a name or a path; default the Vox Nubis app
#                                                 installed: Vox Nubis Dev, else the release, Vox Nubis); a release
#                                                 takes no launch arguments
#   lab/mac-vm/vm.sh quit [APP]                   quit it, by signal (a translocated copy of it too)
#   lab/mac-vm/vm.sh allow-notifications [APP] [SECONDS]   let it notify: its permission prompt answered Allow
#                                                 (waiting up to SECONDS, default 10), or where it asked before,
#                                                 System Settings' Allow notifications for it turned on
#   lab/mac-vm/vm.sh reset                        every Vox Nubis app's Open at Login turned off and Keychain item
#                                                 forgotten, then each quit and deleted with all it keeps
#   lab/mac-vm/vm.sh shot [NAME]                  a screenshot into $VM_SHOTS (default ~/.cache/vox-vmshot); prints its path
#   lab/mac-vm/vm.sh window [APP] [NAME]          the same, of the app's front window alone
#   lab/mac-vm/vm.sh ui [APP]                     the app's accessibility tree: role "label" @x,y
#   lab/mac-vm/vm.sh press LABEL [APP]            press the first element whose label contains LABEL
#   lab/mac-vm/vm.sh click X Y | dclick X Y | rclick X Y | move X Y | drag X1 Y1 X2 Y2
#   lab/mac-vm/vm.sh scroll X Y [STEPS]           scroll at a point, STEPS of 30 pixels (default 10; negative: up)
#   lab/mac-vm/vm.sh type TEXT                    type it into whatever has focus
#   lab/mac-vm/vm.sh key KEY...                   press keys: return, tab, esc, space, delete, arrow-down, ...
#   lab/mac-vm/vm.sh combo MODS KEY               a shortcut: `combo cmd ,`, `combo cmd,shift n`
#   lab/mac-vm/vm.sh log [MINUTES] [PREDICATE]    the unified log (default: 5 minutes of Vox Nubis's subsystem, info level)
#   lab/mac-vm/vm.sh sh COMMAND...                anything else, in a login shell there
#
# Env, from the git-ignored lab/mac-vm/.env.local: MAC_VM_HOST (user@address), MAC_VM_KEY. MAC_HOST (user@address)
# and MAC_SSH_OPTIONS reach the maintainer's Mac for install-mac, from there or from ci/.env.local.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=/dev/null
[ -f "$here/.env.local" ] && . "$here/.env.local"
# shellcheck source=/dev/null
[ -n "${MAC_HOST:-}" ] || { [ -f "$here/../../ci/.env.local" ] && . "$here/../../ci/.env.local"; } || true
# MAC_VM picks the test VM: 1 (default) or 2, the second one (MAC_VM_2_HOST); the pool (lab/pool.sh) says which.
case ${MAC_VM:-1} in
  1) ;;
  2) MAC_VM_HOST=${MAC_VM_2_HOST:?MAC_VM_2_HOST is not set: see lab/mac-vm/.env.local and the mac-test-vm skill} ;;
  *) echo "MAC_VM is 1 or 2, not ${MAC_VM}" >&2; exit 2 ;;
esac
: "${MAC_VM_HOST:?MAC_VM_HOST is not set: see lab/mac-vm/.env.local and the mac-test-vm skill}"
key=${MAC_VM_KEY:-~/.ssh/id_ed25519_verso_mac_vm}
key=${key/#\~/$HOME}
shots=${VM_SHOTS:-$HOME/.cache/vox-vmshot}
# One connection, kept for ten minutes, so each step costs a round trip and not a handshake.
ssh_options=(-i "$key" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=30
  -o ControlMaster=auto -o "ControlPath=$HOME/.ssh/cm-vox-vm-%C" -o ControlPersist=10m)

# remote COMMAND: run it in a login zsh on the VM (Homebrew's tools on the PATH).
remote() { ssh "${ssh_options[@]}" "$MAC_VM_HOST" "zsh -lc $(printf '%q' "$1")" </dev/null; }
# quote WORD...: each word quoted for the remote shell.
quote() { printf '%q ' "$@"; }
# installed_app: the Vox Nubis app a command without APP takes: Vox Nubis Dev where it is installed, else the release.
installed_app() {
  remote 'if [ -d "/Applications/Vox Nubis Dev.app" ]; then echo "Vox Nubis Dev"; elif [ -d "/Applications/Vox Nubis.app" ]; then echo "Vox Nubis"; else echo "Vox Nubis Dev"; fi'
}
# app_path NAME_OR_PATH: an app's path on the VM.
app_path() {
  case $1 in
    /*) printf '%s' "$1" ;;
    *.app) printf '/Applications/%s' "$1" ;;
    *) printf '/Applications/%s.app' "$1" ;;
  esac
}
# running_pattern PATH: pkill's pattern for an app installed at PATH, or the copy macOS runs translocated
# (/private/var/folders/.../AppTranslocation/<id>/d/<name>.app) when it was opened quarantined and not moved by Finder.
running_pattern() {
  local name=${1##*/}
  case $1 in
    /Applications/*) printf '(%s|/AppTranslocation/[^/]+/d/%s)/Contents/' "$1" "$name" ;;
    *) printf '%s/Contents/' "$1" ;;
  esac
}
# input ACTION...: cliclick's actions, then a short wait; a cliclick that exits at once loses its last events (a
# Return typed so never arrives).
input() { remote "cliclick $* w:300"; }
# limited SECONDS COMMAND: a remote command line that is stopped after SECONDS (macOS has no timeout(1)).
limited() { printf "perl -e 'alarm shift; exec @ARGV' %s %s" "$1" "$2"; }
# points X Y: a picture's coordinates as the screen's points.
points() { printf '%d,%d' $(( $1 * 2 )) $(( $2 * 2 )); }
# picture REMOTE_PNG NAME: shrink it to the screen's points halved, fetch it, print where it is.
picture() {
  mkdir -p "$shots"
  local name=${2:-$(date +%H%M%S)}
  remote "width=\$(osascript -l JavaScript -e 'ObjC.import(\"AppKit\"); \$.NSScreen.mainScreen.frame.size.width');
    sips --resampleWidth \$(( width / 2 )) -s format jpeg $1 --out /tmp/vox-shot.jpg >/dev/null && rm $1"
  scp -q "${ssh_options[@]}" "$MAC_VM_HOST:/tmp/vox-shot.jpg" "$shots/$name.jpg"
  printf '%s\n' "$shots/$name.jpg"
}
# install_bundle REMOTE_PATH: put a .app, a .zip of one or a .dmg already on the VM into /Applications.
install_bundle() {
  remote "set -e; file=$(quote "$1"); cd /tmp
    case \$file in
      *.dmg) mount=\$(hdiutil attach -nobrowse -readonly \"\$file\" 2>/dev/null | awk -F'\t' '/Volumes/{print \$NF}')
             for app in \"\$mount\"/*.app; do rm -rf \"/Applications/\${app:t}\"; ditto \"\$app\" \"/Applications/\${app:t}\"; echo \"/Applications/\${app:t}\"; done
             hdiutil detach -quiet \"\$mount\" ;;
      *.zip) rm -rf /tmp/vox-unzip; mkdir /tmp/vox-unzip; ditto -x -k \"\$file\" /tmp/vox-unzip
             for app in /tmp/vox-unzip/*.app; do rm -rf \"/Applications/\${app:t}\"; mv \"\$app\" /Applications/; echo \"/Applications/\${app:t}\"; done
             rm -rf /tmp/vox-unzip ;;
      *.app) rm -rf \"/Applications/\${file:t}\"; mv \"\$file\" /Applications/; echo \"/Applications/\${file:t}\" ;;
    esac
    rm -rf \"\$file\""
}

command=${1:-status}
shift || true
case $command in
  status)
    remote 'echo "$(scutil --get ComputerName), macOS $(sw_vers -productVersion), up $(uptime | sed "s/.*up \([^,]*\),.*/\1/")"
      apps=(/Applications/Vox\ Nubis*.app(N)); if (( $#apps )); then print -l $apps; else echo "no Vox Nubis app installed"; fi
      pgrep -fl "Vox Nubis[^/]*\.app/Contents/" || echo "none running"
      pgrep -fl "Verso[^/]*\.app/Contents/MacOS" | sed "s/^/Verso, leave it alone: /" || true' ;;
  install-mac)
    : "${MAC_HOST:?MAC_HOST (user@address of the Mac that builds) is not set}"
    app=${1:-/Applications/Vox Nubis Dev.app}
    # ~/ is the build Mac's home: a path relative to it is what ssh starts in.
    app=${app#\~/}
    # shellcheck disable=SC2086 # word splitting of MAC_SSH_OPTIONS is wanted
    # A name of its own on each machine, so two agents copying to the two VMs at once do not meet.
    copy=/tmp/vox-copy-$$-$RANDOM.zip
    ssh ${MAC_SSH_OPTIONS:-} -o BatchMode=yes "$MAC_HOST" "rm -f $copy && ditto -c -k --keepParent $(quote "$app") $copy" </dev/null
    mkdir -p "$HOME/.cache"
    tmp=$(mktemp -d "$HOME/.cache/vox-vm-copy.XXXXXX")
    # shellcheck disable=SC2086
    scp -q ${MAC_SSH_OPTIONS:-} "$MAC_HOST:$copy" "$tmp/vox-copy.zip"
    # shellcheck disable=SC2086
    ssh ${MAC_SSH_OPTIONS:-} -o BatchMode=yes "$MAC_HOST" "rm -f $copy" </dev/null
    scp -q "${ssh_options[@]}" "$tmp/vox-copy.zip" "$MAC_VM_HOST:/tmp/vox-copy.zip"
    rm -rf "$tmp"
    install_bundle /tmp/vox-copy.zip ;;
  install)
    file=${1:?install FILE: a .app, a .zip of one, or a .dmg}
    if [ -d "$file" ]; then
      mkdir -p "$HOME/.cache"
      tmp=$(mktemp -d "$HOME/.cache/vox-vm-copy.XXXXXX")
      (cd "$(dirname "$file")" && zip -qry "$tmp/vox-copy.zip" "$(basename "$file")")
      scp -q "${ssh_options[@]}" "$tmp/vox-copy.zip" "$MAC_VM_HOST:/tmp/vox-copy.zip"
      rm -rf "$tmp"
      install_bundle /tmp/vox-copy.zip
    else
      scp -q "${ssh_options[@]}" "$file" "$MAC_VM_HOST:/tmp/$(basename "$file")"
      install_bundle "/tmp/$(basename "$file")"
    fi ;;
  judge)
    # What a downloaded copy meets (the release skill): the quarantine a browser sets, then Gatekeeper's verdict on the
    # disk image and on its app (a release says "Notarized Developer ID" for both), then the app opened, where an
    # app Gatekeeper refuses shows macOS's dialog on the VM's screen (`shot`). An app copied by a shell keeps the
    # quarantine without the mark of Finder's move, so macOS would run it translocated (from a random read-only
    # path: `quit` and `start` miss it, Sparkle cannot update it); once Gatekeeper accepted the image and the app,
    # the copy's quarantine is cleared, as a person's Finder move leaves the app where it lies. A refused one keeps it.
    file=${1:?judge DMG}
    name=$(basename "$file")
    scp -q "${ssh_options[@]}" "$file" "$MAC_VM_HOST:/tmp/$name"
    remote "file=/tmp/$(quote "$name"); mark=\"0083;\$(printf %x \$(date +%s));Safari;\"
      xattr -w com.apple.quarantine \"\$mark\" \"\$file\"
      echo 'The disk image, as Gatekeeper judges it:'
      image=\$(spctl --assess --type open --context context:primary-signature --verbose=2 \"\$file\" 2>&1 || true)
      print -r -- \"\$image\"
      xcrun stapler validate \"\$file\" 2>&1 | tail -n 1 || true
      mount=\$(hdiutil attach -nobrowse -readonly \"\$file\" 2>/dev/null | awk -F'\t' '/Volumes/{print \$NF}')
      for app in \"\$mount\"/*.app(N); do
        target=\"/Applications/\${app:t}\"
        pkill -f \"\$target/Contents/\" ; rm -rf \"\$target\"; ditto \"\$app\" \"\$target\"
        xattr -w com.apple.quarantine \"\$mark\" \"\$target\"
        echo \"\$target, as Gatekeeper judges it:\"
        verdict=\$(spctl --assess --type execute --verbose=2 \"\$target\" 2>&1 || true)
        print -r -- \"\$verdict\"
        codesign --verify --deep --strict \"\$target\" 2>&1 && echo 'its signature: valid' || true
        if [[ \$image == *': accepted'* && \$verdict == *': accepted'* ]]; then
          xattr -d com.apple.quarantine \"\$target\" && echo 'accepted: its quarantine cleared, so it runs from /Applications, not translocated'
        else
          echo 'not accepted: its quarantine kept'
        fi
        open \"\$target\" 2>&1 || true
      done
      hdiutil detach -quiet \"\$mount\"; rm -f \"\$file\"" ;;
  install-release)
    tag=${1:?install-release TAG}
    mkdir -p "$HOME/.cache"
    tmp=$(mktemp -d "$HOME/.cache/vox-vm-release.XXXXXX")
    gh release download "$tag" --repo jakobhviid/vox-nubis --pattern 'vox-nubis-*.dmg' --dir "$tmp"
    "$0" judge "$tmp"/vox-nubis-*.dmg
    rm -rf "$tmp" ;;
  start)
    if [ $# -gt 0 ] && [ "$1" != -- ]; then app=$1; shift; else app=$(installed_app); fi
    [ "${1:-}" = -- ] && shift
    path=$(app_path "$app")
    # Only a Debug build reads launch arguments (LaunchArguments.swift); a release ignores them.
    if [ $# -gt 0 ] && [[ $path != *Dev.app ]]; then echo "vm.sh: $app takes no launch arguments, so $* does nothing" >&2; fi
    remote "pkill -f $(quote "$(running_pattern "$path")MacOS") && sleep 1; open -n $(quote "$path") ${*:+--args $(quote "$@")}" ;;
  quit)
    remote "pkill -f $(quote "$(running_pattern "$(app_path "${1:-$(installed_app)}")")") || true" ;;
  allow-notifications)
    app=${1:-$(installed_app)}
    scp -q "${ssh_options[@]}" "$here/allow.js" "$MAC_VM_HOST:/tmp/vox-allow.js"
    path=$(app_path "$app")
    remote "osascript -l JavaScript /tmp/vox-allow.js $(quote "$(basename "$path" .app)") \
      \$(defaults read $(quote "$path/Contents/Info") CFBundleIdentifier) $(quote "${2:-10}")" ;;
  reset)
    # Vox Nubis's alone: Verso shares the VM. A login item an app registered stays in the system's list until the app
    # unregisters it, and the app password lives in the data-protection Keychain, which outlives the app's folders
    # and which `security` cannot reach. So each app installed undoes both itself before it goes: a Dev build through its launch arguments (`-loginItem off`, then `-forgetKeychain YES`, which
    # deletes its own items and quits); a release, which takes none, through its Settings as a person would
    # (forget.js: Open at Login off, Sign Out). Verso's items stay.
    scp -q "${ssh_options[@]}" "$here/forget.js" "$MAC_VM_HOST:/tmp/vox-forget.js"
    remote 'pkill -f "Vox Nubis[^/]*\.app/Contents/" ; sleep 1
      for app in /Applications/Vox\ Nubis*.app(N); do
        if [[ $app == *Dev.app ]]; then
          open -n "$app" --args -loginItem off; sleep 5; pkill -f "$app/Contents/"; sleep 1
          open -W -n "$app" --args -forgetKeychain YES
          echo "${app:t:r}: Open at Login off, its Keychain items forgotten"
        else
          open "$app"; sleep 3
          print -r -- "${app:t:r}: $(osascript -l JavaScript /tmp/vox-forget.js "$app" "${app:t:r}" 2>&1)"
          pkill -f "$app/Contents/"; sleep 1
        fi
      done
      for app in /Applications/Vox\ Nubis*.app(N); do /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "$app"; rm -rf "$app"; done
      rm -rf ~/Library/Containers/dev.hviid.VoxNubis*(N) ~/Library/Group\ Containers/*dev.hviid.VoxNubis*(N) \
        ~/Library/Preferences/dev.hviid.VoxNubis*(N) ~/Library/Caches/dev.hviid.VoxNubis*(N) \
        ~/Library/Application\ Scripts/*dev.hviid.VoxNubis*(N)
      echo reset' ;;
  shot)
    remote 'screencapture -x /tmp/vox-shot.png'
    picture /tmp/vox-shot.png "${1:-}" ;;
  window)
    app=${1:-$(installed_app)}
    scp -q "${ssh_options[@]}" "$here/ui.js" "$MAC_VM_HOST:/tmp/vox-ui.js"
    remote "id=\$(osascript -l JavaScript /tmp/vox-ui.js window $(quote "$app"))
      [ \"\$id\" != 0 ] || { echo $(quote "no window of $app on screen") >&2; exit 1; }
      screencapture -x -o -l \$id /tmp/vox-shot.png"
    picture /tmp/vox-shot.png "${2:-}" ;;
  ui)
    scp -q "${ssh_options[@]}" "$here/ui.js" "$MAC_VM_HOST:/tmp/vox-ui.js"
    # The walk takes about 30 s, and minutes with a sheet open: give up after 90.
    remote "$(limited 90 "osascript -l JavaScript /tmp/vox-ui.js dump $(quote "${1:-$(installed_app)}")")" ;;
  press)
    scp -q "${ssh_options[@]}" "$here/ui.js" "$MAC_VM_HOST:/tmp/vox-ui.js"
    result=$(remote "$(limited 90 "osascript -l JavaScript /tmp/vox-ui.js press $(quote "${2:-$(installed_app)}" "${1:?press LABEL [APP]}")")")
    printf '%s\n' "$result"
    # An element without AXPress is clicked at its centre.
    if [[ $result == click\ * ]]; then read -r _ x y <<<"$result"; input "c:$(points "$x" "$y")"; fi ;;
  scroll)
    steps=${3:-10}
    direction=-30; [ "$steps" -lt 0 ] && { direction=30; steps=$(( -steps )); }
    input "m:$(points "$1" "$2")"
    remote "osascript -l JavaScript -e 'ObjC.import(\"CoreGraphics\"); for (var i = 0; i < $steps; i++) { \$.CGEventPost(0, \$.CGEventCreateScrollWheelEvent(null, 0, 1, $direction)); delay(0.03); }'" ;;
  click) input "c:$(points "$1" "$2")" ;;
  dclick) input "dc:$(points "$1" "$2")" ;;
  rclick) input "rc:$(points "$1" "$2")" ;;
  move) input "m:$(points "$1" "$2")" ;;
  drag) input "dd:$(points "$1" "$2") w:100 m:$(points "$3" "$4") w:100 du:$(points "$3" "$4")" ;;
  type) input "$(quote "t:$*")" ;;
  key) input "$(for name in "$@"; do quote "kp:$name"; done)" ;;
  combo)
    mods=${1:?combo MODS KEY}; key_name=${2:?combo MODS KEY}
    if [ ${#key_name} -eq 1 ]; then press=$(quote "t:$key_name"); else press=$(quote "kp:$key_name"); fi
    input "kd:$mods $press ku:$mods" ;;
  log)
    minutes=${1:-5}
    predicate=${2:-subsystem == \"dev.hviid.VoxNubis\"}
    remote "/usr/bin/log show --last ${minutes}m --info --style compact --predicate $(quote "$predicate")" ;;
  sh) remote "$*" ;;
  *) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 2 ;;
esac
