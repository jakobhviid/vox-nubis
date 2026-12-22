#!/usr/bin/env python3
"""The packaging check before a tag (ci/release.sh layout): what the release tarball lays out, against the Flatpak's
manifest and against the Homebrew casks that install it, so a file left out fails in seconds rather than in a tagged
build or a `brew install`.

    linux/packaging/layout-check.py MANIFEST TARBALL_STAGE [CASK ...]

TARBALL_STAGE comes from `vox-nubis-tarball.sh` with VOX_NUBIS_LAYOUT_ONLY, which lays out every file with a stand-in
for the window and builds nothing. It checks that the tarball and the Flatpak install the same files, each in its own
place (the manifest's `install` lines in the vox-nubis module, under /app; PLACES), but for those one of them alone
holds (TARBALL_ONLY, FLATPAK_ONLY); and that every file a cask names (`binary`, `artifact`, and the desktop entry its
`inreplace` edits) is in the tarball, as Homebrew stops at a missing one. Prints a line a problem, and exits 1 on any.
Adapted from Verso's (THIRD-PARTY-NOTICES.md).
"""
import fnmatch
import re
import sys
from pathlib import Path

# Where a file of the tarball is in the Flatpak, where that is not the same path under /app.
PLACES = {"libexec/vox-nubis": "/app/bin/vox-nubis"}
# The tarball's own: the launcher in front of the window, the libraries it carries, and the license notices (the
# Flatpak's runtime brings its libraries, and Flatpak needs no launcher).
TARBALL_ONLY = ["bin/vox-nubis", "libexec/lib/*", "share/doc/vox-nubis/*"]
# The top bar icon's icons: the tarball names its own folder of them to the desktop, the Flatpak exports them in hicolor.
TARBALL_ONLY += [f"share/vox-nubis/icons/dev.hviid.VoxNubis-{icon}.svg" for icon in ("symbolic", "*-symbolic", "tray*")]
# The Flatpak's own (the sound theme is a module of its own, not read here).
FLATPAK_ONLY = ["/app/share/icons/hicolor/symbolic/apps/dev.hviid.VoxNubis-*-symbolic.svg",
                "/app/share/icons/hicolor/scalable/apps/dev.hviid.VoxNubis-tray*.svg"]
# The cask's paths start with the tarball's folder, which Homebrew unpacks into the version's folder.
TOP = "vox-nubis/"


def files(root):
    """A tree's files and links, as paths from its root."""
    return {str(path.relative_to(root)) for path in Path(root).rglob("*") if path.is_file() or path.is_symlink()}


def flatpak_files(manifest):
    """The paths the manifest's vox-nubis module installs, from its `install -D... SOURCE /app/...` lines."""
    paths, inside = set(), False
    for line in Path(manifest).read_text().splitlines():
        stripped = line.strip()
        if stripped.startswith("- name:"):
            inside = stripped == "- name: vox-nubis"
            continue
        match = re.match(r"- install\s+-D\S*\s+(?:-m\s*\S+\s+)?(\S+)\s+(/app/\S+)$", stripped)
        if inside and match:
            paths.add(match.group(2))
    return paths


def cask_files(cask):
    """The paths in the tarball a cask names: its binaries' and artifacts' sources, and the file it edits."""
    text = Path(cask).read_text()
    found = re.findall(r'^\s*(?:binary|artifact)\s+"([^"]+)"', text, re.MULTILINE)
    found += re.findall(r'^\s*inreplace\s+"([^"]+)"', text, re.MULTILINE)
    return found


def main(manifest, stage, casks):
    problems = []
    tarball = files(stage)
    flatpak = flatpak_files(manifest)
    if not flatpak:
        problems.append(f"flatpak: {manifest} has no install line in its vox-nubis module (layout-check.py reads them)")
    mapped = set()
    for relative in sorted(tarball):
        if any(fnmatch.fnmatch(relative, pattern) for pattern in TARBALL_ONLY):
            continue
        place = PLACES.get(relative, "/app/" + relative)
        if place not in flatpak:
            problems.append(f"flatpak: lacks {place}, which the tarball has as {relative}")
        else:
            mapped.add(place)
    for path in sorted(flatpak - mapped):
        if not any(fnmatch.fnmatch(path, pattern) for pattern in FLATPAK_ONLY):
            problems.append(f"tarball: lacks the Flatpak's {path} (or layout-check.py, FLATPAK_ONLY, should name it)")
    for cask in casks:
        for path in cask_files(cask):
            if not path.startswith(TOP) or path[len(TOP):] not in tarball:
                problems.append(f"{Path(cask).name}: names {path}, which the tarball does not have")

    for problem in problems:
        print(problem)
    print(f"{len(tarball)} files in the tarball, {len(flatpak)} installed by the Flatpak's module, {len(casks)} "
          f"cask{'' if len(casks) == 1 else 's'}: "
          + ("they agree" if not problems else f"{len(problems)} problem{'s' if len(problems) > 1 else ''}"))
    return 1 if problems else 0


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2], sys.argv[3:]))
