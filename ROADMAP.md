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
  published to Flathub or a package repository.
- Claim the names still unclaimed: the crates (`talk-api` is a generic name, and may be taken; publish under
  `vox-nubis-*` names if so) and Flathub's `dev.hviid.VoxNubis`. The Homebrew casks are in the tap.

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
- Talk's API the chat does not use yet: federation invitations, recordings, calendar meetings (bots, Matterbridge,
  CSV imports and presets are parked, below).

## M2. Chat and calls on GNOME

Built (SPEC.md, "The window (Linux)"; DESIGN.md, "The GNOME interface"): sign-in through the browser, the
conversation list with notifications and incoming calls, the timeline with rich messages, files, link previews,
replies, reactions and the message menu, the composer with mentions, emoji, attachments, editing and drafts, the
conversation details panel (participants with their moderation, shared items with the pinned messages, notifications
with important and sensitive, the picture, and settings with guests, a password, who may join, the lobby's start time
and clearing the history), typing indicators, the pinned-message banner, the conversation row menu and archived
conversations, one's status, search in a conversation, polls, the call window with GStreamer's microphone, speakers
and camera, and preferences. Then breakout rooms (the moderators' dialog, the bar in a room, calls that follow the
rooms) and New Conversation with a people picker. Then message bubbles, link cards and picture groups, the picture
viewer, the "New Messages" line, Mark Unread from Here and folded system messages; the account and its status at the sidebar's foot,
favourites and the conversation list's sort orders (Manual by dragging); search across all conversations
(Ctrl+Shift+F) and the find bar (Ctrl+F); sounds, the keyboard shortcuts and their dialog, start at login; and drag
and drop (below). Then rows built as they come into view, going to an older message (a quote, a pin, a search
match) by loading around it with a gap that fills as it is scrolled to, and threads shown in place under their first
message. Checked in the GNOME lab VM against the lab server, calls included.

Still open:
- Alerts from the notification list (`vox_core::notifications`) rather than unread counts, so a notification read
  or dismissed elsewhere is withdrawn from the desktop (SPEC.md, "Notifications"): Client Push already says when to
  fetch it.
- Editing a scheduled message.
- In the call window: the Camera portal, without which the Flatpak has no camera (ARCHITECTURE.md, "Vox Nubis as a
  Flatpak").
- Certificates: asking about an untrusted certificate of the HPB or Client Push when they run on another host than
  the server (their refusal is an error today, ARCHITECTURE.md, "Certificates").
- Breakout rooms: a room more or less without configuring them again (Talk 25 refuses adding one) is not offered.
  Checked in the GNOME VM on the internal signaling: the dialog, renaming a room, opening the rooms, joining one, and
  a call there going back to the main room when they closed. Not checked there: a participant's call following into
  their room as the rooms open, and the HPB's `switchto`. Once made a moderator, one sees Breakout Rooms in the
  conversation menu only after opening the conversation again.
- The people picker offers users, groups, teams and email addresses; not yet federated users (`federation-v1`,
  the autocomplete's `remotes`) or phone numbers (SIP dial-out).
- **Running in the background, left open** (DESIGN.md, "Running in the background"):
  - Not checked in a Flatpak: the Background portal's question and its refusal, the quick settings' background apps
    and their status line, and the top bar icon through the sandbox (`--talk-name=org.kde.StatusNotifierWatcher`,
    the exported icons). Checked in the GNOME VM outside a sandbox, with and without the AppIndicator extension.
  - Not checked on KDE Plasma's system tray, nor with a tray that starts after the app.
- **KDE Plasma and Fedora's KDE editions** (next; the maintainer, 2026-12-22: there are KDE users, on Fedora KDE and
  Kinoite among them): check and fix in a Plasma lab VM, both from the Homebrew cask (Kinoite is image based, so
  Homebrew or the Flatpak, never rpm) and from the Flatpak: notifications (their buttons, Answer, Answer with Video
  and Decline on a ringing call, urgency, withdrawing, the app's icon in them; GLib's GNotification goes through
  the freedesktop notification service there, not GNOME's), the ringtone, the system tray icon and its menu (Plasma's
  own StatusNotifierItem host), running in the background and the Background portal (xdg-desktop-portal-kde),
  start at login, the light and dark style and the app icon in Plasma's launcher and task manager, screen sharing
  through Plasma's ScreenCast portal, the camera, file choosers and drag and drop with Dolphin. A `lab/kde-vm/` like
  `lab/gnome-vm/` and a skill for it.
  - A call is noticed by the conversation list's refresh: at once where Client Push reaches the app, else within the
    list's 30-second timer, of Talk's 45 seconds of ringing (the lab's Client Push is on 127.0.0.1, so the VM polls).
    Push notifications through Nextcloud's push proxy (M1) would ring a closed app sooner.
  - The top bar icon and its menu are in English only, with the rest of the app (ARCHITECTURE.md, "Translations").
  - The Mac's menu bar item and running with no window (M3; PRINCIPLES.md, 12).
- **Preferences' sidebar icons** for Notifications, Appearance and Privacy are Adwaita's `legacy` ones (as Verso's
  Appearance is), due to go: bring them with the app from GNOME's Icon Development Kit, as the other icons Adwaita
  keeps only there are (DESIGN.md, "Symbolic icons").
- **The app icon's style while Vox Nubis is not running:** the launcher entry names the drawing of the style the
  window last saw, so after a change of style while Vox Nubis is closed, the dash and the window switcher show the
  other style's drawing for its next run, and the app grid until the login after that (ARCHITECTURE.md, "The app
  icon's choice"). Verso's service watches the style for it; here Run in Background (on by default) with Start at
  Login covers it, from login to Quit.
- **The App Icon choice and the Preferences window** not checked with Orca, nor in a Flatpak (where App Icon is
  hidden and the window shows the tile by day or by night), nor over a system package's entry (`vox_linux::app_icon`
  tests it with files only).
- Accessibility: the window with Orca heard, not only its accessibility tree read (the rows, messages, chips and
  badges have names since the December 2026 UX round), and touch: long press and the hover actions on a touch screen
  (the lab VM has no touch input).
- **More than one account, merged** (the maintainer's direction, 2026-12-22; they have ideas on how, to be discussed
  before it is designed): several accounts signed in at once, their conversations in one list rather than a switcher
  between accounts. One is signed in at a time today.
- **The account menu's heading:** with one account, the person's name alone; the server does not matter and is not
  shown (today it reads "jakob@hviid.phd@drive.hviid.cloud", as the login is an email address). With more than one,
  the accounts must be told apart, but how is a design question: a UX-minded design pass decides it as part of the
  merged accounts' design (not simply the server in parentheses).

### Left open from the December 2026 UX rounds

What the review (`docs/ux-review-2026-12.md`) and the rounds that followed it did not finish, so it is not forgotten.
The review's other "should fix" and "polish" items not listed here are still open too: go through it again before the
first stable release.

- **Timeline:** when a conversation opens, the "New Messages" line sits at the bottom of the view rather than the top
  (moving it needs a two-step scroll that must not mark messages read early); while scrolled up, the jump button can
  cover an older bubble's time; a menu GTK flips above a tall row points its arrow the wrong way; after the menu opens
  with the focus on its first emoji, check the Down key still reaches the items.
- **Threads and older messages in the timeline:** a thread's summary sits on the left even under one's own first
  message; opening a thread in place shifts the view by about 30 pixels; a message gone to lands at the view's edge
  rather than its middle; a run around an older message is not kept in the cache, so reopening the conversation
  shows the newest run alone. Not checked in
  the VM: a thread renamed while open in place, and going to a message on a server without `chat-get-context`.
- **The message menu lacks:** Reply in Thread, Forward… (forwarding is drag and drop only), Open With…, and a menu on
  pending or failed messages. Not checked in the VM: the Send Later menu and the breakout room chooser in their new
  menu form.
- **Sidebar:** rows can move under the pointer when the list reorders; the selection highlight is missing while the
  split view is collapsed; browsing by keyboard can leave the highlight on another row than the open one; the focus
  ring stops being drawn after a refresh (the focus itself stays); emoji in previews; the search's empty state.
- **Archived conversations** (`docs/ux-archived-2026-12.md`): they never notify or ring, whatever their level, while
  the server still notifies the other devices; the archive row shows no sign of a mention or call inside; search
  skips them; the archive has no title or way back at its top; archiving has no Undo and is only in the row menu;
  Talk's "Unarchive on New Messages" setting is not offered. Three choices there need the maintainer.
- **Header and details:** no "In a call" subtitle; no banner when the connection to the server is lost; Do Not
  Disturb counts as online in "3 people · 1 online"; the details panel's width changes between its pages; the lobby's
  start time is a 24-hour spin input whatever the clock format.
- **Calls:** not checked in the VM: the toast after hanging up offline (with or without the HPB), a hand raised in
  the moment before the join completes (a peer joining later is told), the speaker view chosen by itself at seven
  people or for a shared screen (it was checked switched by hand, with four), and a shared screen's tile going when
  the sharing stops. The speaker view's main tile fills its space, so a picture of another shape is cropped. A
  reaction floats up only with animations on; the lab VM has them off, where it stands still for three seconds.
  In the speaker view, floating reactions start below the main tile, over the strip, rather than over the call.
  With the window focused, a ringing call shows GNOME's notification and the app's own dialog at once: one is enough.
- **Not checked in a Flatpak:** pasting files (they come through the Documents portal), the HEIC decoding through the
  runtime's libheif, and the video ladders.
- **The lab VM:** in a fresh GNOME VM the tester session's `graphical-session.target` is inactive, so
  xdg-desktop-portal does not start and the app gets no live style or font changes; `lab/gnome-vm/session.sh` should
  start the portals.

### Drag and drop (GNOME)

What should work, and how. Built, and checked in the GNOME VM with Files beside the app, all but 3 and 5, which were
not tried with a browser or an image viewer: 3 shares its path with a link card dropped on a row (checked: the link
went into the composer as text), 5 with a file dropped (checked). Still open: those two with real apps; a link
dragged from a browser onto the timeline rather than the composer; dropping several files at once.

From outside in:
1. Files from Files (or any app) dropped on the open conversation (its timeline or composer): each sent, as the
   Add button's File… sends them (pictures made smaller where that is on). Several at once.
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

Not started. Bring Verso's Mac setup over: the uniffi bridge (`vox-bridge`), the XcodeGen project, the Dev build,
the `mac-dev` and `mac-test-vm` skills, and CI's macOS job; then the same chat as M2, in SwiftUI, with
AVFoundation and ScreenCaptureKit for calls. Its Settings has Linux's pages, App Icon among them (a drawing for the
light appearance and one for the dark, for the Dock and the app switcher while it runs, as Verso's Mac does), once the Mac's icons are drawn. Its release joins Linux's as Verso's does (ARCHITECTURE.md,
"Releases"): the signed and notarized disk image built in the release workflow and attached to the draft before
`publish`, an `on_macos` part in both casks that `ci/release.sh publish` moves, and a macOS section in the release's
notes (`ci/release-notes.sh --platform mac`).

## M4. Calls

Built (ARCHITECTURE.md, "Calls"): Talk's call signaling over the internal signaling and the HPB, the call controller
(mesh and media server), the WebRTC engine on webrtc-rs, Opus audio with RNNoise, VP8 video, typing, reactions,
raise hand, mute and force mute; the `status` data channel (microphone, camera, speaking and name, both ways);
recording consent on joining and the recording's state; live transcription per participant; resuming a dropped
HPB connection, or a new session when it cannot be resumed; ICE restarts on a lost connection, mesh and the media
server's publisher. Vox Nubis calls another Vox Nubis and Talk's own web client, audio and video both ways, over the
internal signaling, through the HPB's Janus, and through TURN alone (`lab/nextcloud-server/call-interop.sh`).

Still open:
- The call window's recording, consent, transcription and reconnecting states: built and checked through the call
  stack against Talk's web client, not yet looked at in the GNOME VM (microphone, camera, speaking and the raised
  hand were, with Talk's web client in the call).
- Network changes for real: ICE restarts were checked with a connection cut on our side only; not yet a real
  interface change (Wi-Fi to cable) or the other side's network changing.
- Live transcription against a real transcription service: the lab has none, so the switch and the lines are built
  from Talk's API documentation only. Recording was checked with a stand-in recording server.
- Screen sharing with Talk's web client (checked between Vox Nubis clients only); simulcast layers from the media
  server (`selectStream`).
- End-to-end encrypted calls (`call-end-to-end-encryption`, Olm and frame keys), HPB only.

### Call layouts (next, Teams as the bar)

The maintainer's choice (2026-12-22), from a comparison with Microsoft Teams' meeting views. Today: a grid of
everyone with no cap, the speaker view, and Auto, which switches to the speaker view by itself from seven tiles or on
a shared screen, with the strip below the main tile. To build:
- **The chosen layout holds:** Grid or Speaker View as the person chose it, never switched by itself for the number
  of people. Separate from it, a shared screen always takes the stage while it is shared, the people in a strip, and
  the chosen layout comes back when the share ends (Grid stays Grid).
- **The strip at the side** on a wide window, below on a narrow one, with a setting to force either.
- **Click a tile to put it on the stage,** a person instead of the shared screen too, and back.
- **Pin for oneself** (a tile's menu): the pinned person stays on the stage or first in the grid. Spotlight for
  everyone is not possible (Talk has no such state).
- **Big grids:** at most 16 a page (4 by 4), then a "+N" tile or pages; the visible tiles go first to cameras on and
  recent speakers. Small tiles ask the media server for a smaller layer where it has simulcast (`selectStream`,
  above), for the battery.
- **Hide participants without video,** and **hide one's own video** for oneself.
- **A shared screen in a window of its own,** and zoom and pan in a shared screen.
- **Several screen shares at once** (Talk allows it, Teams does not): side by side, or one on the stage and the others
  in the strip to click.
- **The layout remembered per conversation.**
- **Keyboard shortcuts** for the layout, pinning the speaker and going through the shares (in the shortcuts dialog).
- Later, for their cost: background blur or replacement (battery), a small window while minimized (GNOME lets no app
  keep a window on top).

### Video efficiency

Stage 1 built (ARCHITECTURE.md, "Video efficiency"): the capability probe (each codec's best working path both
ways, on one test frame: `va`, `nvcodec`, software), received VP8 decoded on the GPU and drawn as dmabuf textures
where that works, YUV textures that GTK 4.20 and newer convert on the GPU, RGB with SIMD otherwise, the camera asked
for what is sent and converted by `vapostproc` where it works, and noise suppression as a setting that can be
turned off. Checked on an Arrow Lake workstation (the GPU's path) and in the GNOME VM (no GPU).

Stage 2 built (ARCHITECTURE.md, "Video efficiency"): AV1, VP9 and H.264 beside VP8, offered for sending only where
this machine encodes them on the GPU (VP8 in libvpx always, last), received wherever it decodes them; the probe's
encoder rows (profiles, largest size, dmabuf or VAMemory input, live bit rate, keyframes on request); GStreamer's
encoders behind a factory in vox-call, with our own VP9 payloader; keyframes on PLI and FIR, the bit rate from REMB
and loss; a failing encoder replaced mid-call (VP8 in a mesh, the same codec in software through the HPB); every
codec decoded through the probe's best decoder into stage 1's drawing ladder; `VOX_NUBIS_CODECS` to force a list.
Through the HPB the call publishes VP8 by default (Janus's and Talk's default) and asks for more only with the
override; the lab's browser peer can ask too. Checked against Talk's web client and between two Vox Nubis, in a
mesh and through the HPB, each codec forced in turn, on the Arrow Lake (AV1 and VP9 on the GPU) and in the lab
without a GPU (VP8 sent, software decoding), with a faked GPU failure and with 5 to 20 % packet loss.

Still open:
- **The camera to the encoder without a copy:** dmabufs from the camera or `vapostproc` straight into a hardware
  encoder (which takes `DMABuf` and `VAMemory`), rather than I420 in memory through `videoconvert`.
- **Publishing more than VP8 through the HPB by default,** once Talk's other clients decode AV1 or VP9 (a
  publisher's one codec is what every subscriber gets, and Talk's mobile clients were not checked).
- **H.264 in hardware:** written for (`vah264enc`, `vah264lpenc`, `nvh264enc`) but untested, as Fedora's drivers
  leave H.264 out; OpenH264 sends only when forced.
- **AMD and NVIDIA** (`va` through Mesa, `nvcodec`): the tuning for NVIDIA's encoders is a guess, and neither was
  checked; nor were the low-power `lp` encoders, which the Arrow Lake does not offer for VP9 or AV1.
- **SVC and simulcast:** one stream per codec; a receiver on a poor link lowers everyone's bit rate on that encoder.
- **`svtav1enc`:** left out, as its low-delay mode hangs (ARCHITECTURE.md); worth trying again with a newer SVT-AV1.
- **Pictures from Chromium's AV1 under heavy loss** arrive less smoothly than its VP8 or VP9 (about 60 to 90 % of
  them at 10 % loss in the lab, none garbled): to look into.
- **The Flatpak's encoders and decoders,** expected from the runtime and its extensions, not yet checked.

Open on Intel's hybrid chips:
- **Runtime-dispatched AVX2 and AVX-VNNI** for our own hot loops (nnnoiseless, the audio level).
- **Fewer timer wakeups,** so the package reaches its deep idle states between frames (the hybrid and low-power
  E-cores).
- **The audio thread realtime through rtkit,** and background work at low priority.

## M5. Audio processing

Built: Google's audio processing module (AEC3, noise suppression, gain control) behind the `apm` feature, beside
RNNoise. Still open: measure both on recorded speech and noise (a fixture set with a known clean voice), choose the
default per platform, and check echo cancellation with a real speaker and microphone.

## First release

Built: Verso's release tooling for Linux (ARCHITECTURE.md, "Packaging" and "Releases"): `ci/release.sh` and its three
stages, the release tarball with the launcher and the app icons, the release workflow on a tag, the `release` skill,
and the casks in the tap, `vox-nubis@beta` and `vox-nubis` (disabled until a stable release), which the workflow
moves with the tap's deploy key. The beta channel is live since 2026-12-18 (`brew install
jakobhviid/tap/vox-nubis@beta`). And the Flatpak (ARCHITECTURE.md, "Vox Nubis as a Flatpak"), our own build for
testing, checked in the GNOME VM.

The tarball needs glibc 2.43 and GNOME 49's libraries (Fedora 44, Ubuntu 26.04, rolling distributions). Older systems
are served by the Flatpak alone: no build against an older base, and no rpm or deb packages.

Still open:
- **The first stable release:** what it waits for (the betas used for a while, the checks below), then
  `ci/release.sh stable`, which takes the stable cask out of `disable!`.
- **Each beta in the GNOME VM before its tag** (`ci/release.sh internal --vm`), which the first betas skipped.
- **The tarball on Ubuntu 26.04 and Arch,** which it claims and has not been run on.
- **The Flatpak released,** the only way onto older systems: built in the release workflow and attached to each
  release; `<releases>` and screenshots in the AppStream metadata; and the manifest for Flathub, which Flathub's
  rules want the maintainer to write.
- **ARM Linux (aarch64):** a tarball and the casks' `arm` part, and the Flatpak for it.
- **Translations** in `po/` (ARCHITECTURE.md, "Translations").

## Parked on purpose

- **The iPhone and the iPad:** Talk's own iOS app is native already. Worth weighing only if the Mac app's Swift makes
  an iPad edition nearly free.
- **A Plasma interface:** a Kirigami frontend over the same core, if a maintainer who uses Plasma comes.
- **Windows.**
- **Noise suppression on the NPU** (Intel's Core Ultra): RNNoise costs little on the CPU, and the NPU's runtimes
  (OpenVINO, Level Zero) would be a large dependency for it.
- **Administration Talk's web client does well:** bots, Matterbridge, conversation presets, importing participants
  from emails or CSV, dial-out, and policies set by an administrator. An "Open in Browser" item reaches them where it
  helps.
