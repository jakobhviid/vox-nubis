#!/usr/bin/env bash
# Delete the lab's Nextcloud (NC_INSTANCE, default ind-vox-nc-1) with all its data, close its tunnel and remove its
# .env file. Touches nothing else.
#
#   lab/nextcloud-server/down.sh
set -euo pipefail
EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
NAME=${NC_INSTANCE:-ind-vox-nc-1}
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
HERE=$(cd "$(dirname "$0")" && pwd)
case "$NAME" in ind-vox-nc-*) ;; *) die "refusing to delete '$NAME': not an ind-vox-nc-* instance" ;; esac

"$HERE/tunnel.sh" close
if [ -n "$(state lab "$NAME")" ]; then
  inc delete --project lab -f "$NAME" </dev/null
  step "deleted $NAME"
else
  step "$NAME does not exist"
fi
# It points at the deleted server.
if [ "$NAME" = ind-vox-nc-1 ]; then rm -f "$HERE/.env.local"; else rm -f "$HERE/.env.$NAME.local"; fi
