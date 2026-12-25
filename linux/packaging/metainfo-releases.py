#!/usr/bin/env python3
"""A build's `<releases>` in the AppStream metadata (ci/release.sh build; ARCHITECTURE.md, "Releases"): written into
METAINFO as the build is made, never by hand, so the tarball and the Flatpak of one build carry the same list.

    linux/packaging/metainfo-releases.py METAINFO [--notes NOTES] [--details URL [--unpublished]] TAG=DATE ...

Each TAG=DATE is a release, newest first (v0.1.0=2027-01-15). A pre-release (v0.1.0-beta.2) is a `development` release,
its version written with a tilde (0.1.0~beta.2), so it sorts before its release, as AppStream compares versions; a
build names its own version without a channel (v2.0.0), as the same files go to beta and to stable. The first release
takes its description from NOTES, the Markdown ci/release-notes.sh prints ("### New", then "- " lines); with
--details, each release links to URL followed by its tag, but the first where --unpublished says it is the build's
own, whose release page is not there yet. A `<releases>` already in METAINFO is replaced.
"""
import argparse
import re
import sys
from pathlib import Path
from xml.sax.saxutils import escape

INDENT = "  "


def description(notes):
    """The notes' Markdown as AppStream's description markup: headings as paragraphs, list items as a list."""
    lines, items = [], []

    def close_list():
        if items:
            lines.append("<ul>")
            lines.extend(f"{INDENT}<li>{item}</li>" for item in items)
            lines.append("</ul>")
            items.clear()

    for raw in notes.splitlines():
        text = raw.strip()
        if not text:
            continue
        # AppStream's description has no inline code: the backticks go, the words stay.
        if text.startswith("- "):
            items.append(escape(text[2:].replace("`", "")))
            continue
        close_list()
        heading = re.match(r"#+\s+(.*)", text)
        lines.append(f"<p>{escape((heading.group(1) + ':') if heading else text).replace('`', '')}</p>")
    close_list()
    return lines


def releases_block(releases, notes, details, unpublished=False):
    lines = [f"{INDENT}<releases>"]
    for index, (tag, date) in enumerate(releases):
        version = tag[1:] if tag.startswith("v") else tag
        kind = ""
        if "-" in version:
            version = version.replace("-", "~", 1)
            kind = ' type="development"'
        inner = []
        if index == 0 and notes:
            body = description(notes)
            if body:
                inner += [f"{INDENT * 3}<description>"] + [f"{INDENT * 4}{line}" for line in body]
                inner += [f"{INDENT * 3}</description>"]
        if details and not (index == 0 and unpublished):
            inner.append(f'{INDENT * 3}<url type="details">{escape(details + tag)}</url>')
        opening = f'{INDENT * 2}<release version="{escape(version)}" date="{date}"{kind}'
        if inner:
            lines += [opening + ">"] + inner + [f"{INDENT * 2}</release>"]
        else:
            lines.append(opening + "/>")
    lines.append(f"{INDENT}</releases>")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("metainfo")
    parser.add_argument("--notes")
    parser.add_argument("--details")
    parser.add_argument("--unpublished", action="store_true")
    parser.add_argument("releases", nargs="+")
    arguments = parser.parse_args()
    releases = []
    for release in arguments.releases:
        match = re.fullmatch(r"(v?[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.]+)?)=([0-9]{4}-[0-9]{2}-[0-9]{2})", release)
        if not match:
            sys.exit(f"metainfo-releases.py: {release} is not TAG=YYYY-MM-DD")
        releases.append(match.groups())
    notes = Path(arguments.notes).read_text() if arguments.notes else ""
    path = Path(arguments.metainfo)
    text = re.sub(r"[ \t]*<releases>.*?</releases>[ \t]*\n", "", path.read_text(), flags=re.DOTALL)
    if "</component>" not in text:
        sys.exit(f"metainfo-releases.py: {path} has no </component>")
    text = text.replace("</component>", releases_block(releases, notes, arguments.details, arguments.unpublished) + "</component>", 1)
    path.write_text(text)


if __name__ == "__main__":
    main()
