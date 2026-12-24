# WORKFLOWS

What you run: building from the source, the lab, and cutting a release. Installing a release is the README's.

## Build and run on Linux

On Fedora 44, or in a Fedora 44 toolbox (`toolbox create -r 44 vox-nubis`):

```sh
sudo dnf install gcc gcc-c++ cmake cargo rust clippy gtk4-devel libadwaita-devel libvpx-devel \
  webrtc-audio-processing-devel clang gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-good
cargo run -p vox-nubis
```

Video decoded and the camera converted on the GPU need GStreamer's `va` plugin and a VA-API driver
(`gstreamer1-plugins-bad-free`, and `libva-intel-media-driver` for Intel or `mesa-va-drivers` for AMD); without them
the CPU does it (ARCHITECTURE.md, "Video efficiency"). `cargo run -p vox-linux --example video-probe` prints what this
machine offers, codec by codec.

Spell checking in the composer needs `libspelling` at run time, with a dictionary such as `hunspell-en` or
`hunspell-da`; building needs neither, as the window loads it at run time (ARCHITECTURE.md, "Spell checking").

The texts follow the desktop's language. A run from the tree reads the catalogs compiled into `target/locale`;
`LANGUAGE` picks another language for one run:

```sh
python3 -I po/i18n.py mo target/locale
LANGUAGE=da cargo run -p vox-nubis
```

Notifications show under the app's name once its desktop entry is installed for the user:

```sh
install -Dm644 linux/packaging/dev.hviid.VoxNubis.desktop ~/.local/share/applications/dev.hviid.VoxNubis.desktop
```

## The Flatpak

`dev.hviid.VoxNubis` (ARCHITECTURE.md, "Vox Nubis as a Flatpak") is on each release as `vox-nubis-x86_64.flatpak` (and
`vox-nubis-aarch64.flatpak`), which `flatpak install --user ./vox-nubis-x86_64.flatpak` installs with GNOME's runtime
from Flathub. A build of one's own is made from what git holds at HEAD, so commit first. On a host with podman or docker
and without flatpak-builder (Silverblue), one script builds it in a Fedora 44 container, the GNOME runtime and SDK
included the first time (a few GB, kept in `~/.cache/vox-nubis-flatpak`):

```sh
linux/packaging/flatpak/build.sh /tmp/vox-flatpak      # gives /tmp/vox-flatpak/vox-nubis-x86_64.flatpak
```

Where flatpak-builder is installed (Fedora: `sudo dnf install flatpak flatpak-builder`), the same by hand:

```sh
linux/packaging/flatpak/source-archive.sh /tmp/vox-flatpak     # HEAD with its crates vendored, and the manifest
cd /tmp/vox-flatpak
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak-builder --user --install-deps-from=flathub --force-clean --repo=repo build dev.hviid.VoxNubis.yml
flatpak build-bundle repo vox-nubis-x86_64.flatpak dev.hviid.VoxNubis --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
```

Install and run it:

```sh
flatpak install --user vox-nubis-x86_64.flatpak
flatpak run dev.hviid.VoxNubis
flatpak kill dev.hviid.VoxNubis          # stops it, and no other build's vox-nubis
```

It keeps its files in `~/.var/app/dev.hviid.VoxNubis/`. The lab's variables reach it with `--env`, as
`flatpak run "--env=VOX_NUBIS_MICROPHONE=audiotestsrc is-live=true freq=440" "--env=VOX_NUBIS_SPEAKER=fakesink
sync=true" dev.hviid.VoxNubis`. Another build of Vox Nubis already running in the session answers in its place (one
instance per app ID on the session bus): quit it first.

## Check a change

The green gate (AGENTS.md):

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 -I po/i18n.py check     # needs gettext's msgfmt
```

After changing a text a person sees, `python3 -I po/i18n.py extract` brings the template and the catalogs in line
(AGENTS.md, "Texts a person sees").

## Measure the audio processing

The recordings are fetched once, each checked against its checksum, into `shared/vox-call/tests/fixtures/cache/`
(not in git); then the measurement prints its tables (ARCHITECTURE.md, "Audio"), in about a minute:

```sh
shared/vox-call/tests/fixtures/fetch.sh
cargo test -p vox-call --release --features apm --test audio_measure -- --ignored --nocapture --test-threads=1
```

Without `--features apm` only RNNoise and no processing are measured. AEC3's own configurations (ARCHITECTURE.md,
"Audio", not chosen) join the echo tables with `--features aec3-config`, which builds the module from source as the
tarball does: meson, ninja and clang, and on Fedora's Rust a `RUSTC` whose sysroot has a `rust-objcopy`
(`linux/packaging/vox-nubis-tarball.sh` makes one in `target/apm-tools`).

The echo canceller through PipeWire, in the GNOME VM: the example `echo-check` plays a far end to virtual speakers
and records a virtual microphone as a call does, the person's voice joins after ten seconds, and the measurement
scores what it recorded.

```sh
cargo build --release -p vox-linux --features vox-call/apm --example echo-check
cargo test -p vox-call --release --features apm --test audio_measure pipewire_inputs -- --ignored   # /tmp/vox-echo-check
# copy echo-check and /tmp/vox-echo-check/* into the VM's /tmp/vox-echo-check (tester's), then:
lab/gnome-vm/run-in-session.sh /opt/exp/echo-check.sh /tmp/vox-echo-check
# copy microphone.wav and sent.wav back to /tmp/vox-echo-check, then:
cargo test -p vox-call --release --features apm --test audio_measure pipewire_recording -- --ignored --nocapture
```

A real call's audio: with `VOX_NUBIS_AUDIO_DUMP` naming a folder, the window writes `far.wav`, `microphone.wav` and
`sent.wav` there for the call's length (ARCHITECTURE.md, "Audio"; a Flatpak's through `flatpak run
--env=VOX_NUBIS_AUDIO_DUMP=…`, to a folder it may write, as `~/.var/app/dev.hviid.VoxNubis/cache/…`). The `recording`
measurement reads the echo's delay every 4 s and, every 2 s, how loud the echo is in the microphone and in what was
sent:

```sh
VOX_NUBIS_AUDIO_DUMP=/tmp/vox-call-audio cargo run -p vox-nubis    # then a call, and hang up
VOX_AUDIO_RECORDING=/tmp/vox-call-audio cargo test -p vox-call --release --features apm --test audio_measure recording -- --ignored --nocapture --exact
```

`docs/echo-test-plan.md` is the real room's check that uses it. `cargo run -p vox-linux --example speaker-drift --
<ppm> <seconds>` plays clicks to the speakers with a set clock drift and prints each click's delay from the speakers'
monitor (ARCHITECTURE.md, "Linux").

The VM needs `webrtc-audio-processing` (`dnf install`) for the example built with `apm`.

## The version

`ci/version.sh` prints the version the tree would have, from the tags; until the first tag it stops and says there
is none, and `ci/release.sh` takes 0.1.0. `ci/release-notes.sh [PREVIOUS_TAG]` prints the notes since a tag.

## Cut a beta

AGENTS.md, "Versioning", has the rules, and the `release` skill the whole procedure. From a clean `develop` on the
workstation, with `gh` signed in, the SSH agent holding the signing key, and the Fedora 44 toolbox `vox-nubis`:

```sh
ci/release.sh                    # the next version, and its notes
ci/release.sh internal --vm      # the tarball from HEAD, unpacked in the GNOME lab VM in ~/.local/opt/vox-nubis
ci/release.sh beta --dry-run     # what the beta would run
ci/release.sh beta               # check, layout, push develop, tag v0.1.0-beta.1, follow the release workflow
```

The tag starts the release workflow: it builds `vox-nubis-x86_64.tar.gz` and `vox-nubis-aarch64.tar.gz` and the Flatpaks
from the tag, publishes the pre-release with them and `SHA256SUMS`, and moves the tap's `vox-nubis@beta` cask to it,
with the repository's `TAP_DEPLOY_KEY` secret (the private half of a deploy key with write access on
`jakobhviid/homebrew-tap`). Without the secret the casks stay, and `ci/release.sh publish v0.1.0-beta.1` moves them from
here. With GitHub's runners away, the workstation does the workflow's steps for x86_64 alone, with
`VOX_NUBIS_ARCHES=x86_64` exported: `ci/release.sh build TAG`, `ci/release.sh flatpak TAG`, then `ci/release.sh publish
TAG`. A stable release, later, is `ci/release.sh stable`: the last published beta, made `main`'s and tagged `v0.1.0`.

**The Mac** joins the same tag (ARCHITECTURE.md, "Releases"): the workflow's `macos` job builds
`vox-nubis-VERSION.dmg` for Apple silicon with `mac/release.sh`, signed with Developer ID and notarized, signs it for
Sparkle and attaches it to the draft (`ci/release.sh mac TAG DMG BUILD`), and `publish` moves each cask's `on_macos`
part (writing it the first time) and the page with Sparkle's feed follows (`pages.yml`). Without the Mac's secrets the
job says so and the release carries Linux alone. On a Mac, the same disk image, to check the build:

```sh
mac/release.sh --unsigned        # no certificate needed: the disk image, not signed (as over SSH)
mac/release.sh --not-notarized   # signed with Developer ID (TEAM_ID, APP_PROFILE, LOGIN_ITEM_PROFILE; in Terminal)
mac/release.sh                   # signed and notarized (NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER)
mac/release-profile.py check     # the App IDs and their Developer ID profiles, through the App Store Connect API key
lab/mac-vm/vm.sh judge mac/build/release/vox-nubis-VERSION.dmg   # Gatekeeper on the test VM, as a download
```

A tarball alone, to try, from the toolbox (with a version given until the first tag). It builds libvpx and Google's
audio processing module from source for the window to link, which needs `nasm` on x86_64, `meson`, `ninja-build` and
`clang` (`sudo dnf install nasm meson ninja-build clang`), and the network for abseil's source:

```sh
VOX_NUBIS_VERSION=0.1.0-beta.1 linux/packaging/vox-nubis-tarball.sh /tmp/vox-tarball
/tmp/vox-tarball/vox-nubis/bin/vox-nubis --version
```

## Try it against the lab

`lab/nextcloud-server/up.sh` (the `lab-nextcloud-server` skill) gives a Nextcloud with Talk and three users. The
window signs in without the browser from the environment:

```sh
set -a; . lab/nextcloud-server/.env.local; set +a
VOX_NUBIS_SERVER=$NEXTCLOUD_URL VOX_NUBIS_LOGIN=$NC_ALICE_USER VOX_NUBIS_APP_PASSWORD=$NC_ALICE_APP_PASSWORD \
  VOX_NUBIS_CREDENTIAL_FILE=/tmp/vox-credential cargo run -p vox-nubis
```

A second participant for calls is the `peer` example: it joins a call, sends a tone (and with `--video` colour
bars) and prints what it heard and saw as one line of JSON: with video, each stream's codec and encoder or decoder,
and how many pictures kept the bars' colours. With `--follow` it follows the HPB's `switchto` (breakout rooms
opening and closing) into the other conversation's call, and says where it went. vox-call's has libvpx alone (VP8
and VP9); vox-linux's `linux-peer` is the same with the video probe's encoders and decoders, as the app has them, and
takes `VOX_NUBIS_CODECS`:

```sh
VOX_SERVER=$NEXTCLOUD_URL VOX_USER=$NC_BOB_USER VOX_APP_PASSWORD=$NC_BOB_APP_PASSWORD \
  cargo run -p vox-linux --example linux-peer -- $NC_ROOM_ONE_TO_ONE 30 --video
```

The video codecs, each in turn, against Talk's web client and between two Vox Nubis (lab-nextcloud-server's skill,
"Vox Nubis against Talk's web client"):

```sh
lab/nextcloud-server/call-interop.sh --video --codecs vp9                # mesh, Vox Nubis on this host (the GPU)
lab/nextcloud-server/call-interop.sh --hpb --video --codecs av1 --browser-codecs av1
lab/nextcloud-server/call-interop.sh --video --vox --codecs h264         # two Vox Nubis, colours checked
lab/nextcloud-server/call-interop.sh --video --vox --loss 10 --codecs av1  # in the lab, 10 % of packets lost
VOX_NUBIS_FAIL_HARDWARE_ENCODER=10 lab/nextcloud-server/call-interop.sh --video   # the GPU fails mid-call
```

The contract tests (AGENTS.md, "The green gate"):

```sh
cargo test -p talk-api --test contract -- --ignored --test-threads=1
cargo test -p vox-core --test session_contract -- --ignored --test-threads=1
cargo test -p talk-api --test push_contract -- --ignored --test-threads=1      # Client Push: the lab server only
cargo test -p vox-core --test updates_contract -- --ignored --test-threads=1
cargo test -p vox-core --test certificates_contract -- --ignored --test-threads=1   # a self-signed certificate
cargo test -p vox-call --test call_contract -- --ignored --test-threads=1
```

The call tests run through the HPB too, with its instance's environment (`lab/nextcloud-server/up.sh --hpb`, then
`. lab/nextcloud-server/.env.hpb.local`). Vox Nubis against Talk's own web client is
`lab/nextcloud-server/call-interop.sh [--hpb] [--no-mcu] [--relay] [--video] [--status] [--drop tcp|silent|restart|ice]`:
`--status` checks each side shows the other's microphone and speaking, `--drop tcp|silent|restart` (HPB) breaks Vox
Nubis's signaling connection mid-call and checks the call goes on, `--drop ice` changes Vox Nubis's network mid-call
(its UDP ports blocked) and reports how long each side heard nothing, and `--no-mcu` runs the HPB without Janus (a
mesh).
