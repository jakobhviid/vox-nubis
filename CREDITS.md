# Credits

## Where it comes from

- **[Verso](https://github.com/jakobhviid/verso)** by Jakob Hviid (MIT), a native Immich app for Linux and Apple's
  platforms: this repository's architecture (a portable Rust core under native apps), its rules, docs, versioning
  and release tooling, lab (the GNOME VM and the macOS test VM), Flatpak build and the Mac's build (the uniffi
  bridge, the XcodeGen project, the Dev build) are Verso's, carried over and adapted, and so is the top bar icon (its
  StatusNotifierItem and menu).

## Learned from, never copied

These are read to learn how Talk's API and signaling behave. Their licenses differ from ours, so nothing is copied
(AGENTS.md, "Hard rules").

- **[Nextcloud Talk](https://github.com/nextcloud/spreed)** (AGPL-3.0), the server, its web app and its API
  documentation; from its web app, the behaviour of making pictures smaller before they are sent and of showing
  consecutive files as one group (read, not copied).
- **[Nextcloud Talk for Android](https://github.com/nextcloud/talk-android)** and
  **[for iOS](https://github.com/nextcloud/talk-ios)** (GPL-3.0), the official native clients.
- **[Nextcloud Talk Desktop](https://github.com/nextcloud/talk-desktop)** (AGPL-3.0), the official desktop client;
  from it, the behaviour of trusting a server's certificate by its fingerprint, one per host (read, not copied).
- **[nextcloud-spreed-signaling](https://github.com/strukturag/nextcloud-spreed-signaling)** by struktur AG
  (AGPL-3.0), the High Performance Backend's signaling server and its protocol documentation.
- **[Client Push](https://github.com/nextcloud/notify_push)** (`notify_push`, AGPL-3.0), Nextcloud's push server and
  its documentation for clients.

## Libraries

- **[webrtc-rs](https://github.com/webrtc-rs/webrtc)** (MIT OR Apache-2.0): WebRTC in Rust, the engine of calls.
- **[Opus](https://opus-codec.org)** (BSD) through the [`opus`](https://crates.io/crates/opus) crate: calls' audio
  codec.
- **[libvpx](https://chromium.googlesource.com/webm/libvpx)** (BSD) through
  [`libvpx-native-sys`](https://github.com/kornelski/rust-vpx) (MPL-2.0): calls' VP8 video, and VP9 decoded and
  encoded in software.
- **[nnnoiseless](https://github.com/jneem/nnnoiseless)** (BSD-3-Clause), RNNoise in Rust: noise suppression.
- **[webrtc-audio-processing](https://gitlab.freedesktop.org/pulseaudio/webrtc-audio-processing)** (BSD) through the
  [`webrtc-audio-processing`](https://github.com/tonarino/webrtc-audio-processing) crate (BSD-3-Clause): Google's
  echo cancellation (AEC3), in every Linux build. The release tarball builds it in, with
  [Abseil](https://abseil.io) (Apache-2.0).
- **[GStreamer](https://gstreamer.freedesktop.org)** (LGPL-2.1, linked) through
  [gstreamer-rs](https://gitlab.freedesktop.org/gstreamer/gstreamer-rs) (MIT OR Apache-2.0): microphone, speakers,
  camera and the shared screen on Linux, and video decoded and encoded on the GPU through its `va` plugin. Through
  it, where the system has them (none linked or shipped): [dav1d](https://code.videolan.org/videolan/dav1d)
  (BSD-2-Clause) and [libaom](https://aomedia.googlesource.com/aom) (BSD-2-Clause) for AV1 in software, and
  [OpenH264](https://www.openh264.org) (BSD-2-Clause, Cisco's build) for H.264.
- **[yuvutils-rs](https://github.com/awxkee/yuvutils-rs)** (BSD-3-Clause OR Apache-2.0): I420 to RGB with SIMD, where
  GTK cannot take YUV.
- **[gtk-rs](https://gtk-rs.org)** (MIT): GTK 4 and libadwaita for Rust.
- **[libspelling](https://gitlab.gnome.org/GNOME/libspelling)** (LGPL-2.1-or-later), with
  **[GtkSourceView](https://gitlab.gnome.org/GNOME/gtksourceview)** (LGPL-2.1-or-later) and
  **[Enchant](https://rrthomas.github.io/enchant/)** (LGPL-2.1-or-later) underneath: spell checking in the composer on
  Linux, loaded at run time where the system has them (the Flatpak builds libspelling; ARCHITECTURE.md, "Spell
  checking").
- **[UniFFI](https://github.com/mozilla/uniffi-rs)** (MPL-2.0): the bridge between the Mac's Swift and the Rust core.
- **[Sparkle](https://sparkle-project.org)** (MIT): updates on the Mac. Its notice, with those of the parts it
  includes, is in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), which the app carries.
- **[GNOME's Icon Development Kit](https://gitlab.gnome.org/Teams/Design/icon-development-kit)** by Jakub Steiner
  (CC0-1.0): the symbolic icons Adwaita lacks (paper plane, people, web browser, a raised hand) and those Breeze
  lacks (the sidebar, the camera and microphone turned off, a display, a new chat, a list, a pin, a calendar), their
  strokes outlined.
- **[GdkPixbuf](https://gitlab.gnome.org/GNOME/gdk-pixbuf)** (LGPL-2.1-or-later), with
  **[glycin](https://gitlab.gnome.org/GNOME/glycin)** (MPL-2.0 OR LGPL-2.1-or-later) and
  **[libheif](https://github.com/strukturag/libheif)** (LGPL-3.0-or-later) underneath, as the system has them:
  HEIC pictures decoded on Linux (ARCHITECTURE.md, "Pictures in HEIF").
- **[oo7](https://github.com/bilelmoussaoui/oo7)** (MIT): the keyring. **[ashpd](https://github.com/bilelmoussaoui/ashpd)**
  (MIT): the ScreenCast and Background portals. **[zbus](https://github.com/dbus2/zbus)** (MIT): D-Bus, for the top
  bar icon.
- **[tokio-tungstenite](https://github.com/snapview/tokio-tungstenite)** (MIT): the HPB's and Client Push's
  WebSockets.
- **[rustls](https://github.com/rustls/rustls)** (Apache-2.0 OR MIT OR ISC): TLS, and the verifier that trusts a
  certificate the person confirmed; **[x509-parser](https://github.com/rusticata/x509-parser)** (MIT OR Apache-2.0):
  reading that certificate's details.
- **[freedesktop.org's sound theme](https://www.freedesktop.org/wiki/Specifications/sound-theme-spec/)** (its
  sounds under GPL-2.0, GPL-2.0-or-later, CC-BY-3.0 or CC-BY-SA, sound by sound; the two Vox Nubis plays are Ekiga's,
  GPL-2.0-or-later), bundled in the Flatpak with its credits, unchanged: the message sound and the ring.
- The other Rust crates we depend on are listed with their licenses in `Cargo.lock`'s dependency tree; a generated
  list comes with the first release.

## The audio measurement's recordings

The audio measurement (`shared/vox-call/tests/audio_measure`) fetches its recordings rather than keeping them in
git; `shared/vox-call/tests/fixtures/sources.tsv` lists each with its address and checksum.
- **Voices:** three readings from LibriVox's
  [Children's Short Works, Vol. 027](https://archive.org/details/childrensshortworks027_1902_librivox), read by
  LibriVox's volunteers into the public domain (Public Domain Mark 1.0).
- **Noises,** from Wikimedia Commons: [Table ventilator](https://commons.wikimedia.org/wiki/File:Table_ventilator.ogg)
  and [Typing fast](https://commons.wikimedia.org/wiki/File:Typing_fast.ogg) by stephan (public domain, from
  pdsounds.org), [Cafe ambiance](https://commons.wikimedia.org/wiki/File:Cafe_ambiance.ogg) by Marble Toast (CC0 1.0),
  and [Karlova 0001](https://commons.wikimedia.org/wiki/File:Karlova_0001.ogg) by Juan de Vojníkov (public domain).
- **The measures** are written from their papers: STOI (Taal, Hendriks, Heusdens and Jensen, IEEE TASLP, 2011) and
  SI-SDR (Le Roux, Wisdom, Erdogan and Hershey, ICASSP 2019). The recordings are decoded with
  [lewton](https://github.com/RustAudio/lewton) (MIT OR Apache-2.0), and the measures' FFTs are
  [RustFFT](https://github.com/ejmahler/RustFFT)'s (MIT OR Apache-2.0), both only in the test.
