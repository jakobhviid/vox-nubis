#!/usr/bin/env python3
"""Build Vox Nubis's page (jakob.hviid.phd/vox-nubis) for the releases there are: site/index.html with each platform's
version and how to install it, and appcast.xml, Sparkle's feed for the Mac's updates, written into an output folder to
be served as it is (the pages workflow). Standard library only. Adapted from Verso's site/build.py.

    gh api 'repos/jakobhviid/vox-nubis/releases?per_page=30' > releases.json
    site/build.py releases.json OUTPUT

site/build-latest.sh gathers releases.json and runs this. Linux's files come from the newest published release that
carries the tarball, and the Mac's disk image from the newest one that carries a disk image with its update file
(ci/sign-mac-update.sh); without one, the page shows the Mac as coming, so it never offers a file that is not there.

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
ICON = "linux/packaging/icons/dev.hviid.VoxNubis.svg"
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


def released(release, kind):
    return (f'<p class="when">{kind} {html.escape(shown(release))}, {html.escape(day(release["published_at"]))}: '
            f'{link(release["html_url"], "its notes and files")}</p>')


def main(releases_file, output):
    every = json.loads(Path(releases_file).read_text())
    releases = published(every)
    linux, tarball = newest_with(releases, TARBALL)
    if linux is None:
        sys.exit(f"no published release in {releases_file} carries {TARBALL}")
    mac, disk_image = newest_mac(releases)
    linux_beta, _ = newest_beta(every, linux, lambda betas: newest_with(betas, TARBALL))
    mac_beta, beta_disk_image = newest_beta(every, mac, newest_mac)

    linux_card = (
        released(linux, "Release")
        + '<p>With <a href="https://brew.sh">Homebrew</a>, which keeps it up to date:</p>'
        '<pre><code>brew install --cask jakobhviid/tap/vox-nubis</code></pre>'
        '<p>Or download it: '
        f'{link(tarball, "the tarball")} (x86_64), which needs '
        'Fedora 44, Ubuntu 26.04 or newer, or Arch, or '
        f'{link(asset_url(linux, FLATPAK), "the Flatpak")} for older systems.</p>'
    )
    if linux_beta:
        linux_card += (released(linux_beta, "Beta") + '<pre><code>brew install --cask jakobhviid/tap/vox-nubis@beta'
                       '</code></pre>')
    if disk_image:
        mac_card = (
            released(mac, "Release")
            + f'<p><a class="button" href="{html.escape(disk_image)}">Download for the Mac</a></p>'
            '<p>For macOS 26 or later, on Apple silicon, signed and notarized. Open the disk image and drag '
            'Vox Nubis into Applications; it updates itself. Or with Homebrew:</p>'
            '<pre><code>brew install --cask jakobhviid/tap/vox-nubis</code></pre>'
        )
    else:
        mac_card = '<p class="when">Coming</p><p>Vox Nubis for the Mac is being finished. It will come as a disk image, ' \
                   'signed and notarized by Apple, and with Homebrew.</p>'
    if mac_beta:
        mac_card += (released(mac_beta, "Beta")
                     + f'<p>{link(beta_disk_image, "The beta’s disk image")}, or '
                     '<code>brew install --cask jakobhviid/tap/vox-nubis@beta</code>. A beta updates itself to the next '
                     'beta or release.</p>')

    page = (SITE / "index.html").read_text()
    values = {"page": PAGE, "repository": REPOSITORY, "linux": linux_card, "macos": mac_card}
    for name, value in values.items():
        page = page.replace("{{" + name + "}}", value)
    left = re.findall(r"\{\{[^}]*\}\}", page)
    if left:
        sys.exit(f"index.html has values build.py does not fill: {', '.join(sorted(set(left)))}")

    output = Path(output)
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    (output / "index.html").write_text(page)
    shutil.copy(ROOT / ICON, output / "icon.svg")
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


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
