# ROADMAP

The single home for what is not built: milestones, open questions, and ideas parked on purpose. There is no
TODO.md and there are no stray TODO comments. Every milestone ends with an end-to-end check on Erebus (AGENTS.md,
"Testing on Erebus"). A finished milestone keeps a short entry: what it delivered, and where SPEC.md and
ARCHITECTURE.md describe it.

## M0. The foundation

The repository, its rules, docs, CI and lab taken from Verso; a workspace that builds, with `talk-api` (status and
Login Flow v2), `vox-core` (the product's names) and a placeholder GNOME window.

Still open:
- Check Nextcloud's trademark guidelines for a third-party app named "for Nextcloud Talk", before anything is
  published to a store or package repository.
- Claim the name where it will be needed: the crates (`talk-api` is a generic name, and may be taken; publish under
  `vox-nubis-*` names if so), Flathub's `dev.hviid.VoxNubis`, the Homebrew tap.

## M1. The API and the lab

- `lab/nextcloud-server/` and its skill: a disposable Nextcloud with Talk in a container on Erebus, seeded users,
  conversations and messages, throwaway credentials in `.env.local`; the HPB and a TURN server as options.
- `talk-api`: capabilities, conversations, chat (history, long polling for new messages, sending, replies,
  reactions, edits and deletes as capabilities allow), participants, avatars, file shares into a conversation.
- `vox-core`: the account and sign-in flow over Login Flow v2, the credential through a keyring trait, the send
  queue and drafts (PRINCIPLES.md, 1).
- Contract tests against the lab server, on the oldest supported Nextcloud and the newest.

## M2. Chat on GNOME

The window as a real client: sign-in through the browser, the conversation list, the timeline, sending, unread
counts, notifications, and the keyring. Open questions:
- Notifications and incoming calls while the window is closed: the Background portal, or a separate service as
  Verso's tray has.
- The layout: libadwaita's split views for the list and the timeline, and how the timeline renders long histories
  (a `GtkListView` with recycling, as Verso's grid does).

## M3. Chat on the Mac

Verso's Mac setup brought over: the uniffi bridge (`vox-bridge`), the XcodeGen project, the Dev build, the
`mac-dev` and `mac-test-vm` skills, and CI's macOS job. The same chat as M2, in SwiftUI.

## M4. Calls, pure Rust

A media crate behind the call trait (ARCHITECTURE.md, "Calls") on webrtc-rs: the internal signaling and the HPB,
ICE through TURN, audio both ways with Talk's web client, then video, on Linux (PipeWire and the portals) and the Mac
(AVFoundation). Screen sharing after.

## M5. Audio processing from libwebrtc

Echo cancellation, noise suppression and gain control from Google's WebRTC through LiveKit's `libwebrtc` bindings,
for the parts that turn out to be needed in M4's calls, measured before and after. Moving the whole engine stays
open if the parts do not come apart cleanly.

## First release

Verso's release tooling brought over when there is a build worth handing anyone: `ci/release.sh` and its three
stages, the packaging (tarball and cask, rpm, deb, Flatpak), the release workflow and the `release` skill;
translations in `po/` (ARCHITECTURE.md, "Translations"); the app icon (DESIGN.md).

## Parked on purpose

- **The iPhone and the iPad:** Talk's own iOS app is native already. Worth weighing only if the Mac app's Swift makes
  an iPad edition nearly free.
- **A Plasma interface:** a Kirigami frontend over the same core, if a maintainer who uses Plasma comes.
- **Windows.**
