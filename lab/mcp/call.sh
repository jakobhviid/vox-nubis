#!/usr/bin/env bash
# Call Vox Nubis's MCP server in a lab VM, as an AI agent would (SPEC.md, "Vox Nubis for AI agents"; AGENTS.md,
# "Checking the apps through MCP"): lab/mcp/mcp.py, copied in and run there against the app's `--mcp` bridge.
#
#   lab/mcp/call.sh gnome [OPTIONS] COMMAND [JSON]   in the GNOME VM's session, through /opt/vox-nubis/vox-nubis
#   lab/mcp/call.sh mac [OPTIONS] COMMAND [JSON]     on the macOS test VM, through /Applications/Vox Nubis Dev.app
#
# COMMAND is discover, tools or a tool's name, several joined by `+` over one connection; OPTIONS are mcp.py's
# (--legacy, --client NAME). A picture a call answers is fetched to $MCP_SHOTS (default ~/.cache/vox-mcp) and its path
# printed. The exit status is mcp.py's: 1 when the server refused or failed a call.
#
# Env: GNOME_VM (lab/gnome-vm/common.sh), MAC_VM_APP (default "Vox Nubis Dev"), and the env files the VM scripts read.
# The app should already run with AI agents on: on GNOME the bridge would start it inside this command's `incus exec`,
# which ends with it; on the Mac, `vm.sh start -- -aiAgents YES`.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
target=${1:?usage: lab/mcp/call.sh gnome|mac [OPTIONS] COMMAND [JSON]}
shift
shots=${MCP_SHOTS:-$HOME/.cache/vox-mcp}
mkdir -p "$shots"
status=0
case $target in
  gnome)
    # shellcheck source=/dev/null
    . "$here/../gnome-vm/common.sh"
    inc file push --project "$P" "$here/mcp.py" "$VM/tmp/vox-mcp.py" --mode 0644 </dev/null
    output=$(vm /usr/local/bin/in-session timeout 120 python3 -I /tmp/vox-mcp.py --binary /opt/vox-nubis/vox-nubis \
      --out /tmp "$@") || status=$?
    while IFS= read -r line; do
      if [[ $line == image\ /tmp/* ]]; then
        remote=${line#image }
        inc file pull --project "$P" "$VM$remote" "$shots/${remote##*/}" </dev/null
        vm rm -f "$remote"
        printf 'image %s\n' "$shots/${remote##*/}"
      else
        printf '%s\n' "$line"
      fi
    done <<<"$output" ;;
  mac)
    vm="$here/../mac-vm/vm.sh"
    app="/Applications/${MAC_VM_APP:-Vox Nubis Dev}.app"
    script=$(base64 <"$here/mcp.py" | tr -d '\n')
    words=$(printf '%q ' --binary "$app" --out /tmp "$@")
    # macOS has no timeout(1): perl's alarm stops a call that hangs.
    output=$("$vm" sh "echo $script | base64 -D >/tmp/vox-mcp.py && perl -e 'alarm shift; exec @ARGV' 120 python3 -I /tmp/vox-mcp.py $words") || status=$?
    while IFS= read -r line; do
      if [[ $line == image\ /tmp/* ]]; then
        remote=${line#image }
        "$vm" sh "base64 -i $(printf '%q' "$remote") && rm -f $(printf '%q' "$remote")" | base64 -d >"$shots/${remote##*/}"
        printf 'image %s\n' "$shots/${remote##*/}"
      else
        printf '%s\n' "$line"
      fi
    done <<<"$output" ;;
  *) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 2 ;;
esac
exit "$status"
