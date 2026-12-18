#!/usr/bin/env bash
# The browser peer's runner, where its container runs: in the lab instance (browser-peer.sh calls this through incus
# exec), or on this host with browser-peer.sh --here (podman). Each peer is a container of the vox-lab-browser-peer
# image on the host's network, named vox-peer-<user>, so one per user at a time.
#
#   run.sh join <token> [--user U] [peer.mjs options]     in the foreground: prints the JSON document
#   run.sh start <token> [--user U] [peer.mjs options]    in the background, until stop; prints the document once
#                                                         it is in the call (or failed), and fails unless in the call
#   run.sh status [--user U]                              the document so far
#   run.sh stop [--user U]                                leave, then print the final document
#   run.sh room                                           a new group conversation of alice's, with bob and carol
#
# Env: PEER_ENGINE (docker, or podman), PEER_ENV (an env file with NEXTCLOUD_URL and the passwords; default: the
# instance's own state), PEER_OUT (documents, screenshots and media; default out/ beside this script).
set -euo pipefail
DIR=$(cd "$(dirname "$0")" && pwd)
OUT=${PEER_OUT:-$DIR/out}
ENGINE=${PEER_ENGINE:-docker}
mkdir -p "$OUT/media"
if [ -n "${PEER_ENV:-}" ]; then
  # shellcheck source=/dev/null
  . "$PEER_ENV"
  URL=$NEXTCLOUD_URL
else
  # shellcheck source=/dev/null
  . /opt/nc/seed/state.env
  port=$(sed -n 's/^NC_PORT=//p' /opt/nc/.env); URL=http://127.0.0.1:${port:-8280}
fi

command=${1:-}; shift || true
token=
case $command in join|start) token=${1:?usage: run.sh $command <token> [options]}; shift ;; esac
user=bob
rest=()
while [ $# -gt 0 ]; do
  case $1 in
    --user) user=$2; shift 2 ;;
    *) rest+=("$1"); shift ;;
  esac
done
password_var=NC_${user^^}_PASSWORD
password=${!password_var:-}
name=vox-peer-$user
engine_options=()
[ "$ENGINE" = podman ] && engine_options+=(--security-opt label=disable)

peer() {
  "$ENGINE" run "$@" "${engine_options[@]}" --network host --shm-size 1g -e PEER_PASSWORD="$password" \
    -v "$DIR:/peer/app:ro" -v "$OUT:/peer/out" vox-lab-browser-peer --url "$URL" --user "$user" --token "$token" \
    --status "/peer/out/$user.json" --screenshot "/peer/out/$user.png" "${rest[@]}"
}
state() { jq -r .state "$OUT/$user.json" 2>/dev/null || echo none; }
fresh() {
  [ -n "$password" ] || { echo "no password for $user" >&2; exit 2; }
  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
  rm -f "$OUT/$user.json" "$OUT/$user.png"
}

case $command in
join)
  fresh
  peer --rm --name "$name"
  ;;
start)
  fresh
  rest=(--seconds 0 "${rest[@]}")
  peer -d --name "$name" >/dev/null
  deadline=$((SECONDS + 120))
  until case $(state) in in-call|failed|done) true ;; *) false ;; esac; do
    if [ "$SECONDS" -ge "$deadline" ] || [ "$("$ENGINE" inspect -f '{{.State.Running}}' "$name" 2>/dev/null)" != true ]; then
      break
    fi
    sleep 1
  done
  cat "$OUT/$user.json" 2>/dev/null || { "$ENGINE" logs --tail 20 "$name" >&2; exit 1; }
  echo
  [ "$(state)" = in-call ]
  ;;
status)
  cat "$OUT/$user.json"; echo
  ;;
stop)
  "$ENGINE" stop -t 30 "$name" >/dev/null 2>&1 || true
  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
  cat "$OUT/$user.json"; echo
  ;;
room)
  ocs() {
    curl -sS --fail-with-body -u "alice:$NC_ALICE_APP_PASSWORD" -H 'OCS-APIRequest: true' -H 'Accept: application/json' \
      -X POST "$URL/ocs/v2.php/apps/spreed/api/v4/room$1" "${@:2}"
  }
  room=$(ocs "" -d roomType=2 --data-urlencode "roomName=Lab call $(date +%H:%M:%S)" | jq -r .ocs.data.token)
  for member in bob carol; do ocs "/$room/participants" -d newParticipant="$member" -d source=users >/dev/null; done
  echo "$room"
  ;;
*) echo "usage: run.sh join|start <token> [--user U] [options] | status|stop [--user U] | room" >&2; exit 2 ;;
esac
