#!/usr/bin/env python3
"""Input for the KDE VM's headless KWin, which reads no input device, through KWin's fake input protocol
(org_kde_kwin_fake_input, the one KDE Connect uses). Run in the session as tester (`in-session input.py ...`).

    input.py click X Y             a left click at X Y (screen pixels), the pointer moved there first
    input.py rclick X Y            a right click
    input.py move X Y              the pointer moved to X Y (hovers, tooltips)
    input.py drag X1 Y1 X2 Y2      press at the first place, move in steps, release at the second
    input.py scroll X Y STEPS      the wheel over X Y: STEPS down (negative: up)
    input.py key NAME...           press and release each key: a letter, a digit, or Return, Escape, Tab, BackSpace,
                                   Delete, space, Up, Down, Left, Right, Home, End, F1 to F12, Menu
    input.py combo MOD... KEY      modifiers (Control, Shift, Alt, Super) held around a key: combo Control q
    input.py type TEXT             type ASCII text, with Shift where a character needs it

Made from the protocol's XML on first use (python3-pywayland, plasma-wayland-protocols-devel and wayland-devel,
which build-image.sh adds to the image). Adapted from Immich Mount's click.py."""
import subprocess
import sys
import time
from pathlib import Path

BINDINGS = Path.home() / ".cache" / "lab-protocols"
if not (BINDINGS / "fake_input").is_dir():
    BINDINGS.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, "-m", "pywayland.scanner", "-i", "/usr/share/wayland/wayland.xml",
                    "/usr/share/plasma-wayland-protocols/fake-input.xml", "-o", str(BINDINGS)],
                   check=True, capture_output=True)
sys.path.insert(0, str(BINDINGS))
from pywayland.client import Display  # noqa: E402
from fake_input import OrgKdeKwinFakeInput  # noqa: E402

BUTTONS = {"left": 0x110, "right": 0x111}
# Linux evdev key codes.
KEYS = {"Escape": 1, "BackSpace": 14, "Tab": 15, "Return": 28, "Control": 29, "Shift": 42, "Alt": 56, "space": 57,
        "Home": 102, "Up": 103, "Left": 105, "Right": 106, "End": 107, "Down": 108, "Delete": 111, "Super": 125,
        "Menu": 127, "minus": 12, "equal": 13, "bracketleft": 26, "bracketright": 27, "semicolon": 39,
        "apostrophe": 40, "grave": 41, "backslash": 43, "comma": 51, "period": 52, "slash": 53}
for index, letter in enumerate("qwertyuiop"):
    KEYS[letter] = 16 + index
for index, letter in enumerate("asdfghjkl"):
    KEYS[letter] = 30 + index
for index, letter in enumerate("zxcvbnm"):
    KEYS[letter] = 44 + index
for index, digit in enumerate("1234567890"):
    KEYS[digit] = 2 + index
for number in range(1, 11):
    KEYS[f"F{number}"] = 58 + number
KEYS["F11"], KEYS["F12"] = 87, 88
# Characters typed with Shift, by the key under them on a US layout, and the unshifted punctuation's keys.
SHIFTED = dict(zip('!@#$%^&*()_+{}:"~|<>?', "1234567890-=[];'`\\,./"))
PLAIN = {"-": "minus", "=": "equal", "[": "bracketleft", "]": "bracketright", ";": "semicolon", "'": "apostrophe",
         "`": "grave", "\\": "backslash", ",": "comma", ".": "period", "/": "slash", " ": "space"}
NAMES = {"-": "minus", "=": "equal", "[": "bracketleft", "]": "bracketright", ";": "semicolon", "'": "apostrophe",
         "`": "grave", "\\": "backslash", ",": "comma", ".": "period", "/": "slash"}

display = Display()
display.connect()
registry = display.get_registry()
found = {}


def announced(registry, name, interface, version):
    if interface == "org_kde_kwin_fake_input":
        found["input"] = registry.bind(name, OrgKdeKwinFakeInput, min(version, 6))


registry.dispatcher["global"] = announced
display.roundtrip()
fake = found.get("input")
if fake is None:
    sys.exit("input.py: KWin offers no fake input to this program")
fake.authenticate("lab input", "input for the lab's checks")
display.roundtrip()


def sync(pause=0.03):
    display.roundtrip()
    time.sleep(pause)


def move(x, y):
    fake.pointer_motion_absolute(float(x), float(y))
    sync(0.1)


def click(x, y, button="left"):
    move(x, y)
    fake.button(BUTTONS[button], 1)
    sync(0.05)
    fake.button(BUTTONS[button], 0)
    sync()


def key(code, state):
    fake.keyboard_key(code, state)
    sync()


def tap(code, modifiers=()):
    for modifier in modifiers:
        key(modifier, 1)
    key(code, 1)
    key(code, 0)
    for modifier in reversed(modifiers):
        key(modifier, 0)


def type_text(text):
    for character in text:
        if character.isalpha() and character.isupper():
            tap(KEYS[character.lower()], (KEYS["Shift"],))
        elif character in SHIFTED:
            base = SHIFTED[character]
            tap(KEYS[NAMES.get(base, base)], (KEYS["Shift"],))
        elif character in PLAIN:
            tap(KEYS[PLAIN[character]])
        elif character in KEYS:
            tap(KEYS[character])
        else:
            sys.exit(f"input.py: cannot type {character!r}")


def main(arguments):
    command = arguments[0] if arguments else "help"
    if command in ("click", "rclick"):
        click(arguments[1], arguments[2], "right" if command == "rclick" else "left")
    elif command == "move":
        move(arguments[1], arguments[2])
    elif command == "drag":
        x1, y1, x2, y2 = map(float, arguments[1:5])
        move(x1, y1)
        fake.button(BUTTONS["left"], 1)
        sync(0.2)
        for step in range(1, 21):
            move(x1 + (x2 - x1) * step / 20, y1 + (y2 - y1) * step / 20)
        sync(0.3)
        fake.button(BUTTONS["left"], 0)
        sync()
    elif command == "scroll":
        move(arguments[1], arguments[2])
        steps = int(arguments[3])
        for _ in range(abs(steps)):
            # Axis 0 is vertical; 15 is one wheel step.
            fake.axis(0, 15.0 if steps > 0 else -15.0)
            sync(0.05)
    elif command == "key":
        for name in arguments[1:]:
            tap(KEYS[name])
    elif command == "combo":
        *modifiers, last = arguments[1:]
        tap(KEYS[last], tuple(KEYS[modifier] for modifier in modifiers))
    elif command == "type":
        type_text(" ".join(arguments[1:]))
    else:
        print(__doc__)
    display.disconnect()


if __name__ == "__main__":
    main(sys.argv[1:])
