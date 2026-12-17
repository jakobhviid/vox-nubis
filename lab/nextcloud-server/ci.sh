#!/usr/bin/env bash
# The lab's Nextcloud in this machine's own Docker, seeded as the lab server is, for CI. The contract tests then run
# against http://127.0.0.1:8280 with the throwaway credentials this writes to lab/nextcloud-server/.env.local.
#
#   lab/nextcloud-server/ci.sh 35        (any tag of the official nextcloud image)
#
# Needs Docker with compose, curl and jq: a GitHub-hosted Ubuntu runner has them. Not for a workstation: it starts
# containers that publish port 8280 and leaves them running.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
VERSION=${1:?usage: $0 <nextcloud image tag, such as 35>}
export NC_DIR=${NC_DIR:-${RUNNER_TEMP:-/tmp}/nc}
step() { printf '%7ss  %s\n' "$SECONDS" "$*"; }
# wait_until SECONDS COMMAND...: poll every 2 s, fail after the deadline.
wait_until() {
  local deadline=$(( SECONDS + $1 )); shift
  until "$@" >/dev/null 2>&1; do
    [ "$SECONDS" -lt "$deadline" ] || { echo "timed out waiting for: $*" >&2; return 1; }
    sleep 2
  done
}
container() { bash "$NC_DIR/seed-container.sh" "$@"; }

step "nextcloud:$VERSION in $NC_DIR"
mkdir -p "$NC_DIR"
cp "$HERE/docker-compose.yml" "$HERE/seed-container.sh" "$NC_DIR/"
NEXTCLOUD_VERSION=$VERSION container prepare
(cd "$NC_DIR" && docker compose --progress quiet up -d)
wait_until 600 container ready
step "configure"
NC_CLI_URL=http://127.0.0.1:8280 container configure
step "seed"
container seed
umask 077
{
  echo "NEXTCLOUD_URL=http://127.0.0.1:8280"
  container env
} > "$HERE/.env.local"
step "$(container summary)"
