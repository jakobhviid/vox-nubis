#!/bin/sh
# Build Vox Nubis's page for the releases there are (site/build.py) into OUTPUT: Linux's files from the latest release
# that carries them, the Mac's from the newest with a disk image, and Sparkle's feed. Needs `gh` signed in; reads,
# changes nothing.
#
#   site/build-latest.sh OUTPUT
set -eu
output=$1
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh api 'repos/jakobhviid/vox-nubis/releases?per_page=30' > "$work/releases.json"
python3 -I site/build.py "$work/releases.json" "$output"
