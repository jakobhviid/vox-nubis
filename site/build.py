#!/usr/bin/env python3
"""Build Vox Nubis's page (jakob.hviid.phd/vox-nubis; DESIGN.md, "The website") for the releases there are:
site/index.html with each platform's version and how to install it, its pictures, style and icons, llms.txt and the
shared link's card, and appcast.xml, Sparkle's feed for the Mac's updates, written into an output folder to be served
as it is (the pages workflow). Standard library only. Adapted from Verso's site/build.py.

    gh api 'repos/jakobhviid/vox-nubis/releases?per_page=30' > releases.json
    site/build.py releases.json OUTPUT

site/build-latest.sh gathers releases.json and runs this. Linux's files come from the newest published release that
carries the tarball, and the Mac's disk image from the newest one that carries a disk image with its update file
(ci/sign-mac-update.sh); without one, the page shows the Mac as coming, so it never offers a file that is not there.
Each platform's card shows its stable channel and beneath it the beta: the newest beta's version where one came out
after the stable release, else the word that the beta channel follows stable.

Each {{shot NAME|ALT}} in index.html is the picture site/screenshots/NAME.webp (or .png), with NAME-dark beside it for
the dark appearance where there is one; a picture not taken yet leaves its place out, and the build lists those. Every
local file the page links is checked, so a renamed picture fails the build rather than leaving a broken image.

Sparkle's feed holds the stable release's update and, where a beta came out after it, the beta's on Sparkle's `beta`
channel, which only a beta's build takes (mac/VoxNubis/App/Updates.swift). A feed with no update is written too, so
the app's check finds a feed and nothing newer rather than an error. Each update's notes are the macOS sections of the
releases' notes (ci/release.sh mac), shown in Sparkle's update window.
"""

import email.utils
import functools
import html
import json
import re
import shutil
import struct
import sys
import urllib.request
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
PAGE = "https://jakob.hviid.phd/vox-nubis/"
REPOSITORY = "https://github.com/jakobhviid/vox-nubis"
# A build's files carry its version and build number (vox-nubis-2.0.0-202612251530-x86_64.tar.gz); releases before
# 2.0.0's builds had them without (vox-nubis-x86_64.tar.gz, vox-nubis-1.2.0.dmg).
TARBALL = r"vox-nubis-(?:[0-9.]+-[0-9]{12}-)?x86_64\.tar\.gz"
FLATPAK = r"vox-nubis-(?:[0-9.]+-[0-9]{12}-)?x86_64\.flatpak"
DISK_IMAGE = r"vox-nubis-.*\.dmg"
# A build's disk image: its version without a channel, and its build number.
BUILD_IMAGE = re.compile(r"vox-nubis-([0-9]+\.[0-9]+\.[0-9]+)-([0-9]{12})\.dmg")
# A beta's tag: the version as a pre-release with the build number (v2.0.0-build.202612251530).
BUILD_TAG = re.compile(r"v([0-9]+\.[0-9]+\.[0-9]+)-build\.([0-9]+)")
# The oldest macOS the app runs on (mac/project.yml's deploymentTarget), which Sparkle checks before it offers an update.
MINIMUM_MACOS = "26.0"
# The app icon, the tile by day and by night (DESIGN.md, "The icon"), as the page's brand and the tab's icon.
ICONS = {
    "icon.svg": "linux/packaging/icons/dev.hviid.VoxNubis.svg",
    "icon-night.svg": "linux/packaging/icons/dev.hviid.VoxNubis-night.svg",
}
# Copied as they are: the style, the page for language models, and the shared link's card (rendered from
# social-preview.html).
FILES = ("style.css", "llms.txt", "social-preview.png")
# How many Mac releases the update window's notes reach back over: a person further behind sees these.
NOTES_RELEASES = 5


def published(releases):
    """The published releases, newest first: no drafts, no pre-releases."""
    kept = [release for release in releases if not release.get("draft") and not release.get("prerelease")]
    return sorted(kept, key=lambda release: release.get("published_at") or "", reverse=True)


def newest_with(releases, pattern):
    """The newest release with an asset whose name matches `pattern`, and that asset's address; or (None, None)."""
    for release in releases:
        for asset in release.get("assets", []):
            if re.fullmatch(pattern, asset["name"]):
                return release, asset["browser_download_url"]
    return None, None


def asset_url(release, pattern):
    for asset in (release or {}).get("assets", []):
        if re.fullmatch(pattern, asset["name"]):
            return asset["browser_download_url"]
    return None


def shown(release):
    """A release's version as a person reads it: 2.0.0 (build 202612251530) for a beta, 2.0.0 for a release."""
    tag = release["tag_name"]
    beta = BUILD_TAG.fullmatch(tag)
    return f"{beta.group(1)} (build {beta.group(2)})" if beta else tag.lstrip("v")


def mac_update(release):
    """A release's disk image (its asset) and its update file's fields (ci/sign-mac-update.sh: the build number and the
    signature), or (None, None) when it carries no disk image with an update file."""
    image = next((asset for asset in release.get("assets", []) if re.fullmatch(DISK_IMAGE, asset["name"])), None)
    update_url = asset_url(release, re.escape(image["name"] + ".update")) if image else None
    if update_url is None:
        return None, None
    return image, update_fields(update_url)


@functools.cache
def update_fields(url):
    with urllib.request.urlopen(url, timeout=60) as response:
        text = response.read().decode()
    return dict(line.split("=", 1) for line in text.split() if "=" in line)


def newest_mac(releases):
    """The newest release in `releases` (newest first) with a disk image and its update file, and the image's address."""
    for release in releases:
        image, update = mac_update(release)
        if update is not None:
            return release, image["browser_download_url"]
    return None, None


def newest_beta(every, after, find):
    """The newest beta (a published pre-release) that `find` finds something in, where it came out after `after`, the
    stable release: the beta channel's. (None, None) otherwise."""
    betas = [release for release in every if release.get("prerelease") and not release.get("draft")]
    betas.sort(key=lambda release: release.get("published_at") or "", reverse=True)
    beta, found = find(betas)
    if beta and (after is None or (beta.get("published_at") or "") > (after.get("published_at") or "")):
        return beta, found
    return None, None


def mac_notes(releases):
    """The update window's notes: the macOS sections of the newest Mac releases in `releases` (newest first, the
    latest NOTES_RELEASES), as one small page in the system's font, for Sparkle to show as it is. Each section holds the
    Mac's changes since the Mac release before it (ci/release.sh mac: a stable release's since the last stable one, a
    beta's since the last beta or release), less its first paragraph, the disk
    image and how to install it, which is for the release's page. Each is marked with its build number, and Sparkle
    marks the one installed (`sparkle-installed-version`), so the style hides it and every older one: a person sees
    what came since their version. Empty when none has notes."""
    def inline(text):
        text = re.sub(r"`([^`]+)`", r"<code>\1</code>", html.escape(text))
        return re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", r'<a href="\2">\1</a>', text)
    sections, count, seen, builds = [], 0, set(), set()
    for release in releases:
        if count == NOTES_RELEASES:
            break
        _, update = mac_update(release)
        body = release.get("body") or ""
        # A beta's notes have a macOS section, whose first paragraph is the disk image and how to install it; a stable
        # release's are the maintainer's, for both systems, before its "Installing" (ci/release.sh, release_text).
        found = re.search(r"^## macOS\s*\n(.*?)(?=^## |\Z)", body, re.M | re.S)
        blocks = re.split(r"\n\s*\n", found.group(1).strip())[1:] if found else []
        if not found and re.search(r"^## Installing\s*$", body, re.M):
            blocks = re.split(r"\n\s*\n", re.split(r"^## Installing\s*$", body, flags=re.M)[0].strip())
        # Stable and its beta are the same build: its notes once, the stable release's (the newer, read first).
        if update is None or not blocks or update["build"] in builds:
            continue
        builds.add(update["build"])
        parts = []
        for block in blocks:
            if re.match(r"^Vox Nubis [0-9.]+ \(build [0-9]+\), from [0-9a-f]+\.$", block.strip()):
                continue
            # A block is read line by line: a heading (`##` or `###`, the stable notes' sections and a beta's
            # platforms' parts), list items whose text wraps onto indented lines, and paragraphs; a `#` title is the
            # release's own name, which the section's heading already says.
            kind, text = None, []

            def flush():
                if kind == "li":
                    item = " ".join(text)
                    if item not in seen:
                        seen.add(item)
                        if parts and parts[-1].startswith("<ul>") and parts[-1].endswith("</ul>") and continuing[0]:
                            parts[-1] = parts[-1][:-5] + f"<li>{inline(item)}</li></ul>"
                        else:
                            parts.append(f"<ul><li>{inline(item)}</li></ul>")
                        continuing[0] = True
                elif kind == "p":
                    parts.append(f"<p>{inline(' '.join(text))}</p>")
                    continuing[0] = False

            continuing = [False]
            for line in block.splitlines():
                stripped = line.strip()
                if not stripped:
                    continue
                heading = re.match(r"^(#{1,4}) (.*)$", stripped)
                if heading:
                    flush()
                    kind, text = None, []
                    continuing[0] = False
                    if parts and parts[-1].startswith("<h4>"):
                        parts.pop()
                    if len(heading.group(1)) > 1:
                        parts.append(f"<h4>{inline(heading.group(2))}</h4>")
                elif stripped.startswith("- "):
                    flush()
                    kind, text = "li", [stripped[2:]]
                elif kind and line[:1].isspace():
                    text.append(stripped)
                elif kind == "p":
                    text.append(stripped)
                else:
                    flush()
                    kind, text = "p", [stripped]
            flush()
        if parts and parts[-1].startswith("<h4>"):
            parts.pop()
        marker = f'<section data-sparkle-version="{html.escape(update["build"])}"'
        if any(part.startswith(("<ul>", "<p>")) for part in parts):
            count += 1
            sections.append(f'{marker}><h3>Vox Nubis {html.escape(shown(release))}</h3>'
                            + "".join(parts) + "</section>")
        else:
            sections.append(f"{marker} hidden></section>")
    if not count:
        return ""
    style = ("<style>:root{color-scheme:light dark}body{font:13px -apple-system,sans-serif;margin:8px 10px}"
             "section{margin-bottom:14px}h3{font-size:13px;margin:0 0 4px}"
             "h4{font-size:12px;margin:8px 0 2px;color:GrayText}p,ul{margin:4px 0}ul{padding-left:18px}"
             "code{font:12px ui-monospace,monospace}"
             ".sparkle-installed-version,.sparkle-installed-version~section{display:none}</style>")
    return '<!doctype html><meta charset="utf-8">' + style + "".join(sections)


def appcast_item(release, disk_image, notes="", channel=None):
    """One update in Sparkle's feed, from the disk image's update file: the version Sparkle compares is the build
    number, and the disk image's size and signature are what the app checks before installing it."""
    image, update = mac_update(release)
    if update is None:
        return ""
    # Sparkle's short version is the build's version, without a channel (the disk image's name has it); before 2.0.0's
    # builds, the tag's.
    named = BUILD_IMAGE.fullmatch(image["name"])
    version = named.group(1) if named else release["tag_name"].lstrip("v")
    when = datetime.fromisoformat(release["published_at"].replace("Z", "+00:00"))
    # CDATA keeps the notes' HTML as it is; their text is escaped, so "]]>" cannot occur in it.
    description = f"      <description><![CDATA[{notes}]]></description>\n" if notes else ""
    beta = f"      <sparkle:channel>{html.escape(channel)}</sparkle:channel>\n" if channel else ""
    return f"""    <item>
      <title>Vox Nubis {html.escape(shown(release))}</title>
      <pubDate>{email.utils.format_datetime(when)}</pubDate>
      <sparkle:version>{html.escape(update["build"])}</sparkle:version>
      <sparkle:shortVersionString>{html.escape(version)}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>{MINIMUM_MACOS}</sparkle:minimumSystemVersion>
{beta}{description}      <enclosure url="{html.escape(disk_image)}" length="{image["size"]}" type="application/octet-stream"
                 sparkle:edSignature="{html.escape(update["signature"])}"/>
    </item>
"""


def appcast(items):
    return f"""<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Vox Nubis</title>
    <link>{PAGE}</link>
{"".join(items)}  </channel>
</rss>
"""


def day(timestamp):
    return datetime.fromisoformat(timestamp.replace("Z", "+00:00")).strftime("%-d %B %Y")


def link(url, text):
    return f'<a href="{html.escape(url)}">{html.escape(text)}</a>' if url else html.escape(text)


def picture_size(path):
    """A PNG's or a WebP's width and height, from its header."""
    data = path.read_bytes()[:40]
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return struct.unpack(">II", data[16:24])
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        kind = data[12:16]
        if kind == b"VP8X":
            return int.from_bytes(data[24:27], "little") + 1, int.from_bytes(data[27:30], "little") + 1
        if kind == b"VP8L":
            bits = int.from_bytes(data[21:25], "little")
            return (bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1
        if kind == b"VP8 ":
            return (int.from_bytes(data[26:28], "little") & 0x3FFF,
                    int.from_bytes(data[28:30], "little") & 0x3FFF)
    sys.exit(f"{path} is neither a PNG nor a WebP")


def find_shot(name):
    for suffix in (".webp", ".png"):
        path = SITE / "screenshots" / f"{name}{suffix}"
        if path.is_file():
            return path
    return None


class Shots:
    """The page's pictures: each {{shot NAME|ALT}} made a <picture>; one not taken yet leaves its place out."""

    def __init__(self):
        self.used = []
        self.missing = []

    def __call__(self, match):
        name, alt = match.group(1), match.group(2).strip()
        light = find_shot(name)
        if light is None:
            self.missing.append(name)
            return "<!-- to come -->"
        dark = find_shot(f"{name}-dark")
        first = not self.used
        self.used += [path for path in (light, dark) if path]
        width, height = picture_size(light)
        # The hero's pictures are wanted at once; the others load as they come near.
        loading = 'fetchpriority="high"' if first else 'loading="lazy"'
        source = (f'<source srcset="screenshots/{dark.name}" media="(prefers-color-scheme: dark)">' if dark else "")
        return (f'<picture>{source}<img src="screenshots/{light.name}" alt="{html.escape(alt)}" width="{width}" '
                f'height="{height}" {loading} decoding="async"></picture>')


def command(text):
    """A command to copy, in the page's command block (the page's script adds a Copy button)."""
    return f'<pre class="command"><code>{html.escape(text)}</code></pre>'


def when(release, kind, dot):
    """A channel's heading: its dot, its kind, the version and day, and a link to the release's notes and files."""
    return (f'<p class="when"><span class="dot {dot}" aria-hidden="true"></span>{kind} '
            f'{html.escape(shown(release))}, {html.escape(day(release["published_at"]))} · '
            f'{link(release["html_url"], "notes and files")}</p>')


def beta_block(beta, body):
    """The beta channel beneath a card's stable one: the newest beta where one is ahead, else that it follows stable."""
    if beta:
        text = when(beta, "Beta", "beta") + body
    else:
        text = ('<p class="when"><span class="dot beta" aria-hidden="true"></span>Beta</p>'
                '<p>No beta is ahead of the stable release: the beta channel follows stable until the next beta.</p>'
                + body)
    return f'<div class="channel beta">{text}</div>'


TARBALL_STEPS = """mkdir -p ~/.local/opt ~/.local/share/applications
tar -xzf vox-nubis-*-x86_64.tar.gz -C ~/.local/opt
cp -r ~/.local/opt/vox-nubis/share/icons ~/.local/share/
sed "s|^Exec=vox-nubis|Exec=$HOME/.local/opt/vox-nubis/bin/vox-nubis|" \\
  ~/.local/opt/vox-nubis/share/applications/dev.hviid.VoxNubis.desktop \\
  > ~/.local/share/applications/dev.hviid.VoxNubis.desktop"""


def main(releases_file, output):
    every = json.loads(Path(releases_file).read_text())
    releases = published(every)
    linux, tarball = newest_with(releases, TARBALL)
    if linux is None:
        sys.exit(f"no published release in {releases_file} carries {TARBALL}")
    mac, disk_image = newest_mac(releases)
    linux_beta, _ = newest_beta(every, linux, lambda betas: newest_with(betas, TARBALL))
    mac_beta, beta_disk_image = newest_beta(every, mac, newest_mac)
    flatpak = asset_url(linux, FLATPAK)

    linux_card = (
        '<div class="channel stable">' + when(linux, "Stable", "stable")
        + '<p>With <a href="https://brew.sh">Homebrew</a>, which keeps it up to date:</p>'
        + command("brew install --cask jakobhviid/tap/vox-nubis")
        + f'<p>Or without Homebrew: {link(tarball, "the tarball")} for Fedora 44, Ubuntu 26.04 or newer and Arch, or '
        f'{link(flatpak, "the Flatpak")}, which runs on older systems too, with GNOME’s runtime from Flathub:</p>'
        + command(f"flatpak install --user ./{flatpak.rsplit('/', 1)[-1]}" if flatpak
                  else "flatpak install --user ./vox-nubis-*-x86_64.flatpak")
        + '<details><summary>Installing the tarball</summary><p>It unpacks anywhere, here into '
        '<code>~/.local/opt</code>, with the app grid’s entry and icon, which its notifications need:</p>'
        + command(TARBALL_STEPS) + '</details></div>'
        + beta_block(linux_beta, '<p>Every beta and every stable release:</p>'
                     + command("brew install --cask jakobhviid/tap/vox-nubis@beta"))
    )
    if disk_image:
        mac_card = (
            '<div class="channel stable">' + when(mac, "Stable", "stable")
            + f'<p><a class="button" href="{html.escape(disk_image)}">Download for the Mac</a></p>'
            '<p>Signed and notarized by Apple. Open the disk image and drag Vox Nubis into Applications; it updates '
            'itself. Or with Homebrew:</p>'
            + command("brew install --cask jakobhviid/tap/vox-nubis") + '</div>'
            + beta_block(mac_beta, (f'<p>{link(beta_disk_image, "The beta’s disk image")}, or:</p>' if mac_beta
                                    else '<p>Every beta and every stable release:</p>')
                         + command("brew install --cask jakobhviid/tap/vox-nubis@beta")
                         + '<p>A beta updates itself to the next beta or release.</p>')
        )
    else:
        mac_card = ('<div class="channel stable"><p class="when"><span class="dot soon" aria-hidden="true"></span>'
                    'Coming</p><p>Vox Nubis for the Mac is being finished. It will come as a disk image, signed and '
                    'notarized by Apple, and with Homebrew.</p></div>')

    version_line = (f'Stable {html.escape(shown(linux))}, released {html.escape(day(linux["published_at"]))}: '
                    f'{link(linux["html_url"], "what is new")}.')
    values = {"page": PAGE, "repository": REPOSITORY, "releases_url": f"{REPOSITORY}/releases", "linux": linux_card,
              "macos": mac_card, "version_line": version_line}
    page = (SITE / "index.html").read_text()
    shots = Shots()
    page = re.sub(r"\{\{shot ([a-z0-9-]+)\|([^}]*)\}\}", shots, page)
    # A published page shows no empty frame: a picture's place, and the frame around it, wait for the picture.
    page = re.sub(r'<div class="shot[^"]*"><!-- to come --></div>\n?\s*', "", page)
    for name, value in values.items():
        page = page.replace("{{" + name + "}}", value)
    left = re.findall(r"\{\{[^}]*\}\}", page)
    if left:
        sys.exit(f"index.html has values build.py does not fill: {', '.join(sorted(set(left)))}")

    output = Path(output)
    if output.exists():
        shutil.rmtree(output)
    (output / "screenshots").mkdir(parents=True)
    (output / "index.html").write_text(page)
    for name, source in ICONS.items():
        shutil.copy(ROOT / source, output / name)
    for name in FILES:
        shutil.copy(SITE / name, output / name)
    for path in shots.used:
        shutil.copy(path, output / "screenshots" / path.name)
    # A renamed picture or icon would leave a broken image rather than fail, so every local link is checked.
    local = re.findall(r'(?:src|href|srcset)="([^"#:]+)"', page)
    broken = [path for path in local if not (output / path).is_file() and not (output / path).is_dir()]
    if broken:
        sys.exit(f"index.html links files the page does not have: {', '.join(sorted(set(broken)))}")
    items = [appcast_item(mac, disk_image, mac_notes(releases))] if disk_image else []
    if mac_beta:
        # The beta channel's notes reach back over the betas and the releases alike, as a beta's build takes both.
        betas_and_releases = sorted((release for release in every if not release.get("draft")
                                     and (release.get("published_at") or "") <= mac_beta["published_at"]),
                                    key=lambda release: release.get("published_at") or "", reverse=True)
        items.append(appcast_item(mac_beta, beta_disk_image, mac_notes(betas_and_releases), channel="beta"))
    (output / "appcast.xml").write_text(appcast(items))
    mac_line = (f", the Mac {shown(mac)}" if mac else ", no Mac release yet")
    print(f"built the page for Linux {shown(linux)}{mac_line}, "
          f"{len([item for item in items if item])} update(s) in appcast.xml, in {output}")
    if shots.missing:
        print(f"pictures to come ({len(shots.missing)}): {', '.join(shots.missing)}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
