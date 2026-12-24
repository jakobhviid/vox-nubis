#!/bin/bash
# In-VM, as root: synthesize input in the headless shell through Clutter virtual
# devices created by org.gnome.Shell.Eval (needs --unsafe-mode).
#
#   input.sh click <x> <y>       left click at screen coordinates
#   input.sh rclick <x> <y>      right click there
#   input.sh move <x> <y>        the pointer moved there, no click (hover)
#   input.sh drag <x> <y> <x2> <y2>   press at x y, move to x2 y2 in steps, release
#   input.sh repeat <keysym-name> <count> <ms>   one key pressed and released <count> times, <ms> apart (a held key)
#   input.sh type <text>         type ASCII text (letters, digits, space, . _ - @ : /)
#   input.sh key <keysym-name>   one key, e.g. Return, Escape, BackSpace
#   input.sh down <keysym-name>  a key pressed and held (push to talk), until
#   input.sh up <keysym-name>    it is let go
#   input.sh combo <modifier> <keysym-name>   a key with a modifier held, e.g. combo Control_L v
#   input.sh scroll <x> <y> <steps> <dy> <ms>   a touchpad scroll, as below
#   input.sh swipe <x> <y> <steps> <dx> <ms>    the same sideways (negative dx moves the content right)
#   input.sh wheel <x> <y> up|down <count>      a mouse wheel's clicks there (with down Control_L first: Ctrl+wheel)
#   input.sh pinch <x> <y> <from> <to> <steps>  two fingers on a touchscreen about x y, <from> to <to> pixels apart
#   input.sh touchdrag <x> <y> <x2> <y2> <steps> one finger on a touchscreen, from x y to x2 y2
#
# What made it work on GNOME 50 (each found the hard way):
#  - the Eval scope has no Clutter global: use imports.gi
#  - timestamps: Clutter.CURRENT_TIME; made-up monotonic times dropped the clicks
#  - one Eval per event, with the devices kept on the shell's global object
#  - GNOME 51 has no Clutter.get_default_backend: the stage's context gives the backend
set -euo pipefail
ev() {
  local out
  out=$(/usr/local/bin/in-session gdbus call --session --dest org.gnome.Shell \
    --object-path /org/gnome/Shell --method org.gnome.Shell.Eval \
    "const {Clutter} = imports.gi;
     const seat = (Clutter.get_default_backend?.() ?? global.stage.context.get_backend()).get_default_seat();
     global._labPointer ??= seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
     global._labKeyboard ??= seat.create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
     $1; true")
  case "$out" in "(true, "*) ;; *) echo "$out" >&2; exit 1 ;; esac
}
key() {
  ev "global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$1, Clutter.KeyState.PRESSED)"
  ev "global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$1, Clutter.KeyState.RELEASED)"
}
case ${1:?click|type|key} in
combo)
  ev "global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$2, Clutter.KeyState.PRESSED)"
  key "$3"
  ev "global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$2, Clutter.KeyState.RELEASED)"
  ;;
click)
  ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)"
  ev "global._labPointer.notify_button(Clutter.CURRENT_TIME, Clutter.BUTTON_PRIMARY, Clutter.ButtonState.PRESSED)"
  ev "global._labPointer.notify_button(Clutter.CURRENT_TIME, Clutter.BUTTON_PRIMARY, Clutter.ButtonState.RELEASED)"
  ;;
move) ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)" ;;
drag)
  ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)"
  ev "global._labPointer.notify_button(Clutter.CURRENT_TIME, Clutter.BUTTON_PRIMARY, Clutter.ButtonState.PRESSED)"
  for step in 1 2 3 4 5 6 7 8 9 10; do
    ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2 + ($4 - $2) * $step / 10, $3 + ($5 - $3) * $step / 10)"
    sleep 0.05
  done
  sleep 0.3
  ev "global._labPointer.notify_button(Clutter.CURRENT_TIME, Clutter.BUTTON_PRIMARY, Clutter.ButtonState.RELEASED)"
  ;;
repeat)
  ev "const GLib = imports.gi.GLib; let left = $3;
      GLib.timeout_add(GLib.PRIORITY_DEFAULT, $4, () => {
        global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$2, Clutter.KeyState.PRESSED);
        global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$2, Clutter.KeyState.RELEASED);
        return --left > 0; })"
  ;;
rclick)
  ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)"
  ev "global._labPointer.notify_button(Clutter.CURRENT_TIME, Clutter.BUTTON_SECONDARY, Clutter.ButtonState.PRESSED)"
  ev "global._labPointer.notify_button(Clutter.CURRENT_TIME, Clutter.BUTTON_SECONDARY, Clutter.ButtonState.RELEASED)"
  ;;
type)
  printf '%s' "$2" | sed 's/./&\n/g' | while IFS= read -r c; do
    case "$c" in
      ' ') key space ;; .) key period ;; _) key underscore ;; -) key minus ;;
      @) key at ;; :) key colon ;; /) key slash ;; +) key plus ;; '(') key parenleft ;; ')') key parenright ;;
      [A-Za-z0-9]) key "$c" ;;
      *) echo "input.sh: cannot type '$c'" >&2; exit 1 ;;
    esac
  done
  ;;
key) key "$2" ;;
down) ev "global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$2, Clutter.KeyState.PRESSED)" ;;
up) ev "global._labKeyboard.notify_keyval(Clutter.CURRENT_TIME, Clutter.KEY_$2, Clutter.KeyState.RELEASED)" ;;
# A touchpad's two-finger scroll: <steps> events of <dy> pixels each, <ms> apart, at x y (negative dy scrolls up),
# then the end of the gesture (which starts GTK's kinetic scrolling). Run in the shell, so the timing is its own.
scroll)
  ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)"
  ev "const GLib = imports.gi.GLib; let left = $4;
      GLib.timeout_add(GLib.PRIORITY_DEFAULT, $6, () => {
        if (left-- > 0) { global._labPointer.notify_scroll_continuous(Clutter.CURRENT_TIME, 0, $5, Clutter.ScrollSource.FINGER, Clutter.ScrollFinishFlags.NONE); return true; }
        global._labPointer.notify_scroll_continuous(Clutter.CURRENT_TIME, 0, 0, Clutter.ScrollSource.FINGER, Clutter.ScrollFinishFlags.VERTICAL);
        return false; })"
  ;;
swipe)
  ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)"
  ev "const GLib = imports.gi.GLib; let left = $4;
      GLib.timeout_add(GLib.PRIORITY_DEFAULT, $6, () => {
        if (left-- > 0) { global._labPointer.notify_scroll_continuous(Clutter.CURRENT_TIME, $5, 0, Clutter.ScrollSource.FINGER, Clutter.ScrollFinishFlags.NONE); return true; }
        global._labPointer.notify_scroll_continuous(Clutter.CURRENT_TIME, 0, 0, Clutter.ScrollSource.FINGER, Clutter.ScrollFinishFlags.HORIZONTAL);
        return false; })"
  ;;
wheel)
  ev "global._labPointer.notify_absolute_motion(Clutter.CURRENT_TIME, $2, $3)"
  direction=UP; [ "$4" = down ] && direction=DOWN
  for _ in $(seq "$5"); do
    ev "global._labPointer.notify_discrete_scroll(Clutter.CURRENT_TIME, Clutter.ScrollDirection.$direction, Clutter.ScrollSource.WHEEL)"
    sleep 0.1
  done
  ;;
# Two touch points moving apart (or together) along the horizontal through x y, run in the shell for its timing.
pinch)
  ev "global._labTouch ??= seat.create_virtual_device(Clutter.InputDeviceType.TOUCHSCREEN_DEVICE);
      const GLib = imports.gi.GLib; const steps = $6; let step = 0;
      const at = (gap) => [[$2 - gap / 2, $3], [$2 + gap / 2, $3]];
      at($4).forEach(([x, y], slot) => global._labTouch.notify_touch_down(Clutter.CURRENT_TIME, slot, x, y));
      GLib.timeout_add(GLib.PRIORITY_DEFAULT, 30, () => {
        step++;
        at($4 + ($5 - $4) * step / steps).forEach(([x, y], slot) => global._labTouch.notify_touch_motion(Clutter.CURRENT_TIME, slot, x, y));
        if (step < steps) return true;
        [0, 1].forEach((slot) => global._labTouch.notify_touch_up(Clutter.CURRENT_TIME, slot));
        return false; })"
  ;;
touchdrag)
  ev "global._labTouch ??= seat.create_virtual_device(Clutter.InputDeviceType.TOUCHSCREEN_DEVICE);
      const GLib = imports.gi.GLib; const steps = $6; let step = 0;
      global._labTouch.notify_touch_down(Clutter.CURRENT_TIME, 0, $2, $3);
      GLib.timeout_add(GLib.PRIORITY_DEFAULT, 30, () => {
        step++;
        global._labTouch.notify_touch_motion(Clutter.CURRENT_TIME, 0, $2 + ($4 - $2) * step / steps, $3 + ($5 - $3) * step / steps);
        if (step < steps) return true;
        global._labTouch.notify_touch_up(Clutter.CURRENT_TIME, 0);
        return false; })"
  ;;
esac
