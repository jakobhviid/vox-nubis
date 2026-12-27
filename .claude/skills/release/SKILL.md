---
name: release
description: Use to build or publish a release of Vox Nubis, or when the maintainer asks to "make a build", "make a beta", "make a stable release", "build the tarball", "build the Flatpak" or "build the disk image" - build once with ci/release.sh build (the gate, Linux's tarball and Flatpak in the toolbox here, the Mac's signed and notarized disk image on the Mac over SSH, a manifest), then publish the same files with ci/release.sh publish BUILD beta|stable (tags, the GitHub release, the Homebrew casks, Sparkle's feed on the gh-pages branch). The naming (a version and a build number, no channel), what each step checks, the Mac's signing assets, and the traps. AGENTS.md, "Versioning", has the rules; ARCHITECTURE.md, "Releases", the design; this is the procedure.
---

# Releasing Vox Nubis

AGENTS.md, "Versioning", has the rules; ARCHITECTURE.md, "Releases", the design another project can follow. Two
commands, run from the main checkout on the workstation (Linux, the Fedora 44 toolbox `vox-nubis`), with `gh` signed
in and the SSH agent holding the signing key. `--dry-run` anywhere prints what would change and changes nothing
outside the checkout. Nothing on GitHub builds a release.

## The commands

| The maintainer asks | Command | What it does |
|---|---|---|
| "make a build", "try it in the VM" | `ci/release.sh build [REF] [--vm]` | A candidate in `target/builds/VERSION-BUILD/` |
| "make a beta" | `ci/release.sh publish BUILD beta` | That build's files as a pre-release, the beta cask, the feed's beta item |
| "make a stable release" | `ci/release.sh publish BUILD stable` | The same files as the release, both casks, the feed, `main` |
| "what is the next version" | `ci/release.sh` | The version and its notes |

`BUILD` is a build number (`202612251530`), a build's folder name (`2.0.0-202612251530`) or `latest`;
`ci/release.sh builds` lists them.

**`build [REF] [--version X.Y.Z] [--vm] [--no-mac] [--no-gate]`** (default `develop`) makes a clean worktree of the
commit (`~/.cache/vox-nubis-release/vox-nubis`), numbers it (the version from `ci/version.sh` there, or `--version`;
the build number `date -u +%Y%m%d%H%M`), and runs, each step's log in `logs/`:
1. **mac**, in the background from the start: `ci/mac.sh sync` puts the worktree in the Mac checkout of releases
   (`Developer/Private/vox-nubis-release`, `VOX_NUBIS_MAC_CHECKOUT`), and `ci/mac.sh release VERSION BUILD` runs
   `mac/release.sh` in a Terminal window of the maintainer's session (`mac/release.command`, the log polled over SSH):
   the bridge, the Release build for Apple silicon signed with Developer ID, notarized and stapled, in
   `vox-nubis-VERSION-BUILD.dmg`, signed, notarized, stapled and judged by `spctl`. The disk image comes back, its
   sha256 held to the Mac's.
2. **gate**: clippy, the tests and the translations in the toolbox, and the core's check for `aarch64-apple-darwin`
   in a `rust:1` container.
3. **tarball**: the AppStream `<releases>` written into the worktree (`metainfo-releases.py --unpublished`, the build's
   version and the stable releases before it), then `vox-nubis-tarball.sh`, which checks `bin/vox-nubis --version`
   says "Vox Nubis VERSION (build BUILD)"; then the Flatpak's source from the same tree.
4. **flatpak**: `linux/packaging/flatpak/build.sh --from` (podman, privileged; the runtime and SDK kept in
   `~/.cache/vox-nubis-flatpak`), the bundle's files held to the tarball's (`layout-check.py --bundle`), and
   `SHA256SUMS` of the two Linux files.
5. **manifest**: `manifest.json`, the commit, the version, the build number, the gate, the toolchains here and on the
   Mac, the Mac's signing lines, and each file's sha256 and size.
6. **vm**, with `--vm`: the tarball unpacked as tester would into `~/.local/opt/vox-nubis` in the GNOME lab VM
   (`GNOME_VM`, default `ind-vox-gnome-1`; also `ci/release.sh vm [BUILD]`).

It ends in a summary, a line a step with its time. A build with `--no-mac` or `--no-gate` is for the lab alone;
`publish` refuses it. The Rust caches are kept in `target/release-cache` (`VOX_NUBIS_TARGET_ROOT`), so a build after
another takes minutes.

**Before beta:** the build on the GNOME VM (`--vm`) and on the test VM (`lab/mac-vm/vm.sh judge DMG`, then sign in,
the list, a message), and the packaging matrix on its files: `lab/packaging/matrix.sh --dist
target/builds/VERSION-BUILD` (the `lab-packaging-matrix` skill).

**`publish BUILD beta`** holds each file to the manifest, then: signs the disk image for Sparkle
(`ci/sign-mac-update.sh` with `~/.config/vox-release/sparkle-ed25519.pem`: `vox-nubis-VERSION-BUILD.dmg.update`), tags
the commit `vVERSION-build.BUILD` (signed; the commit must be on `origin/develop`), pushes the tag, makes the release
as a draft titled "Vox Nubis VERSION (build BUILD)" with the files and the notes from the commits (the Mac's since the
last Mac release, Linux's since the last stable one), holds the uploaded files' sha256 to the build's, publishes it as
a pre-release (never Latest), moves `vox-nubis@beta` in a clone of the tap (`ci/cask.py`; a commit "vox-nubis@beta
VERSION (build BUILD)", the tap's README made again), and pushes Sparkle's feed alone (`appcast.xml`, from `site/build.py`) to
the `gh-pages` branch; the page itself changes with a stable release or `page`. A build goes to beta once.

**`publish BUILD stable`** does the same with the tag `vVERSION`, the title "Vox Nubis VERSION", GitHub's Latest, the
notes the maintainer approved, `docs/releases/VERSION.md` committed on develop (`--notes FILE` for another file; none,
and it stops), followed by "Installing", both casks, and moves `main` to the commit (forward only). It refuses
a build that was never published to beta unless `--straight` says so, and a version already released. **Before
stable:** time on beta without a blocking report, the adversarial review (AGENTS.md), Sparkle from the last stable
release to it on the test VM, notes the maintainer approved, the parity list read (`docs/parity.md`).

The steps alone: `check [REF]` (the gate and the chat's contract tests against the lab's Nextcloud on Erebus),
`layout [BUNDLE]` (below), `vm [BUILD]`, `builds` (`ci/release.sh --help`).

## The names

A version and a build number, no channel anywhere (AGENTS.md, "Versioning"):

| What | Beta | Stable |
|---|---|---|
| The apps (About, `--version`, Sparkle) | 2.0.0 (build 202612251530) | the same |
| The files | `vox-nubis-2.0.0-202612251530-x86_64.tar.gz`, `...-x86_64.flatpak`, `vox-nubis-2.0.0-202612251530.dmg`, `.dmg.update`, `SHA256SUMS` | the same files |
| The tag | `v2.0.0-build.202612251530` | `v2.0.0`, the same commit |
| The release | "Vox Nubis 2.0.0 (build 202612251530)", a pre-release | "Vox Nubis 2.0.0", Latest |
| The casks | `vox-nubis@beta`: `version "2.0.0,202612251530"` | both |
| The appcast item | `sparkle:version` 202612251530, `shortVersionString` 2.0.0, channel `beta` | the same, no channel |

## The Mac's signing assets

On the maintainer's Mac. The certificate and the API key are the maintainer's (check read-only, never import one);
the provisioning profiles are ours to handle:
- the Developer ID Application identity in the login keychain (`security find-identity -v -p codesigning`);
- the app's Developer ID profile, "Vox Nubis Provisioning Profile", for `dev.hviid.VoxNubis` with App Groups,
  Communication Notifications and Time Sensitive Notifications (a capability turned on in the portal means the profile
  regenerated there, or made by `mac/release-profile.py make`; `mac/release-profile.py fetch` on the Mac then saves it
  and installs it for Xcode; an old profile fails the export). The login item
  helper's ("Vox Nubis Login Item", `LOGIN_ITEM_PROFILE`) is optional;
- the team in `mac/Config/Local.xcconfig` and the App Store Connect API key's IDs in `mac/.env.local` (the build copies
  both from Verso's checkout on the Mac where the release checkout lacks them), the key in
  `~/.appstoreconnect/private_keys/AuthKey_ID.p8`, where the maintainer keeps it for Verso.

`mac/release.sh` finds the profile by its name: of the installed profiles named "Vox Nubis Provisioning Profile", the
newest (by its creation date) that is still valid and grants `dev.hviid.VoxNubis` to the team, printing the one it
picked and why it left each other one. `APP_PROFILE=UUID` (and `LOGIN_ITEM_PROFILE`), which `ci/release.sh build`
passes on (`ci/mac.sh`), names one instead. `ci/mac.sh sh 'mac/release.sh --profiles'` makes that choice alone and
builds nothing. **Refreshing a profile is an agent's job**, never the maintainer's:
1. Regenerate it in the developer portal (a capability turned on there), or make it through the API (`make`, which
   needs a key whose role may manage profiles).
2. `ci/mac.sh sh 'python3 mac/release-profile.py fetch'`: the active profile saved and copied as
   `UUID.provisionprofile` into `~/Library/Developer/Xcode/UserData/Provisioning Profiles`, where Xcode and
   `mac/release.sh` read it. Copying a profile there by hand is the same (as for Verso and Immich Mount).
3. Build: the old profile stays beside the new one under the same name, and the build takes the new one (check with
   `mac/release.sh --profiles`). The helper's profile is named with `LOGIN_ITEM_PROFILE="Vox Nubis Login Item"` (or its
   UUID, as `fetch` prints), as the releases before 2.0.0's builds carried it.

Never ask the maintainer to open a profile: Finder installs it under System Settings' Device Management as well. Not
used: `xcodebuild -allowProvisioningUpdates` with the API key (`-authenticationKeyPath`), which would make profiles in
the team's account on its own; untried for Developer ID export. The profiles and the
certificate expire together (2027-12-07): a release with an expired one stops at the export.

## The pieces

- **The tarball** (a prefix `vox-nubis/`): `bin/vox-nubis`, the launcher, which checks glibc 2.43 and libadwaita 1.8
  and then runs `libexec/vox-nubis`, with libvpx built in; the desktop entry, the AppStream metadata and the icons in
  `share/`; the licenses in `share/doc/vox-nubis/`. x86_64 alone since 2.0.0 (ROADMAP.md, "On ARM").
- **The Flatpak:** a bundle of `linux/packaging/flatpak/dev.hviid.VoxNubis.yml`, the GNOME 51 runtime's, for systems
  the tarball's glibc 2.43 does not reach. ARCHITECTURE.md, "Vox Nubis as a Flatpak".
- **`ci/release.sh layout`:** the tarball's files laid out in the toolbox with a stand-in for the window, held against
  the Flatpak manifest's `install` lines and the casks of the tap's clone beside this checkout (`../homebrew-tap`, or
  `VOX_NUBIS_TAP_DIR`) as the next `publish` writes them (`ci/cask.py`), in seconds; `layout BUNDLE` holds a built bundle too. A new file needs its place in the
  manifest, or `TARBALL_ONLY`, `FLATPAK_ONLY` or `BUNDLE_ONLY` in `layout-check.py`, and in the casks.
- **The casks** (`ci/cask.py`): an `on_linux` part with one `sha256`, the URL made from `version.csv`, and `depends_on
  arch: :x86_64` (the first publish takes the old `on_arm`/`on_intel` blocks away); an `on_macos` part with the disk
  image's URL, `depends_on arch: :arm64` and `macos: :tahoe`, `auto_updates true`, the app, its sandbox's folders to
  zap. A stable cask's `disable!` goes with its first release. `publish --dry-run` with `VOX_NUBIS_TAP_DIR` pointing
  at a copy of the tap writes what it would into that copy, and refuses that variable on a real run.
- **Sparkle's feed** (`appcast.xml` on the page, `https://jakob.hviid.phd/vox-nubis/appcast.xml`): the newest stable
  release's item, and the newest beta's on the `beta` channel where it came after it. The Mac app chooses the channel
  (Settings, General, Get Beta Versions).

## What each channel gets

| Channel | A build | Beta | Stable |
|---|---|---|---|
| GitHub release (the files) | | a pre-release, never Latest | Latest, the same files |
| The Mac's updates (Sparkle) | | the beta channel | everyone |
| Homebrew `jakobhviid/tap/vox-nubis@beta` | | the beta | the release |
| Homebrew `jakobhviid/tap/vox-nubis` | | | the release |
| The lab | the GNOME VM with `--vm`, the test VM, the matrix | | |

## Traps

- **A beta pushes the feed alone** (since 2.1.0's beta): `site/` can hold a page meant for the next stable release
  (2.1's, from 14775c4), and 2.1.0's beta publish put it live by rebuilding the whole page; it was put back by hand
  (gh-pages f7776ca). `ci/release.sh page` still pushes all of `site/`: run it only when the page should change.

- **The Mac's signing needs the maintainer's session:** over SSH the login keychain is locked, so `ci/mac.sh release`
  opens a Terminal window there. A prompt for the keychain (SecurityAgent) waits for the maintainer; the run says so.
  Take the Mac's lock first (`/tmp/vox-mac-lock`, the `mac-dev` skill) and use the release checkout alone.
- **The signing key:** tags are signed with the SSH agent's key. An empty agent stops `publish`: ask the maintainer to
  load it, never tag unsigned.
- **GitHub Pages serves the `gh-pages` branch:** until it is switched from the Actions source, a pushed branch changes
  nothing that is served.
- **The contract tests need Erebus:** `check` brings up `ind-vox-nc-release-1` (port 8380) and keeps it warm. `unable
  to create session key: disk quota exceeded` is Erebus's kernel keyring, full (stop lab instances of ours no longer
  in use); `127.0.0.1:PORT is taken` is a tunnel left running (`pgrep -af 'socat TCP-LISTEN'`).
- **No `--version` on an older system:** the launcher answers first, with what the system lacks, and exits with 1.
- **`/tmp` on the workstation fills:** `ci/release.sh` keeps its temporary files in `target/release-tmp` (`TMPDIR`),
  which needs about 15 GB free: clear cargo's incremental folders in the slots and `target/release-cache` first.
- **A bundle that does not agree with its tarball** stops the build: a file one of them lacks needs its place (the
  manifest, or `layout-check.py`'s lists), and a file that differs means the two were not built from the same tree.
- **A version tagged on another commit** stops `build` (`--version` chooses another); a stable version already
  released stops `publish`.
