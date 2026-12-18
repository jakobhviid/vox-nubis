#!/usr/bin/env bash
# Seed the server up.sh built: alice, bob and carol with app passwords, four conversations made through Talk's API,
# and messages, a mention, a reply, a reaction and a shared file in "Lab group". Writes the env file, then takes the
# warm snapshot that up.sh restores from then on.
#
#   lab/nextcloud-server/seed.sh [--hpb]
#
# Env: NC_INSTANCE, NC_PORT (instance.sh), EREBUS_DIR.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
export T0
. "$HERE/instance.sh"
lab_instance "$@"
[ ${#ARGS[@]} -eq 0 ] || die "usage: $0 [--hpb]"

[ "$(state "$P" "$NAME")" = RUNNING ] || die "$NAME is not running; run up.sh first"
. "$HERE/../warm.sh"
if has_fresh "$NAME" && [ -f "$ENV_FILE" ]; then
  step "$NAME is seeded already: up.sh restored its snapshot"
  exit 0
fi
instance_ports

inc file push --project "$P" "$HERE/seed-container.sh" "$NAME/opt/nc/seed-container.sh" </dev/null
step "seed: users, conversations, messages"
in_ct bash /opt/nc/seed-container.sh seed

step "$(in_ct bash /opt/nc/seed-container.sh summary)"

# Warm: the seeded server as a snapshot, taken stopped so Postgres is consistent, which up.sh restores before each check.
# The env file comes after it, so no test has the credentials before the snapshot is taken.
step "taking its seeded snapshot"
snapshot_fresh "$NAME"
wait_for "$P" "$NAME" "Nextcloud status.php" bash /opt/nc/seed-container.sh ready
wait_for "$P" "$NAME" "the calls layer" bash /opt/nc/seed-container.sh calls-ready
wait_for "$P" "$NAME" "Client Push" bash /opt/nc/seed-container.sh push-ready
write_env
NC_INSTANCE=$NAME NC_PORT=$NC_PORT "$HERE/tunnel.sh" open
