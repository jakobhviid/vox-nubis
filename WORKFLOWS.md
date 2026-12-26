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

`dev.hviid.VoxNubis` (ARCHITECTURE.md, "Vox Nubis as a Flatpak") is on each release as
`vox-nubis-VERSION-BUILD-x86_64.flatpak`, which `flatpak install --user ./vox-nubis-*-x86_64.flatpak` installs with GNOME's runtime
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

`ci/version.sh` prints the version the tree would have, from the tags (AGENTS.md, "Versioning").
`ci/release-notes.sh [PREVIOUS_TAG]` prints the notes since a tag.

## Build, then publish

AGENTS.md, "Versioning", has the rules, ARCHITECTURE.md, "Releases", the design, and the `release` skill the whole
procedure. On the workstation, with `gh` signed in, the SSH agent holding the signing key, the Fedora 44 toolbox
`vox-nubis`, and the Mac reachable (`ci/.env.local`, `ci/mac.sh`):

```sh
ci/release.sh                              # the next version, and its notes
ci/release.sh build --vm                   # develop's head: the gate, Linux here, the Mac's disk image there,
                                           # into target/builds/2.0.0-202612251530/, then on the GNOME lab VM
ci/release.sh builds                       # the builds, newest last
lab/packaging/matrix.sh --dist target/builds/2.0.0-202612251530   # its files on Fedora, Ubuntu and Arch
ci/release.sh publish latest beta --dry-run
ci/release.sh publish latest beta          # tag v2.0.0-build.202612251530, the pre-release, vox-nubis@beta, the feed
ci/release.sh publish 202612251530 stable  # the same files: v2.0.0, Latest, both casks, main; docs/releases/2.0.0.md
```

`build` takes a ref (any commit; develop by default), `--version X.Y.Z` to choose the version by hand, `--no-mac` for a Linux build for the lab alone, and runs the Mac's part over SSH: a
checkout of its own there (`Developer/Private/vox-nubis-release`, `VOX_NUBIS_MAC_CHECKOUT`) gets the build's tree, and
`mac/release.sh` runs in a Terminal window of the maintainer's session (`ci/mac.sh release VERSION BUILD`), where the
login keychain is open. Publishing needs Sparkle's key, `~/.config/vox-release/sparkle-ed25519.pem`, and push access
to `jakobhviid/homebrew-tap`; nothing on GitHub builds.

On a Mac, the disk image alone, to check the build:

```sh
mac/release.sh --unsigned        # no certificate needed: the disk image, not signed (as over SSH)
mac/release.sh --not-notarized   # signed with Developer ID (from Config/Local.xcconfig; in Terminal)
mac/release.sh                   # signed and notarized (the App Store Connect key named in mac/.env.local)
mac/release-profile.py check     # the App IDs and their Developer ID profiles, through the App Store Connect API key
lab/mac-vm/vm.sh judge mac/build/release/vox-nubis-VERSION-BUILD.dmg   # Gatekeeper on the test VM, as a download
```

A tarball alone, to try, from the toolbox. It builds libvpx and Google's
audio processing module from source for the window to link, which needs `nasm` on x86_64, `meson`, `ninja-build` and
`clang` (`sudo dnf install nasm meson ninja-build clang`), and the network for abseil's source:

```sh
VOX_NUBIS_VERSION=2.0.0 VOX_NUBIS_BUILD=202612251530 linux/packaging/vox-nubis-tarball.sh /tmp/vox-tarball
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

`VOX_NUBIS_CALL_PAGE_SIZE=2` makes a page of a call's grid hold two tiles instead of sixteen, for a check of the
grid's pages with few people (the Mac's Dev build takes `-callPageSize 2`).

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

## The account's database, and going back to 2.0

Each account's state is in two SQLite files (ARCHITECTURE.md, "The store"; SPEC.md, "What it keeps"), the account's
folder named after its key (`alice@cloud.example.com` as `alice_cloud.example.com`):

| | What must survive | What may go |
|---|---|---|
| Linux | `~/.local/share/vox-nubis/<account>/state.sqlite3` | `~/.cache/vox-nubis/<account>/cache.sqlite3` |
| Flatpak | `~/.var/app/dev.hviid.VoxNubis/data/vox-nubis/<account>/state.sqlite3` | `~/.var/app/dev.hviid.VoxNubis/cache/vox-nubis/<account>/cache.sqlite3` |
| Mac | `~/Library/Containers/dev.hviid.VoxNubis/Data/Library/Application Support/data/<account>/state.sqlite3` | `.../Data/Library/Caches/account/<account>/cache.sqlite3` |

With the app closed, `sqlite3 -readonly state.sqlite3 'SELECT token, item, row FROM intents'` shows the outbox
(`drafts`, `call_layouts`, `manual_order` and `scheduled_here` the same way). Deleting `cache.sqlite3` and its `-wal`
and `-shm` costs only a fetch.

The first start of 2.1 moves 2.0's files in and renames each to `<name>.migrated`, beside where it was. Where that
fails, the log says "the account's database is not used in this run, the files are: ..." and the app runs on the
files, the database left as it was before; the next start tries again.

Going back to 2.0.0 needs nothing to start it: 2.0.0 ignores the database and the renamed files, so it starts without
the drafts, the unsent messages, the cache and the call layouts that moved, and without anything 2.1 wrote since. What
it writes then, 2.1 moves in at its next start, the outbox merged by each message's reference. To give 2.0.0 what
moved, quit, rename the files back **and delete the account's two databases** (else 2.1 would send again what 2.0.0
sends from the outbox), then start 2.0.0. Deleting the databases deletes what 2.1 kept since, messages still unsent in
2.1 among it: let 2.1 send them first.

```sh
for folder in ~/.local/share/vox-nubis/<account> ~/.cache/vox-nubis/<account>; do
  find "$folder" -name '*.migrated' -exec sh -c 'mv -n "$1" "${1%.migrated}"' _ {} \;
  rm -f "$folder"/state.sqlite3* "$folder"/cache.sqlite3*
done
```

2.0.0 then has what it had when 2.1 moved it, not what changed in 2.1 since; starting 2.1 again moves it in afresh. The
renamed files are kept through 3.x; the first release after deletes them (ROADMAP.md).
