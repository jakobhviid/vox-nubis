#!/usr/bin/env python3
"""Draws Vox Nubis's icons (DESIGN.md, "The icon") from the chosen drafts in drafts/: a blue cloud that is a speech
bubble, with a voice's waveform in white, on a light rounded-square tile (the same tile on GNOME and the Mac, as
Verso's icons are).

    linux/packaging/icons/draw.py [OUT_DIR]     (default: this folder)

writes:
    dev.hviid.VoxNubis.svg            the app icon, 128 by 128: the cloud on the tile (the default)
    dev.hviid.VoxNubis-cloud.svg      the same cloud without the tile, filling the square, for those who prefer it
    dev.hviid.VoxNubis-symbolic.svg   the one-colour icon, 16 by 16, for the top bar, notifications and menus

The symbolic icon is one path, the waveform's bars holes in it (`fill-rule="evenodd"`): GTK draws symbolic icons with
its own SVG renderer, which ignores masks, so a cut made with a mask shows as a plain cloud. Making that path needs
shapely (`pip install shapely`, in a venv); the other two need the standard library only. rsvg-convert makes PNGs of
them.
"""
import sys
from pathlib import Path

# The cloud-bubble, on a 128 grid (the drafts' proportions): four lobes, a body joining them with a flat bottom, and
# the tail at the lower left.
LOBES = [(35, 62, 22), (60, 47, 30), (89, 50, 22), (100, 67, 17)]
BODY = (13, 52, 104, 34, 17)  # x, y, width, height, corner radius
TAIL = "M 37 80 L 38 103 Q 38.5 108.5 43.5 105.5 L 74 82 Z"
# The waveform: bar heights, centred in the cloud, kept well inside it.
BARS = [7, 5.5, 20, 34, 9, 12.5, 15, 26, 5.5, 12]
BAR_WIDTH = 3.6
BAR_GAP = 3.1
WAVE_CENTRE = (64, 60)


def cloud_shapes(fill: str, extra: str = "") -> str:
    shapes = [f'<circle cx="{x}" cy="{y}" r="{r}" fill="{fill}"{extra}/>' for x, y, r in LOBES]
    x, y, width, height, radius = BODY
    shapes.append(f'<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="{radius}" fill="{fill}"{extra}/>')
    shapes.append(f'<path d="{TAIL}" fill="{fill}"{extra} stroke-linejoin="round"/>')
    return "\n    ".join(shapes)


def bars(fill: str, scale: float = 1.0, offset: tuple = (0.0, 0.0)) -> str:
    total = len(BARS) * BAR_WIDTH + (len(BARS) - 1) * BAR_GAP
    left = WAVE_CENTRE[0] - total / 2
    out = []
    for index, height in enumerate(BARS):
        x = left + index * (BAR_WIDTH + BAR_GAP)
        y = WAVE_CENTRE[1] - height / 2
        out.append(
            f'<rect x="{(x * scale + offset[0]):.2f}" y="{(y * scale + offset[1]):.2f}" width="{BAR_WIDTH * scale:.2f}" '
            f'height="{height * scale:.2f}" rx="{BAR_WIDTH * scale / 2:.2f}" fill="{fill}"/>'
        )
    return "\n    ".join(out)


def app_icon(tile: bool = True) -> str:
    # Without the tile the cloud is scaled up round its middle to fill the square, as GNOME's own icons do.
    fill = "" if tile else ' transform="translate(64 64) scale(1.13) translate(-65 -62.5)"'
    tile_shapes = (
        '''<rect x="6" y="6" width="116" height="116" rx="26" fill="url(#tile)" filter="url(#tile-shadow)"/>
  <rect x="6.5" y="6.5" width="115" height="115" rx="25.5" fill="none" stroke="#ffffff" stroke-opacity="0.8"/>'''
        if tile
        else ""
    )
    # One gradient for the whole cloud (user space, so the lobes do not each get their own), drawn twice: a lighter
    # rim, then the body shrunk inside it, as the drafts have.
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#fbfbfa"/>
      <stop offset="1" stop-color="#eceae8"/>
    </linearGradient>
    <linearGradient id="rim" gradientUnits="userSpaceOnUse" x1="40" y1="16" x2="80" y2="108">
      <stop offset="0" stop-color="#38b0f7"/>
      <stop offset="1" stop-color="#1d4fc4"/>
    </linearGradient>
    <linearGradient id="cloud" gradientUnits="userSpaceOnUse" x1="44" y1="18" x2="84" y2="104">
      <stop offset="0" stop-color="#16aaf8"/>
      <stop offset="0.5" stop-color="#0d5fd8"/>
      <stop offset="1" stop-color="#0a2fa0"/>
    </linearGradient>
    <filter id="shadow" x="-20%" y="-20%" width="140%" height="140%">
      <feDropShadow dx="0" dy="1.5" stdDeviation="2" flood-color="#0b2a6e" flood-opacity="0.25"/>
    </filter>
    <filter id="inset" x="-10%" y="-10%" width="120%" height="120%">
      <feMorphology in="SourceAlpha" operator="erode" radius="3.2" result="shrunk"/>
      <feGaussianBlur in="shrunk" stdDeviation="0.6" result="soft"/>
      <feComposite in="SourceGraphic" in2="soft" operator="in"/>
    </filter>
    <filter id="tile-shadow" x="-10%" y="-10%" width="120%" height="125%">
      <feDropShadow dx="0" dy="2" stdDeviation="1.6" flood-color="#000000" flood-opacity="0.22"/>
    </filter>
  </defs>
  {tile_shapes}
  <g{fill}>
    <g filter="url(#shadow)">
      {cloud_shapes("url(#rim)")}
    </g>
    <g filter="url(#inset)">
      {cloud_shapes("url(#cloud)")}
    </g>
    {bars("#ffffff")}
  </g>
</svg>
'''


def symbolic_icon() -> str:
    """The cloud-bubble filled in one colour, the waveform cut out of it, on a 16 grid, as a single path."""
    from shapely.geometry import LineString, Point, Polygon, box
    from shapely.ops import unary_union

    # The cloud spans x 13 to 117 and y 17 to 108 on the 128 grid: fitted into 15 pixels and centred.
    scale = 15 / 104
    offset = (0.5 - 13 * scale, (16 - 91 * scale) / 2 - 17 * scale)

    def at(x, y):
        return (x * scale + offset[0], y * scale + offset[1])

    shapes = [Point(*at(x, y)).buffer(r * scale, quad_segs=24) for x, y, r in LOBES]
    x, y, width, height, radius = BODY
    left, top = at(x + radius, y + radius)
    right, bottom = at(x + width - radius, y + height - radius)
    shapes.append(box(left, top, right, bottom).buffer(radius * scale, quad_segs=24))
    # The tail, its curve sampled: M 37 80 L 38 103 Q 38.5 108.5 43.5 105.5 L 74 82 Z.
    curve = [((1 - t) ** 2 * 38 + 2 * (1 - t) * t * 38.5 + t * t * 43.5, (1 - t) ** 2 * 103 + 2 * (1 - t) * t * 108.5 + t * t * 105.5)
             for t in (i / 12 for i in range(13))]
    shapes.append(Polygon([at(37, 80)] + [at(*point) for point in curve] + [at(74, 82)]))
    cloud = unary_union(shapes)

    # Fewer, wider bars, their heights in pixels: at 16 pixels ten would blur together.
    few = [2.4, 5.6, 3.0, 4.6, 2.4]
    bar_width, gap = 1.3, 1.0
    total = len(few) * bar_width + (len(few) - 1) * gap
    centre_x, centre_y = at(*WAVE_CENTRE)
    for index, bar_height in enumerate(few):
        bx = centre_x - total / 2 + index * (bar_width + gap) + bar_width / 2
        half = bar_height / 2 - bar_width / 2
        cloud = cloud.difference(LineString([(bx, centre_y - half), (bx, centre_y + half)]).buffer(bar_width / 2, quad_segs=12))
    cloud = cloud.simplify(0.01)

    def ring(coordinates):
        points = list(coordinates)[:-1]
        return "M " + " L ".join(f"{px:.2f} {py:.2f}" for px, py in points) + " Z"

    path = " ".join([ring(cloud.exterior.coords)] + [ring(hole.coords) for hole in cloud.interiors])
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <path fill="#2e3436" fill-rule="evenodd" d="{path}"/>
</svg>
'''


def main() -> None:
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent
    out.mkdir(parents=True, exist_ok=True)
    (out / "dev.hviid.VoxNubis.svg").write_text(app_icon())
    (out / "dev.hviid.VoxNubis-cloud.svg").write_text(app_icon(tile=False))
    (out / "dev.hviid.VoxNubis-symbolic.svg").write_text(symbolic_icon())
    print(f"wrote the icons into {out}")


if __name__ == "__main__":
    main()
