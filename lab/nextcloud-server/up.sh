#!/usr/bin/env bash
# Create a disposable Nextcloud with Talk on Erebus (project `lab`): a Debian 13 system container with Docker nested,
# Nextcloud, Postgres, Redis and cron in Docker, a static page with OpenGraph tags for link previews, Client Push
# (notify_push and its push server), and for calls coturn (STUN and TURN) and the browser peer's image; with --hpb
# also the High Performance Backend (the signaling server, Janus and NATS), configured in Talk.
#
#   lab/nextcloud-server/up.sh                  warm: restore the seeded snapshot; otherwise build it
#   lab/nextcloud-server/up.sh --fresh          build it again, even when it is warm
#   lab/nextcloud-server/up.sh --hpb [--fresh]  the same for ind-vox-nc-hpb-1, the server with the HPB
#
# The instance is on NAT (incusbr0), which this host does not route to, so up.sh also opens tunnel.sh's tunnel:
# 127.0.0.1:$NC_PORT here reaches Nextcloud on the same port in the instance, and likewise coturn's port (TCP), the
# push server's and the signaling server's (instance.sh has the ports). Other lab instances reach them at
# <instance>.incus:<port>.
#
# Warm: once seed.sh has run, it takes a snapshot of the seeded server, and later starts restore it (the credentials
# in the env file stay valid). A snapshot taken before the calls layer or the Client Push layer (CALLS_VERSION and
# PUSH_VERSION in seed-container.sh) gets it on the next up.sh, which then takes the snapshot again; the seed and its
# credentials stay as they were.
#
# Env overrides:
#   NEXTCLOUD_VERSION  tag of the official nextcloud Docker image   (default: 35, the stable major in December 2026)
#   NC_INSTANCE, NC_PORT, NC_TURN_PORT, NC_SIGNALING_PORT, NC_PUSH_PORT  the instance and its ports (instance.sh)
#   EREBUS_DIR         path of the erebus repo                      (default: erebus next to this repository)
#
# Afterwards: seed.sh (users, conversations, messages; writes the env file), down.sh (delete it).
set -euo pipefail

EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
NEXTCLOUD_VERSION=${NEXTCLOUD_VERSION:-35}
IMAGE=images:debian/13
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"   # inc, step, die, wait_for, state
export T0

HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/../warm.sh"
. "$HERE/instance.sh"
lab_instance "$@"
build=false
for argument in "${ARGS[@]}"; do
  case $argument in
    --fresh) build=true ;;
    *) die "usage: $0 [--hpb] [--fresh]" ;;
  esac
done
export NC_INSTANCE=$NAME NC_PORT
ready() { wait_for "$P" "$NAME" "Nextcloud status.php" bash /opt/nc/seed-container.sh ready; }
calls_ready() { wait_for "$P" "$NAME" "coturn${SIGNALING:+ and the signaling server}" bash /opt/nc/seed-container.sh calls-ready; }
SIGNALING=; $HPB && SIGNALING=$SIGNALING_PORT
# The calls layer: coturn, the HPB with --hpb, the browser peer's image, and Talk configured for them.
calls() {
  push_stack
  inc exec --project "$P" "$NAME" --env HPB="$HPB" --env TURN_PORT="$TURN_PORT" --env SIGNALING_PORT="$SIGNALING_PORT" \
    -- bash /opt/nc/seed-container.sh calls </dev/null
  calls_ready
}
push_ready() { wait_for "$P" "$NAME" "Client Push" bash /opt/nc/seed-container.sh push-ready; }
# Client Push: the notify_push app and its push server, set up in Nextcloud.
push() {
  push_stack
  inc exec --project "$P" "$NAME" --env PUSH_PORT="$PUSH_PORT" --env PUSH_HOST="$NAME.incus" -- \
    bash /opt/nc/seed-container.sh push </dev/null
  push_ready
}
# have_version LAYER, want_version LAYER: the version of a layer (calls, push) the instance has, and the one
# seed-container.sh brings.
have_version() { in_ct cat "/opt/nc/seed/$1.version" 2>/dev/null || true; }
want_version() { sed -n "s/^${1^^}_VERSION=//p" "$HERE/seed-container.sh"; }

sweep_expired
if ! $build && has_fresh "$NAME" && [ -f "$ENV_FILE" ]; then
  step "restoring $NAME to its seeded snapshot"
  restore_fresh "$NAME"
  ready
  stale=
  for layer in calls push; do
    [ "$(have_version "$layer")" = "$(want_version "$layer")" ] || stale="$stale $layer"
  done
  if [ -n "$stale" ]; then
    # Built before these layers: add them to the seeded server, keep the instance's own ports, then snapshot again.
    # The tunnel stays closed meanwhile, so no test on this host writes into the snapshot.
    "$HERE/tunnel.sh" close
    instance_ports
    TURN_PORT=${TURN_PORT:-$((3478 + NC_PORT - 8280))}
    PUSH_PORT=${PUSH_PORT:-${NC_PUSH_PORT:-$((NC_PORT + 2))}}
    for layer in $stale; do
      step "adding $layer layer $(want_version "$layer") to $NAME (it has '$(have_version "$layer")')"
      "$layer"
    done
    write_env
    step "taking its seeded snapshot again"
    snapshot_fresh "$NAME"
    ready
  fi
  push_ready
  calls_ready
  "$HERE/tunnel.sh" open
  step "ready: $NAME, seeded as before (seed.sh has nothing to do)"
  exit 0
fi
if [ -n "$(state "$P" "$NAME")" ]; then
  step "deleting $NAME to build it again"
  inc delete --project "$P" -f "$NAME" </dev/null
fi
# A server built anew has credentials of its own: the old ones go, so seed.sh runs.
rm -f "$ENV_FILE"

step "launch $NAME ($IMAGE, NAT, nextcloud:$NEXTCLOUD_VERSION)"
# Not --ephemeral: Erebus reboots itself for OS updates, which would delete an ephemeral instance. user.expires lets a
# later session delete it once it is forgotten (lab/warm.sh).
inc launch "$IMAGE" "$NAME" --project "$P" -c user.expires="$(expires_at)" \
  -c security.nesting=true -c limits.cpu=4 -c limits.memory=6GiB -d root,size=20GiB </dev/null
wait_for "$P" "$NAME" "network" getent hosts download.docker.com

step "install Docker Engine (docker.com apt repo) and compose plugin"
inc exec --project "$P" "$NAME" -- bash -euo pipefail -c '
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq ca-certificates curl jq socat >/dev/null
  install -m 0755 -d /etc/apt/keyrings
  curl -fsSL https://download.docker.com/linux/debian/gpg -o /etc/apt/keyrings/docker.asc
  . /etc/os-release
  echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian $VERSION_CODENAME stable" \
    > /etc/apt/sources.list.d/docker.list
  apt-get update -qq
  apt-get install -y -qq docker-ce docker-ce-cli containerd.io docker-compose-plugin >/dev/null
' </dev/null
wait_for "$P" "$NAME" "docker daemon" docker info
in_ct docker info --format 'docker {{.ServerVersion}}, storage driver {{.Driver}}'

step "push the stack and prepare it"
push_stack
inc exec --project "$P" "$NAME" --env NEXTCLOUD_VERSION="$NEXTCLOUD_VERSION" --env NC_PORT="$NC_PORT" -- \
  bash /opt/nc/seed-container.sh prepare </dev/null

step "pull images"
inc exec --project "$P" "$NAME" --cwd /opt/nc -- docker compose --progress quiet pull </dev/null
step "start the stack (Nextcloud installs itself on its first start)"
inc exec --project "$P" "$NAME" --cwd /opt/nc -- docker compose --progress quiet up -d </dev/null
ready
step "Nextcloud is installed"

IP=$(inc list --project "$P" "^$NAME\$" -f json </dev/null |
     jq -r '.[0].state.network.eth0.addresses[] | select(.family=="inet") | .address' | head -1)
step "configure: trusted domains, local remote servers, cron, Talk"
inc exec --project "$P" "$NAME" --env NC_TRUSTED="$NAME.incus $IP" \
  --env NC_CLI_URL="http://127.0.0.1:$NC_PORT" -- bash /opt/nc/seed-container.sh configure </dev/null
step "calls: coturn${SIGNALING:+, the HPB (signaling server, Janus, NATS)}, the browser peer's image"
calls
step "Client Push: notify_push and its push server on $PUSH_PORT"
push

"$HERE/tunnel.sh" open
step "ready: $NAME (http://$NAME.incus:$NC_PORT from other lab instances); next: seed.sh"
