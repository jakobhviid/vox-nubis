#!/usr/bin/env bash
# A browser peer for call tests: headless Chromium in Talk's own web client, in a container in the lab instance (so it
# reaches Nextcloud, the signaling server and coturn directly), joining a conversation's call with fake media: a sine
# tone as the microphone, Chromium's test pattern as the camera, and a canvas as the screen it shares. It prints one
# JSON document: whether it joined, who else was in the call, and what it received (inbound-rtp audio and video from
# getStats, the remote audio's level and strongest frequency from WebAudio, frames decoded) and sent.
#
#   lab/nextcloud-server/browser-peer.sh [--hpb] join <token> [--user bob] [--seconds 20] [--tone 440 | --audio x.wav]
#                                        [--video] [--relay any|udp|tcp] [--toggle-mute N] [--codecs vp9,vp8]
#                                        [--share] [--window WxH] [--camera WxH@FPS | --no-camera]
#   lab/nextcloud-server/browser-peer.sh [--hpb] start <token> [same options]   in the background, until stop; prints
#                                        the document once it is in the call, and fails if it did not get there
#   lab/nextcloud-server/browser-peer.sh [--hpb] status [--user bob]            the document so far
#   lab/nextcloud-server/browser-peer.sh [--hpb] stop [--user bob]              leave the call, print the document
#   lab/nextcloud-server/browser-peer.sh [--hpb] share|unshare [--user bob]     a started peer starts or stops sharing
#                                        its screen with Talk's own buttons; prints the document once it does
#   lab/nextcloud-server/browser-peer.sh [--hpb] hand|lower [--user bob]        a started peer raises or lowers its hand
#                                        with Talk's own button; prints the document once it did (`hand`)
#   lab/nextcloud-server/browser-peer.sh [--hpb] react <emoji> [--user bob]     a started peer sends a reaction from
#                                        Talk's reactions menu; prints the document once it did (`reactionsSent`;
#                                        `reactionsSeen` lists those that floated over its call, sent or received)
#   lab/nextcloud-server/browser-peer.sh [--hpb] room [--with N]                a new group conversation (alice, with
#                                        bob and carol, and peer01 to peerNN with --with), for a call test of its own;
#                                        prints its token
#   lab/nextcloud-server/browser-peer.sh [--hpb] users <N> [<first>]            the lab users peer01 (or peer<first>)
#                                        to peerNN (display names Peer 01 ...) on the instance, with random passwords;
#                                        N is the last number, not a count. Keeps those the server has whose app
#                                        password it takes, and makes or sets again the others (whatever the
#                                        instance's state says). Their passwords and app passwords go to the
#                                        instance's state and into .env.peers.local here (.env.hpb.peers.local with
#                                        --hpb), beside the lines of users made before, which stay
#   lab/nextcloud-server/browser-peer.sh [--hpb] users <name>...                the same for users by name (ls6-ann:
#                                        display name ls6-ann, env lines NC_LS6_ANN_...), for an agent's own users
#   lab/nextcloud-server/browser-peer.sh [--hpb] drop <name>...                 deletes those users on the server,
#                                        their app passwords with them, and their lines from the state and here
#   lab/nextcloud-server/browser-peer.sh [--hpb] --here <any of the above>      the peer on this host instead (podman,
#                                        image built on first use), through the tunnel and TURN over TCP, as a client
#                                        here connects; its documents and screenshots go to evidence/peer-<instance>/
#                                        (not users)
#
# --user is a seeded user (alice, bob, carol; default bob) or a peerNN from users: it logs in with that user's
# password. --seconds 0 with join stays until interrupted. --relay forces TURN (udp or tcp: only TURN URLs of that
# transport). --share starts sharing the screen once in the call. --window, --camera and --no-camera make a peer
# cheaper, for many in one call (peer.mjs). A screenshot of the end is pulled to evidence/<user>.png (git-ignored).
# Env: NC_INSTANCE (instance.sh), EREBUS_DIR.
set -euo pipefail

EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/instance.sh"
lab_instance "$@"
set -- "${ARGS[@]}"
here=false
if [ "${1:-}" = --here ]; then here=true; shift; fi
[ $# -ge 1 ] || die "usage: $0 [--hpb] [--here] join|start <token> [options] | status|stop|share|unshare|hand|lower [--user U] | react <emoji> [--user U] | room [--with N] | users <N> [<first>] | users <name>... | drop <name>..."

arguments=()
user=bob
audio=
while [ $# -gt 0 ]; do
  case $1 in
    --audio) [ -f "$2" ] || die "no file $2"; audio=$2; arguments+=(--audio "/peer/out/media/$(basename "$2")"); shift 2 ;;
    --user) user=$2; arguments+=("$1" "$2"); shift 2 ;;
    *) arguments+=("$1"); shift ;;
  esac
done

if $here; then
  # On this host, through the tunnel: Nextcloud, the signaling server and TURN over TCP at 127.0.0.1, as a client
  # here reaches them.
  [ -f "$ENV_FILE" ] || die "no $(basename "$ENV_FILE"): run up.sh and seed.sh"
  out=$HERE/evidence/peer-$NAME
  mkdir -p "$out/media"
  [ -z "$audio" ] || cp "$audio" "$out/media/"
  podman image exists vox-lab-browser-peer || podman build -q -t vox-lab-browser-peer "$HERE/browser-peer" >/dev/null
  status=0
  PEER_ENGINE=podman PEER_ENV=$ENV_FILE PEER_OUT=$out bash "$HERE/browser-peer/run.sh" "${arguments[@]}" || status=$?
  exit "$status"
fi

[ "$(state "$P" "$NAME")" = RUNNING ] || die "$NAME is not running; run up.sh first"
# The peer's files (the image has only Chromium and puppeteer), and an --audio file, go to the instance each time.
tar -C "$HERE" -cf - browser-peer | inc exec --project "$P" "$NAME" -- tar -xf - --no-same-owner -C /opt/nc
inc exec --project "$P" "$NAME" -- docker image inspect vox-lab-browser-peer >/dev/null 2>&1 </dev/null ||
  die "$NAME has no browser peer image: run up.sh"
in_ct mkdir -p /opt/nc/browser-peer/out/media
[ -z "$audio" ] || inc file push --project "$P" "$audio" "$NAME/opt/nc/browser-peer/out/media/$(basename "$audio")" </dev/null

status=0
if [ "${arguments[0]}" = users ] || [ "${arguments[0]}" = drop ]; then
  # The users' credentials, for a client on this host (a Rust peer): the instance's env file's name with .peers.
  # Merged: the lines of these users replace their old ones, and other users' lines stay; dropped users' go.
  peers_env=${ENV_FILE%.local}.peers.local
  lines=$(inc exec --project "$P" "$NAME" -- bash /opt/nc/browser-peer/run.sh "${arguments[@]}" </dev/null) || exit
  if [ "${arguments[0]}" = drop ]; then
    gone=()
    for member in "${arguments[@]:1}"; do upper=${member^^}; gone+=("NC_${upper//[^A-Z0-9]/_}_"); done
  else
    gone=()
    while IFS= read -r line; do [ -n "$line" ] && gone+=("${line%%=*}="); done <<< "$lines"
  fi
  (
    umask 077
    {
      # The old file's lines, but for those starting with one of the prefixes in `gone`.
      [ ! -f "$peers_env" ] || awk -v gone="${gone[*]}" 'BEGIN { n = split(gone, prefixes, " ") }
        { for (i = 1; i <= n; i++) if (index($0, prefixes[i]) == 1) next; print }' "$peers_env"
      [ -z "$lines" ] || printf '%s\n' "$lines"
    } > "$peers_env.tmp"
  )
  mv "$peers_env.tmp" "$peers_env"
  step "updated $(basename "$peers_env")"
  exit 0
fi
inc exec --project "$P" "$NAME" -- bash /opt/nc/browser-peer/run.sh "${arguments[@]}" </dev/null || status=$?
case ${arguments[0]} in
  join|stop)
    mkdir -p "$HERE/evidence"
    inc file pull --project "$P" "$NAME/opt/nc/browser-peer/out/$user.png" "$HERE/evidence/$user.png" </dev/null 2>/dev/null || true
    ;;
esac
exit "$status"
