#!/bin/sh
# Draws the Mac design's mockups (docs/mac-design/*.png) from these HTML pages with a headless Chromium.
# CHROME names the headless shell; the emoji font is Noto Color Emoji, copied to /tmp/voxmock-fonts/ first
# (EMOJI_FONT, else found in a GNOME runtime). Inter must be installed. Run from anywhere.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$(dirname "$here")
chrome=${CHROME:-$HOME/.cache/ms-playwright/chromium_headless_shell-1255/chrome-headless-shell-linux64/chrome-headless-shell}
mkdir -p /tmp/voxmock-fonts
if [ ! -f /tmp/voxmock-fonts/NotoColorEmoji.ttf ]; then
  font=${EMOJI_FONT:-$(find "$HOME/.cache" "$HOME/.local/share/flatpak" /var/lib/flatpak -name NotoColorEmoji.ttf 2>/dev/null | head -1)}
  cp "$font" /tmp/voxmock-fonts/NotoColorEmoji.ttf
fi

shot() { # page?query width height name [scale]
  "$chrome" --no-sandbox --hide-scrollbars --force-device-scale-factor="${5:-1}" --window-size="$2,$3" \
    --screenshot="$out/$4.png" "file://$here/$1" 2>/dev/null
}
only=${1:-}
run() { [ -z "$only" ] || [ "$only" = "$4" ] && shot "$@" || true; }

run 'main.html' 1320 860 main-window-light
run 'main.html?dark&insp&jump&accts' 1320 860 main-window-dark
run 'message-menu.html' 940 640 message-menu
run 'settings.html?general' 680 700 settings-general
run 'settings.html?appearance' 680 610 settings-appearance
run 'settings.html?accounts' 680 550 settings-accounts
run 'settings.html?audio' 680 640 settings-audio-video
run 'menu-bar-extra.html' 900 440 menu-bar-extra
run 'call.html?grid' 1320 860 call-grid
run 'call.html?speaker' 1320 860 call-speaker
run 'incoming-call.html' 1280 260 incoming-call
