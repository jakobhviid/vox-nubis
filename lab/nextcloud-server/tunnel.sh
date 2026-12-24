#!/usr/bin/env bash
# The tunnel from this host to a lab Nextcloud, which is on NAT (incusbr0) and which nothing outside Erebus reaches
# otherwise (the lab project forbids proxy devices): for each of the instance's ports, this host's 127.0.0.1:<port>,
# through incus exec, socat on both ends, to 127.0.0.1:<port> in the instance. The ports are Nextcloud's, coturn's
# (TURN over TCP: UDP has no way through), the push server's (Client Push) and, with the HPB, the signaling server's,
# read from the instance (instance.sh). It outlives this shell, and restores of the instance; up.sh opens it.
#
#   lab/nextcloud-server/tunnel.sh [--hpb] open      open it (what is not open), then check status.php through it
#   lab/nextcloud-server/tunnel.sh [--hpb] check     status.php through it
#   lab/nextcloud-server/tunnel.sh [--hpb] status
#   lab/nextcloud-server/tunnel.sh [--hpb] close
#
# Env: NC_INSTANCE (instance.sh), EREBUS_DIR.
set -euo pipefail

EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/instance.sh"
lab_instance "$@"
set -- "${ARGS[@]}"
RUN=${XDG_RUNTIME_DIR:-/tmp/vox-lab-$(id -u)}/vox-lab-tunnel/$NAME
mkdir -p "$RUN" && chmod 700 "$RUN"

is_open() { [ -f "$RUN/$1.pid" ] && kill -0 "$(cat "$RUN/$1.pid")" 2>/dev/null; }
open_ports() { local file; for file in "$RUN"/*.pid; do [ -f "$file" ] && basename "$file" .pid; done; return 0; }
ping_here() {
  curl -fsS --max-time 10 "http://127.0.0.1:$NC_PORT/status.php" 2>/dev/null | grep -q '"installed":true'
}
# until_ok SECONDS COMMAND...: poll every 2 s.
until_ok() {
  local deadline=$(( SECONDS + $1 )); shift
  until "$@"; do [ "$SECONDS" -lt "$deadline" ] || return 1; sleep 2; done
}
forward() {
  local port=$1
  is_open "$port" && return 0
  if ss -ltn "sport = :$port" | grep -q LISTEN; then die "127.0.0.1:$port is taken by another process (instance.sh)"; fi
  # One incus exec per connection (about 0.1 s each), so a client's few kept-alive connections cost little.
  setsid socat "TCP-LISTEN:$port,bind=127.0.0.1,reuseaddr,fork" \
    "EXEC:$EREBUS_DIR/bin/incus exec --project $P $NAME -- socat STDIO TCP\\:127.0.0.1\\:$port" \
    </dev/null >"$RUN/$port.log" 2>&1 &
  echo $! > "$RUN/$port.pid"
}

case ${1:-status} in
open)
  [ "$(state "$P" "$NAME")" = RUNNING ] || die "$NAME is not running"
  instance_ports
  forward "$NC_PORT"
  [ -z "$TURN_PORT" ] || forward "$TURN_PORT"
  [ -z "$SIGNALING_PORT" ] || forward "$SIGNALING_PORT"
  [ -z "$PUSH_PORT" ] || forward "$PUSH_PORT"
  until_ok 30 ping_here || die "no answer through 127.0.0.1:$NC_PORT ($RUN/$NC_PORT.log)"
  step "this host: 127.0.0.1:$NC_PORT (Nextcloud)${TURN_PORT:+, :$TURN_PORT (TURN over TCP)}${SIGNALING_PORT:+, :$SIGNALING_PORT (signaling)}${PUSH_PORT:+, :$PUSH_PORT (Client Push)} reach $NAME"
  # Nextcloud names its push server by the instance's name (seed-container.sh push): this host reaches it only when
  # the name means the tunnel here.
  if [ -n "$PUSH_PORT" ] && ! getent ahostsv4 "$NAME.incus" | grep -q '^127\.0\.0\.1 '; then
    echo "warning: $NAME.incus is not 127.0.0.1 here, so clients on this host get no Client Push; add to /etc/hosts:" >&2
    echo "  127.0.0.1 $NAME.incus" >&2
  fi
  ;;
check)
  instance_ports
  ping_here && step "this host: status.php through 127.0.0.1:$NC_PORT" || die "no answer through 127.0.0.1:$NC_PORT"
  ;;
status)
  ports=
  for port in $(open_ports); do is_open "$port" && ports="$ports 127.0.0.1:$port"; done
  if [ -n "$ports" ]; then echo "open:$ports"; else echo "closed"; fi
  ;;
close)
  for port in $(open_ports); do
    if is_open "$port"; then
      kill -- "-$(cat "$RUN/$port.pid")" 2>/dev/null || kill "$(cat "$RUN/$port.pid")" 2>/dev/null || true
    fi
    rm -f "$RUN/$port.pid"
  done
  step "closed the tunnel to $NAME"
  ;;
*) die "usage: $0 [--hpb] open | check | status | close" ;;
esac
