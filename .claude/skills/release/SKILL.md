---
name: release
description: Use to cut or check a release of Vox Nubis, or when the maintainer asks to "make a beta", "make a stable release", "build the tarball" or "build the Flatpak" - the three stages (internal, untagged; the beta from develop; stable from main), each one command of ci/release.sh (internal, beta, stable) that ends in a line a step, what each checks and builds, the release workflow a tag starts (the tarball, the Flatpak, the AppStream `<releases>`), the Homebrew casks it moves, and the release's traps. AGENTS.md, "Versioning", has the rules; this is the procedure. Adapted from Verso's release skill.
---

# Releasing Vox Nubis

AGENTS.md, "Versioning", has the rules: the three stages, what passes before each, who decides, what may come between
a beta and its release; ARCHITECTURE.md, "Releases" and "Packaging", the decisions. Each stage is one command, run
from the main checkout on the workstation; `--dry-run` prints its steps and runs none. Each ends in a summary, a line
a step (ok, failed or skipped, its time and its log in `target/release-logs/STAGE-WHEN/`), with a failed step's error
lines quoted. A failed step skips the steps after it. Linux is the only platform released; the Mac joins with M3
(ROADMAP.md).

## The commands

| The maintainer asks | Command | What it does |
|---|---|---|
| "build the tarball", "try it in the VM" | `ci/release.sh internal [--vm]` | Internal testing, no tag |
| "make a beta" | `ci/release.sh beta` | Checked, tagged, built and published by the release workflow |
| "make a stable release" | `ci/release.sh stable` | The release, from the last published beta |

**`internal`** builds the tarball from a clean HEAD into `target/dist/internal/`, after clippy and the tests where Rust
changed since the last internal build (`target/release-state/internal-linux`, else the last tag); with `--vm` it
unpacks it into `/opt/vox-nubis` in the GNOME lab VM (`ind-vox-gnome-1`, or `GNOME_VM`), which must be up (the
`lab-desktop-vm` skill); run it there as `/opt/vox-nubis/bin/vox-nubis`. The state is written only when the run passed.

**`beta`**, on a clean `develop`, numbers the next beta (`v0.1.0-beta.1` before the first tag, then
`v<ci/version.sh>-beta.N`) and runs: `check` (the gate, the portable crates for macOS, the chat's contract tests
against the lab's Nextcloud on Erebus), `layout` (below), `git push origin develop`, `tag` (signed, pushed), then
`watch`, which follows the release workflow's run for the tag until it ends. It says so where no internal build was
made of what ships at the commit.

**`stable`** takes the last published beta's commit, or `develop`'s head where only what does not ship changed since
it (`unshipped` in the script), checks it unless that commit passed already, pushes it to `main`, tags it (`tag VERSION
COMMIT`; a release stopped after its tag goes on from it), and follows the workflow.

The steps run alone too: `ci/release.sh` (the next version and its notes), `check [REF]`, `layout [BUNDLE]`, `tag
[VERSION [COMMIT]]`, `build TAG`, `flatpak TAG [BUNDLE]`, `publish TAG`, `watch TAG` (`ci/release.sh --help`).

## The release workflow

A pushed `v*` tag starts `.github/workflows/release.yml`:
1. **`linux`**, in a `fedora:44` container: `ci/release.sh build TAG`, which writes the release's `<releases>` into the
   AppStream metadata of a worktree of the tag (`linux/packaging/metainfo-releases.py`), then builds the tarball from
   it (`linux/packaging/vox-nubis-tarball.sh`, built as the tag's version), `SHA256SUMS`, and the draft release with
   both, titled "Vox Nubis VERSION (Linux)", its notes since the last stable release (none for the first beta: it
   points to the README's Status), a pre-release for a beta; and the Flatpak's source from the same worktree into
   `target/dist/TAG/flatpak/` (the archive with the crates and that metadata, and the manifest with the archive's
   sha256), which the job uploads with the tarball as the run's artifact `flatpak-source`.
2. **`flatpak`**, in the image of `flatpak/flatpak-github-actions` (pinned by digest, GNOME 51's runtime and SDK in
   it): the action (pinned by commit) builds the bundle from that source, `vox-nubis-x86_64.flatpak` with Flathub as
   its runtime's home, and keeps it as the run's artifact; then `ci/release.sh flatpak TAG vox-nubis-x86_64.flatpak`
   holds its files to the tarball's (`layout-check.py --bundle`: the same files, each the same bytes but the window),
   adds its line to `SHA256SUMS` and uploads both to the draft.
3. **`publish`**: `ci/release.sh publish TAG`, which refuses a draft without the bundle or with a `SHA256SUMS` that
   lacks either line, then publishes the draft (a beta as a pre-release and never Latest, a
   stable release as Latest) and moves the casks in `jakobhviid/homebrew-tap`: `vox-nubis@beta` for every release,
   `vox-nubis` too for a stable one, each commit named `vox-nubis@beta 0.1.0-beta.1` on the tap's `main`, the tap's
   README list made again with its `scripts/gen-readme.py`. It pushes with the `TAP_DEPLOY_KEY` secret; without it, a
   warning, and the casks stay.

By hand, `gh workflow run release.yml -f tag=TAG` builds a tag again (delete its draft first), and `-f dry_run=true`
builds and changes nothing, the bundle kept as the run's artifact. GitHub runs a workflow by hand, or finds it by its
file, only once it is on the default branch (`main`): until the first stable release, run `build TAG`, `flatpak TAG`
and `publish TAG` here instead, and `watch` looks the run up by the workflow's name. Here `flatpak TAG` builds the
bundle itself, with `linux/packaging/flatpak/build.sh --from target/dist/TAG/flatpak` (podman, privileged; the
runtime and SDK kept in `~/.cache/vox-nubis-flatpak`), and reads it with `ostree`, which Silverblue has.

## The pieces

- **The tarball** (`vox-nubis-x86_64.tar.gz`, a prefix `vox-nubis/`): `bin/vox-nubis`, the launcher, which checks glibc
  2.43 and libadwaita 1.8 and then runs `libexec/vox-nubis`; libvpx in `libexec/lib/`; the desktop entry, the AppStream
  metadata and the icons in `share/`; the licenses in `share/doc/vox-nubis/`. The script checks every library is found
  and that `bin/vox-nubis --version` says the version it was built as.
- **The Flatpak** (`vox-nubis-x86_64.flatpak`): a bundle of `linux/packaging/flatpak/dev.hviid.VoxNubis.yml`, the
  GNOME 51 runtime's, which `flatpak install --user ./vox-nubis-x86_64.flatpak` fetches from Flathub, for systems the
  tarball's glibc 2.43 does not reach. ARCHITECTURE.md, "Vox Nubis as a Flatpak".
- **`<releases>`** in the AppStream metadata is never in git: `build` writes it into the worktree it builds from
  (ARCHITECTURE.md, "Releases"). A beta's version there is `0.1.0~beta.2`, so it sorts before its release.
- **`ci/release.sh layout`:** the tarball's files laid out in the toolbox with a stand-in for the window
  (`VOX_NUBIS_LAYOUT_ONLY`), held against the Flatpak manifest's `install` lines and the casks of the tap's clone beside
  this checkout (`../homebrew-tap`, or `VOX_NUBIS_TAP_DIR`) by `linux/packaging/layout-check.py`, in seconds, and the
  AppStream metadata's screenshots to `docs/screenshots/`; `layout BUNDLE` holds a built bundle's files to them too. A
  new file needs its place in the manifest, or `TARBALL_ONLY`, `FLATPAK_ONLY` or `BUNDLE_ONLY` in the script, and in
  the casks where Homebrew should move it.
- **The casks** (`Casks/vox-nubis@beta.rb`, `Casks/vox-nubis.rb` in the tap): an `on_linux` part with the version, the
  sha256 and the tarball's URL, which `publish` sets (`cask_at`). Until its first release a cask carries a placeholder
  sha256 with a `# Placeholder until` line above it, and the stable one a `disable!` with the two lines that say why;
  the first bump takes both away.

## What each channel gets

| Channel | Internal | Beta | Stable |
|---|---|---|---|
| GitHub release (the tarball, the Flatpak, `SHA256SUMS`) | | a pre-release, never Latest | Latest |
| Homebrew `jakobhviid/tap/vox-nubis@beta` | | the beta | the release |
| Homebrew `jakobhviid/tap/vox-nubis` | | | the release |
| The GNOME lab VM | the tarball, with `--vm` | | |

## Traps

- **A clean checkout:** every stage starts from a clean HEAD, and another session's uncommitted work may be in it:
  never commit it; ask before setting it aside (`git stash push -u -- <its paths>`, then `git stash pop` after).
- **The signing key:** `tag` signs with the SSH agent's key. An empty agent stops it: ask the maintainer to load it,
  never tag unsigned.
- **A tag left a draft is passed over** when the next release's notes are made, and when `stable` looks for its beta:
  only a published release counts.
- **The contract tests need Erebus:** `check` brings up `ind-vox-nc-release-1` (port 8380, beside the everyday lab
  server) and keeps it warm; where Erebus is away, a beta waits. Two ways it fails to start: `unable to create
  session key: disk quota exceeded` is Erebus's kernel keyring, shared by every lab container's Docker, full (stop lab
  instances of ours no longer in use, then `docker compose up -d` in its `/opt/nc`); `127.0.0.1:PORT is taken` is a
  tunnel (`socat TCP-LISTEN:PORT`) to another instance on the same ports, left running (`pgrep -af 'socat
  TCP-LISTEN'`; end only those to instances that are stopped).
- **`build` refuses a tag that has a release,** a draft included: delete the draft to build it again, here or with the
  workflow.
- **No `--version` on an older system:** the launcher answers first, with what the system lacks, and exits with 1.
- **`/tmp` on the workstation fills:** `ci/release.sh` keeps its temporary files in `target/release-tmp` (`TMPDIR`).
- **The Flatpak job's pins move together:** the image's tag (`gnome-51`) follows the manifest's `runtime-version`; a
  new runtime means the image's new digest (`skopeo inspect
  docker://ghcr.io/flathub-infra/flatpak-github-actions:gnome-NN`) and, where its inputs changed, the action's
  commit.
- **The workflow's caches reach a tag's run only from `main`:** GitHub gives a run the caches of its own ref and of
  the default branch, and each tag is a ref of its own. A run by hand from `main` (`dry_run`) saves caches every tag
  can take.
- **A bundle that does not agree with its tarball** stops `flatpak` before anything is attached: a file one of them
  lacks needs its place (the manifest, or `layout-check.py`'s lists), and a file that differs means the two were not
  built from the same tree.
