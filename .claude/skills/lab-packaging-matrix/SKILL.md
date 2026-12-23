---
name: lab-packaging-matrix
description: Use before or after a release, or after changing how Vox Nubis is packaged or installed (linux/packaging/, the launcher, the desktop entry, the icons, README.md's install lines, the Flatpak), to check that the tarball installs as README.md says and starts on Fedora 44, Ubuntu 26.04 and Arch at once, that Ubuntu 24.04 gets the launcher's reason, and that the Flatpak installs and starts on Ubuntu 24.04, in throwaway containers on the Incus lab host (lab/packaging/). Also the aarch64 tarball, built and checked under qemu in a lab VM (lab/packaging/aarch64.sh). Adapted from Verso's lab-packaging-matrix skill.
---

# The packaging matrix

Read AGENTS.md, "Testing on Erebus", first: its rules apply here too. From a worktree of this repository, set
`EREBUS_DIR` (the scripts look for `erebus` beside the checkout, which a worktree is not).

```sh
ci/release.sh internal                                        # the tarball from HEAD, in target/dist/internal
linux/packaging/flatpak/build.sh target/dist/internal         # the Flatpak from HEAD, beside it
lab/packaging/matrix.sh --dist target/dist/internal           # those, on every row
lab/packaging/matrix.sh                                       # the latest release's, a beta too
lab/packaging/matrix.sh v0.1.0-beta.5 fedora/44 ubuntu/24.04  # one tag, chosen rows
```

- **One row per distribution,** each from an ephemeral container named `ind-vox-pkg-<row><LAB_SUFFIX>`, with a
  `user.expires` three hours ahead, deleted when it stops at the end. Give `LAB_SUFFIX` (`-2`) when another agent runs
  the matrix at the same time. The exit code fails when any row fails; each row's log is in `/tmp/vox-matrix.*/`. All
  five rows take about 4 minutes; the Flatpak's, which downloads GNOME's runtime, is the longest.
- **What is checked** is decided per row by `install-test.sh`, which says so in its header:
  - `fedora/44`, `ubuntu/26.04`, `archlinux`: the libraries a GNOME desktop has (GTK 4, libadwaita, GStreamer's base
    plugins), then README.md's lines for the tarball (the first `sh` block after **The tarball**, from this checkout)
    run as a user, `tester`. The launcher goes into the window (`--version` says the release's version), `ldd` finds
    every library, the app grid's entry runs the install's launcher, both icons are in tester's icon theme, and the
    window keeps running for 10 seconds under a headless weston with a session bus.
  - `ubuntu/24.04` (too old, glibc 2.39): README.md's lines unpack it, and the launcher says why and exits with 1,
    without libadwaita and with 24.04's.
  - `flatpak:ubuntu/24.04`: the Flatpak installs for tester with GNOME's runtime from Flathub, says its version and
    keeps its window running for 10 seconds. Its container has `security.nesting` for the sandbox. Releases up to
    0.1.0-beta.5 have no Flatpak, so this row fails on them: leave it out (`matrix.sh v0.1.0-beta.5 fedora/44 ...`).
- **A release's files** come from `jakobhviid/vox-nubis`'s GitHub release through `gh`, checked against its
  `SHA256SUMS`, so the tag must be there.
- **Not in the matrix:** a desktop. Notifications, the top bar icon, sign-in and calls need a GNOME session: install
  the same way in a GNOME VM of that distribution (`GNOME_DISTRO=ubuntu/26.04` or `archlinux` with
  `lab/gnome-vm/up.sh`, the `lab-desktop-vm` skill). Homebrew's casks are not in it either: in such a VM, as tester,
  make `/home/linuxbrew/.linuxbrew` tester's as root (tester has no sudo), run Homebrew's install script with
  `NONINTERACTIVE=1`, then `brew install --cask jakobhviid/tap/vox-nubis@beta`.

## aarch64

The release workflow builds aarch64 on GitHub's arm runners. Here, `lab/packaging/aarch64.sh` builds and checks it in
a Fedora 44 VM on Erebus (`ind-vox-arm-1`, 8 vCPUs, with a `user.expires`) that runs arm64 containers through
qemu-user:

```sh
lab/packaging/aarch64.sh tarball target/arm                # the tarball from this tree, under qemu
lab/packaging/aarch64.sh run fedora:44 target/arm/vox-nubis-aarch64.tar.gz      # install-test.sh, arm64
lab/packaging/aarch64.sh run ubuntu:26.04 target/arm/vox-nubis-aarch64.tar.gz
lab/packaging/aarch64.sh flatpak target/arm                # the Flatpak from HEAD, longer still
lab/packaging/aarch64.sh down                              # delete the VM
```

The build keeps cargo's target folder in the VM: from nothing it takes about an hour, and where only Vox Nubis's own
crates changed about half an hour (the window's crate with LTO, on one core). The VM has 12 GiB; once, with Erebus
busy, it stopped in the middle of a build, and `tarball` again took it up from the kept target folder. `run` checks in a
container without a desktop the same way as the rows above, but slower under qemu.

When a row fails, rerun just that row, then look inside a kept container: launch one without `--ephemeral` (with a
`user.expires`), push the files, README.md and `install-test.sh` as `matrix.sh` does, run it by hand, and delete the
container after.
