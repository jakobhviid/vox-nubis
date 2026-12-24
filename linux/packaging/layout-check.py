#!/usr/bin/env python3
"""The packaging check (ci/release.sh layout, and `flatpak` before a bundle is attached): what the release tarball lays
out, against the Flatpak's manifest or a built Flatpak, and against the Homebrew casks that install it, so a file left
out fails in seconds rather than in a tagged build or a `brew install`.

    linux/packaging/layout-check.py MANIFEST TARBALL [CASK ...]
    linux/packaging/layout-check.py --bundle FLATPAK_FILES TARBALL

TARBALL is the tarball's folder, `vox-nubis/`, as `vox-nubis-tarball.sh` with VOX_NUBIS_LAYOUT_ONLY lays it out (every
file, with a stand-in for the window, nothing built), or a built `vox-nubis-x86_64.tar.gz`. The first form checks that
the tarball and the Flatpak install the same files, each in its own place (the manifest's `install` lines in the
vox-nubis module, under /app, and its `po/i18n.py` lines: the desktop entry, and a catalog for each language in po/;
PLACES), but for those one of them alone holds (TARBALL_ONLY, FLATPAK_ONLY); that every
file a cask names (`binary`, `artifact`, and the desktop entry its `inreplace` edits) is in the tarball, as Homebrew
stops at a missing one; and that every screenshot the AppStream metadata names is in this repository, at the path its
URL gives. With --bundle, the files of a built Flatpak (FLATPAK_FILES, a bundle's `files/`, which is /app) take the
manifest's place, the other modules' files among them (BUNDLE_ONLY); and against a built tarball, every file both carry
but the window must be the same, byte for byte, so the two of one release say the same (the AppStream metadata with
its `<releases>` above all). Prints a line a problem, and exits 1 on any. Adapted from Verso's (THIRD-PARTY-NOTICES.md).
"""
import fnmatch
import re
import sys
import tarfile
from pathlib import Path

# Where a file of the tarball is in the Flatpak, where that is not the same path under /app.
PLACES = {"libexec/vox-nubis": "/app/bin/vox-nubis"}
# The tarball's own: the launcher in front of the window, and the license notices (Flatpak needs no launcher).
TARBALL_ONLY = ["bin/vox-nubis", "share/doc/vox-nubis/*"]
# The top bar icon's icons: the tarball names its own folder of them to the desktop, the Flatpak exports them in hicolor.
TARBALL_ONLY += [f"share/vox-nubis/icons/dev.hviid.VoxNubis-{icon}.svg" for icon in ("symbolic", "*-symbolic", "tray*")]
# The Flatpak's own (the sound theme is a module of its own, not read here).
FLATPAK_ONLY = ["/app/share/icons/hicolor/symbolic/apps/dev.hviid.VoxNubis-*-symbolic.svg",
                "/app/share/icons/hicolor/scalable/apps/dev.hviid.VoxNubis-tray*.svg"]
# A built Flatpak's own besides: the other modules' (the sound theme, with its license; libspelling, which the tarball
# takes from the system, with its catalogs), and what flatpak-builder adds: the manifest, the composed AppStream
# catalog, and every module's license files gathered under the app's ID.
BUNDLE_ONLY = ["/app/share/sounds/freedesktop/*", "/app/share/licenses/sound-theme-freedesktop/*", "/app/manifest.json",
               "/app/lib/libspelling-1.so*", "/app/share/locale/*/LC_MESSAGES/libspelling.mo",
               "/app/share/app-info/*", "/app/share/swcatalog/*", "/app/share/licenses/dev.hviid.VoxNubis/*"]
# The cask's paths start with the tarball's folder, which Homebrew unpacks into the version's folder.
TOP = "vox-nubis/"
# The AppStream metadata, in the tarball, and where its screenshots' URLs point: this repository's default branch.
METAINFO = "share/metainfo/dev.hviid.VoxNubis.metainfo.xml"
SCREENSHOTS = "https://raw.githubusercontent.com/jakobhviid/vox-nubis/main/"
REPOSITORY = Path(__file__).resolve().parents[2]
# The languages with a catalog, each of which `po/i18n.py mo` compiles.
CATALOGS = sorted(path.stem for path in (REPOSITORY / "po").glob("*.po"))


class Tarball:
    """The tarball's files, from its laid-out folder or from the built archive, and their contents."""

    def __init__(self, path):
        self.path = Path(path)
        self.packed = self.path.is_file()
        if self.packed:
            self.archive = tarfile.open(self.path)
            self.members = {member.name[len(TOP):]: member for member in self.archive.getmembers()
                            if member.name.startswith(TOP) and (member.isfile() or member.issym())}
            self.files = set(self.members)
        else:
            self.files = files(self.path)

    def read(self, relative):
        if self.packed:
            return self.archive.extractfile(self.members[relative]).read()
        return (self.path / relative).read_bytes()


def files(root):
    """A tree's files and links, as paths from its root."""
    return {str(path.relative_to(root)) for path in Path(root).rglob("*") if path.is_file() or path.is_symlink()}


def screenshots(metainfo):
    """The problems with the screenshots the AppStream metadata names: a URL elsewhere, or a file this tree lacks."""
    problems = []
    for url in re.findall(r"<image[^>]*>([^<]+)</image>", metainfo):
        if not url.startswith(SCREENSHOTS):
            problems.append(f"metainfo: screenshot {url} is not under {SCREENSHOTS}")
        elif not (REPOSITORY / url[len(SCREENSHOTS):]).is_file():
            problems.append(f"metainfo: screenshot {url} names {url[len(SCREENSHOTS):]}, which this tree lacks")
    return problems


def flatpak_files(manifest):
    """The paths the manifest's vox-nubis module installs, from its `install -D... SOURCE /app/...` lines, and its
    `po/i18n.py` lines: `desktop SOURCE /app/...` writes the one file, and `mo /app/...` a catalog for each language
    with one in po/ (CATALOGS)."""
    paths, inside = set(), False
    for line in Path(manifest).read_text().splitlines():
        stripped = line.strip()
        if stripped.startswith("- name:"):
            inside = stripped == "- name: vox-nubis"
            continue
        if not inside:
            continue
        match = re.match(r"- install\s+-D\S*\s+(?:-m\s*\S+\s+)?(\S+)\s+(/app/\S+)$", stripped)
        if match:
            paths.add(match.group(2))
        match = re.match(r"- python3 (?:-I )?po/i18n\.py desktop \S+ (/app/\S+)$", stripped)
        if match:
            paths.add(match.group(1))
        match = re.match(r"- python3 (?:-I )?po/i18n\.py mo (/app/\S+)$", stripped)
        if match:
            paths.update(f"{match.group(1)}/{language}/LC_MESSAGES/vox-nubis.mo" for language in CATALOGS)
    return paths


def cask_files(cask):
    """The paths in the tarball a cask names: its binaries' and artifacts' sources, and the file it edits."""
    text = Path(cask).read_text()
    found = re.findall(r'^\s*(?:binary|artifact)\s+"([^"]+)"', text, re.MULTILINE)
    found += re.findall(r'^\s*inreplace\s+"([^"]+)"', text, re.MULTILINE)
    return found


def compare(tarball, flatpak, flatpak_only, problems):
    """The tarball's files against the Flatpak's paths: each in its place, but for those one of them alone holds."""
    mapped = {}
    for relative in sorted(tarball.files):
        if any(fnmatch.fnmatch(relative, pattern) for pattern in TARBALL_ONLY):
            continue
        place = PLACES.get(relative, "/app/" + relative)
        if place not in flatpak:
            problems.append(f"flatpak: lacks {place}, which the tarball has as {relative}")
        else:
            mapped[place] = relative
    for path in sorted(flatpak - set(mapped)):
        if not any(fnmatch.fnmatch(path, pattern) for pattern in flatpak_only):
            problems.append(f"tarball: lacks the Flatpak's {path} (or layout-check.py, FLATPAK_ONLY, should name it)")
    return mapped


def main(manifest, stage, casks):
    problems = []
    tarball = Tarball(stage)
    flatpak = flatpak_files(manifest)
    if not flatpak:
        problems.append(f"flatpak: {manifest} has no install line in its vox-nubis module (layout-check.py reads them)")
    compare(tarball, flatpak, FLATPAK_ONLY, problems)
    for cask in casks:
        for path in cask_files(cask):
            if not path.startswith(TOP) or path[len(TOP):] not in tarball.files:
                problems.append(f"{Path(cask).name}: names {path}, which the tarball does not have")
    if METAINFO in tarball.files:
        problems += screenshots(tarball.read(METAINFO).decode())
    else:
        problems.append(f"tarball: lacks {METAINFO}")

    return report(problems, f"{len(tarball.files)} files in the tarball, {len(flatpak)} installed by the Flatpak's "
                  f"module, {len(casks)} cask{'' if len(casks) == 1 else 's'}")


def main_bundle(folder, stage):
    problems = []
    tarball = Tarball(stage)
    flatpak = {"/app/" + relative for relative in files(folder)}
    mapped = compare(tarball, flatpak, FLATPAK_ONLY + BUNDLE_ONLY, problems)
    same = 0
    if tarball.packed:
        # The window is built twice, once a package; everything else both carry is the same file.
        for place, relative in sorted(mapped.items()):
            if relative in PLACES:
                continue
            if (Path(folder) / place[len("/app/"):]).read_bytes() != tarball.read(relative):
                problems.append(f"flatpak: {place} differs from the tarball's {relative}")
            else:
                same += 1
    return report(problems, f"{len(tarball.files)} files in the tarball, {len(flatpak)} in the Flatpak"
                  + (f", {same} the same in both" if tarball.packed else ""))


def report(problems, counts):
    for problem in problems:
        print(problem)
    print(f"{counts}: " + ("they agree" if not problems
                           else f"{len(problems)} problem{'s' if len(problems) > 1 else ''}"))
    return 1 if problems else 0


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--bundle":
        sys.exit(main_bundle(sys.argv[2], sys.argv[3]))
    if len(sys.argv) < 3 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2], sys.argv[3:]))
