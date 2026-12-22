#!/usr/bin/env python3
"""Draws Vox Nubis's icons (DESIGN.md, "The icon") from the chosen drafts in drafts/: a blue cloud that is a speech
bubble, with a voice's waveform in white (the same seven bars in every version), on a light rounded-square tile (the
same tile on GNOME and the Mac, as Verso's icons are).

    linux/packaging/icons/draw.py [OUT_DIR]     (default: this folder)

writes:
    dev.hviid.VoxNubis.svg            the app icon, 128 by 128: the cloud on the tile (the default)
    dev.hviid.VoxNubis-cloud.svg      the same cloud without the tile, filling the square, for those who prefer it
    dev.hviid.VoxNubis-night.svg      the app icon by night, for the desktop's dark style: a charcoal tile
    dev.hviid.VoxNubis-cloud-night.svg  the cloud by night: deep navy in its blue rim, the waveform light blue
    dev.hviid.VoxNubis-symbolic.svg   the one-colour icon, 16 by 16, for the top bar, notifications and menus

The symbolic icon is one path, the waveform's bars holes in it (`fill-rule="evenodd"`): GTK draws symbolic icons with
its own SVG renderer, which ignores masks, so a cut made with a mask shows as a plain cloud. Making that path needs
shapely (`pip install shapely`, in a venv); the other two need the standard library only. rsvg-convert makes PNGs of
them.
"""
import sys
from pathlib import Path

# The cloud-bubble, on a 128 grid (the drafts' proportions): four lobes, a body joining them with a flat bottom, and
# the tail at the lower left. Each end of the body lies inside its outer lobe, so each side of the cloud is one round
# arc (two circles reaching the same edge a little apart made a flat, dented side).
LOBES = [(35, 64, 22), (60, 47, 30), (89, 50, 22), (100, 69, 17)]
BODY = (18, 52, 99, 34, 17)  # x, y, width, height, corner radius
TAIL = "M 37 80 L 38 103 Q 38.5 108.5 43.5 105.5 L 74 82 Z"
# The waveform, one for every version of the icon so they read as one mark: seven bars centred in the cloud, in this
# order a dot, a middle bar, the tallest peak, a short bar, the second peak, a dot, a short bar. Bold enough to stay
# apart at 32 pixels and in the 16 pixel symbolic icon (thinner bars blur into a grey band there). A bar shorter than
# it is wide is a round dot.
BARS = [7, 20, 34, 12.5, 26, 5.5, 12]
BAR_WIDTH = 6.24
BAR_GAP = 4.3
WAVE_CENTRE = (64, 60)


def bar_lines() -> list:
    """Each bar as its centre line, (x, top, bottom) on the 128 grid, to be drawn with round caps BAR_WIDTH wide."""
    total = len(BARS) * BAR_WIDTH + (len(BARS) - 1) * BAR_GAP
    left = WAVE_CENTRE[0] - total / 2 + BAR_WIDTH / 2
    half = [max(height, BAR_WIDTH) / 2 - BAR_WIDTH / 2 for height in BARS]
    return [(left + index * (BAR_WIDTH + BAR_GAP), WAVE_CENTRE[1] - h, WAVE_CENTRE[1] + h) for index, h in enumerate(half)]


def cloud_shapes(fill: str, extra: str = "") -> str:
    shapes = [f'<circle cx="{x}" cy="{y}" r="{r}" fill="{fill}"{extra}/>' for x, y, r in LOBES]
    x, y, width, height, radius = BODY
    shapes.append(f'<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="{radius}" fill="{fill}"{extra}/>')
    shapes.append(f'<path d="{TAIL}" fill="{fill}"{extra} stroke-linejoin="round"/>')
    return "\n    ".join(shapes)


def bars(fill: str) -> str:
    out = []
    for x, top, bottom in bar_lines():
        r = BAR_WIDTH / 2
        out.append(
            f'<rect x="{x - r:.2f}" y="{top - r:.2f}" width="{BAR_WIDTH:.2f}" height="{bottom - top + BAR_WIDTH:.2f}" '
            f'rx="{r:.2f}" fill="{fill}"/>'
        )
    return "\n    ".join(out)


def app_icon(tile: bool = True, night: bool = False) -> str:
    """The app icon on a tile (iOS's and Verso's way) or without one (GNOME's way), by day or by night (for the
    desktop's dark style). By night the tile is charcoal and the cloud stays blue, as an iOS dark icon keeps its colour;
    without a tile the cloud itself goes dark, deep navy inside its blue rim, its waveform in light blue."""
    # Without the tile the cloud is scaled up round its middle to fill the square, as GNOME's own icons do.
    fill = "" if tile else ' transform="translate(64 64) scale(1.13) translate(-65 -62.5)"'
    tile_top, tile_bottom, tile_line, tile_line_opacity = ("#3a3a3f", "#222225", "#ffffff", "0.12") if night else ("#fbfbfa", "#eceae8", "#ffffff", "0.8")
    tile_shapes = (
        f'''<rect x="6" y="6" width="116" height="116" rx="26" fill="url(#tile)" filter="url(#tile-shadow)"/>
  <rect x="6.5" y="6.5" width="115" height="115" rx="25.5" fill="none" stroke="{tile_line}" stroke-opacity="{tile_line_opacity}"/>'''
        if tile
        else ""
    )
    dark_cloud = night and not tile
    body = ("#22324d", "#16213a", "#0c1426") if dark_cloud else ("#16aaf8", "#0d5fd8", "#0a2fa0")
    waveform = "url(#wave)" if dark_cloud else "#ffffff"
    shadow = ("#000000", "0.45") if night else ("#0b2a6e", "0.25")
    # One gradient for the whole cloud (user space, so the lobes do not each get their own), drawn twice: a lighter
    # rim, then the body shrunk inside it, as the drafts have.
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{tile_top}"/>
      <stop offset="1" stop-color="{tile_bottom}"/>
    </linearGradient>
    <linearGradient id="rim" gradientUnits="userSpaceOnUse" x1="40" y1="16" x2="80" y2="108">
      <stop offset="0" stop-color="#38b0f7"/>
      <stop offset="1" stop-color="#1d4fc4"/>
    </linearGradient>
    <linearGradient id="cloud" gradientUnits="userSpaceOnUse" x1="44" y1="18" x2="84" y2="104">
      <stop offset="0" stop-color="{body[0]}"/>
      <stop offset="0.5" stop-color="{body[1]}"/>
      <stop offset="1" stop-color="{body[2]}"/>
    </linearGradient>
    <linearGradient id="wave" gradientUnits="userSpaceOnUse" x1="0" y1="43" x2="0" y2="77">
      <stop offset="0" stop-color="#8fd6ff"/>
      <stop offset="1" stop-color="#3aa0f5"/>
    </linearGradient>
    <filter id="shadow" x="-20%" y="-20%" width="140%" height="140%">
      <feDropShadow dx="0" dy="1.5" stdDeviation="2" flood-color="{shadow[0]}" flood-opacity="{shadow[1]}"/>
    </filter>
    <filter id="inset" x="-10%" y="-10%" width="120%" height="120%">
      <feMorphology in="SourceAlpha" operator="erode" radius="3.2" result="shrunk"/>
      <feGaussianBlur in="shrunk" stdDeviation="0.6" result="soft"/>
      <feComposite in="SourceGraphic" in2="soft" operator="in"/>
    </filter>
    <filter id="tile-shadow" x="-10%" y="-10%" width="120%" height="125%">
      <feDropShadow dx="0" dy="2" stdDeviation="1.6" flood-color="#000000" flood-opacity="{"0.4" if night else "0.22"}"/>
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
    {bars(waveform)}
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

    # The same waveform as the app icon, cut out.
    for x, top, bottom in bar_lines():
        (bx, by_top), (_, by_bottom) = at(x, top), at(x, bottom)
        cloud = cloud.difference(LineString([(bx, by_top), (bx, by_bottom)]).buffer(BAR_WIDTH * scale / 2, quad_segs=12))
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
    (out / "dev.hviid.VoxNubis-night.svg").write_text(app_icon(night=True))
    (out / "dev.hviid.VoxNubis-cloud-night.svg").write_text(app_icon(tile=False, night=True))
    (out / "dev.hviid.VoxNubis-symbolic.svg").write_text(symbolic_icon())
    print(f"wrote the icons into {out}")


if __name__ == "__main__":
    main()
