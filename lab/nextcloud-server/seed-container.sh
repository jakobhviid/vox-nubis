#!/usr/bin/env bash
# Runs where the Docker stack runs: inside the lab instance (up.sh and seed.sh push and call it) or on a CI runner
# (ci.sh). One phase at a time:
#   prepare     .env (the image tag, random database and admin passwords) and the link-preview page
#   ready       exit 0 once Nextcloud is installed and answers (polled by wait_for)
#   configure   trusted domains, local remote servers allowed, cron, Talk
#   seed        alice, bob and carol with app passwords; four conversations; messages, a mention, a reply, a
#               reaction and a shared file in "Lab group"
#   env         print the .env.local lines, all but NEXTCLOUD_URL
#   summary     one-line verdict, the reference API included
#
# Env: NC_DIR (default /opt/nc, where docker-compose.yml is), NEXTCLOUD_VERSION (prepare), NC_TRUSTED (configure:
# more trusted domains, space separated), NC_CLI_URL (configure: overwrite.cli.url). State, throwaway credentials
# only, is kept in $NC_DIR/seed.
set -euo pipefail

DIR=${NC_DIR:-/opt/nc}
S=$DIR/seed
BASE=http://127.0.0.1:8280
PREVIEW_URL=http://preview.vox-lab.test/
cd "$DIR"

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
    printf 'NEXTCLOUD_VERSION=%s\nDB_PASSWORD=%s\nADMIN_PASSWORD=%s\n' \
      "${NEXTCLOUD_VERSION:?}" "$(random)" "$(random)" > .env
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

*) echo "usage: $0 prepare|ready|configure|seed|env|summary" >&2; exit 2 ;;
esac
