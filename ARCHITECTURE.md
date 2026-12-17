# ARCHITECTURE

How Vox Nubis is built and why. [SPEC.md](SPEC.md) is the contract (what it does), and [PRINCIPLES.md](PRINCIPLES.md)
holds the invariants. This file is the model and the reasoning: every design choice is stated with its reason, and
where a question tends to come back, the alternative that lost is named with the reason it lost.

It goes by layer: what Vox Nubis is; the shared core (`talk-api`, `vox-core`); calls; Linux; the Mac; and what runs
across the platforms (translations, releases, testing).

A claim marked *verified* was observed on a real system, in the lab AGENTS.md describes ("Testing on Erebus").

## What Vox Nubis is

Vox Nubis ("Vox Nubis for Nextcloud Talk", Latin for "the voice of the cloud") is a native client for Nextcloud
Talk: conversations, chat, and audio and video calls, against a person's own Nextcloud server.

**Why it exists:** Talk's official desktop client is the web app bundled in Electron, on Linux and the Mac alike,
and no native client exists for GNOME or the Mac. The community clients that exist are Qt or Kirigami (Kommunicator,
TalQ), Flutter (Tala), or alphas that cover chat only (Nextcloud Native). Prior art, below, has the list.

Order of platforms:
1. **Linux, on GNOME** (GTK 4 and libadwaita) first.
2. **The Mac** next (SwiftUI and AppKit), on the same core through a bridge, as Verso's Mac app is.
3. **The iPhone and the iPad** are not planned: Talk's own iOS app is native already (ROADMAP.md, "Parked on
   purpose").

**On KDE Plasma** the GTK window runs as on GNOME. There is no Plasma interface, as there is no maintainer who uses
Plasma every day; a Kirigami frontend over the same core is possible later. There is no Windows edition.

## The shared core

What more than one platform uses lives in `shared/`, and what one platform alone uses lives in its own folder
(`linux/`, later `mac/`), named by where it runs. This is Verso's layout, for Verso's reason: the Mac's Swift calls
the same Rust the Linux window does, so the two behave alike and a fix lands once.

### Crates

| Crate | Runs on | Kind | Holds |
|---|---|---|---|
| `talk-api` | every platform | lib | The Nextcloud client: `status.php`, Login Flow v2 and, next, Talk's OCS endpoints (conversations, chat, participants, call signaling over the internal backend) and the High Performance Backend's WebSocket |
| `vox-core` | every platform | lib | The model the apps share: the account and sign-in flow, the conversation list and its order, the message timeline and its cache, drafts and the send queue (PRINCIPLES.md, 1), the call's state machine, the product's names and notice (`product`) |
| `vox-nubis` | Linux (GNOME) | bin | The window, GTK 4 and libadwaita over `vox-core` |

To come, as Verso has them: a media crate behind the call trait (below), a bridge crate for the Mac (`vox-bridge`,
through uniffi), and on Linux, if the window and a background part need splitting, a toolkit-free crate between them
(Verso's `verso-desktop`).

**What keeps the boundary honest:**
- The core is compiled for `aarch64-apple-darwin` without a Mac (the green gate's portability check, AGENTS.md).
  It runs with `--no-default-features`, which leaves out TLS: ring's C code does not cross-compile for macOS on
  Linux.
- OS services (the keyring, notifications, directories, the clock, audio and video devices) come in through traits,
  and the core's tests run with in-memory ones.

**Key dependencies:**

| Area | Crates |
|---|---|
| Core | `reqwest` (rustls with the system's root certificates, no OpenSSL), `serde`, `thiserror`, `url`, `tokio` (timers only), `getrandom` (reference ids); next a WebSocket client for the HPB |
| Calls | `webrtc` (webrtc-rs) first; later LiveKit's `libwebrtc` for audio processing (Calls) |
| Window | `gtk4`, `libadwaita` |
| Mac bridge (to come) | `uniffi` |

**Error types:** the core uses typed errors (`thiserror`), so each app can tell offline from signed out from a
refused request from a server that answers strangely. `anyhow` with context is for the edges, if a command line comes.

### Signing in

Sign-in is Nextcloud's **Login Flow v2**: the app asks the server to start a flow, opens the address it gets in the
system browser, and polls until the person has signed in there, when the server hands back an **app password**.

- **Why the browser:** the person signs in on Nextcloud's own page, with whatever it asks for (two factors, single
  sign-on, a passkey), and the app never sees their password. It is what Talk's own clients and Nextcloud's desktop
  client do.
- **Why an app password:** it can be revoked alone, from Settings, Security, Devices and sessions, where it is named
  after the app's user agent (`Vox Nubis (Linux)`; `product::user_agent`).
- **The poll** answers 404 until the flow is done, then the app password once; a flow is forgotten after 20 minutes
  (per Nextcloud's documentation; not yet verified).
- **Where it is kept:** the keyring on Linux (the Secret Service, through the portal in a Flatpak), the Keychain on
  the Mac (SECURITY.md).

### Chat

Two layers, as everywhere in the core: `talk-api` speaks the protocol and types what Nextcloud sends; `vox-core`
turns it into what the apps show, as state machines with no network in them, so every rule is a unit test.

| Module | Holds |
|---|---|
| `talk_api::capabilities` | Talk's features by name and the settings the chat needs (`chat.max-length`, read privacy, `attachments`), and whether the server resolves links (`core => reference-api`) |
| `talk_api::conversations` | The list (v4 `room`), with `X-Nextcloud-Talk-Hash` and `X-Nextcloud-Talk-Modified-Before`; one conversation, note to self, making one, favourites, avatars; types, roles and permission bits |
| `talk_api::chat` | History, waiting, sending, editing, deleting, read and unread, the context around a message, mention suggestions, shared items; the message model |
| `talk_api::reactions` | Adding, taking back and listing reactions |
| `talk_api::rich` | A message's `{placeholders}` and parameters made into segments: text, mentions, files, other objects |
| `talk_api::files` | Attaching (upload, then share into the conversation), downloading, previews, avatars, the account's user id |
| `talk_api::references` | Link previews, resolved by the server |
| `vox_core::conversations` | The list kept by token, its order, full and incremental refreshes, what a refresh removed, unread totals |
| `vox_core::timeline` | One conversation's messages and outbox, merged: the rules below |
| `vox_core::session` | A timeline driven against the server: loading, waiting, the outbox sent in order, attachments, edits, reactions, read marker, previews |
| `vox_core::drafts`, `vox_core::links` | Drafts per conversation behind a store trait; finding links and caching their previews |
| `vox_core::account` | The sign-in flow and the key store trait |

**Capabilities first.** A server's capabilities decide which features the app offers, never the version number.
Talk's change while it runs; the conversation list's `X-Nextcloud-Talk-Hash` changes with them, and
`vox_core::conversations` says when to fetch them again.

**Waiting, not polling on a timer.** New messages come by a request the server holds open until something arrives
(`lookIntoFuture=1`, up to 60 s), as Talk's own clients do. The request's own deadline is the wait plus a margin, so a
dropped connection is noticed rather than waited on (PRINCIPLES.md, 3). History and waiting never move the read
marker (`setReadMarker=0`) nor mark notifications read: the app moves it when the person has seen the messages, so
an open but unseen window does not swallow them. Talk puts the marker on the newest shown message at or before the
one given: hidden system messages do not count (*verified*, Talk 25).

**Changes arrive as messages.** An edit, a deletion or a reaction is a system message (`message_edited`,
`message_deleted`, `reaction`, `reaction_revoked`) whose `parent` is the changed message as it is now; the timeline
replaces the message with it and does not show the system message. `history_cleared` drops everything before it and
is shown. History pages need none of this: they carry messages as they are.

**The outbox, and honest sending** (PRINCIPLES.md, 1 and 2). Every outgoing message gets a random reference id
(64 hex characters, `vox_core::new_reference_id`), which comes back on its message. Messages go in the order they were
written, one at a time. A send that fails at the server (too long, read-only, no permission) is marked failed with the
reason and kept for the person to edit, retry or discard. A send whose outcome is unknown (the connection dropped
after the request left) is **unconfirmed**: nothing overtakes it, and before it is sent again the newest 100 messages
are checked for its reference id. If it is there, it was delivered; only if it is not does a text go back in the
queue. An unconfirmed **file** is never uploaded again by itself: it waits for its echo, as uploading twice is worse
than waiting. The outbox is serialisable, so an app keeps it through a restart; a message that was sending when the
app stopped comes back unconfirmed.

**Attachments** are Talk's two-step: upload over WebDAV into the account's files, then share into the conversation,
which posts the message. Two paths, by capability:
- **Classic** (`/Talk` folder): uploaded with `If-None-Match: *`, so an existing file is never overwritten; a taken
  name becomes `name (1).ext`, as Nextcloud names copies. Then a room share (type 10) with `talkMetaData` (caption,
  reply, silent) and the reference id.
- **Conversation subfolders** (`config => attachments => conversation-subfolders`): Talk's attachment endpoints. The
  file goes into the conversation's Draft folder under a temporary name (the reference id), and the attachment call
  moves it into the shared folder, settles its name and posts the message, so nobody sees a half-uploaded file.
  Talk 25 has it; its sharing API still takes the classic path too, and both are contract-tested (*verified*).

WebDAV paths use the account's **user id**, which may differ from its login name, so the account keeps both. Bytes
come from the app (the core never reads files itself); large files will need Nextcloud's chunked upload (ROADMAP.md).

**Link previews are resolved by the server** (Nextcloud's reference API), never fetched by the app: the person's
address is not handed to every site a message links to, Nextcloud's own links (a file, a Deck card, a conversation)
resolve with what the account may see, and the result matches what Talk's web app shows. The first link of a
person's message gets a card; each link is asked for once per session, and a link the server cannot resolve is
remembered as such. A preview's picture is usually on the server and fetched with the account's credentials
(`Client::fetch_own`), which refuses any URL on another host, so the app password never leaves the server.

**Rich text, segmented in the core.** Talk's messages are rich object strings: text with `{placeholders}` and a
parameter for each (a mention, a file, a poll, the actor of a system message). The core makes them into segments, so
every app lays out mentions and files natively without parsing text of its own, and an unknown kind still shows its
name. Markdown (`markdown: true`) is left to each platform's renderer.

**PHP's JSON** sends an empty map as `[]`, some ids as numbers, a file's size and dimensions as strings, and the
account's display name twice (`displayname`, `display-name`); `talk-api` reads both
(`serde_lenient`), so a conversation without a last message or a message without reactions does not fail to parse.

**A cache, not a store** (PRINCIPLES.md, 5): the timeline can be cached for a fast start and offline reading, and the
server's answer always wins. The cache itself is to build (ROADMAP.md).

## Calls

Talk calls are WebRTC. Signaling goes over one of two paths, which a server's settings decide:
- **The internal signaling**, through Talk's OCS API, by polling; calls are then a mesh, every participant sending to
  every other.
- **The High Performance Backend** (HPB): a WebSocket to the signaling server, with Janus as the SFU, so each
  participant sends once. Larger calls need it.

The media engine sits behind a trait in the core: what the apps and the signaling ask of a call (join, leave, mute,
a track's state, devices) is one interface, and the engine behind it can change without the apps noticing.

**The engine starts as webrtc-rs** (pure Rust: ICE, DTLS-SRTP, data channels, Opus and VP8 through the codec crates).
It keeps the build to Cargo alone, cross-compiles for the Mac as the rest of the core does, and is enough to prove
signaling, ICE through TURN, and audio both ways with Talk's web client and the HPB (the maintainer's choice,
2026-12).

**What webrtc-rs lacks, and where it would come from:** echo cancellation, noise suppression, automatic gain and
jitter handling of the quality browsers have, and camera, microphone and screen capture. Capture is each platform's
(PipeWire and the portals on Linux, AVFoundation and ScreenCaptureKit on the Mac), behind the trait. The audio
processing is taken from Google's WebRTC through LiveKit's `libwebrtc` bindings, for the parts that turn out to be
needed, rather than written: the alternative, moving the whole engine to `libwebrtc`, stays open if the parts do not
come apart cleanly (ROADMAP.md, M5).

## Linux

The window is GTK 4 and libadwaita, following the GNOME HIG (PRINCIPLES.md, 7). Open questions for M2, in ROADMAP.md:
whether notifications and an incoming call need a background part when the window is closed (the Background portal,
as GNOME's own apps use) or a separate service as Verso's tray has, and how the sidebar of conversations and the
timeline map to libadwaita's split views.

**Packaging** comes from Verso when there is something to ship: the tarball for Homebrew's cask, the rpm and the deb
built in containers of their distributions, and a Flatpak, which for Vox Nubis can be a first-class build rather than
Verso's test one (AGENTS.md, "Keep a Flatpak possible").

## The Mac

To come (ROADMAP.md, M3), the way Verso's Mac app is built: SwiftUI and AppKit, an XcodeGen project, the core
through a uniffi bridge (`vox-bridge`) built by a script into `mac/build/`, and a Dev build with an identity of its
own (`dev.hviid.VoxNubis.Dev`) so it runs beside a release.

## Across the platforms

### Translations

From Verso, when the first texts settle: gettext catalogs in `po/`, one source for Linux and the Mac, every text
with a comment for translators. English first; the languages follow Verso's list.

### Releases

Verso's three stages and channels (AGENTS.md, "Versioning"), with its scripts, when there is a first build to hand
anyone.

### Testing

| Layer | What | Where |
|---|---|---|
| Unit | Address parsing, the API's models against what Nextcloud sends, the core's state machines | `cargo test` |
| Contract | `talk-api` and `vox-core`'s session against a real Nextcloud with Talk, run on demand and before milestones (`cargo test -p talk-api --test contract` and `-p vox-core --test session_contract`, with `--ignored` and the lab's `.env.local`; the `lab-nextcloud-server` skill) | Erebus `lab/nextcloud-server` |
| Calls | A call between Vox Nubis and Talk's web client in a browser, through the internal signaling and through the HPB, with TURN | Erebus |
| Desktop | The window, notifications, the keyring, PipeWire audio in a real session, screenshots | `lab/gnome-vm` |
| The Mac | As Verso's: CI's macOS job, and the maintainer's Mac | To come |

### Prior art

| Project | Relation to this one |
|---|---|
| [nextcloud/talk-desktop](https://github.com/nextcloud/talk-desktop) (AGPL-3.0) | The official desktop client: Talk's web app in Electron. What Vox Nubis is the native alternative to. Read, never copied |
| [nextcloud/talk-android](https://github.com/nextcloud/talk-android), [talk-ios](https://github.com/nextcloud/talk-ios) (GPL-3.0) | The official mobile clients, native; the best reference for how a native client uses the API and signaling. Read, never copied |
| [Kommunicator](https://codeberg.org/lubuwest/kommunicator) | A Kirigami (KDE, Qt 6) client for Linux, in alpha |
| [TalQ](https://help.nextcloud.com/t/talq-a-native-non-electron-windows-desktop-client-for-nextcloud-talk-open-source-beta/245200) | A Qt and C++ client, Windows first |
| [Tala](https://github.com/kz6fittycent/tala) (AGPL-3.0) | A Flutter client with chat and calls, as a snap |
| [Nextcloud Native](https://linuxiac.com/this-new-nextcloud-client-looks-surprisingly-good-already/) | A multi-app Nextcloud client in alpha, with Talk's chat and no calls yet |

Credits and licenses: [CREDITS.md](CREDITS.md).

## Note for the house guidelines

This project follows the maintainer's house style, `rust-cli-guidelines` (a private guide), which assumes
run-and-exit command-line tools. The deviations are Verso's, for the same reasons:

- **A desktop app first,** with no command line yet: the guidelines' CLI surface (`--json`, `--llm`, completions)
  applies when one comes.
- **`CLAUDE.md` is a symlink** to `AGENTS.md` (the maintainer's choice), rather than the short pointer.
- **Typed errors in the core,** with `anyhow` at the edges.
- **The repository is sorted by where code runs** (`shared/`, `linux/`, `mac/`) rather than `crates/`.
- **The release pipeline** is Verso's tagged three stages, not the guidelines' release on every push to main, and
  every release is kept.
