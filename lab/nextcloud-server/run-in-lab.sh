#!/usr/bin/env bash
# Run a binary built here inside the lab instance, next to the servers, with the instance's env file in its
# environment: for a call test that should not go through the tunnel. It runs on the instance's network, where the
# env file's addresses (127.0.0.1:<port>) are the same services they are here, and UDP to coturn, Janus and the
# browser peers works.
#
#   lab/nextcloud-server/run-in-lab.sh [--hpb] [--host] <binary> [args...]
#
# By default it runs in a fedora:44 container (the userland it was built in, so its glibc matches), with libvpx and
# GStreamer's plugins for video added for a call binary (VP8 and VP9 from libvpx, AV1 from libaom and dav1d, H.264
# from OpenH264; the image vox-lab-run-gst, built in the instance on first use); --host runs it in the instance's
# Debian 13 directly (a static or musl binary). RUST_LOG, RUST_BACKTRACE, the peer example's VOX_SERVER, VOX_USER and
# VOX_APP_PASSWORD, and VOX_NUBIS_CODECS and VOX_NUBIS_VIDEO pass through. Its exit code is the script's. Env: NC_INSTANCE (instance.sh), EREBUS_DIR.
set -euo pipefail

EREBUS_DIR=${EREBUS_DIR:-$(cd "$(dirname "$0")/../../.." && pwd)/erebus}
P=lab
# shellcheck source=/dev/null
. "$EREBUS_DIR/lib/erebus.sh"
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/instance.sh"
lab_instance "$@"
set -- "${ARGS[@]}"
host=false
if [ "${1:-}" = --host ]; then host=true; shift; fi
[ $# -ge 1 ] && [ -f "$1" ] || die "usage: $0 [--hpb] [--host] <binary> [args...]"
binary=$1; shift
[ -f "$ENV_FILE" ] || die "no $(basename "$ENV_FILE"): run up.sh and seed.sh"
[ "$(state "$P" "$NAME")" = RUNNING ] || die "$NAME is not running; run up.sh first"

name=$(basename "$binary")
# A directory of its own per run, so two can run side by side (two peers in one call).
dir=/opt/nc/run/$$-$RANDOM
in_ct sh -c "mkdir -p -m 700 /opt/nc/run && rm -rf $dir && mkdir -m 700 $dir"
trap 'in_ct rm -rf "$dir" 2>/dev/null || true' EXIT
inc file push --project "$P" --mode 0755 "$binary" "$NAME$dir/$name" </dev/null
inc file push --project "$P" --mode 0600 "$ENV_FILE" "$NAME$dir/lab.env" </dev/null
passed=()
for variable in RUST_LOG RUST_BACKTRACE VOX_SERVER VOX_USER VOX_APP_PASSWORD VOX_NUBIS_CODECS VOX_NUBIS_VIDEO; do
  [ -z "${!variable:-}" ] || passed+=(-e "$variable=${!variable}")
done

if $host; then
  inc exec --project "$P" "$NAME" "${passed[@]/#-e/--env}" -- \
    bash -c 'dir=$1; shift; set -a; . "$dir/lab.env"; set +a; cd "$dir" && exec "./$0" "$@"' "$name" "$dir" "$@" </dev/null
else
  in_ct sh -c 'docker image inspect vox-lab-run-gst >/dev/null 2>&1 ||
    printf "FROM fedora:44\nRUN dnf -y -q install libvpx gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free gstreamer1-plugin-dav1d gstreamer1-plugin-openh264 && dnf clean all\n" |
      docker build -q -t vox-lab-run-gst - >/dev/null'
  inc exec --project "$P" "$NAME" -- docker run --rm --network host --env-file "$dir/lab.env" "${passed[@]}" \
    -v "$dir:/opt/run:ro" -w /opt/run vox-lab-run-gst "/opt/run/$name" "$@" </dev/null
fi
