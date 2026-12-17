#!/usr/bin/env bash
# The tunnel from this host to the lab's Nextcloud, which is on NAT (incusbr0) and which nothing outside Erebus reaches
# otherwise (the lab project forbids proxy devices): this host's 127.0.0.1:$NC_PORT, through incus exec, socat on both
# ends, to port 8280 in the instance. It outlives this shell, and restores of the instance; up.sh opens it.
#
#   lab/nextcloud-server/tunnel.sh open      open it (if it is not open), then check status.php through it
#   lab/nextcloud-server/tunnel.sh check     status.php through it
#   lab/nextcloud-server/tunnel.sh status
#   lab/nextcloud-server/tunnel.sh close
#
# Env: NC_INSTANCE (default ind-vox-nc-1), NC_PORT (default 8280; another instance needs another port), EREBUS_DIR.
set -euo pipefail

EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
NAME=${NC_INSTANCE:-ind-vox-nc-1}
PORT=${NC_PORT:-8280}
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
RUN=${XDG_RUNTIME_DIR:-/tmp/vox-lab-$(id -u)}/vox-lab-tunnel/$NAME
mkdir -p "$RUN" && chmod 700 "$RUN"

is_open() { [ -f "$RUN/pid" ] && kill -0 "$(cat "$RUN/pid")" 2>/dev/null; }
ping_here() {
  curl -fsS --max-time 10 "http://127.0.0.1:$PORT/status.php" 2>/dev/null | grep -q '"installed":true'
}
# until_ok SECONDS COMMAND...: poll every 2 s.
until_ok() {
  local deadline=$(( SECONDS + $1 )); shift
  until "$@"; do [ "$SECONDS" -lt "$deadline" ] || return 1; sleep 2; done
}

case ${1:-status} in
open)
  [ "$(state "$P" "$NAME")" = RUNNING ] || die "$NAME is not running"
  if ! is_open; then
    if ss -ltn "sport = :$PORT" | grep -q LISTEN; then die "127.0.0.1:$PORT is taken by another process; set NC_PORT"; fi
    # One incus exec per connection (about 0.1 s each), so a client's few kept-alive connections cost little.
    setsid socat "TCP-LISTEN:$PORT,bind=127.0.0.1,reuseaddr,fork" \
      "EXEC:$EREBUS_DIR/bin/incus exec --project $P $NAME -- socat STDIO TCP\\:127.0.0.1\\:8280" \
      </dev/null >"$RUN/log" 2>&1 &
    echo $! > "$RUN/pid"
  fi
  until_ok 30 ping_here || die "no answer through 127.0.0.1:$PORT ($RUN/log)"
  step "this host: http://127.0.0.1:$PORT reaches $NAME"
  ;;
check)
  ping_here && step "this host: status.php through 127.0.0.1:$PORT" || die "no answer through 127.0.0.1:$PORT"
  ;;
status)
  if is_open; then echo "open (pid $(cat "$RUN/pid"), http://127.0.0.1:$PORT)"; else echo "closed"; fi
  ;;
close)
  if is_open; then
    kill -- "-$(cat "$RUN/pid")" 2>/dev/null || kill "$(cat "$RUN/pid")" 2>/dev/null || true
    step "closed the tunnel to $NAME"
  fi
  rm -f "$RUN/pid"
  ;;
*) die "usage: $0 open | check | status | close" ;;
esac
