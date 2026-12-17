#!/usr/bin/env bash
# Create a disposable Nextcloud with Talk on Erebus (project `lab`): a Debian 13 system container with Docker nested,
# Nextcloud, Postgres, Redis and cron in Docker, and a static page with OpenGraph tags for link previews.
#
#   lab/nextcloud-server/up.sh            warm: restore the seeded snapshot; otherwise build it
#   lab/nextcloud-server/up.sh --fresh    build it again, even when it is warm
#
# The instance is on NAT (incusbr0), which this host does not route to, so up.sh also opens tunnel.sh's tunnel:
# http://127.0.0.1:$NC_PORT here reaches Nextcloud's port 8280 in the instance. Other lab instances reach it at
# http://<instance>.incus:8280.
#
# Warm: once seed.sh has run, it takes a snapshot of the seeded server, and later starts restore it (the credentials
# in .env.local stay valid). An instance other than ind-vox-nc-1 writes .env.<name>.local instead.
#
# Env overrides:
#   NEXTCLOUD_VERSION  tag of the official nextcloud Docker image   (default: 35, the stable major in December 2026)
#   NC_INSTANCE        Incus instance name, ind-vox-nc-*           (default: ind-vox-nc-1)
#   NC_PORT            the tunnel's port on this host               (default: 8280; another instance needs another)
#   EREBUS_DIR         path of the erebus repo                      (default: erebus next to this repository)
#
# Afterwards: seed.sh (users, conversations, messages; writes .env.local), down.sh (delete it).
set -euo pipefail

EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
NEXTCLOUD_VERSION=${NEXTCLOUD_VERSION:-35}
NAME=${NC_INSTANCE:-ind-vox-nc-1}
IMAGE=images:debian/13
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"   # inc, step, die, wait_for, state
export T0

HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/../warm.sh"
build=false
for argument in "$@"; do
  case $argument in
    --fresh) build=true ;;
    *) die "usage: $0 [--fresh]" ;;
  esac
done
case "$NAME" in ind-vox-nc-*) ;; *) die "NC_INSTANCE must be an ind-vox-nc-* name, not '$NAME'" ;; esac
ENV_FILE=$HERE/.env.local
[ "$NAME" = ind-vox-nc-1 ] || ENV_FILE=$HERE/.env.$NAME.local
in_ct() { inc exec --project "$P" "$NAME" -- "$@" </dev/null; }
ready() { wait_for "$P" "$NAME" "Nextcloud status.php" bash /opt/nc/seed-container.sh ready; }

sweep_expired
if ! $build && has_fresh "$NAME" && [ -f "$ENV_FILE" ]; then
  step "restoring $NAME to its seeded snapshot"
  restore_fresh "$NAME"
  ready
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
in_ct mkdir -p /opt/nc
inc file push --project "$P" "$HERE/docker-compose.yml" "$NAME/opt/nc/docker-compose.yml" </dev/null
inc file push --project "$P" "$HERE/seed-container.sh" "$NAME/opt/nc/seed-container.sh" </dev/null
inc exec --project "$P" "$NAME" --env NEXTCLOUD_VERSION="$NEXTCLOUD_VERSION" -- \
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
  --env NC_CLI_URL="http://127.0.0.1:${NC_PORT:-8280}" -- bash /opt/nc/seed-container.sh configure </dev/null

"$HERE/tunnel.sh" open
step "ready: $NAME (http://$NAME.incus:8280 from other lab instances); next: seed.sh"
