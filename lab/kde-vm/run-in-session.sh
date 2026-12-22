#!/usr/bin/env bash
# Run a command as tester inside the headless Plasma session (session bus, XDG_RUNTIME_DIR and WAYLAND_DISPLAY set).
# Arguments pass through unchanged; use single quotes for ~ or $HOME so they expand inside the VM. Homebrew is on the
# PATH of an interactive shell, as in Konsole: `bash -ic 'brew ...'`.
#
#   lab/kde-vm/run-in-session.sh -d /home/linuxbrew/.linuxbrew/bin/vox-nubis   # a GUI app, detached
#   lab/kde-vm/run-in-session.sh input.py click 1300 870                        # a click on the screen
#   lab/kde-vm/run-in-session.sh act.py tree vox-nubis                           # what shows, by name
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/common.sh"
[ $# -gt 0 ] || die "usage: $0 [-d] <command …>"
vm /usr/local/bin/in-session "$@"
