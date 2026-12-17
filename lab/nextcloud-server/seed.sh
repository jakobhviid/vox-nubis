#!/usr/bin/env bash
# Seed the server up.sh built: alice, bob and carol with app passwords, four conversations made through Talk's API,
# and messages, a mention, a reply, a reaction and a shared file in "Lab group". Writes .env.local, then takes the
# warm snapshot that up.sh restores from then on.
#
#   lab/nextcloud-server/seed.sh
#
# Env: NC_INSTANCE (default ind-vox-nc-1), NC_PORT (the tunnel's port, default 8280), EREBUS_DIR.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
NAME=${NC_INSTANCE:-ind-vox-nc-1}
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
export T0

[ "$(state "$P" "$NAME")" = RUNNING ] || die "$NAME is not running; run up.sh first"
. "$HERE/../warm.sh"
ENV_FILE=$HERE/.env.local
[ "$NAME" = ind-vox-nc-1 ] || ENV_FILE=$HERE/.env.$NAME.local
if has_fresh "$NAME" && [ -f "$ENV_FILE" ]; then
  step "$NAME is seeded already: up.sh restored its snapshot"
  exit 0
fi
in_ct() { inc exec --project "$P" "$NAME" -- "$@" </dev/null; }

inc file push --project "$P" "$HERE/seed-container.sh" "$NAME/opt/nc/seed-container.sh" </dev/null
step "seed: users, conversations, messages"
in_ct bash /opt/nc/seed-container.sh seed

step "write $(basename "$ENV_FILE")"
umask 077
{
  echo "NEXTCLOUD_URL=http://127.0.0.1:${NC_PORT:-8280}"
  in_ct bash /opt/nc/seed-container.sh env
} > "$ENV_FILE.tmp"
mv "$ENV_FILE.tmp" "$ENV_FILE"
step "$(in_ct bash /opt/nc/seed-container.sh summary)"

# Warm: the seeded server as a snapshot, taken stopped so Postgres is consistent, which up.sh restores before each check.
step "taking its seeded snapshot"
snapshot_fresh "$NAME"
wait_for "$P" "$NAME" "Nextcloud status.php" bash /opt/nc/seed-container.sh ready
"$HERE/tunnel.sh" open
