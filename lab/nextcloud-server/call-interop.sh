#!/usr/bin/env bash
# A call between Vox Nubis (the `peer` example, on the workstation) and Talk's own web client (the browser peer, in
# the lab), checked both ways: each hears the other's tone, and with video each decodes the other's pictures.
#
#   lab/nextcloud-server/call-interop.sh [--hpb] [--relay] [--video] [--status] [--drop tcp|silent|restart|ice]
#
# --hpb uses the HPB instance (Janus); --relay makes Vox Nubis use TURN alone. --status mutes and unmutes both sides
# (Vox Nubis every 5 s, the browser every 6 s) and checks each shows the other's microphone and speaking change. Exits
# 1 when a check fails. ROOM names a conversation of alice's with bob to use instead of a new one. Needs the peer built in the vox-nubis toolbox (cargo build -p vox-call --example peer).
#
# --drop (with --hpb) breaks Vox Nubis's HPB connection 20 s into a 75 s call and checks the call goes on: tcp closes it
# (the tunnel's connection killed), silent freezes it for 45 s (the tunnel's socat stopped), restart restarts the
# signaling server's container (which loses every session, so a new one is made). Afterwards each side must still
# hear the other: Vox Nubis's level and packets since it reconnected, the browser's packets since the drop and the
# level its live connections report (getStats), read 8 s before the end.
#
# --drop ice (either server) is a network change on Vox Nubis's side: the peer runs in the lab (run-in-lab.sh) and 20 s
# in, every UDP port it has is blocked for the rest of the call (nftables in the instance), as if its address had
# changed, so only connections it makes again over new sockets carry media: an ICE restart, or one made anew. It reports
# how long each side heard nothing (the peer's longest_silence_s, the browser's audio.longestGapSeconds) and how the
# connections came back (ice_restarts, ice_restarts_answered, connections_remade, the browser's timeline), and checks
# each side hears the other at the end. NC_INSTANCE (instance.sh) names another instance, with its env file.
#
# --no-mcu (with --hpb) runs the call through the HPB without its media server, a mesh as with the internal signaling:
# the signaling server is started again without Janus for the run (a few seconds, and every session on it is lost), and
# with it again after.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
mode=() env_file=$here/.env.local relay="" video="" status="" drop="" no_mcu=false
while [ $# -gt 0 ]; do
  argument=$1; shift
  case $argument in
    --drop) drop=${1:-}; shift || true; case $drop in tcp|silent|restart|ice) ;; *) echo "--drop takes tcp, silent, restart or ice" >&2; exit 2 ;; esac ;;
    --hpb) mode=(--hpb); env_file=$here/.env.hpb.local ;;
    --relay) relay=--relay ;;
    --video) video=--video ;;
    --status) status=--status ;;
    --no-mcu) no_mcu=true ;;
    *) echo "usage: $0 [--hpb] [--no-mcu] [--relay] [--video] [--status] [--drop tcp|silent|restart|ice]" >&2; exit 2 ;;
  esac
done
[ -z "${NC_INSTANCE:-}" ] || env_file=$here/.env.$NC_INSTANCE.local
set -a; . "$env_file"; set +a
: "${EREBUS_DIR:=$(cd "$root/.." && pwd)/erebus}"
instance=${NC_INSTANCE:-$([ ${#mode[@]} -gt 0 ] && echo ind-vox-nc-hpb-1 || echo ind-vox-nc-1)}
in_lab() { "$EREBUS_DIR/bin/incus" exec --project lab "$instance" -- "$@" </dev/null; }
# The signaling server with or without Janus (an override of its environment beside the instance's compose files).
signaling_mcu() {
  if [ "$1" = off ]; then
    in_lab sh -c 'cd /opt/nc && printf "services:\n  signaling:\n    environment:\n      USE_JANUS: \"\"\n" >docker-compose.nomcu.yml &&
      COMPOSE_FILE=$(sed -n "s/^COMPOSE_FILE=//p" .env):docker-compose.nomcu.yml docker compose --progress quiet up -d --no-deps signaling'
  else
    in_lab sh -c 'cd /opt/nc && rm -f docker-compose.nomcu.yml && docker compose --progress quiet up -d --no-deps signaling'
  fi
  local deadline=$((SECONDS + 60))
  until in_lab curl -fsS -o /dev/null "http://127.0.0.1:${NC_SIGNALING_URL##*:}/api/v1/welcome"; do
    [ "$SECONDS" -lt "$deadline" ] || { echo "the signaling server did not come back" >&2; exit 1; }
    sleep 1
  done
}
if $no_mcu; then
  [ ${#mode[@]} -gt 0 ] || { echo "--no-mcu needs --hpb" >&2; exit 2; }
  signaling_mcu off
  trap 'signaling_mcu on' EXIT
fi
peer=${PEER:-$root/target/vox-toolbox/debug/examples/peer}
[ -x "$peer" ] || { echo "no peer at $peer: build it with cargo build -p vox-call --example peer" >&2; exit 2; }

token=${ROOM:-$("$here/browser-peer.sh" "${mode[@]}" room 2>/dev/null | tail -1)}
"$here/browser-peer.sh" "${mode[@]}" start "$token" --user bob --seconds 90 --tone 440 ${video:+--video} ${status:+--toggle-mute 6} >/dev/null
cleanup() {
  "$here/browser-peer.sh" "${mode[@]}" stop --user bob >/dev/null 2>&1 || true
  if [ "$drop" = ice ]; then in_lab nft delete table inet voxdrop 2>/dev/null || true; fi
  if $no_mcu; then signaling_mcu on; fi
}
trap cleanup EXIT
run_peer() {
  toolbox run -c vox-nubis env VOX_SERVER="$NEXTCLOUD_URL" VOX_USER="$NC_ALICE_USER" VOX_APP_PASSWORD="$NC_ALICE_APP_PASSWORD" \
    "$peer" "$token" "$1" $video $relay ${status:+--toggle-mute 5} </dev/null 2>"$here/evidence/interop-peer.log" | tail -1
}
mkdir -p "$here/evidence"
browser_status() { "$here/browser-peer.sh" "${mode[@]}" status 2>/dev/null; }
before="{}" late="{}"
if [ -z "$drop" ]; then
  ours=$(run_peer 25)
elif [ "$drop" = ice ]; then
  stripped=$(mktemp -d)
  strip -o "$stripped/peer" "$peer"
  out=$(mktemp)
  in_lab nft delete table inet voxdrop 2>/dev/null || true
  started=$SECONDS
  VOX_SERVER=$NEXTCLOUD_URL VOX_USER=$NC_ALICE_USER VOX_APP_PASSWORD=$NC_ALICE_APP_PASSWORD \
    "$here/run-in-lab.sh" "${mode[@]}" "$stripped/peer" "$token" 75 $video $relay 2>"$here/evidence/interop-peer.log" | tail -1 >"$out" &
  runner=$!
  sleep 20
  before=$(browser_status)
  # The peer's UDP ports (its connections' sockets) and its TCP connections to TURN (relays over TCP), all blocked
  # from now on; the signaling's connections stay.
  ports=$(in_lab ss -uanpH | grep '"peer"' | awk '{print $4}' | sed 's/.*://' | sort -un | paste -sd, -)
  turn=${NC_TURN_URL_TCP##*:}; turn=${turn%%\?*}
  tcp_ports=$(in_lab ss -tanpH "dport = :$turn" | grep '"peer"' | awk '{print $4}' | sed 's/.*://' | sort -un | paste -sd, -)
  [ -n "$ports" ] || { echo "no UDP ports found for the peer" >&2; exit 1; }
  echo "dropping (ice) at $(date +%T), $((SECONDS - started)) s in: UDP ports $ports, TCP ports ${tcp_ports:-none} (to TURN)" >&2
  tcp_in="" tcp_out=""
  [ -z "$tcp_ports" ] || { tcp_in="tcp dport { $tcp_ports } drop;"; tcp_out="tcp sport { $tcp_ports } drop;"; }
  "$EREBUS_DIR/bin/incus" exec --project lab "$instance" -- nft -f - <<<"table inet voxdrop {
    chain input { type filter hook input priority -10; udp dport { $ports } drop; $tcp_in }
    chain output { type filter hook output priority -10; udp sport { $ports } drop; $tcp_out }
  }"
  in_lab nft list table inet voxdrop >/dev/null || { echo "the ports were not blocked" >&2; exit 1; }
  sleep $(( 67 - (SECONDS - started) > 0 ? 67 - (SECONDS - started) : 0 ))
  late=$(browser_status)
  wait "$runner"
  ours=$(cat "$out"); rm -f "$out" "$stripped/peer"; rmdir "$stripped"
  in_lab nft delete table inet voxdrop 2>/dev/null || true
else
  [ ${#mode[@]} -gt 0 ] || { echo "--drop needs --hpb" >&2; exit 2; }
  out=$(mktemp)
  started=$SECONDS
  run_peer 75 >"$out" &
  runner=$!
  sleep 20
  before=$(browser_status)
  # The tunnel's socat that carries the peer's connection to the signaling server (the browser peer is in the lab).
  signaling=${NC_SIGNALING_URL##*:}
  local_port=$(ss -tnpH "dport = :$signaling" | grep '"peer"' | awk '{print $4}' | sed 's/.*://' | head -1)
  connection=$(ss -tnpH "sport = :$signaling and dport = :$local_port" | grep -o 'pid=[0-9]*' | head -1 | cut -d= -f2)
  [ -n "$connection" ] || { echo "no tunnel connection found for the peer" >&2; exit 1; }
  echo "dropping ($drop) at $(date +%T)" >&2
  case $drop in
    tcp) kill "$connection" ;;
    silent) kill -STOP "$connection"; sleep 45; kill -CONT "$connection"; kill "$connection" ;;
    restart) "$EREBUS_DIR/bin/incus" exec --project lab "$instance" -- sh -c \
      'docker restart $(docker ps --format "{{.Names}}" | grep -- "-signaling-1$")' </dev/null >/dev/null ;;
  esac
  # 8 s before the peer's end (a restart alone takes about 10 s): what the browser hears now.
  sleep $(( 67 - (SECONDS - started) > 0 ? 67 - (SECONDS - started) : 0 ))
  late=$(browser_status)
  wait "$runner"
  ours=$(cat "$out"); rm -f "$out"
fi
theirs=$(browser_status)
python3 - "$ours" "$theirs" "$video" "$status" "$drop" "$before" "$late" <<'PY'
import json, sys
def document(text):
    return json.loads(text[text.index("{"):]) if "{" in text else {}
ours = json.loads(sys.argv[1]); theirs = document(sys.argv[2]); video = sys.argv[3] == "--video"
status = sys.argv[4] == "--status"
drop = sys.argv[5]; before = document(sys.argv[6]); late = document(sys.argv[7])
checks = [
    ("Vox Nubis connected", ours["connected"] >= 1),
    # Muted half the time (--status), the browser sends about half the packets.
    ("Vox Nubis hears the browser", ours["loudest_dbfs"] > -40 and ours["audio_packets_received"] > (200 if status else 500)),
    ("the browser hears Vox Nubis's 660 Hz", theirs["audio"]["received"] and abs((theirs["audio"].get("frequencyHz") or 0) - 660) < 15),
]
if video:
    checks += [("Vox Nubis sees the browser", ours["video_frames"] > 100), ("the browser sees Vox Nubis", theirs["video"]["framesDecoded"] > 100)]
if status:
    shown = list(theirs.get("remoteState", {}).values())
    told = ours.get("status_received", {})
    checks += [
        ("the browser shows Vox Nubis muted and unmuted", any(len(entry["seen"].get("muted", [])) == 2 and entry["changes"].get("muted", 0) >= 2 for entry in shown)),
        ("the browser shows Vox Nubis speaking and not", any(len(entry["seen"].get("speaking", [])) == 2 and entry["changes"].get("speaking", 0) >= 2 for entry in shown)),
        ("Vox Nubis sees the browser's microphone change", ours["microphone_changes"] >= 2),
        ("Vox Nubis hears the browser tell its speaking", told.get("speaking", 0) >= 1 and told.get("stoppedSpeaking", 0) >= 1 and ours["speaking_changes"] >= 2),
    ]
if drop == "ice":
    heard_since = late.get("audio", {}).get("packets", 0) - before.get("audio", {}).get("packets", 0)
    checks += [
        ("Vox Nubis hears the browser at the end", ours.get("silent_at_end_s", 99) < 1 and ours["loudest_dbfs"] > -40),
        # A connection made anew reads silent in getStats' level, a restarted one can in WebAudio's: either will do.
        ("the browser hears Vox Nubis after the change", heard_since > 500
         and max(late.get("audio", {}).get("liveLevel", 0), late.get("audio", {}).get("recentLevel", 0)) > 0.01),
    ]
    print(json.dumps({"vox_nubis_longest_silence_s": ours.get("longest_silence_s"), "browser_longest_gap_s": theirs.get("audio", {}).get("longestGapSeconds"),
                      "browser_gaps": theirs.get("audio", {}).get("gaps"), "ice_restarts": ours.get("ice_restarts"),
                      "ice_restarts_answered": ours.get("ice_restarts_answered"), "connections_remade": ours.get("connections_remade"),
                      "browser_timeline": theirs.get("timeline")}))
elif drop:
    after = ours.get("after_reconnect") or {}
    heard_since = late.get("audio", {}).get("packets", 0) - before.get("audio", {}).get("packets", 0)
    checks += [
        ("Vox Nubis noticed the drop and reconnected", ours["reconnecting"] >= 1 and ours["resumed"] + ours["fresh_sessions"] >= 1),
        ("the session was resumed" if drop != "restart" else "a new session was made", ours["resumed" if drop != "restart" else "fresh_sessions"] >= 1),
        ("Vox Nubis hears the browser after reconnecting", after.get("loudest_dbfs", -96) > -40 and after.get("audio_packets_received", 0) > 500),
        # getStats' level of a live connection: WebAudio reads a track that came after a new session as silent.
        ("the browser hears Vox Nubis after the drop", heard_since > 500 and late.get("audio", {}).get("liveLevel", 0) > 0.01),
    ]
failed = [name for name, ok in checks if not ok]
for name, ok in checks:
    print(("ok    " if ok else "FAIL  ") + name)
print(json.dumps({"ours": ours, "theirs_audio": theirs.get("audio"), "theirs_video": theirs.get("video"), "theirs_shown": theirs.get("remoteState"),
                  "theirs_data_channel": theirs.get("dataChannel"), "theirs_late_audio": late.get("audio"), "theirs_packets_before_drop": before.get("audio", {}).get("packets")}))
sys.exit(1 if failed else 0)
PY
