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

Both parts get the steps that restart a running Vox Nubis as the new version, where they lack them: the `on_linux`
part's postflight asks it (`vox-nubis --restart-for-update`), the `on_macos` part quits it for Homebrew to open again.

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
{mac_restart}
    zap trash: [
      "~/Library/Containers/dev.hviid.VoxNubis",
      "~/Library/Group Containers/*.dev.hviid.VoxNubis",
    ]

    caveats <<~EOS
      Open Vox Nubis and sign in to your Nextcloud. It updates itself, and
      restarts as the new version once an update is ready (after a call).

      Vox Nubis is an independent, unofficial project, not affiliated with,
      endorsed by, or sponsored by Nextcloud GmbH.
    EOS
  end
""".format(repository=REPOSITORY, mac_restart="{mac_restart}")

# A running Vox Nubis restarts as the new version after an upgrade (ARCHITECTURE.md, "Restarting for an update"). On
# the Mac, Homebrew quits the app named here and opens it again where it ran (the app keeps its mode); Sparkle updates
# it otherwise.
MAC_RESTART = """
    # Why: an upgrade (`--greedy`, as the app updates itself) quits a running Vox Nubis and opens it again, so the
    # old version does not run on for days.
    uninstall quit: "dev.hviid.VoxNubis"
"""
MAC_PART = MAC_PART.replace("{mac_restart}", MAC_RESTART)

# On Linux the new version asks a running one to restart (after its call), in the mode it ran in.
LINUX_RESTART = """    # Why: Homebrew swaps the files while a running Vox Nubis goes on as the old version, for days where the
    # computer is seldom restarted. The new version asks it to restart, after its call where one is going, with its
    # window or in the background as it ran; one not running is not started. The bus is reached from the sandbox
    # (`network_access`), and the running app, not this step, starts the new version.
    run "/bin/sh",
        args:           ["-c", "{{HOMEBREW_PREFIX}}/bin/vox-nubis --restart-for-update"],
        network_access: true,
        print_stdout:   true,
        must_succeed:   false
"""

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
    body = stanza_groups(body)
    url = (f'    url "{REPOSITORY}/releases/download/{tag_part(channel)}/'
           'vox-nubis-#{version.csv.first}-#{version.csv.second}-x86_64.tar.gz"')
    return replace_part(text, "linux", with_linux_restart(set_lines(body, version, build, sha, url, "on_linux")))


def stanza_groups(body):
    """The part's lines grouped as `brew style` wants (Cask/StanzaGrouping): version and sha256 with url in one
    group, no blank line inside it; `depends_on` a group of its own after it."""
    out = []
    for index, line in enumerate(body):
        if line == "" and out and out[-1].startswith("    version ") and index + 1 < len(body) \
                and body[index + 1].startswith("    sha256 "):
            continue
        if line.startswith("    depends_on ") and out and out[-1].startswith("    url "):
            out.append("")
        out.append(line)
    return out


LINUX_CAVEAT = ["      After an upgrade, a running Vox Nubis restarts as the new version,",
                "      after its call where one is going."]
MAC_CAVEAT = ["      Open Vox Nubis and sign in to your Nextcloud. It updates itself, and",
              "      restarts as the new version once an update is ready (after a call)."]


def with_linux_restart(body):
    """The on_linux part's lines with LINUX_RESTART last in its postflight_steps, and its caveat, where it has not."""
    calls = "      Calls use the system's GStreamer and its sound server."
    if calls in body and LINUX_CAVEAT[0] not in body:
        at = body.index(calls) + 1
        body = body[:at] + LINUX_CAVEAT + body[at:]
    if any("--restart-for-update" in line for line in body) or "    postflight_steps do" not in body:
        return body
    start = body.index("    postflight_steps do")
    end = next(index for index in range(start + 1, len(body)) if body[index] == "    end")
    return body[:end] + ["", *(f"  {line}" if line else line for line in LINUX_RESTART.rstrip("\n").split("\n"))] + body[end:]


def with_mac_restart(body):
    """The on_macos part's lines with MAC_RESTART after its app, and its caveat, where it has not."""
    opening = "      Open Vox Nubis and sign in to your Nextcloud. It updates itself."
    if opening in body:
        at = body.index(opening)
        body = body[:at] + MAC_CAVEAT + body[at + 1:]
    if any(line.startswith("    uninstall quit:") for line in body) or '    app "Vox Nubis.app"' not in body:
        return body
    at = body.index('    app "Vox Nubis.app"') + 1
    return body[:at] + MAC_RESTART.rstrip("\n").split("\n") + body[at:]


def mac(text, version, build, channel, sha):
    """The on_macos part at VERSION,BUILD; written first where there is none."""
    if part(text, "macos") is None:
        text = with_mac_part(text)
    body = [line for line in body_of(text, "macos") if not re.match(r"^ +# Placeholder until ", line)]
    url = (f'    url "{REPOSITORY}/releases/download/{tag_part(channel)}/'
           'vox-nubis-#{version.csv.first}-#{version.csv.second}.dmg"')
    return replace_part(text, "macos", with_mac_restart(set_lines(body, version, build, sha, url, "on_macos")))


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
