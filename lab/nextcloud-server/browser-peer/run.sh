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
#   run.sh share|unshare [--user U]                       start or stop sharing the screen (a command file the
#                                                         peer reads every second); prints the document once done,
#                                                         and fails unless it is
#   run.sh hand|lower [--user U]                          raise or lower the hand, alike
#   run.sh react <emoji> [--user U]                       send a reaction from Talk's reactions menu, alike
#   run.sh room [--with N]                                a new group conversation of alice's, with bob and carol
#                                                         (and peer01 to peerNN with --with)
#   run.sh users <N> [<first>] | users <name>...          the lab users peer01 (or peer<first>) to peerNN, or users
#                                                         by name (display name the name), each with a random
#                                                         password and an app password, kept in the instance's
#                                                         seed/state.env; a user the server has, whose app password
#                                                         it takes, is kept, any other made or set again; prints
#                                                         their env lines (in the instance only)
#   run.sh drop <name>...                                 deletes those users on the server (their app passwords go
#                                                         with them) and their lines from seed/state.env
#
# A peer's own API calls take the user's app password from the state (NC_<USER>_APP_PASSWORD) when it has one.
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
with=0
while [ $# -gt 0 ]; do
  case $1 in
    --user) user=$2; shift 2 ;;
    --with) with=$2; shift 2 ;;
    *) rest+=("$1"); shift ;;
  esac
done
# A user's env lines are named by its name in capitals, with anything but letters and digits as _ (ls6-ann:
# NC_LS6_ANN_PASSWORD).
stem() { local upper=${1^^}; printf '%s' "${upper//[^A-Z0-9]/_}"; }
password_var=NC_$(stem "$user")_PASSWORD
password=${!password_var:-}
app_password_var=NC_$(stem "$user")_APP_PASSWORD
name=vox-peer-$user
engine_options=()
[ "$ENGINE" = podman ] && engine_options+=(--security-opt label=disable)

peer() {
  "$ENGINE" run "$@" "${engine_options[@]}" --network host --shm-size 1g -e PEER_PASSWORD="$password" \
    -e PEER_APP_PASSWORD="${!app_password_var:-}" \
    -v "$DIR:/peer/app:ro" -v "$OUT:/peer/out" vox-lab-browser-peer --url "$URL" --user "$user" --token "$token" \
    --status "/peer/out/$user.json" --screenshot "/peer/out/$user.png" --commands "/peer/out/$user.command" "${rest[@]}"
}
state() { jq -r .state "$OUT/$user.json" 2>/dev/null || echo none; }
fresh() {
  [ -n "$password" ] || { echo "no password for $user" >&2; exit 2; }
  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
  rm -f "$OUT/$user.json" "$OUT/$user.png" "$OUT/$user.command"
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
share|unshare)
  # The peer reads the command within a second; done once the document says it is (or is not) sharing.
  [ "$(state)" = in-call ] || { echo "$user is not in a call" >&2; exit 1; }
  want=$([ "$command" = share ] && echo true || echo false)
  echo "$command" > "$OUT/$user.command"
  deadline=$((SECONDS + 20))
  until [ "$(jq -r .sharing "$OUT/$user.json" 2>/dev/null)" = "$want" ] && [ ! -e "$OUT/$user.command" ]; do
    [ "$SECONDS" -lt "$deadline" ] || break
    sleep 1
  done
  sleep 1
  cat "$OUT/$user.json"; echo
  [ "$(jq -r .sharing "$OUT/$user.json")" = "$want" ]
  ;;
hand|lower)
  # The peer reads the command within a second; done once the document says the hand is up (or down).
  [ "$(state)" = in-call ] || { echo "$user is not in a call" >&2; exit 1; }
  want=$([ "$command" = hand ] && echo true || echo false)
  echo "$command" > "$OUT/$user.command"
  deadline=$((SECONDS + 20))
  until [ "$(jq -r .hand "$OUT/$user.json" 2>/dev/null)" = "$want" ] && [ ! -e "$OUT/$user.command" ]; do
    [ "$SECONDS" -lt "$deadline" ] || break
    sleep 1
  done
  sleep 1
  cat "$OUT/$user.json"; echo
  [ "$(jq -r .hand "$OUT/$user.json")" = "$want" ]
  ;;
react)
  # Done once the document counts one more reaction sent.
  [ "$(state)" = in-call ] || { echo "$user is not in a call" >&2; exit 1; }
  emoji=${rest[0]:?usage: run.sh react <emoji> [--user U]}
  before=$(jq -r .reactionsSent "$OUT/$user.json")
  echo "react $emoji" > "$OUT/$user.command"
  deadline=$((SECONDS + 20))
  until [ "$(jq -r .reactionsSent "$OUT/$user.json" 2>/dev/null)" -gt "$before" ] && [ ! -e "$OUT/$user.command" ]; do
    [ "$SECONDS" -lt "$deadline" ] || break
    sleep 1
  done
  cat "$OUT/$user.json"; echo
  [ "$(jq -r .reactionsSent "$OUT/$user.json")" -gt "$before" ]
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
  members=(bob carol)
  for ((n = 1; n <= with; n++)); do
    member=$(printf 'peer%02d' "$n")
    password_var=NC_${member^^}_PASSWORD
    [ -n "${!password_var:-}" ] || { echo "no user $member: run users $with first" >&2; exit 1; }
    members+=("$member")
  done
  for member in "${members[@]}"; do ocs "/$room/participants" -d newParticipant="$member" -d source=users >/dev/null; done
  echo "$room"
  ;;
users|drop)
  # users: peer01..peerNN (Peer 01 ..), or peerFF..peerNN with a first number, or users by name; random passwords and
  # an app password each, kept in the instance's state.env. The server decides what is kept, not the state: a user it
  # does not have is made again with a new password, and an app password it refuses is asked again. Prints their env
  # lines. drop: the users deleted on the server and their lines taken out of the state.
  [ -z "${PEER_ENV:-}" ] || { echo "$command runs in the instance, not with --here" >&2; exit 2; }
  [ ${#rest[@]} -gt 0 ] || { echo "usage: run.sh users <N> [<first>] | users <name>... | drop <name>..." >&2; exit 2; }
  S=/opt/nc/seed
  occ() { (cd /opt/nc && docker compose exec -T "$@"); }
  put() {
    grep -v "^$1=" "$S/state.env" > "$S/state.tmp" || true
    printf '%s=%s\n' "$1" "$2" >> "$S/state.tmp"
    mv "$S/state.tmp" "$S/state.env"
    printf -v "$1" '%s' "$2"
  }
  forget() {
    grep -v -e "^$1_USER=" -e "^$1_PASSWORD=" -e "^$1_APP_PASSWORD=" "$S/state.env" > "$S/state.tmp" || true
    mv "$S/state.tmp" "$S/state.env"
  }
  exists() { occ -u www-data app php occ user:info "$1" >/dev/null 2>&1; }
  members=() names=()
  if [[ ${rest[0]} =~ ^[0-9]+$ ]]; then
    [ "$command" = users ] || { echo "drop takes names, not numbers" >&2; exit 2; }
    last=${rest[0]} first=${rest[1]:-1}
    # The last number, not a count: "users 2 91" would make nobody.
    [ $((10#$first)) -le $((10#$last)) ] || { echo "users <N> [<first>]: N ($last) is the last number and below the first ($first)" >&2; exit 2; }
    for ((n = 10#$first; n <= 10#$last; n++)); do members+=("$(printf 'peer%02d' "$n")"); names+=("Peer $(printf %02d "$n")"); done
  else
    for member in "${rest[@]}"; do
      [[ $member =~ ^[a-z0-9][a-z0-9._-]*$ ]] || { echo "not a lab user's name: $member" >&2; exit 2; }
      members+=("$member") names+=("$member")
    done
  fi
  if [ "$command" = drop ]; then
    for member in "${members[@]}"; do
      if exists "$member"; then occ -u www-data app php occ user:delete "$member" >/dev/null; fi
      forget "NC_$(stem "$member")"
      echo "dropped $member" >&2
    done
    exit 0
  fi
  for i in "${!members[@]}"; do
    member=${members[$i]}
    upper=$(stem "$member")
    password_var=NC_${upper}_PASSWORD app_var=NC_${upper}_APP_PASSWORD
    if ! exists "$member"; then
      password=$(head -c 300 /dev/urandom | tr -dc A-Za-z0-9 | cut -c1-24)
      occ -e OC_PASS="$password" -u www-data app php occ user:add --password-from-env \
        --display-name "${names[$i]}" "$member" >/dev/null
      put "NC_${upper}_USER" "$member"
      put "$password_var" "$password"
      put "$app_var" ""
    elif [ -z "${!password_var:-}" ]; then
      password=$(head -c 300 /dev/urandom | tr -dc A-Za-z0-9 | cut -c1-24)
      occ -e OC_PASS="$password" -u www-data app php occ user:resetpassword --password-from-env "$member" >/dev/null
      put "NC_${upper}_USER" "$member"
      put "$password_var" "$password"
      put "$app_var" ""
    fi
    # An app password the server no longer takes (revoked by a Sign Out, say) is asked again.
    if [ -n "${!app_var:-}" ] && [ "$(curl -s -o /dev/null -w '%{http_code}' -u "$member:${!app_var}" \
        -H 'OCS-APIRequest: true' "$URL/ocs/v2.php/cloud/user")" != 200 ]; then
      put "$app_var" ""
    fi
    if [ -z "${!app_var:-}" ]; then
      app=$(curl -sS --fail-with-body -u "$member:${!password_var}" -H 'OCS-APIRequest: true' \
        -H 'Accept: application/json' "$URL/ocs/v2.php/core/getapppassword" | jq -r .ocs.data.apppassword)
      put "$app_var" "$app"
    fi
    printf 'NC_%s_USER=%s\nNC_%s_PASSWORD=%s\nNC_%s_APP_PASSWORD=%s\n' \
      "$upper" "$member" "$upper" "${!password_var}" "$upper" "${!app_var}"
  done
  echo "users ${members[*]}" >&2
  ;;
*) echo "usage: run.sh join|start <token> [--user U] [options] | status|stop|share|unshare|hand|lower [--user U] | react <emoji> [--user U] | room [--with N] | users <N> [<first>] | users <name>... | drop <name>..." >&2; exit 2 ;;
esac
