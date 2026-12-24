#!/usr/bin/env python3
"""Vox Nubis's Mac app icon (DESIGN.md, "The icon"), from the Linux drawing's own cloud (linux/packaging/icons/draw.py:
its lobes, body, tail, rim and seven bars), without the Linux tile: the cloud stands on Apple's rounded square, whose
background is the Icon Composer document's own fill, so macOS 26 and later shape, light and shade it as their own
icons, and make the tinted and clear looks from its layers. Writes, beside this script:

- VoxNubis/AppIcon.icon: the Icon Composer document, in layers from the top: the waveform (white), the cloud's body
  and its lighter rim; the fill a light gradient in the light appearance and a charcoal one in the dark, the cloud
  blue in both, as an iOS dark icon keeps its colour (and as the Linux tile by night does)
- VoxNubis/AppIconDev.icon: the development build's, the same with an orange DEV tag at the lower right, where the
  cloud leaves room, so Vox Nubis Dev and a release tell apart in the Dock

    mac/make-icons.py                       write both documents
    mac/make-icons.py --background sky      the same on a light sky blue fill, in place of the light grey
    mac/make-icons.py --out DIR             write them into DIR instead (for trying a variant)

The deployment target is macOS 26, so the documents are all the app needs: no PNG sets. Icon Composer's ictool
renders them on a Mac (`ictool AppIcon.icon --export-image --platform macOS --rendition Default ...`), which is how
they were looked at. Needs python3 alone; run it again when the drawing changes.

What changes from the Linux drawing, so the cloud sits on Apple's square:
- No tile of its own, no drop shadow and no inset filter: the system's square is the tile, and the system adds the
  shadow and the glass's edges. The rim and the body are two flat layers, the body the rim's shapes inset by the
  rim's width (draw.py makes that inset with a filter, which an icon's layers cannot carry).
- The cloud is scaled to CLOUD_WIDTH of the 1024 square, a little smaller than on the Linux tile, inside Apple's
  grid, and set a little above the middle, as the tail's weight pulls it down.
"""
import argparse
import importlib.util
import json
import math
import shutil
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("draw", HERE.parent / "linux/packaging/icons/draw.py")
draw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(draw)

SIZE = 1024
# The cloud's box on draw.py's 128 grid: the outer lobes' edges and the tail's tip.
LEFT, RIGHT = min(x - r for x, _, r in draw.LOBES), max(x + r for x, _, r in draw.LOBES)
TOP, BOTTOM = min(y - r for _, y, r in draw.LOBES), 108.5
CLOUD_WIDTH = 760
SCALE = CLOUD_WIDTH / (RIGHT - LEFT)
CENTRE = (SIZE / 2, SIZE / 2 + 6)
TRANSFORM = (f"translate({CENTRE[0]:g} {CENTRE[1]:g}) scale({SCALE:.6f}) "
             f"translate({-(LEFT + RIGHT) / 2:g} {-(TOP + BOTTOM) / 2:g})")
# draw.py's inset filter erodes the body by 3.2 of the 128 grid: the rim's width.
RIM = 3.2

FILLS = {
    # Light grey, as the Linux tile and Verso's Mac icon: white at the top to a warm grey.
    "grey": (("#ffffff", "#e9e7e4"), ("#3a3a3f", "#1f1f22")),
    # A pale sky, the cloud's own blue in it.
    "sky": (("#f5faff", "#cfe4fa"), ("#24324a", "#121a2a")),
}
RIM_STOPS = ("#38b0f7", "#1d4fc4")
BODY_STOPS = ("#16aaf8", "#0d5fd8", "#0a2fa0")
DEV_STOPS = ("#ffb340", "#f27d0c")


def offset_line(p, q, d):
    """The line through p and q moved d along (dy, -dx): inward for draw.TAIL's outline on the y-down grid."""
    dx, dy = q[0] - p[0], q[1] - p[1]
    length = math.hypot(dx, dy)
    nx, ny = dy / length, -dx / length
    return (p[0] + nx * d, p[1] + ny * d), (q[0] + nx * d, q[1] + ny * d)


def meet(a, b):
    (x1, y1), (x2, y2) = a
    (x3, y3), (x4, y4) = b
    den = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4)
    t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / den
    return x1 + t * (x2 - x1), y1 + t * (y2 - y1)


def inset_tail(d):
    """draw.TAIL (M 37 80 L 38 103 Q 38.5 108.5 43.5 105.5 L 74 82 Z) moved in by d on its two outer sides and round its
    tip; its top side lies inside the body, so it is left where it is."""
    a, b, c, e, f = (37, 80), (38, 103), (38.5, 108.5), (43.5, 105.5), (74, 82)
    # The outline runs a, b, (c), e, f, down the left side and up the right: inward is offset_line's own side.
    left = offset_line(a, b, d)
    tip_in = offset_line(b, c, d)
    tip_out = offset_line(c, e, d)
    right = offset_line(e, f, d)
    b2 = meet(left, tip_in)
    c2 = meet(tip_in, tip_out)
    e2 = meet(tip_out, right)
    a2 = (left[0][0], a[1])
    f2 = (f[0] - d, f[1])
    return (f"M {a2[0]:.2f} {a2[1]:.2f} L {b2[0]:.2f} {b2[1]:.2f} Q {c2[0]:.2f} {c2[1]:.2f} {e2[0]:.2f} {e2[1]:.2f} "
            f"L {f2[0]:.2f} {f2[1]:.2f} Z")


def cloud(fill, inset=0.0):
    shapes = [f'<circle cx="{x}" cy="{y}" r="{r - inset:g}" fill="{fill}"/>' for x, y, r in draw.LOBES]
    x, y, w, h, r = draw.BODY
    shapes.append(f'<rect x="{x + inset:g}" y="{y + inset:g}" width="{w - 2 * inset:g}" height="{h - 2 * inset:g}" '
                  f'rx="{r - inset:g}" fill="{fill}"/>')
    shapes.append(f'<path d="{inset_tail(inset) if inset else draw.TAIL}" fill="{fill}" stroke-linejoin="round"/>')
    return "\n    ".join(shapes)


def svg(defs, body):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" viewBox="0 0 {SIZE} {SIZE}">\n'
            f'<defs>{defs}</defs>\n{body}\n</svg>\n')


def gradient(name, stops, x1, y1, x2, y2):
    step = 1 / (len(stops) - 1)
    s = "".join(f'<stop offset="{i * step:g}" stop-color="{c}"/>' for i, c in enumerate(stops))
    return (f'<linearGradient id="{name}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">'
            f'{s}</linearGradient>')


def rim_layer():
    return svg(gradient("rim", RIM_STOPS, 40, 16, 80, 108), f'<g transform="{TRANSFORM}">\n    {cloud("url(#rim)")}\n</g>')


def body_layer():
    return svg(gradient("body", BODY_STOPS, 44, 18, 84, 104),
               f'<g transform="{TRANSFORM}">\n    {cloud("url(#body)", RIM)}\n</g>')


def wave_layer():
    return svg("", f'<g transform="{TRANSFORM}">\n    {draw.bars("#ffffff")}\n</g>')


def dev_layer():
    """An orange tag with DEV in white at the lower right, below the cloud's right lobes and clear of its tail. The
    letters are drawn, not set in a font, as on Verso's Dev icon."""
    w, h = 280, 124
    x, y = 620, 752
    letters = "M0 0 V100 H38 A50 50 0 0 0 38 0 Z M150 0 H100 V100 H150 M100 50 H140 M175 0 L205 100 L235 0"
    k = 0.7  # the letters' 235 by 100 box, scaled into the tag
    lx, ly = x + (w - 235 * k) / 2, y + (h - 100 * k) / 2
    body = (f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{h / 2}" fill="url(#dev)"/>\n'
            f'<g transform="translate({lx:.2f} {ly:.2f}) scale({k})" fill="none" stroke="#ffffff" stroke-width="17" '
            f'stroke-linejoin="round" stroke-linecap="round"><path d="{letters}"/></g>')
    return svg(gradient("dev", DEV_STOPS, 0, y, 0, y + h), body)


def fill(stops):
    return {
        "linear-gradient": [srgb(stops[0]), srgb(stops[1])],
        "orientation": {"start": {"x": 0.5, "y": 0}, "stop": {"x": 0.5, "y": 1}},
    }


def srgb(hex_colour):
    r, g, b = (int(hex_colour[i:i + 2], 16) / 255 for i in (1, 3, 5))
    return f"srgb:{r:.5f},{g:.5f},{b:.5f},1.00000"


def group(name, layers, shadow="none", lighting=None):
    g = {"name": name, "layers": layers, "shadow": {"kind": shadow, "opacity": 0.5},
         "translucency": {"enabled": False, "value": 0.5}}
    if lighting:
        g["lighting"] = lighting
    return g


def layer(name, image, glass):
    return {"name": name, "image-name": image, "glass": glass}


def document(dev, background):
    light, dark = FILLS[background]
    groups = []
    if dev:
        groups.append(group("Dev", [layer("Tag", "dev.svg", False)], shadow="neutral"))
    groups.append(group("Waveform", [layer("Bars", "wave.svg", True)]))
    groups.append(group("Cloud", [layer("Body", "body.svg", True), layer("Rim", "rim.svg", False)],
                        shadow="neutral", lighting="combined"))
    return {
        "fill-specializations": [{"value": fill(light)}, {"appearance": "dark", "value": fill(dark)}],
        "groups": groups,
        "supported-platforms": {"squares": "shared"},
    }


def write(folder, dev, background):
    if folder.exists():
        shutil.rmtree(folder)
    assets = folder / "Assets"
    assets.mkdir(parents=True)
    (assets / "rim.svg").write_text(rim_layer())
    (assets / "body.svg").write_text(body_layer())
    (assets / "wave.svg").write_text(wave_layer())
    if dev:
        (assets / "dev.svg").write_text(dev_layer())
    (folder / "icon.json").write_text(json.dumps(document(dev, background), indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--background", choices=sorted(FILLS), default="grey")
    parser.add_argument("--out", type=Path, default=HERE / "VoxNubis")
    args = parser.parse_args()
    write(args.out / "AppIcon.icon", False, args.background)
    write(args.out / "AppIconDev.icon", True, args.background)
    print(f"wrote {args.out / 'AppIcon.icon'} and {args.out / 'AppIconDev.icon'}")


if __name__ == "__main__":
    main()
