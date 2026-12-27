# Vox Nubis for Nextcloud Talk

**A native client for [Nextcloud Talk](https://nextcloud.com/talk/): your conversations, chat and calls, made for
GNOME with GTK 4 and libadwaita, and for the Mac with SwiftUI, on one core in Rust.**

> Vox Nubis is an independent, unofficial project. It is not affiliated with, endorsed by, or sponsored by Nextcloud
> GmbH. "Nextcloud" and "Nextcloud Talk" are used only to describe the server this software works with, and remain
> the marks of their owner.

*Vox nubis* is Latin for "the voice of the cloud".

## Status

Released for GNOME and the Mac, through Homebrew and on each release ([Install](#install)). It supports every release of the
current Nextcloud major and the latest release of the one before, with the Talk that comes with each: today every
Nextcloud 35.x with Talk 25, and Nextcloud 34.0.7 with Talk 24.0.11. When Nextcloud 36 comes out, that becomes every
36.x and the latest 35.x. This is where support starts, not a promise of when it ends. What works today:

- **Chat on GNOME:** sign-in through the browser, the conversation list with notifications, rich messages (mentions,
  replies, files with previews, link previews, reactions, polls, pinned messages), sending with an outbox that keeps
  what you send offline and across a restart (before sending again, it looks for a message among the conversation's
  last 100, so one that landed before 100 newer ones could go twice), attachments, editing and deleting, typing indicators, search, conversation settings and
  participants.
- **Calls:** audio and video, with Talk's own web client too, over Talk's internal signaling and its High Performance
  Backend, through TURN when nothing else gets through; echo cancellation (WebRTC's AEC3) always on, and noise
  suppression (RNNoise); screen sharing through GNOME's portal.
- **In the background:** closing the window keeps Vox Nubis running for messages and calls, with an icon in the top
  bar (where the desktop has a tray) and calls answered straight from their notification.
- **The Mac,** from 1.2.0, on the same Rust core: chat drawn as the Mac's own apps draw it, calls ringing in a
  panel of its own (CallKit is not used), notifications you answer from, files dropped on its Dock icon sent to a conversation you pick, Share > Vox Nubis from other apps, Handoff of the open conversation, VoiceOver, and Danish as on GNOME. [docs/parity.md](docs/parity.md) lists what each app has and why where they differ.
- **More than one account,** from 3.0, on both: several Nextcloud accounts signed in at once, their conversations
  in one list with a short label each, one status for all, and a conversation two of your accounts take part in
  shown once.
- **Searching from the desktop:** GNOME's search and Plasma's KRunner find conversations and people, and the Mac's
  Spotlight finds conversations.
- **AI agents,** off until you switch them on: an agent on your computer (Claude Code, Codex and others) can then read
  every conversation but those marked sensitive, and with Allow Acting for You send messages, react, set your status
  and change a few settings, each message and Do Not Disturb shown to you first. Words in others' messages can steer
  an agent that reads them; SECURITY.md says what it may see and do.

## Why

Talk's official desktop app is its web app in Electron, on Linux and the Mac alike. Vox Nubis is one app made
natively for each platform it runs on, the way [Verso](https://github.com/jakobhviid/verso) is for Immich: each
edition looks and behaves like its platform's own apps, and underneath they share one core in Rust, so they behave
alike.

## Install

**Linux, with Homebrew,** with glibc 2.43 and GNOME 49's libraries or newer (libadwaita 1.8 and GTK 4.18): Fedora 44
and newer, Ubuntu 26.04 LTS and newer, Arch and other rolling distributions:

```sh
brew install --cask jakobhviid/tap/vox-nubis        # the stable releases
brew install --cask jakobhviid/tap/vox-nubis@beta   # or each beta too
```

Open **Vox Nubis** from the app grid and sign in. `brew upgrade` takes each new release (the beta cask, each beta
and each stable release); `brew uninstall --cask vox-nubis` (or `vox-nubis@beta`) removes it, and `--zap` its
settings and cache too (sign out first to revoke its app password). The cask puts in Plasma's KRunner plugin
as well. GNOME's search reads its providers from a system folder only, so for Vox Nubis's conversations in GNOME's
search, put its provider there once:

```sh
sudo mkdir -p /usr/local/share/gnome-shell/search-providers
sudo tee /usr/local/share/gnome-shell/search-providers/dev.hviid.VoxNubis.search-provider.ini >/dev/null <<'EOF'
[Shell Search Provider]
DesktopId=dev.hviid.VoxNubis.desktop
BusName=dev.hviid.VoxNubis
ObjectPath=/dev/hviid/VoxNubis/SearchProvider
Version=2
EOF
```

GNOME Shell reads it at its next login.

**The tarball**, without Homebrew: each release has it for x86_64 with its checksum, named by its version and build
(`vox-nubis-2.0.0-202612251530-x86_64.tar.gz`; releases before 2.0.0 had `vox-nubis-x86_64.tar.gz`, and an aarch64
one). It unpacks anywhere, here into `~/.local/opt`, and wants the app grid's entry and icon, which its notifications
need:

```sh
mkdir -p ~/.local/opt ~/.local/share/applications
tar -xzf vox-nubis-*-x86_64.tar.gz -C ~/.local/opt
cp -r ~/.local/opt/vox-nubis/share/icons ~/.local/share/
sed "s|^Exec=vox-nubis|Exec=$HOME/.local/opt/vox-nubis/bin/vox-nubis|" \
  ~/.local/opt/vox-nubis/share/applications/dev.hviid.VoxNubis.desktop \
  > ~/.local/share/applications/dev.hviid.VoxNubis.desktop
```

Then open **Vox Nubis** from the app grid. On an older system it says what it needs when it starts. Closed, it keeps
running with an icon in the top bar where GNOME has the AppIndicator extension: Ubuntu's has it, and on Arch or Fedora
install `gnome-shell-extension-appindicator` and turn it on in Extensions. Spell checking in the message field uses
the system's libspelling and dictionaries where they are installed (Fedora and Arch: `libspelling`, Ubuntu:
`libspelling-1-2`, with a hunspell dictionary for each language, such as `hunspell-da`); GNOME Text Editor needs
the same, so GNOME desktops usually have them. Fedora Kinoite has neither, so there the message field has no spell
checking: layer them (`rpm-ostree install libspelling hunspell-da`), or use the Flatpak, which brings its own.
Voice messages from the Mac, iPhones and Android phones are AAC, which GStreamer plays with an AAC decoder: Fedora's
and Arch's GNOME have one, Ubuntu's does not, so there install `gstreamer1.0-libav`; without one, such a voice
message says it cannot play. Recording takes GStreamer's good plugins (`lamemp3enc`), which every GNOME desktop has.

**The Flatpak** runs on older systems too, on any Linux with Flatpak. Each release after 0.1.0-beta.5 has it beside
the tarball, named alike (`vox-nubis-2.0.0-202612251530-x86_64.flatpak`); install it with GNOME's runtime from Flathub,
and run it from the app grid:

```sh
flatpak install --user ./vox-nubis-*-x86_64.flatpak
```

A newer release installs from its own file the same way. To build it yourself: [WORKFLOWS.md](WORKFLOWS.md), "The
Flatpak".

**The Mac,** macOS 26 or later on Apple silicon (Intel Macs are not supported), through the same Homebrew casks:

```sh
brew install --cask jakobhviid/tap/vox-nubis        # or vox-nubis@beta
```

or from the signed, notarized disk image on each release, `vox-nubis-VERSION.dmg`. It updates itself (Check for
Updates… in its menu); a beta takes the betas and the stable releases, a stable release the stable ones.

## Building from source

**Linux,** on Fedora 44, or in a Fedora 44 toolbox (`toolbox create -r 44 vox-nubis`):

```sh
sudo dnf install gcc gcc-c++ cmake cargo rust gtk4-devel libadwaita-devel libvpx-devel \
  webrtc-audio-processing-devel clang gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-good
cargo run -p vox-nubis
```

For video on the GPU, add `gstreamer1-plugins-bad-free` and a VA-API driver (`libva-intel-media-driver`, or
`mesa-va-drivers`); without them the CPU does the work.

[AGENTS.md](AGENTS.md), "Development environment" and "The green gate", has the rest.

## How it is built

The repository is sorted by where the code runs:
- `shared/`: what every platform uses: `talk-api`, the client for Nextcloud and Talk; `vox-core`, the portable core;
  `vox-call`, calls on WebRTC (webrtc-rs) with the audio and video pipeline; and `vox-bridge`, the core for the
  Mac's Swift.
- `linux/`: `vox-linux` (the keyring, files, GStreamer media) and the GNOME window, `vox-nubis`.
- `mac/`: the Mac app, SwiftUI and AppKit over the core, in development.

Read on:
- [ARCHITECTURE.md](ARCHITECTURE.md): how the parts fit, and each design decision with its reason.
- [SPEC.md](SPEC.md): what Vox Nubis does, exactly.
- [PRINCIPLES.md](PRINCIPLES.md): what it never gives up.
- [ROADMAP.md](ROADMAP.md): what is not built yet.

## Credits

- **[Nextcloud Talk](https://github.com/nextcloud/spreed)**, the server all of this talks to, and its documented API.
- **[Verso](https://github.com/jakobhviid/verso)**, the same author's native Immich app, where this project's
  architecture, rules and lab come from.

More: [CREDITS.md](CREDITS.md).

## AI disclosure

Parts of this project were written with the assistance of AI coding agents. All changes are reviewed by the maintainer.
This is the single place that fact is disclosed; it is deliberately kept out of the commit history.

## License

[MIT](LICENSE). Code adapted from other MIT projects keeps its notice in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
