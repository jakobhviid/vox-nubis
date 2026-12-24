#!/bin/sh
# As root in the VM: the lab Nextcloud's ports on this VM's loopback, so a client here reaches it at the addresses it
# names for itself (http://127.0.0.1:8280, Client Push at ws://127.0.0.1:8282/ws), as a client on the lab host does
# through tunnel.sh. Signed in at http://127.0.0.1:8280 rather than http://ind-vox-nc-1.incus:8280, Vox Nubis then uses
# Client Push; by the instance's name it polls, as the server's WebSocket is on a loopback address (the
# lab-nextcloud-server skill, Traps). Needs socat (dnf -y install socat).
#
#   forward.sh start [HOST] [PORT...]   default ind-vox-nc-1.incus 8280 8282; for the HPB server
#                                       ind-vox-nc-hpb-1.incus 8290 8291 8292
#   forward.sh stop                     stops the forwards this script started
set -eu
pids=/run/lab-forward.pids
case ${1:-} in
start)
  host=${2:-ind-vox-nc-1.incus}
  [ $# -ge 2 ] && shift 2 || set --
  [ $# -gt 0 ] || set -- 8280 8282
  for port in "$@"; do
    socat TCP-LISTEN:"$port",bind=127.0.0.1,fork,reuseaddr TCP:"$host":"$port" </dev/null >/dev/null 2>&1 &
    echo $! >>"$pids"
    echo "127.0.0.1:$port -> $host:$port"
  done
  ;;
stop)
  [ -f "$pids" ] || exit 0
  while read -r pid; do kill "$pid" 2>/dev/null || true; done <"$pids"
  rm -f "$pids"
  ;;
*)
  echo "usage: $0 start [HOST] [PORT...] | stop" >&2
  exit 2
  ;;
esac
