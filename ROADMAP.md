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

Built: the lab server (`lab/nextcloud-server`, Nextcloud 35 with Talk 25), and the chat's shared core with its
contract tests against it (ARCHITECTURE.md, "Chat"; SPEC.md, "Chat"): capabilities, the conversation list, history
and waiting, sending through an honest outbox, edits, deletions, reactions, read markers, mentions, shared items,
attachments on both of Talk's paths, downloads and previews, link previews, drafts and sign-in. Then the rest of
Talk's chat and conversation API, with the core's models for it: participants and moderation, bans, conversation
settings and tags, pins, threads, polls, reminders, scheduled messages, locations, voice messages, chunked and
streamed files, message search, notifications and statuses; breakout rooms, with `switchto` on the HPB and the same
moves read off the conversation list without it. Client Push (`notify_push`) says when to fetch the
notifications and the conversation list, with timers where the server has none (SPEC.md, "Updates"); the lab
server runs it.

Still open:
- The lab: the calls layer (coturn, the HPB, the browser peer) in CI's weekly run, if call tests are to run there
  too (the chat's contract tests run there, untried on a GitHub runner until the first run).
- Push notifications (a device registered with Nextcloud's push proxy), if the apps want alerts while closed; until
  then they listen to Client Push, or poll, while they run.
- Client Push in CI's stack (`ci.sh`), so `push_contract` and `updates_contract` run there too; they run against the
  lab server only.
- Conversation summaries (`chat-summary-api`, through Nextcloud's task processing): the lab has no AI provider, so
  the server does not offer them there.
- Talk's API the chat does not use yet: bots, federation invitations, Matterbridge, recordings, importing
  participants from CSV, conversation presets, calendar meetings.

## M2. Chat and calls on GNOME

Built (SPEC.md, "The window (Linux)"; DESIGN.md, "The GNOME interface"): sign-in through the browser, the
conversation list with notifications and incoming calls, the timeline with rich messages, files, link previews,
replies, reactions and the message menu, the composer with mentions, emoji, attachments, editing and drafts, the
conversation details panel (participants with their moderation, shared items with the pinned messages, notifications
with important and sensitive, the picture, and settings with guests, a password, who may join, the lobby's start time
and clearing the history), typing indicators,
the pinned-message banner, the conversation row menu and archived conversations, one's status, search
in a conversation, polls, the call window with GStreamer's microphone, speakers and camera, and preferences. Checked in the
GNOME lab VM against the lab server, a call included. Then breakout rooms: the moderators' dialog, the bar in a
room and in an open main conversation, and calls that follow the rooms. Then New Conversation with a people picker (search
by name, one-to-one or a named group with everyone added, a group without people, open conversations to join),
the picker adding participants on the details panel too.

Still open:
- Alerts from the notification list (`vox_core::notifications`) rather than unread counts, so a notification read
  or dismissed elsewhere is withdrawn from the desktop (SPEC.md, "Notifications"): Client Push already says when to
  fetch it.
- Building rows only as they come into view
  (the list view measures and draws only those on screen; their widgets are built when a page arrives).
- Editing a scheduled message; threads shown inline in the timeline (they have a dialog of their own today);
  search across all conversations, and jumping to a hit not yet loaded (the timeline has no gaps yet); a pinned
  message in Shared Items that is older than those loaded only says so.
- In the call window: the Camera portal, without which a Flatpak has no camera (ARCHITECTURE.md, "Vox Nubis as a
  Flatpak"); a layout for many participants (a speaker view).
- Notifications and calls while the window is closed: the Background portal, or a separate service as Verso's tray
  has.
- Certificates: asking about an untrusted certificate of the HPB or Client Push when they run on another host than
  the server (their refusal is an error today, ARCHITECTURE.md, "Certificates").
- Translations and packaging (First release).
- Breakout rooms in the window: checked in the lab through the API and the call stack (a call following `switchto`
  into a room and back, with Talk's web client in it), not yet in the GNOME VM. Renaming a room, and a room more or
  less without configuring them again (Talk 25 refuses adding one), are not offered.
- The people picker offers users, groups, teams and email addresses; not yet federated users (`federation-v1`,
  the autocomplete's `remotes`) or phone numbers (SIP dial-out).
- A setting to choose the app icon with the tile or without it (DESIGN.md, "The icon"), as Verso's Preferences choose
  its looks: both are drawn.

### Drag and drop (GNOME)

What should work, and how. Built, and checked in the GNOME VM with Files beside the app, all but 3 and 5, which were
not tried with a browser or an image viewer: 3 shares its path with a link card dropped on a row (checked: the link
went into the composer as text), 5 with a file dropped (checked). Still open: those two with real apps; a link
dragged from a browser onto the timeline rather than the composer; dropping several files at once.

From outside in:
1. Files from Files (or any app) dropped on the open conversation (its timeline or composer): each sent, as the
   attach button sends them (pictures made smaller where that is on). Several at once.
2. Files dropped on a conversation in the sidebar: sent there, the conversation opened.
3. A link dragged from a browser (`text/uri-list` with `http(s)`, or text that is a link) dropped on the composer
   or the timeline: inserted into the composer as text, never sent as a file.
4. Text dropped on the composer: inserted where it is dropped (GTK's text view does this).
5. A picture dragged as image data (from a browser or an image viewer, with no file): written to a temporary file
   and sent as a picture.
6. A picture dropped on the conversation's picture in the details panel: set as the conversation's picture, for
   moderators.

Inside the app:
7. Conversations dragged in the sidebar, in Manual order, to reorder them; only the app's own conversation drags
   are taken, so a dragged link or text never moves a row.
8. A file or picture in the timeline dragged onto another conversation in the sidebar: shared there (Talk has no
   forwarding of its own: the file, in the account's files, is shared into the other conversation).
9. A message dragged onto another conversation in the sidebar: its text posted there, quoted as forwarded
   ("Forwarded from Alice: ...").

From inside out:
10. A file or picture from the timeline dragged to Files or another app: the file itself (downloaded to the cache
    as the drag starts; a file too large to fetch quickly offers its link instead).
11. A link preview card or a link dragged out: its address (`text/uri-list` and text).
12. A message dragged out: its text.

## M3. Chat on the Mac

Verso's Mac setup brought over: the uniffi bridge (`vox-bridge`), the XcodeGen project, the Dev build, the
`mac-dev` and `mac-test-vm` skills, and CI's macOS job. The same chat as M2, in SwiftUI. Its release joins Linux's as
Verso's does (ARCHITECTURE.md, "Releases"): the signed and notarized disk image built in the release workflow and
attached to the draft before `publish`, an `on_macos` part in both casks that `ci/release.sh publish` moves, and a
macOS section in the release's notes (`ci/release-notes.sh --platform mac`).

## M4. Calls

Built (ARCHITECTURE.md, "Calls"): Talk's call signaling over the internal signaling and the HPB, the call controller
(mesh and media server), the WebRTC engine on webrtc-rs, Opus audio with RNNoise, VP8 video, typing, reactions,
raise hand, mute and force mute; the `status` data channel (microphone, camera, speaking and name, both ways);
recording consent on joining and the recording's state; live transcription per participant; resuming a dropped
HPB connection, or a new session when it cannot be resumed; ICE restarts on a lost connection (a network change),
mesh and the media server's publisher. Vox Nubis calls another Vox Nubis and Talk's own web client, audio and video both
ways, over the internal signaling, through the HPB's Janus, and through TURN alone (`lab/nextcloud-server/call-interop.sh`).

Still open:
- The call window's recording, consent, transcription and reconnecting states: built and checked through the call
  stack against Talk's web client, not yet looked at in the GNOME VM (microphone, camera, speaking and the raised
  hand were, with Talk's web client in the call).
- Live transcription against a real transcription service: the lab has none, so the switch and the lines are built
  from Talk's API documentation only. Recording was checked with a stand-in recording server.
- Screen sharing with Talk's web client (checked between Vox Nubis clients only); simulcast layers from the media
  server (`selectStream`).
- The platforms' capture and playback: PipeWire and the camera and screen portals on Linux, AVFoundation and
  ScreenCaptureKit on the Mac.
- End-to-end encrypted calls (`call-end-to-end-encryption`, Olm and frame keys), HPB only.

## M5. Audio processing

Built: Google's audio processing module (AEC3, noise suppression, gain control) behind the `apm` feature, beside
RNNoise. Still open: measure both on recorded speech and noise (a fixture set with a known clean voice), choose the
default per platform, and check echo cancellation with a real speaker and microphone.

## First release

Built: Verso's release tooling for Linux (ARCHITECTURE.md, "Packaging" and "Releases"): `ci/release.sh` and its three
stages, the release tarball with the launcher and the app icons, the release workflow on a tag, the `release` skill,
and the casks in the tap, `vox-nubis@beta` and `vox-nubis` (disabled until a stable release). The first beta is
out: `v0.1.0-beta.2` (2026-12-18), a GitHub pre-release, `brew install jakobhviid/tap/vox-nubis@beta`; the tag
`v0.1.0-beta.1` has no release (its build stopped). And the Flatpak
(ARCHITECTURE.md, "Vox Nubis as a Flatpak"), our own build for testing, checked in the GNOME VM.

Still open:
- **The tap's deploy key:** an SSH key with write access on `jakobhviid/homebrew-tap`, its public half a deploy key
  there and its private half the `TAP_DEPLOY_KEY` secret here. Without it the workflow publishes and the casks stay,
  for `ci/release.sh publish TAG` on the workstation.
- **The release workflow, end to end on GitHub:** the first beta was built and published from the workstation
  (`ci/release.sh build`, `publish`), after the workflow's runs for `v0.1.0-beta.1` and `v0.1.0-beta.2` stopped on two
  silent failures of the script at those tags (an `ldd` pipe and the notes' base), both fixed on `develop`. The next
  beta's run is the first to go through.
- **The Flatpak:** built in the release workflow and attached to each release; `<releases>` and screenshots in the
  AppStream metadata; and the manifest for Flathub, which Flathub's rules want the maintainer to write.
- **rpm and deb packages,** Verso's, built in containers of their distributions.
- **Translations** in `po/` (ARCHITECTURE.md, "Translations").

## Parked on purpose

- **The iPhone and the iPad:** Talk's own iOS app is native already. Worth weighing only if the Mac app's Swift makes
  an iPad edition nearly free.
- **A Plasma interface:** a Kirigami frontend over the same core, if a maintainer who uses Plasma comes.
- **Windows.**
- **Administration Talk's web client does well:** bots, Matterbridge, conversation presets, importing participants
  from emails, dial-out, and policies set by an administrator. An "Open in Browser" item reaches them where it helps.
