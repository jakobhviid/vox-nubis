---
name: release
description: Use to cut or check a release of Vox Nubis, or when the maintainer asks to "make a beta", "make a stable release", "build the tarball", "build the Flatpak" or "build the disk image" - the three stages (internal, untagged; the beta from develop; stable from main), each one command of ci/release.sh (internal, beta, stable) that ends in a line a step, what each checks and builds, the release workflow a tag starts (the tarball, the Flatpak, the AppStream `<releases>`, the Mac's signed and notarized disk image, Sparkle's feed on the page), the Homebrew casks it moves, the Mac's secrets and profile, and the release's traps. AGENTS.md, "Versioning", has the rules; this is the procedure. Adapted from Verso's release skill.
---

# Releasing Vox Nubis

AGENTS.md, "Versioning", has the rules: the three stages, what passes before each, who decides, what may come between
a beta and its release; ARCHITECTURE.md, "Releases" and "Packaging", the decisions. Each stage is one command, run
from the main checkout on the workstation; `--dry-run` prints its steps and runs none. Each ends in a summary, a line
a step (ok, failed or skipped, its time and its log in `target/release-logs/STAGE-WHEN/`), with a failed step's error
lines quoted. A failed step skips the steps after it. Linux and the Mac are released together from one tag; the Mac
is Apple silicon alone, and its part is built only where the repository has the Mac's secrets (below).

## The commands

| The maintainer asks | Command | What it does |
|---|---|---|
| "build the tarball", "try it in the VM" | `ci/release.sh internal [--vm]` | Internal testing, no tag |
| "make a beta" | `ci/release.sh beta` | Checked, tagged, built and published by the release workflow |
| "make a stable release" | `ci/release.sh stable` | The release, from the last published beta |

**`internal`** builds the tarball from a clean HEAD into `target/dist/internal/`, after clippy and the tests where Rust
changed since the last internal build (`target/release-state/internal-linux`, else the last tag); with `--vm` it
unpacks it as tester would, into `~/.local/opt/vox-nubis` in the GNOME lab VM (`ind-vox-gnome-1`, or `GNOME_VM`), which
must be up (the `lab-desktop-vm` skill). That leaves `deploy.sh`'s `/opt/vox-nubis` and launcher entry alone, so a VM
another agent checks a build in takes it too: use one where no Vox Nubis runs that you did not start (`pgrep -a
vox-nubis` in it), such as `GNOME_VM=ind-vox-gnome-2`, and run it there with `lab/gnome-vm/run-in-session.sh -d
/home/tester/.local/opt/vox-nubis/bin/vox-nubis`. From a worktree, set `EREBUS_DIR`. The state is written only when the
run passed. The packaging matrix (the `lab-packaging-matrix` skill) installs the same tarball on Fedora, Ubuntu and
Arch at once: `lab/packaging/matrix.sh --dist target/dist/internal`.

**`beta`**, on a clean `develop`, numbers the next beta (`v0.1.0-beta.1` before the first tag, then
`v<ci/version.sh>-beta.N`) and runs: `check` (the gate, the portable crates for macOS, the chat's contract tests
against the lab's Nextcloud on Erebus), `layout` (below), `git push origin develop`, `tag` (signed, pushed), then
`watch`, which follows the release workflow's run for the tag until it ends. It says so where no internal build was
made of what ships at the commit.

**`stable`** takes the last published beta's commit, or `develop`'s head where only what does not ship changed since
it (`unshipped` in the script), checks it unless that commit passed already, pushes it to `main`, tags it (`tag VERSION
COMMIT`; a release stopped after its tag goes on from it), and follows the workflow.

The steps run alone too: `ci/release.sh` (the next version and its notes), `check [REF]`, `layout [BUNDLE]`, `tag
[VERSION [COMMIT]]`, `build TAG [--no-draft]`, `flatpak TAG [BUNDLE] [--no-draft]`, `draft TAG`, `publish TAG`, `watch
TAG` (`ci/release.sh --help`). A release carries x86_64 and aarch64 (`VOX_NUBIS_ARCHES`, default `x86_64 aarch64`), each
built on a machine of that architecture: `build` and `flatpak` make this machine's.

## The release workflow

A pushed `v*` tag starts `.github/workflows/release.yml`:
1. **`linux`**, for each architecture on GitHub's runner of it (`ubuntu-latest`, `ubuntu-24.04-arm`), in a `fedora:44`
   container: `ci/release.sh build TAG --no-draft`, which writes the release's `<releases>` into the AppStream
   metadata of a worktree of the tag (`linux/packaging/metainfo-releases.py`), then builds the tarball from it
   (`linux/packaging/vox-nubis-tarball.sh`, built as the tag's version, `vox-nubis-ARCH.tar.gz`), and the Flatpak's
   source from the same worktree into `target/dist/TAG/flatpak/` (the archive with the crates and that metadata, and
   the manifest with the archive's sha256). The job keeps the tarball as the artifact `linux-ARCH`, and x86_64's the
   source as `flatpak-source`.
2. **`flatpak`**, for each architecture on its runner, in the image of `flatpak/flatpak-github-actions` (pinned by
   digest, an index with amd64 and arm64, GNOME 51's runtime and SDK in it): the action (pinned by commit) builds the
   bundle from that one source, `vox-nubis-ARCH.flatpak` with Flathub as its runtime's home, and keeps it as the run's
   artifact; then `ci/release.sh flatpak TAG vox-nubis-ARCH.flatpak --no-draft` holds its files to its architecture's
   tarball (`layout-check.py --bundle`: the same files, each the same bytes but the window). The image has no `gh`.
3. **`macos`**, beside the Linux jobs, on GitHub's `xcode-27` image (ARCHITECTURE.md, "Releases"): with the Mac's
   secrets (below) it makes a signing keychain, installs the profiles (`MAC_APP_PROFILE`, and `MAC_LOGIN_ITEM_PROFILE`
   where it is set) and builds
   `mac/release.sh`: the Release build for Apple silicon, signed with Developer ID under the hardened runtime, the
   login item helper inside, notarized and stapled, in `vox-nubis-VERSION.dmg`, signed, notarized, stapled and judged
   by `spctl`. It keeps the disk image as the artifact `macos`, then waits for the draft and runs `ci/release.sh mac
   TAG DMG BUILD`: the disk image signed for Sparkle with `SPARKLE_KEY_PEM` (`ci/sign-mac-update.sh`, the
   `.dmg.update` beside it), both attached, the title made "(Linux and macOS)" and a macOS section put at the top of
   the notes (the Mac's changes since the last stable release with a disk image; a beta's since the last beta or
   release with one). Without the secrets it says which
   are missing and stops, and the release carries Linux alone; with them, a failed Mac build holds `publish` back.
4. **`draft`**: `ci/release.sh draft TAG` with every artifact, which writes `SHA256SUMS` of the four files and makes
   the draft release with them, titled "Vox Nubis VERSION (Linux)", its notes since the last stable release (none for
   the first beta: it points to the README's Status), a pre-release for a beta. On a draft already there it uploads
   the files again.
5. **`publish`**, after `macos` too: `ci/release.sh publish TAG`, which refuses a draft without each architecture's
   tarball and bundle or with a `SHA256SUMS` that lacks a line (and a disk image without its `.update`), then
   publishes the draft (a beta as a pre-release and never Latest, a stable release as Latest) and moves the casks in
   `jakobhviid/homebrew-tap`: `vox-nubis@beta` for every release, `vox-nubis` too for a stable one, their `on_linux`
   part and, where the release has a disk image, their `on_macos` part (written by the first such release), each
   commit named `vox-nubis@beta 0.1.0-beta.1` on the tap's `main`, the tap's README list made again with its
   `scripts/gen-readme.py`. It pushes with the `TAP_DEPLOY_KEY` secret; without it, a warning, and the casks stay.
6. **`pages`**: `pages.yml`, called at the tag: Vox Nubis's page and Sparkle's feed (`site/build.py`,
   `https://jakob.hviid.phd/vox-nubis/appcast.xml`) from the releases as published now. Until GitHub Pages is on, a
   warning and nothing deployed; the `github-pages` environment must allow the `v*` tags (Traps).

By hand, `gh workflow run release.yml -f tag=TAG` builds a tag again (delete its draft first), and `-f dry_run=true`
builds and changes nothing, the bundle kept as the run's artifact. GitHub runs a workflow by hand, or finds it by its
file, only once it is on the default branch (`main`): until the first stable release, run `build TAG`, `flatpak TAG` and
`publish TAG` here instead, with `VOX_NUBIS_ARCHES=x86_64` exported where no aarch64 machine builds its part
(`lab/packaging/aarch64.sh` builds one under qemu, too slowly for a release), and `watch` looks the run up by the
workflow's name. Here `build` and `flatpak` add to the draft themselves, and `flatpak TAG` builds the bundle itself,
with `linux/packaging/flatpak/build.sh --from target/dist/TAG/flatpak` (podman, privileged; the runtime and SDK kept in
`~/.cache/vox-nubis-flatpak`), and reads it with `ostree`, which Silverblue has.

## The Mac's secrets and profile

The repository's Actions secrets, Verso's names (the certificate, the API key and the team are Verso's, the same
team): `MAC_CERTIFICATE_P12` (the Developer ID Application certificate with its key, a .p12 exported from Keychain
Access, base64) and `MAC_CERTIFICATE_PASSWORD`, `MAC_TEAM_ID`, `ASC_KEY_P8` (the App Store Connect API key, base64),
`ASC_KEY_ID`, `ASC_ISSUER_ID`; and Vox Nubis's own: `MAC_APP_PROFILE` (the app's Developer ID provisioning profile,
base64), `MAC_LOGIN_ITEM_PROFILE` (the login item helper's, base64; optional) and `SPARKLE_KEY_PEM` (Vox Nubis's
Ed25519 key for Sparkle, the PEM; kept on the workstation in `~/.config/vox-release/sparkle-ed25519.pem`). GitHub never shows a secret again: set each from its file, `base64 -i
FILE | gh secret set NAME -R jakobhviid/vox-nubis`, or `gh secret set NAME -R jakobhviid/vox-nubis < FILE` for the PEM.

The profiles are Developer ID ones, with the team's Developer ID Application certificate, made in the developer
portal and valid with it until 2027-12-07:
- the app's, "Vox Nubis Provisioning Profile", for the App ID `dev.hviid.VoxNubis` with App Groups, Communication
  Notifications and Time Sensitive Notifications on (the last two since 2.0.0; a capability turned on in the portal
  means the profile regenerated there, then `mac/release-profile.py fetch` on the build Mac saves it and prints the
  `gh secret set` line, and the build fails to export with an old profile that lacks one): the Keychain
  access group needs a profile, and it grants the App Groups `group.dev.hviid.VoxNubis` and the team's (`TEAM.*`, the
  one the app uses), as Verso's does;
- the login item helper's, "Vox Nubis Login Item", for the App ID `dev.hviid.VoxNubis.LoginItem` with no capability.
  It is optional: the helper's one entitlement is the sandbox, and without the secret it is signed with the
  certificate alone, which Apple's rules allow; with it the helper carries its profile (`mac/release.sh` checks).

The workflow names each to the build by the name inside it, so other names work too. `mac/release-profile.py check`
reads what the team has, through the API key in `mac/.env.local`; `mac/release-profile.py make` makes both with a key
whose role may manage profiles. A new certificate means new profiles and their secrets set again.

## The pieces

- **The tarball** (`vox-nubis-x86_64.tar.gz` and `vox-nubis-aarch64.tar.gz`, a prefix `vox-nubis/`): `bin/vox-nubis`,
  the launcher, which checks glibc 2.43 and libadwaita 1.8 and then runs `libexec/vox-nubis`, with libvpx built in
  (the script builds it from source; `nasm` on x86_64); the desktop entry, the AppStream metadata and the icons in
  `share/`; the licenses in `share/doc/vox-nubis/`. The script checks every library is found, no `libvpx.so` is
  linked and no libvpx symbol exported, and that `bin/vox-nubis --version` says the version it was built as.
- **The Flatpak** (`vox-nubis-x86_64.flatpak` and `vox-nubis-aarch64.flatpak`): a bundle of
  `linux/packaging/flatpak/dev.hviid.VoxNubis.yml`, the GNOME 51 runtime's, which `flatpak install --user
  ./vox-nubis-x86_64.flatpak` fetches from Flathub, for systems the tarball's glibc 2.43 does not reach.
  ARCHITECTURE.md, "Vox Nubis as a Flatpak".
- **`<releases>`** in the AppStream metadata is never in git: `build` writes it into the worktree it builds from
  (ARCHITECTURE.md, "Releases"). A beta's version there is `0.1.0~beta.2`, so it sorts before its release.
- **`ci/release.sh layout`:** the tarball's files laid out in the toolbox with a stand-in for the window
  (`VOX_NUBIS_LAYOUT_ONLY`), held against the Flatpak manifest's `install` lines and the casks of the tap's clone beside
  this checkout (`../homebrew-tap`, or `VOX_NUBIS_TAP_DIR`) by `linux/packaging/layout-check.py`, in seconds, and the
  AppStream metadata's screenshots to `docs/screenshots/`; `layout BUNDLE` holds a built bundle's files to them too. A
  new file needs its place in the manifest, or `TARBALL_ONLY`, `FLATPAK_ONLY` or `BUNDLE_ONLY` in the script, and in
  the casks where Homebrew should move it.
- **The disk image** (`vox-nubis-VERSION.dmg`, and `vox-nubis-VERSION.dmg.update` with its build number and Sparkle
  signature): `Vox Nubis.app` for macOS 26 or later on Apple silicon, beside a link to Applications. `mac/release.sh
  --unsigned` builds it with no certificate (over SSH, the login keychain is out of reach), `--not-notarized` signs
  it, and `lab/mac-vm/vm.sh judge DMG` (or `install-release TAG`) shows Gatekeeper's verdict on the test VM.
- **Sparkle's feed** (`appcast.xml` on the page, `site/build.py`): the stable release's update, and the newest beta's
  on the `beta` channel where it is newer; a beta's build takes both, a release's build releases alone.
- **The casks** (`Casks/vox-nubis@beta.rb`, `Casks/vox-nubis.rb` in the tap): an `on_linux` part with the version, the
  sha256 and the tarball's URL, which `publish` sets (`cask_at`). With x86_64's alone the part has one `sha256` and
  `depends_on arch: :x86_64`; with both it has an `on_arm` and an `on_intel` block, each with its `sha256` and `url`,
  and `publish` sets both. (`arch` with `sha256 arm: ..., intel: ...`, which `brew style` suggests, leaves Linux with
  no sha256 in Homebrew 7.0.) The arm part is the tap's change, made by hand once a release carries aarch64; until then
  `publish` says the cask has none. Until its first release a cask carries a placeholder
  sha256 with a `# Placeholder until` line above it, and the stable one a `disable!` with the two lines that say why;
  the first bump takes both away. The `on_macos` part (`mac_part` in `ci/release.sh`: the disk image's URL,
  `depends_on arch: :arm64` and `macos: :tahoe`, `auto_updates true`, the app, its sandbox's folders to zap) goes in
  before `on_linux` with the first release that carries a disk image, and moves with each one after it. `publish
  TAG --dry-run` with `VOX_NUBIS_TAP_DIR` pointing at a copy of the tap writes what it would into that copy, and
  refuses that variable on a real run.

## What each channel gets

| Channel | Internal | Beta | Stable |
|---|---|---|---|
| GitHub release (the tarball, the Flatpak, `SHA256SUMS`, the disk image) | | a pre-release, never Latest | Latest |
| The Mac's updates (Sparkle) | | the beta channel | the default channel, and the beta channel too |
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
- **The Mac's job is unproven until a tag runs it:** the signing keychain, the profiles, the notary service and the
  attach ran only in rehearsal (`mac/release.sh --unsigned` on the Mac, `publish --dry-run` on a copy of the tap). A
  dry run by hand (`-f dry_run=true`) needs the workflow on `main`.
- **The page's job needs two settings:** GitHub Pages on, with GitHub Actions as its source, and the `github-pages`
  environment allowing the `v*` tags (the job runs at the tag): `gh api -X POST
  repos/jakobhviid/vox-nubis/environments/github-pages/deployment-branch-policies -f name='v*' -f type=tag`. Without
  the tag rule the deploy is refused after the release is published; run the `pages` job again once it is there.
- **A stable release from its beta's commit keeps the beta's page:** Pages names a deployment by its commit
  (`pages_build_version`, the run's SHA), and a second deployment of a commit is reported a success while the first
  one's files stay served. 1.2.0, from 1.2.0-beta.5's commit, kept beta.5's page and feed after three deploys (the
  ETag's first part is the served files' time, in hex seconds). Deploy from another commit: a docs commit on `main`
  (`git push origin develop:main` where develop is the release's commit with docs after it), then `gh workflow run
  pages.yml --ref main`. A run on `develop` is refused by the environment's rules (main and `v*` alone).
- **The Developer ID profile and the certificate expire together:** a release with an expired one stops at the
  export. The `macos` job's log prints the profile's end date.
- **aarch64 is unproven until a tag runs it:** the arm runners with a `fedora:44` container, the Flatpak action's
  `arch` on the arm image, and the `draft` job ran on GitHub only once a tag starts them. A tarball built under qemu
  (`lab/packaging/aarch64.sh`) proves the scripts; a dry run by hand from `main` (`-f dry_run=true`) proves the
  workflow without a release.
- **A bundle that does not agree with its tarball** stops `flatpak` before anything is attached: a file one of them
  lacks needs its place (the manifest, or `layout-check.py`'s lists), and a file that differs means the two were not
  built from the same tree.
