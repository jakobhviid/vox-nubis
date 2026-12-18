#!/usr/bin/env bash
# Delete a lab Nextcloud (ind-vox-nc-1, or with --hpb ind-vox-nc-hpb-1, or NC_INSTANCE) with all its data, close its
# tunnel and remove its env file. Touches nothing else.
#
#   lab/nextcloud-server/down.sh [--hpb]
set -euo pipefail
EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/instance.sh"
lab_instance "$@"
[ ${#ARGS[@]} -eq 0 ] || die "usage: $0 [--hpb]"

NC_INSTANCE=$NAME "$HERE/tunnel.sh" close
if [ -n "$(state lab "$NAME")" ]; then
  inc delete --project lab -f "$NAME" </dev/null
  step "deleted $NAME"
else
  step "$NAME does not exist"
fi
# It points at the deleted server.
rm -f "$ENV_FILE"
