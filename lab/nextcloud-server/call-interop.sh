#!/usr/bin/env bash
# A call between Vox Nubis (the `peer` example, on the workstation) and Talk's own web client (the browser peer, in
# the lab), checked both ways: each hears the other's tone, and with video each decodes the other's pictures.
#
#   lab/nextcloud-server/call-interop.sh [--hpb] [--relay] [--video] [--status] [--drop tcp|silent|restart|ice]
#                                        [--codecs LIST] [--browser-codecs LIST] [--vox] [--lab] [--loss PERCENT]
#
# --hpb uses the HPB instance (Janus); --relay makes Vox Nubis use TURN alone. --status mutes and unmutes both sides
# (Vox Nubis every 5 s, the browser every 6 s) and checks each shows the other's microphone and speaking change. Exits
# 1 when a check fails. ROOM names a conversation of alice's with bob to use instead of a new one. Needs the peer built
# in the vox-nubis toolbox (cargo build -p vox-linux --example linux-peer: vox-call's peer with the video probe's
# encoders and decoders); PEER names another build.
#
# Video codecs: --codecs sets Vox Nubis's VOX_NUBIS_CODECS (vp9,vp8 ...), --browser-codecs the browser's (its codec
# preferences, and the codecs its HPB offers ask for). Without them each side offers what it can, and through the HPB
# the browser publishes VP8, as Talk's web client does. With --video the result has the codec each side sent and
# received, and what encoded and decoded Vox Nubis's. --vox puts a second Vox Nubis (bob) in the browser's place: both
# send colour bars, and each must receive them with their colours. --lab runs the peers in the lab (run-in-lab.sh, the
# software encoders alone) instead of on this host (the hardware's, through the tunnel and TURN over TCP). --loss
# PERCENT (with --lab) drops that share of the UDP packets the Vox Nubis peers receive from 10 s on (nftables in the
# instance), and checks their pictures still have the bars' colours over the last 10 s: no garbled pictures.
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
codecs="" browser_codecs="" vox=false lab=false loss=
while [ $# -gt 0 ]; do
  argument=$1; shift
  case $argument in
    --drop) drop=${1:-}; shift || true; case $drop in tcp|silent|restart|ice) ;; *) echo "--drop takes tcp, silent, restart or ice" >&2; exit 2 ;; esac ;;
    --hpb) mode=(--hpb); env_file=$here/.env.hpb.local ;;
    --relay) relay=--relay ;;
    --video) video=--video ;;
    --status) status=--status ;;
    --no-mcu) no_mcu=true ;;
    --codecs) codecs=${1:?--codecs takes a list}; shift ;;
    --browser-codecs) browser_codecs=${1:?--browser-codecs takes a list}; shift ;;
    --vox) vox=true ;;
    --lab) lab=true ;;
    --loss) loss=${1:?--loss takes a percentage}; shift; lab=true ;;
    *) echo "usage: $0 [--hpb] [--no-mcu] [--relay] [--video] [--status] [--drop tcp|silent|restart|ice] [--codecs LIST] [--browser-codecs LIST] [--vox] [--lab] [--loss PERCENT]" >&2; exit 2 ;;
  esac
done
[ -z "${NC_INSTANCE:-}" ] || env_file=$here/.env.$NC_INSTANCE.local
if $vox && { [ -n "$drop" ] || [ -n "$status" ] || [ -n "$browser_codecs" ]; }; then
  echo "--vox goes without --drop, --status and --browser-codecs" >&2; exit 2
fi
if [ -n "$loss" ] && [ -n "$drop" ]; then echo "--loss goes without --drop" >&2; exit 2; fi
set -a; . "$env_file"; set +a
: "${EREBUS_DIR:=$(cd "$root/.." && pwd)/erebus}"
export EREBUS_DIR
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
peer=${PEER:-$root/target/vox-toolbox/debug/examples/linux-peer}
[ -x "$peer" ] || { echo "no peer at $peer: build it with cargo build -p vox-linux --example linux-peer" >&2; exit 2; }

token=${ROOM:-$("$here/browser-peer.sh" "${mode[@]}" room 2>/dev/null | tail -1)}
$vox || "$here/browser-peer.sh" "${mode[@]}" start "$token" --user bob --seconds 90 --tone 440 ${video:+--video} ${status:+--toggle-mute 6} \
  ${browser_codecs:+--codecs "$browser_codecs"} >/dev/null
cleanup() {
  $vox || "$here/browser-peer.sh" "${mode[@]}" stop --user bob >/dev/null 2>&1 || true
  if [ "$drop" = ice ] || [ -n "$loss" ]; then in_lab nft delete table inet voxdrop 2>/dev/null || true; fi
  if $no_mcu; then signaling_mcu on; fi
}
trap cleanup EXIT
# The peer as a user (alice, or bob for --vox's second) for some seconds: on this host in the toolbox, or with --lab in
# the instance (stripped, as the push is slow otherwise); the last line of its output, its log to evidence/.
stripped=""
run_peer() {
  local user=$1 seconds=$2 user_var password_var
  user_var=NC_${user^^}_USER password_var=NC_${user^^}_APP_PASSWORD
  if $lab; then
    if [ -z "$stripped" ]; then
      stripped=$(mktemp -d)
      strip -o "$stripped/linux-peer" "$peer"
    fi
    VOX_SERVER=$NEXTCLOUD_URL VOX_USER=${!user_var} VOX_APP_PASSWORD=${!password_var} VOX_NUBIS_CODECS=$codecs \
      "$here/run-in-lab.sh" "${mode[@]}" "$stripped/linux-peer" "$token" "$seconds" $video $relay ${status:+--toggle-mute 5} \
      2>"$here/evidence/interop-peer-$user.log" | tail -1
  else
    toolbox run -c vox-nubis env VOX_SERVER="$NEXTCLOUD_URL" VOX_USER="${!user_var}" VOX_APP_PASSWORD="${!password_var}" \
      VOX_NUBIS_CODECS="$codecs" ${VOX_NUBIS_FAIL_HARDWARE_ENCODER:+VOX_NUBIS_FAIL_HARDWARE_ENCODER=$VOX_NUBIS_FAIL_HARDWARE_ENCODER} \
      "$peer" "$token" "$seconds" $video $relay ${status:+--toggle-mute 5} </dev/null 2>"$here/evidence/interop-peer-$user.log" | tail -1
  fi
}
mkdir -p "$here/evidence"
browser_status() { $vox && echo "{}" || "$here/browser-peer.sh" "${mode[@]}" status 2>/dev/null; }
# --loss: from 10 s on, PERCENT of the UDP packets to the Vox Nubis peers' ports dropped in the instance.
start_loss() {
  sleep 10
  local ports
  ports=$(in_lab ss -uanpH | grep '"linux-peer"' | awk '{print $4}' | sed 's/.*://' | sort -un | paste -sd, -)
  [ -n "$ports" ] || { echo "no UDP ports found for the peers" >&2; return; }
  echo "dropping $loss% of the UDP to ports $ports from $(date +%T)" >&2
  in_lab nft delete table inet voxdrop 2>/dev/null || true
  "$EREBUS_DIR/bin/incus" exec --project lab "$instance" -- nft -f - <<<"table inet voxdrop {
    chain input { type filter hook input priority -10; udp dport { $ports } numgen random mod 100 < $loss drop; }
  }"
}
before="{}" late="{}" second="{}"
if [ -z "$drop" ]; then
  seconds=$([ -n "$loss" ] && echo 40 || echo 25)
  [ -z "$loss" ] || start_loss &
  if $vox; then
    out=$(mktemp)
    run_peer bob "$seconds" >"$out" &
    second_runner=$!
    ours=$(run_peer alice "$seconds")
    wait "$second_runner"
    second=$(cat "$out"); rm -f "$out"
  else
    ours=$(run_peer alice "$seconds")
  fi
  wait
elif [ "$drop" = ice ]; then
  stripped=$(mktemp -d)
  strip -o "$stripped/peer" "$peer"
  out=$(mktemp)
  in_lab nft delete table inet voxdrop 2>/dev/null || true
  started=$SECONDS
  VOX_SERVER=$NEXTCLOUD_URL VOX_USER=$NC_ALICE_USER VOX_APP_PASSWORD=$NC_ALICE_APP_PASSWORD VOX_NUBIS_CODECS=$codecs \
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
  run_peer alice 75 >"$out" &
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
[ -z "$stripped" ] || rm -rf "$stripped"
theirs=$(browser_status)
python3 - "$ours" "$theirs" "$video" "$status" "$drop" "$before" "$late" "$second" "$loss" <<'PY'
import json, sys
def document(text):
    return json.loads(text[text.index("{"):]) if "{" in text else {}
ours = json.loads(sys.argv[1]); theirs = document(sys.argv[2]); video = sys.argv[3] == "--video"
status = sys.argv[4] == "--status"
drop = sys.argv[5]; before = document(sys.argv[6]); late = document(sys.argv[7])
second = document(sys.argv[8]); loss = sys.argv[9]
def streams(peer):
    return sorted({f'{"sent" if s["sending"] else "received"} {s["codec"]} ({s["coder"]}, {"hardware" if s["hardware"] else "software"})' for s in peer.get("video_streams", [])})
def bars(peer):
    # Every picture of the last 10 s had the bars' colours (another Vox Nubis's), and there were enough of them.
    late_frames = peer.get("late_frames", {})
    return late_frames.get("count", 0) > 100 and late_frames.get("with_bars", 0) == late_frames.get("count")
if second:
    checks = [
        ("Vox Nubis (alice) connected", ours["connected"] >= 1),
        ("Vox Nubis (bob) connected", second.get("connected", 0) >= 1),
        ("alice hears bob", ours["loudest_dbfs"] > -40 and ours["audio_packets_received"] > 500),
        ("bob hears alice", second.get("loudest_dbfs", -96) > -40 and second.get("audio_packets_received", 0) > 500),
    ]
    if video:
        checks += [("alice sees bob's bars in their colours", bars(ours)), ("bob sees alice's bars in their colours", bars(second))]
    for name, ok in checks:
        print(("ok    " if ok else "FAIL  ") + name)
    print(json.dumps({"alice_video": streams(ours), "bob_video": streams(second), "alice_codecs": ours.get("video_codecs"),
                      "alice_late_frames": ours.get("late_frames"), "bob_late_frames": second.get("late_frames")}))
    print(json.dumps({"alice": ours, "bob": second}))
    sys.exit(0 if all(ok for _, ok in checks) else 1)
checks = [
    ("Vox Nubis connected", ours["connected"] >= 1),
    # Muted half the time (--status), the browser sends about half the packets.
    ("Vox Nubis hears the browser", ours["loudest_dbfs"] > -40 and ours["audio_packets_received"] > (200 if status else 500)),
    ("the browser hears Vox Nubis's 660 Hz", theirs["audio"]["received"] and abs((theirs["audio"].get("frequencyHz") or 0) - 660) < 15),
]
if video:
    checks += [("Vox Nubis sees the browser", ours["video_frames"] > 100), ("the browser sees Vox Nubis", theirs["video"]["framesDecoded"] > 100)]
    if loss:
        # The browser's camera is Chromium's test pattern, not bars: pictures keep coming over the last 10 s.
        checks.append(("Vox Nubis still gets pictures under loss", ours.get("late_frames", {}).get("count", 0) > 100))
    print(json.dumps({"vox_nubis_video": streams(ours), "vox_nubis_codecs": ours.get("video_codecs"),
                      "browser_received": theirs.get("video", {}).get("codecs"), "browser_sent": theirs.get("sent", {}).get("videoCodecs")}))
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
