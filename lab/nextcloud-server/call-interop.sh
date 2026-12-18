#!/usr/bin/env bash
# A call between Vox Nubis (the `peer` example, on the workstation) and Talk's own web client (the browser peer, in
# the lab), checked both ways: each hears the other's tone, and with video each decodes the other's pictures.
#
#   lab/nextcloud-server/call-interop.sh [--hpb] [--relay] [--video]
#
# --hpb uses the HPB instance (Janus); --relay makes Vox Nubis use TURN alone. Exits 1 when a check fails. Needs the
# peer built in the vox-nubis toolbox (cargo build -p vox-call --example peer).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
mode=() env_file=$here/.env.local relay="" video=""
for argument in "$@"; do
  case $argument in
    --hpb) mode=(--hpb); env_file=$here/.env.hpb.local ;;
    --relay) relay=--relay ;;
    --video) video=--video ;;
    *) echo "usage: $0 [--hpb] [--relay] [--video]" >&2; exit 2 ;;
  esac
done
set -a; . "$env_file"; set +a
peer=${PEER:-$root/target/vox-toolbox/debug/examples/peer}
[ -x "$peer" ] || { echo "no peer at $peer: build it with cargo build -p vox-call --example peer" >&2; exit 2; }

token=$("$here/browser-peer.sh" "${mode[@]}" room 2>/dev/null | tail -1)
"$here/browser-peer.sh" "${mode[@]}" start "$token" --user bob --seconds 90 --tone 440 ${video:+--video} >/dev/null
trap '"$here/browser-peer.sh" "${mode[@]}" stop --user bob >/dev/null 2>&1 || true' EXIT
ours=$(toolbox run -c vox-nubis env VOX_SERVER="$NEXTCLOUD_URL" VOX_USER="$NC_ALICE_USER" VOX_APP_PASSWORD="$NC_ALICE_APP_PASSWORD" \
  "$peer" "$token" 25 $video $relay 2>/dev/null | tail -1)
theirs=$("$here/browser-peer.sh" "${mode[@]}" status 2>/dev/null)
python3 - "$ours" "$theirs" "$video" <<'PY'
import json, sys
ours = json.loads(sys.argv[1]); text = sys.argv[2]; theirs = json.loads(text[text.index("{"):]); video = sys.argv[3] == "--video"
checks = [
    ("Vox Nubis connected", ours["connected"] >= 1),
    ("Vox Nubis hears the browser", ours["loudest_dbfs"] > -40 and ours["audio_packets_received"] > 500),
    ("the browser hears Vox Nubis's 660 Hz", theirs["audio"]["received"] and abs((theirs["audio"].get("frequencyHz") or 0) - 660) < 15),
]
if video:
    checks += [("Vox Nubis sees the browser", ours["video_frames"] > 100), ("the browser sees Vox Nubis", theirs["video"]["framesDecoded"] > 100)]
failed = [name for name, ok in checks if not ok]
for name, ok in checks:
    print(("ok    " if ok else "FAIL  ") + name)
print(json.dumps({"ours": ours, "theirs_audio": theirs["audio"], "theirs_video": theirs["video"]}))
sys.exit(1 if failed else 0)
PY
