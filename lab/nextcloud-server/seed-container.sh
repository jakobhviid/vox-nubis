#!/usr/bin/env bash
# Runs where the Docker stack runs: inside the lab instance (up.sh and seed.sh push and call it) or on a CI runner
# (ci.sh). One phase at a time:
#   prepare     .env (the image tag, random database and admin passwords) and the link-preview page
#   ready       exit 0 once Nextcloud is installed and answers (polled by wait_for)
#   configure   trusted domains, local remote servers allowed, cron, Talk
#   calls       coturn, and with HPB=true the High Performance Backend (docker-compose.calls.yml), configured in
#               Talk; the browser peer's image (lab instances only: up.sh runs it, ci.sh does not)
#   calls-ready exit 0 once coturn, and the signaling server with Janus, answer
#   push        Client Push: the notify_push app and its push server (docker-compose.push.yml), set up in Nextcloud
#   push-ready  exit 0 once Nextcloud's self-test of the push server passes
#   seed        alice, bob and carol with app passwords; four conversations; messages, a mention, a reply, a
#               reaction and a shared file in "Lab group"
#   env         print the .env.local lines, all but NEXTCLOUD_URL
#   summary     one-line verdict, the reference API included
#
# Env: NC_DIR (default /opt/nc, where docker-compose.yml is), NEXTCLOUD_VERSION and NC_PORT (prepare: the image tag,
# and the port Nextcloud is published on, default 8280), NC_TRUSTED (configure: more trusted domains, space
# separated), NC_CLI_URL (configure: overwrite.cli.url), HPB, TURN_PORT and SIGNALING_PORT (calls), PUSH_PORT (push,
# default NC_PORT + 2). State, throwaway credentials only, is kept in $NC_DIR/seed; ports and secrets in $NC_DIR/.env.
set -euo pipefail

DIR=${NC_DIR:-/opt/nc}
S=$DIR/seed
PREVIEW_URL=http://preview.vox-lab.test/
# The version of the calls layer; up.sh applies it again to a warm instance whose snapshot has an older one.
CALLS_VERSION=1
# The version of the Client Push layer, likewise.
PUSH_VERSION=2
cd "$DIR"
# dotenv KEY: a value from .env, or nothing.
dotenv() { { sed -n "s/^$1=//p" .env 2>/dev/null || true; } | tail -1; }
port=$(dotenv NC_PORT)
NC_PORT=${port:-${NC_PORT:-8280}}
BASE=http://127.0.0.1:$NC_PORT

# setenv KEY VALUE: add a value to .env, once: .env keeps it, so a phase can run again with the same values.
setenv() { grep -q "^$1=" .env || printf '%s=%s\n' "$1" "$2" >> .env; }
# compose_with FILE: add a compose file to COMPOSE_FILE in .env, so a plain `docker compose` takes it.
compose_with() {
  local files
  files=$(dotenv COMPOSE_FILE)
  case ":${files:-docker-compose.yml}:" in *":$1:"*) return 0 ;; esac
  (
    umask 077
    grep -v '^COMPOSE_FILE=' .env > .env.tmp || true
    printf 'COMPOSE_FILE=%s:%s\n' "${files:-docker-compose.yml}" "$1" >> .env.tmp
  )
  mv .env.tmp .env
}
random() { head -c 300 /dev/urandom | tr -dc A-Za-z0-9 | cut -c1-24; }   # no SIGPIPE under pipefail
occ() { docker compose exec -T -u www-data app php occ "$@"; }
# occ_pass PASSWORD ARGS...: occ with OC_PASS set, for --password-from-env.
occ_pass() { local pass=$1; shift; docker compose exec -T -e OC_PASS="$pass" -u www-data app php occ "$@"; }

state() { [ -f "$S/state.env" ] && . "$S/state.env"; return 0; }
# put KEY VALUE: remember a value in the state file, and in this shell.
put() {
  touch "$S/state.env"
  grep -v "^$1=" "$S/state.env" > "$S/state.tmp" || true
  printf '%s=%s\n' "$1" "$2" >> "$S/state.tmp"
  mv "$S/state.tmp" "$S/state.env"
  printf -v "$1" '%s' "$2"
}

# ocs USER METHOD PATH [curl args...]: an OCS call as USER with the app password; prints the body, fails on HTTP >= 400.
ocs() {
  local user=$1 method=$2 path=$3 var
  shift 3
  var=NC_${user^^}_APP_PASSWORD
  curl -sS --fail-with-body -u "$user:${!var}" -X "$method" -H 'OCS-APIRequest: true' \
    -H 'Accept: application/json' "$BASE/ocs/v2.php$path" "$@"
}
ROOM=/apps/spreed/api/v4/room
CHAT=/apps/spreed/api/v1/chat
# say USER TOKEN MESSAGE [REPLY_TO]: post a chat message; prints its id.
say() {
  ocs "$1" POST "$CHAT/$2" --data-urlencode "message=$3" ${4:+--data-urlencode "replyTo=$4"} | jq -r .ocs.data.id
}
# find_room NAME TYPE: the token of alice's conversation of that name and type, or nothing.
find_room() {
  ocs alice GET "$ROOM" | jq -r --arg name "$1" --argjson type "$2" \
    '[.ocs.data[] | select(.type == $type and .name == $name)][0].token // empty'
}

# A 48x48 PNG in four stripes: the preview page's og:image and the file shared into "Lab group".
PNG_BASE64=iVBORw0KGgoAAAANSUhEUgAAADAAAAAwCAIAAADYYG7QAAAAR0lEQVR42u3VQREAIAwDwepEDkpqB1Wgob8ws5kTsL9U7ZMVEBAQEBDQsBs2ICAgICCgKahWZwUEBAQEBDTM2wMBAQEBfQ56d6GOzwFgyGQAAAAASUVORK5CYII=

case ${1:-} in
prepare)
  command -v jq >/dev/null || { apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq jq >/dev/null; }
  mkdir -p "$S" preview
  chmod 700 "$S"
  if [ ! -f .env ]; then
    printf 'NEXTCLOUD_VERSION=%s\nNC_PORT=%s\nDB_PASSWORD=%s\nADMIN_PASSWORD=%s\n' \
      "${NEXTCLOUD_VERSION:?}" "$NC_PORT" "$(random)" "$(random)" > .env
    chmod 600 .env
  fi
  cat > preview/index.html <<'EOF'
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Vox Nubis lab page</title>
  <meta property="og:title" content="Vox Nubis lab page">
  <meta property="og:description" content="A static page in the Vox Nubis lab, for link previews.">
  <meta property="og:image" content="http://preview.vox-lab.test/vox-lab.png">
  <meta property="og:type" content="website">
  <meta property="og:url" content="http://preview.vox-lab.test/">
</head>
<body>
  <h1>Vox Nubis lab page</h1>
  <p>A static page in the Vox Nubis lab, for link previews.</p>
  <img src="vox-lab.png" alt="Four blue and white stripes">
</body>
</html>
EOF
  echo "$PNG_BASE64" | base64 -d > preview/vox-lab.png
  echo "prepared $DIR: nextcloud:$(sed -n 's/^NEXTCLOUD_VERSION=//p' .env)"
  ;;

ready)
  curl -fsS --max-time 5 "$BASE/status.php" |
    jq -e '.installed == true and .maintenance == false and .needsDbUpgrade == false' >/dev/null
  ;;

configure)
  index=0
  for domain in localhost 127.0.0.1 ${NC_TRUSTED:-}; do
    occ config:system:set trusted_domains "$index" --value="$domain" >/dev/null
    index=$((index + 1))
  done
  # The link-preview page resolves to a private address, which Nextcloud refuses to fetch unless this is on.
  occ config:system:set allow_local_remote_servers --type=boolean --value=true >/dev/null
  occ config:system:set overwrite.cli.url --value="${NC_CLI_URL:-$BASE}" >/dev/null
  occ background:cron >/dev/null
  if ! occ app:list --output=json | jq -e '.enabled.spreed' >/dev/null; then
    occ app:install spreed >/dev/null || occ app:enable spreed >/dev/null
  fi
  echo "Nextcloud $(curl -fsS "$BASE/status.php" | jq -r .versionstring), Talk $(occ app:list --output=json | jq -r .enabled.spreed)"
  ;;

calls)
  # Ports and secrets, once: .env keeps them, so this phase can run again with the same values.
  setenv NC_PORT "$NC_PORT"
  setenv TURN_PORT "${TURN_PORT:-3478}"
  setenv TURN_SECRET "$(random)"
  compose_with docker-compose.calls.yml
  if [ "${HPB:-false}" = true ]; then
    setenv COMPOSE_PROFILES hpb
    setenv SIGNALING_PORT "${SIGNALING_PORT:-$((NC_PORT + 1))}"
    setenv SIGNALING_SECRET "$(random)"
    setenv SIGNALING_HASH_KEY "$(random)$(random | cut -c1-8)"
    setenv SIGNALING_BLOCK_KEY "$(random | cut -c1-16)"
    setenv SIGNALING_INTERNAL_SECRET "$(random)"
    setenv TURN_API_KEY "$(random)"
  fi
  turn_port=$(dotenv TURN_PORT) turn_secret=$(dotenv TURN_SECRET) signaling_port=$(dotenv SIGNALING_PORT)
  mkdir -p calls/janus
  cat > calls/turnserver.conf <<CONF
listening-port=$turn_port
fingerprint
use-auth-secret
static-auth-secret=$turn_secret
realm=vox-lab.test
no-tls
no-dtls
no-multicast-peers
min-port=49152
max-port=49407
log-file=stdout
simple-log
CONF
  if [ -n "$signaling_port" ]; then
    cat > calls/janus/janus.jcfg <<CONF
general: {
  configs_folder = "/etc/janus"
  log_to_stdout = true
  debug_level = 4
  server_name = "vox-lab-janus"
}
media: {
  rtp_port_range = "20000-20999"
}
nat: {
  full_trickle = true
  ice_enforce_list = "eth0"
}
plugins: {
  disable = "libjanus_audiobridge.so,libjanus_echotest.so,libjanus_nosip.so,libjanus_recordplay.so,libjanus_sip.so,libjanus_streaming.so,libjanus_textroom.so,libjanus_videocall.so,libjanus_voicemail.so,libjanus_lua.so,libjanus_duktape.so"
}
transports: {
  disable = "libjanus_http.so,libjanus_pfunix.so,libjanus_mqtt.so,libjanus_nanomsg.so,libjanus_rabbitmq.so"
}
loggers: {
  disable = "libjanus_jsonlog.so"
}
events: {
  broadcast = true
  disable = "libjanus_sampleevh.so,libjanus_mqttevh.so,libjanus_nanomsgevh.so,libjanus_rabbitmqevh.so,libjanus_gelfevh.so"
}
CONF
    cat > calls/janus/janus.transport.websockets.jcfg <<CONF
general: {
  json = "indented"
  ws = true
  ws_port = 8188
  ws_ip = "127.0.0.1"
  wss = false
}
admin: {
  admin_ws = false
  admin_wss = false
}
CONF
    cat > calls/janus/janus.eventhandler.wsevh.jcfg <<CONF
general: {
  enabled = true
  events = "handles,media,webrtc"
  grouping = true
  json = "compact"
  backend = "ws://127.0.0.1:$signaling_port/spreed"
  subprotocol = "janus-events"
}
CONF
    printf 'general: {\n}\n' > calls/janus/janus.plugin.videoroom.jcfg
  fi
  # Only the calls services: pulling Nextcloud's tag again could bring a newer image, which up would then start.
  services=(coturn)
  [ -z "$signaling_port" ] || services+=(nats janus signaling signaling-bridge)
  docker compose --progress quiet pull --ignore-buildable "${services[@]}"
  docker compose --progress quiet build
  docker compose --progress quiet up -d "${services[@]}"
  docker build -q -t vox-lab-browser-peer browser-peer >/dev/null
  # For run-in-lab.sh: a binary built on Fedora 44 runs in its own userland.
  docker pull -q fedora:44 >/dev/null

  # The first-run wizard's dialog would cover Talk's page at the browser peer's first login.
  occ app:disable firstrunwizard >/dev/null 2>&1 || true
  # Talk: the lab's coturn for STUN and TURN (TURN over UDP and TCP), and the signaling server with HPB=true.
  occ config:app:set spreed stun_servers --value='[]' >/dev/null
  occ talk:stun:add "127.0.0.1:$turn_port" >/dev/null
  occ config:app:set spreed turn_servers --value='[]' >/dev/null
  occ talk:turn:add turn "127.0.0.1:$turn_port" udp,tcp --secret="$turn_secret" >/dev/null
  occ config:app:set spreed signaling_servers --value='{"servers":[],"secret":""}' >/dev/null
  if [ -n "$signaling_port" ]; then
    occ talk:signaling:add "http://127.0.0.1:$signaling_port" "$(dotenv SIGNALING_SECRET)" >/dev/null
  fi
  mkdir -p "$S"
  echo "$CALLS_VERSION" > "$S/calls.version"
  echo "calls: coturn on $turn_port${signaling_port:+, signaling server on $signaling_port}"
  ;;

calls-ready)
  turn_port=$(dotenv TURN_PORT) signaling_port=$(dotenv SIGNALING_PORT)
  ss -ltn "sport = :$turn_port" | grep -q LISTEN
  if [ -n "$signaling_port" ]; then
    curl -fsS --max-time 5 "http://127.0.0.1:$signaling_port/api/v1/welcome" >/dev/null
    # Talk reaches it through the bridge, at the URL clients get.
    docker compose exec -T app curl -fsS --max-time 5 "http://127.0.0.1:$signaling_port/api/v1/welcome" >/dev/null
    # Janus is connected once the signaling server says so in its log.
    docker compose logs signaling 2>/dev/null | grep -q 'Connected to Janus'
  fi
  ;;

push)
  mkdir -p "$S"
  setenv NC_PORT "$NC_PORT"
  setenv PUSH_PORT "${PUSH_PORT:-$((NC_PORT + 2))}"
  compose_with docker-compose.push.yml
  push_port=$(dotenv PUSH_PORT)
  if ! occ app:list --output=json | jq -e '.enabled.notify_push' >/dev/null; then
    occ app:install notify_push >/dev/null || occ app:enable notify_push >/dev/null
  fi
  # The push server calls Nextcloud as `app`, and Nextcloud must take it as a proxy, as it passes on the client's
  # address (its self-test checks): the stack's network is a trusted proxy.
  domains=$(occ config:system:get trusted_domains)
  grep -qx app <<<"$domains" || occ config:system:set trusted_domains "$(grep -c . <<<"$domains")" --value=app >/dev/null
  subnet=$(docker network inspect vox-nc_default -f '{{(index .IPAM.Config 0).Subnet}}')
  occ config:system:set trusted_proxies 0 --value="$subnet" >/dev/null
  # Only the push services: up without --no-deps could recreate Nextcloud for a changed compose file.
  docker compose --progress quiet up -d --no-deps push push-bridge
  # The push server starts in a second or two; the setup runs Nextcloud's self-test and, once it passes, names the
  # push server in the capabilities: by the instance's name (PUSH_HOST, from up.sh), which the GNOME VMs resolve to
  # the instance and this host to its tunnel (a line in /etc/hosts, tunnel.sh says which), so both get Client Push.
  for attempt in $(seq 1 30); do
    if occ notify_push:setup "http://${PUSH_HOST:-127.0.0.1}:$push_port" > "$S/push-setup.log" 2>&1; then
      break
    fi
    [ "$attempt" -lt 30 ] || { cat "$S/push-setup.log" >&2; exit 1; }
    sleep 2
  done
  echo "$PUSH_VERSION" > "$S/push.version"
  echo "Client Push: notify_push $(occ app:list --output=json | jq -r .enabled.notify_push) on $push_port"
  ;;

push-ready)
  occ notify_push:self-test >/dev/null 2>&1
  ;;

seed)
  mkdir -p "$S"
  state
  for user in alice bob carol; do
    upper=${user^^}
    pass_var=NC_${upper}_PASSWORD app_var=NC_${upper}_APP_PASSWORD
    if [ -z "${!pass_var:-}" ]; then
      pass=$(random)
      if occ user:info "$user" >/dev/null 2>&1; then
        occ_pass "$pass" user:resetpassword --password-from-env "$user" >/dev/null
      else
        occ_pass "$pass" user:add --password-from-env --display-name "${user^}" "$user" >/dev/null
      fi
      put "$pass_var" "$pass"
      put "$app_var" ""
    fi
    if [ -z "${!app_var:-}" ]; then
      # The way a client turns a password into an app password (Nextcloud's OCS API).
      app=$(curl -sS --fail-with-body -u "$user:${!pass_var}" -H 'OCS-APIRequest: true' \
        -H 'Accept: application/json' "$BASE/ocs/v2.php/core/getapppassword" | jq -r .ocs.data.apppassword)
      put "$app_var" "$app"
    fi
  done
  # A user's first conversation list makes Talk's own conversations ("Talk updates", "Let's get started!", "Note to
  # self"): list once, so the snapshot has them and a test's first list sees what later lists do.
  for user in alice bob carol; do ocs "$user" GET "$ROOM" >/dev/null; done
  echo "users alice, bob, carol with app passwords"

  group=$(find_room "Lab group" 2)
  [ -n "$group" ] || group=$(ocs alice POST "$ROOM" -d roomType=2 --data-urlencode "roomName=Lab group" | jq -r .ocs.data.token)
  members=$(ocs alice GET "$ROOM/$group/participants" | jq -r '.ocs.data[].actorId')
  for user in bob carol; do
    grep -qx "$user" <<<"$members" ||
      ocs alice POST "$ROOM/$group/participants" -d newParticipant="$user" -d source=users >/dev/null
  done
  # 200 with the existing one when alice and bob have one already.
  one=$(ocs alice POST "$ROOM" -d roomType=1 -d invite=bob | jq -r .ocs.data.token)
  public=$(find_room "Lab public" 3)
  [ -n "$public" ] || public=$(ocs alice POST "$ROOM" -d roomType=3 --data-urlencode "roomName=Lab public" | jq -r .ocs.data.token)
  note=$(ocs alice GET "$ROOM/note-to-self" | jq -r .ocs.data.token)
  put NC_ROOM_GROUP "$group"
  put NC_ROOM_ONE_TO_ONE "$one"
  put NC_ROOM_PUBLIC "$public"
  put NC_ROOM_NOTE "$note"
  echo "conversations: group $group, one-to-one $one, public $public, note to self $note"

  if [ -f "$S/chat.done" ]; then
    echo "messages seeded already"
    exit 0
  fi
  first=$(say alice "$group" "Welcome to the lab group. This is its first message.")
  users=(alice bob carol)
  for number in $(seq 1 60); do
    say "${users[number % 3]}" "$group" "Paging message $number of 60." >/dev/null
  done
  say alice "$group" "Have a look at the lab page: $PREVIEW_URL" >/dev/null
  say carol "$group" "@bob could you check the lab page?" >/dev/null
  say bob "$group" "Replying to the welcome message." "$first" >/dev/null
  ocs bob POST "/apps/spreed/api/v1/reaction/$group/$first" --data-urlencode "reaction=👍" >/dev/null
  echo "$PNG_BASE64" | base64 -d > "$S/vox-lab.png"
  curl -sS --fail-with-body -u "alice:$NC_ALICE_APP_PASSWORD" -T "$S/vox-lab.png" \
    "$BASE/remote.php/dav/files/alice/vox-lab.png" >/dev/null
  ocs alice POST /apps/files_sharing/api/v1/shares --data-urlencode path=/vox-lab.png -d shareType=10 \
    --data-urlencode shareWith="$group" >/dev/null
  say alice "$one" "Hi Bob, this is our one-to-one conversation." >/dev/null
  say bob "$one" "Hi Alice." >/dev/null
  say alice "$public" "This conversation is public: guests may join by its link." >/dev/null
  say alice "$note" "A note to self." >/dev/null
  put NC_MESSAGE_FIRST "$first"
  touch "$S/chat.done"
  echo "messages: 64 in Lab group (60 for paging), a reaction, a shared file, and one or two in each other conversation"
  ;;

env)
  state
  printf 'NEXTCLOUD_VERSION=%s\n' "$(curl -fsS "$BASE/status.php" | jq -r .versionstring)"
  printf 'TALK_VERSION=%s\n' "$(occ app:list --output=json | jq -r .enabled.spreed)"
  printf 'NC_ADMIN_USER=admin\nNC_ADMIN_PASSWORD=%s\n' "$(sed -n 's/^ADMIN_PASSWORD=//p' .env)"
  for user in alice bob carol; do
    upper=${user^^}
    pass_var=NC_${upper}_PASSWORD app_var=NC_${upper}_APP_PASSWORD
    printf 'NC_%s_USER=%s\nNC_%s_PASSWORD=%s\nNC_%s_APP_PASSWORD=%s\n' \
      "$upper" "$user" "$upper" "${!pass_var}" "$upper" "${!app_var}"
  done
  printf 'NC_ROOM_GROUP=%s\nNC_ROOM_ONE_TO_ONE=%s\nNC_ROOM_PUBLIC=%s\nNC_ROOM_NOTE=%s\n' \
    "$NC_ROOM_GROUP" "$NC_ROOM_ONE_TO_ONE" "$NC_ROOM_PUBLIC" "$NC_ROOM_NOTE"
  printf 'NC_PREVIEW_URL=%s\n' "$PREVIEW_URL"
  push_port=$(dotenv PUSH_PORT)
  [ -z "$push_port" ] || printf 'NC_PUSH_WS_URL=ws://127.0.0.1:%s/ws\n' "$push_port"
  turn_port=$(dotenv TURN_PORT) signaling_port=$(dotenv SIGNALING_PORT)
  if [ -n "$turn_port" ]; then
    printf 'NC_SIGNALING_MODE=%s\n' "$([ -n "$signaling_port" ] && echo external || echo internal)"
    printf 'NC_STUN_URL=stun:127.0.0.1:%s\n' "$turn_port"
    printf 'NC_TURN_URL_UDP=turn:127.0.0.1:%s?transport=udp\nNC_TURN_URL_TCP=turn:127.0.0.1:%s?transport=tcp\n' \
      "$turn_port" "$turn_port"
    printf 'NC_TURN_SECRET=%s\n' "$(dotenv TURN_SECRET)"
  fi
  if [ -n "$signaling_port" ]; then
    printf 'NC_SIGNALING_URL=http://127.0.0.1:%s\nNC_SIGNALING_WS_URL=ws://127.0.0.1:%s/spreed\n' \
      "$signaling_port" "$signaling_port"
    printf 'NC_SIGNALING_SECRET=%s\n' "$(dotenv SIGNALING_SECRET)"
  fi
  ;;

summary)
  state
  rooms=$(ocs alice GET "$ROOM" | jq '.ocs.data | length')
  messages=$(ocs alice GET "$CHAT/$NC_ROOM_GROUP?lookIntoFuture=0&limit=200&setReadMarker=0" |
    jq '[.ocs.data[] | select(.messageType == "comment")] | length')
  title=$(ocs alice GET "/references/resolve" -G --data-urlencode "reference=$PREVIEW_URL" |
    jq -r --arg url "$PREVIEW_URL" '.ocs.data.references[$url].openGraphObject.name // "unresolved"')
  echo "rooms(alice)=$rooms group_comments=$messages preview_title=\"$title\""
  ;;

*) echo "usage: $0 prepare|ready|configure|calls|calls-ready|push|push-ready|seed|env|summary" >&2; exit 2 ;;
esac
