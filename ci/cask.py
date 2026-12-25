#!/usr/bin/env python3
"""A Homebrew cask of Vox Nubis's moved to a build published on a channel (ci/release.sh publish; ARCHITECTURE.md,
"Releases"): reads the cask, prints it moved. Standard library only.

    ci/cask.py CASK --version VERSION BUILD --channel beta|stable --linux SHA256 [--mac SHA256] [--released]
    ci/cask.py --mac-part

Both parts take `version "VERSION,BUILD"` (2.0.0,202612251530), Homebrew's comma form, and make their URLs from it
(`version.csv`): the release's tag, v2.0.0-build.202612251530 on beta and v2.0.0 on stable, and the files' names, which
carry both (vox-nubis-2.0.0-202612251530-x86_64.tar.gz, vox-nubis-2.0.0-202612251530.dmg) and are the same on both
channels. `--linux` sets the `on_linux` part's sha256, of x86_64's tarball: builds have no aarch64 since 2.0.0
(ROADMAP.md), so a part with an `on_arm` and an `on_intel` block is made one `sha256` and `url` with `depends_on arch:
:x86_64`. `--mac` sets the `on_macos` part's, of the disk image, the part written first where the cask has none (before
`on_linux`, from `--mac-part`'s text).

`--released` takes away what keeps a cask from installing before its first release: the stable cask's `disable!` and
the two lines that say why. A placeholder's note (`# Placeholder until ...`) goes with the first version set.
"""

import argparse
import re
import sys
from pathlib import Path

REPOSITORY = "https://github.com/jakobhviid/vox-nubis"

MAC_PART = """  on_macos do
    version "0.0.0,000000000000"
    sha256 "0000000000000000000000000000000000000000000000000000000000000000"

    # The notarized app, for Apple silicon alone.
    url "{repository}/releases/download/v#{{version.csv.first}}/vox-nubis-#{{version.csv.first}}-#{{version.csv.second}}.dmg"

    # Why: the app updates itself (Sparkle, from Vox Nubis's page's signed feed), so `brew upgrade` leaves it be.
    auto_updates true
    depends_on arch: :arm64
    depends_on macos: :tahoe

    app "Vox Nubis.app"

    zap trash: [
      "~/Library/Containers/dev.hviid.VoxNubis",
      "~/Library/Group Containers/*.dev.hviid.VoxNubis",
    ]

    caveats <<~EOS
      Open Vox Nubis and sign in to your Nextcloud. It updates itself.

      Vox Nubis is an independent, unofficial project, not affiliated with,
      endorsed by, or sponsored by Nextcloud GmbH.
    EOS
  end
""".format(repository=REPOSITORY)

SHA = re.compile(r"^[0-9a-f]{64}$")
VERSION = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+$")
BUILD = re.compile(r"^[0-9]{12}$")


def part(text, name):
    """The (start, end) line indexes of the part `  on_NAME do` ... `  end`, or None."""
    lines = text.split("\n")
    start = next((index for index, line in enumerate(lines) if line == f"  on_{name} do"), None)
    if start is None:
        return None
    end = next(index for index in range(start + 1, len(lines)) if lines[index] == "  end")
    return start, end


def replace_part(text, name, body):
    lines = text.split("\n")
    start, end = part(text, name)
    return "\n".join(lines[:start + 1] + body + lines[end:])


def body_of(text, name):
    lines = text.split("\n")
    start, end = part(text, name)
    return lines[start + 1:end]


def tag_part(channel):
    """The release's tag in a URL, from the cask's version: a beta's carries the build number."""
    return "v#{version.csv.first}-build.#{version.csv.second}" if channel == "beta" else "v#{version.csv.first}"


def set_lines(body, version, build, sha, url, part_name):
    out = []
    for line in body:
        if re.match(r'^    version "[^"]*"$', line):
            line = f'    version "{version},{build}"'
        elif re.match(r'^    sha256 "[0-9a-f]+"$', line):
            line = f'    sha256 "{sha}"'
        elif re.match(r'^    url "[^"]*"$', line):
            line = url
        out.append(line)
    if url not in out or f'    sha256 "{sha}"' not in out or f'    version "{version},{build}"' not in out:
        sys.exit(f"ci/cask.py: the {part_name} part has no version, sha256 or url line to set; move it by hand")
    return out


def linux(text, version, build, channel, sha):
    """The on_linux part at VERSION,BUILD, with x86_64's tarball alone."""
    body = [line for line in body_of(text, "linux") if not re.match(r"^ +# Placeholder until ", line)]
    # An on_arm and an on_intel block: the intel one's lines, a level out, in their place, the arm one gone.
    if "    on_arm do" in body or "    on_intel do" in body:
        out, block, intel = [], None, []
        for line in body:
            if line in ("    on_arm do", "    on_intel do"):
                block = line.strip().split()[0]
                continue
            if block and line == "    end":
                if block == "on_intel":
                    out.extend(intel)
                    out.append("    depends_on arch: :x86_64")
                block = None
                continue
            if block == "on_intel":
                intel.append(line[2:] if line.startswith("      ") else line)
            elif block is None:
                out.append(line)
        body = out
        # Two blocks side by side left one blank line too many at their seam.
        body = [line for index, line in enumerate(body) if not (line == "" and index > 0 and body[index - 1] == "")]
    body = [line.replace("(x86_64 and aarch64)", "(x86_64)") for line in body]
    url = (f'    url "{REPOSITORY}/releases/download/{tag_part(channel)}/'
           'vox-nubis-#{version.csv.first}-#{version.csv.second}-x86_64.tar.gz"')
    return replace_part(text, "linux", set_lines(body, version, build, sha, url, "on_linux"))


def mac(text, version, build, channel, sha):
    """The on_macos part at VERSION,BUILD; written first where there is none."""
    if part(text, "macos") is None:
        text = with_mac_part(text)
    body = [line for line in body_of(text, "macos") if not re.match(r"^ +# Placeholder until ", line)]
    url = (f'    url "{REPOSITORY}/releases/download/{tag_part(channel)}/'
           'vox-nubis-#{version.csv.first}-#{version.csv.second}.dmg"')
    return replace_part(text, "macos", set_lines(body, version, build, sha, url, "on_macos"))


def with_mac_part(text):
    """The cask with MAC_PART before its on_linux part, and the note on why it had Linux's alone made the note on why
    one cask serves both."""
    token = re.search(r'^cask "(.*)" do$', text, re.MULTILINE).group(1)
    lines, out, skipping = text.split("\n"), [], False
    for line in lines:
        if line.startswith("  # Why a part for Linux alone: "):
            out.append(f"  # Why one cask for both systems: `brew install --cask jakobhviid/tap/{token}` is the one command on")
            out.append("  # either. Each part has a version of its own, as a release carries the Mac only when it was built for it.")
            skipping = True
            continue
        if skipping and line.startswith("  # "):
            continue
        skipping = False
        if line == "  on_linux do":
            out.extend(MAC_PART.rstrip("\n").split("\n"))
        out.append(line)
    return "\n".join(out)


def released(text):
    """Without the stable cask's `disable!` and the two lines that say why, the blank lines left folded to one."""
    lines = [line for line in text.split("\n") if not (line.startswith("  # Why disabled: ")
             or line == "  # The first stable release's bump takes this away."
             or line.startswith("  disable! "))]
    return "\n".join(line for index, line in enumerate(lines)
                     if not (line == "" and index > 0 and lines[index - 1] == ""))


def main():
    if sys.argv[1:] == ["--mac-part"]:
        print(f'cask "vox-nubis" do\n{MAC_PART}end')
        return
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("cask")
    parser.add_argument("--version", nargs=2, metavar=("VERSION", "BUILD"), required=True)
    parser.add_argument("--channel", choices=("beta", "stable"), required=True)
    parser.add_argument("--linux", metavar="SHA256", required=True)
    parser.add_argument("--mac", metavar="SHA256")
    parser.add_argument("--released", action="store_true")
    options = parser.parse_args()
    version, build = options.version
    if not VERSION.match(version) or not BUILD.match(build):
        sys.exit(f"ci/cask.py: {version} {build} is not a version (X.Y.Z) and a build number")
    for sha in [options.linux] + ([options.mac] if options.mac else []):
        if not SHA.match(sha):
            sys.exit(f"ci/cask.py: {sha} is not a sha256")
    text = Path(options.cask).read_text()
    text = linux(text, version, build, options.channel, options.linux)
    if options.mac:
        text = mac(text, version, build, options.channel, options.mac)
    if options.released:
        text = released(text)
    sys.stdout.write(text if text.endswith("\n") else text + "\n")


if __name__ == "__main__":
    main()
