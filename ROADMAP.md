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
- In a Flatpak, a camera plugged in during a call shows in the camera menu only the next time the camera turns on
  (the cameras are listed then, ARCHITECTURE.md, "Vox Nubis as a Flatpak").
- Breakout rooms: a room more or less without configuring them again (Talk 25 refuses adding one) is not offered.
  Checked in the GNOME VM on the internal signaling: the dialog, renaming a room, opening the rooms, joining one, and
  a call there going back to the main room when they closed. Not checked there: a participant's call following into
  their room as the rooms open, and the HPB's `switchto`. Once made a moderator, one sees Breakout Rooms in the
  conversation menu only after opening the conversation again.
- The people picker: a user of another server was offered, chosen and refused by that server in the lab
  (`reach-remote`: the lab's servers do not federate), never added end to end; a phone number is added, but calling
  it from a call (dial-out, `call/{token}/dialout/{attendeeId}`) is not offered, and needs a SIP bridge to check. On
  the details panel's Add People page the search's placeholder and its toasts are cut short by the panel's width.
- **Running in the background, left open** (DESIGN.md, "Running in the background"):
  - In a Flatpak, Start at Login through the Background portal is not checked at a real login (the lab's session
    has none), nor a left click on the top bar icon (its menu's Open was).
  - Not checked with a tray that starts after the app.
  - A call is noticed by the conversation list's refresh: at once where Client Push reaches the app, else within the
    list's 30-second timer, of Talk's 45 seconds of ringing (the lab's Client Push is on 127.0.0.1, so the VM polls).
    Push notifications through Nextcloud's push proxy (M1) would ring a closed app sooner.
  - The Mac's menu bar item and running with no window (M3; PRINCIPLES.md, 12).
- **KDE Plasma and Fedora's KDE editions** (the maintainer, 2026-12-22: there are KDE users, on Fedora KDE and
  Kinoite among them). Checked from the Homebrew cask on Fedora Kinoite 45 (Plasma 6.8) in `lab/kde-vm/`, and in
  part from the Flatpak: notifications and their buttons with the window open and closed, the ringtone, the tray
  icon and its menu, closing into the background, Start at Login, the dark style, the launcher and task manager,
  file choosers and drag and drop with Dolphin, the clock format; before that, in the Flatpak, the Secret portal
  through KWallet (the sign-in survives a restart), running with the window closed, the ring, Answer and Decline.
  Since, on Kinoite: in the Flatpak, Start at Login through the Background portal (the entry written without a
  dialog, a login's autostart starts it hidden and signed in with its tray icon, turning it off removes the entry),
  Attach File and Save As through KDE's file dialog, the Camera portal's question and the camera's stream, and
  screen sharing to a browser peer (it receives the screen); in the Flatpak and a cask built from the tree, the tray
  icon following a live switch to Breeze Dark and back; in the cask, the clock following the clock's own 12 or
  24-hour choice at once, and App Icon's choice showing at once in the launcher, the task manager and the window; in
  the Flatpak, the clock following the region's time format (12 hours in Canadian English, 24 in Danish English).
  On Fedora KDE Plasma Desktop 45 (the rpm edition, Plasma 6.8.4, in an ad hoc VM): the tarball signs in, shows its
  tray icon and follows a switch to Breeze Dark, closes into the background, rings with a critical notification
  with Decline, Answer with Video and Answer (Answer opens the call), and leaves; the Flatpak signs in through
  KWallet, rings (the popup hid then, as below; Decline from the history stops the ring), and shares the screen to a
  browser peer. Since (2026-12-23), **a ringing call's popup stays in the Flatpak on Plasma:** Plasma's
  notification portal showed it as a normal popup that hid after about 10 s while the call rang for 45. With the
  maintainer's leave, the Flatpak may talk to `org.freedesktop.Notifications`, and on Plasma in a sandbox the ring
  goes straight to Plasma's server as critical (`ring_notification`; ARCHITECTURE.md, "Vox Nubis as a Flatpak").
  Checked on Kinoite 45 (Plasma 6.8.4) with a Flatpak built from the tree and a browser peer calling, the window
  closed: the popup is critical, with the conversation's picture and Decline, Answer with Video and Answer, and still
  shows at 38 and 48 s; the caller hanging up at 40 s takes it away and a missed call notifies (through the portal,
  as before); Decline stops the ring and nothing comes back within 40 s; Answer opens the call's window in front and
  the peer has the call; Answer with Video joins with the camera on (the Camera portal asks) and the peer receives
  video; after the ring rings out the popup stays until the caller hangs up, as outside a sandbox; with the window
  focused its dialog shows and the popup is closed at once; quitting while it rings closes it. On GNOME 50 (Fedora
  44) the same Flatpak still rings through the portal (an urgent banner with the three buttons, still up at 37 s,
  Decline takes it away) and sends nothing to `org.freedesktop.Notifications`. Left:
  - **The KDE bug report on the notification portal,** for the maintainer to file. Vox Nubis no longer meets the bug
    for a ringing call (above, built), but its other notifications go through the portal, and every GTK app in a
    Flatpak meets it with an urgent one. Plasma's notification portal (`plasmanotify` in plasmashell) shows an
    `urgent` notification as a normal one, with a timeout and no critical stripe; it stays in the notification
    history with its buttons, which work. The report, as drafted:

    > **Title:** Notification portal: an "urgent" notification from a sandboxed app shows as a normal popup and
    > times out
    >
    > **Product:** plasmashell, Notifications (the `plasmanotify` portal backend)
    >
    > **Versions:** Plasma 6.8.4 (plasma-workspace 6.8.4), xdg-desktop-portal 1.22.2, xdg-desktop-portal-kde
    > 6.8.4, KDE Frameworks 6.33.0, Flatpak 1.18.6, Fedora Kinoite 45, Wayland.
    >
    > **What happens:** a notification a Flatpak app sends through `org.freedesktop.portal.Notification` with
    > `priority` `urgent` shows as a normal popup: it has the timeout bar, no critical stripe, and hides after a few
    > seconds into the history. The same notification sent outside a sandbox to `org.freedesktop.Notifications`
    > with `urgency` 2 is critical and stays until it is answered. For an incoming call, the popup with Answer and
    > Decline goes while the call still rings.
    >
    > **How to reproduce:** with any Flatpak app installed (here `dev.hviid.VoxNubis`, on the GNOME 51 runtime):
    >
    >     flatpak run --command=gdbus dev.hviid.VoxNubis call --session \
    >       --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
    >       --method org.freedesktop.portal.Notification.AddNotification urgent-test \
    >       "{'title': <'Urgent portal notification'>, 'body': <'priority urgent'>, 'priority': <'urgent'>,
    >         'buttons': <[{'label': <'Answer'>, 'action': <'app.answer'>}]>}"
    >
    > The popup hides after about 5 to 10 seconds. For comparison, outside a sandbox:
    >
    >     gdbus call --session --dest org.freedesktop.Notifications \
    >       --object-path /org/freedesktop/Notifications --method org.freedesktop.Notifications.Notify \
    >       "Critical test" 0 "" "Critical notification" "urgency 2" "[]" "{'urgency': <byte 2>}" "int32 -1"
    >
    > stays, with the critical stripe.
    >
    > **Expected:** the portal's `urgent` priority treated as `urgency` 2 (critical): the popup stays until it is
    > acted on or withdrawn, as GNOME Shell does with an urgent portal notification. GLib's `GNotification` sends
    > `urgent` for `G_NOTIFICATION_PRIORITY_URGENT`, so every GTK app in a Flatpak meets this.
  - **Screen sharing with KWin rendering in software** (`KWIN_RENDER_NODES=` set and empty, as on a machine with
    no GPU): the app's stream links (BGRA, 1440 by 900) and KWin's previews move, but a browser peer received no
    video, where a newer Flatpak build's share from the lab's usual session reaches the peer. Not looked into.
  - **The camera's picture:** in the Flatpak the Camera portal asks ("Allow Vox Nubis to Use the Camera?") and the
    app's stream links to the lab's PipeWire test camera, but the self view stays the avatar, as with that test
    camera on GNOME (the lab-desktop-vm skill's Traps); a real webcam is not checked on Plasma.
  - **Icons Breeze lacks:** the app carries its own (DESIGN.md, "Symbolic icons"), seen on Plasma in the header, New
    Conversation, the pre-join sheet and the call's controls. Not checked on Plasma: the Flatpak, the details panel's
    (pin, list), and a tile's pin and muted microphone.
  - **A crash in GTK 4.24's styles:** once, opening the call's pre-join right after closing New Conversation (a build
    of the tree with the cask's libraries), the app stopped in `gtk_css_node_invalidate` on a frame tick. The same
    steps twice more did not repeat it. Not looked into.
  - **Plasma's clock choice in the Flatpak:** the sandbox cannot read Plasma's layout file, so the Flatpak on Plasma
    follows the region's format (the time locale's) and not the clock's own choice; where the runtime lacks the
    region's locale, the portal's GSettings default as before.
  - On Fedora KDE, not checked: Start at Login, file choosers and drag and drop, the camera, App Icon and the clock
    (the same Plasma 6.8.4, GLib 2.90 and portals as Kinoite 45, so the same results are expected).
  - **A ringing call's popup after it rings out:** the ring stops at 45 s, but the notification stays until the call
    ends (Answer still joins it), on every desktop. On Plasma it is critical and stays on screen meanwhile, as it
    already did outside a sandbox: a group call that goes on for an hour keeps it up for an hour. Whether a rung-out
    call's notification should go (or become a missed call) is a decision for the maintainer.
  - **A Plasma popup left by a stopped app:** when the Flatpak is killed while a call rings, Plasma drops the popup's
    buttons but keeps it on screen until it is closed by hand (Quit closes it; a crash cannot).
  - **The ring's pause hung the window once,** in the Kinoite VM with only PipeWire's `auto_null` sink (before the
    lab's null sinks were made): as the ring rang out, the main thread waited in `libgstplay` (GTK's media file
    pausing) and never returned, so the window and the tray's Open did nothing. With the lab's sinks it did not
    repeat. Not looked into: a machine with no sound device may meet it. Likely cause, from reading the code (not
    confirmed by a backtrace): not the pause, but dropping the last `gtk::MediaFile` in `sounds::stop_ringing`, whose
    GstPlay joins its own thread from the main thread while that thread waits on the sink's state change. Smallest
    fix: keep one `MediaFile` per sound and reuse it; `vox_linux::playback::Playback`'s synchronous `set_state(Null)`
    on drop may hang voice messages the same way. Confirm first: a VM with only `auto_null`, then
    `gdb -batch -ex 'thread apply all bt'` while it hangs.
  - **A ring answered on another device keeps its popup** (found in review, 2026-12-23): `RingStopped` with
    `missed: None` (`window.rs`, the `RingStopped` arm) withdraws nothing, and the core gives `None` both for a ring
    that rang out and for the server's Stop (joined elsewhere). So after answering on the phone the desktop keeps an
    urgent popup whose Answer joins a second time, until the whole call ends. A bug, not the maintainer's decision
    above: the core should tell the two apart, and a Stop should withdraw.
  - **Smaller, from the same review** (`ring_notification.rs`): `withdraw_all` on quit cannot close a ring whose id
    has not come back yet (the main loop no longer runs); with the window focused, the critical popup flashes before
    the app's dialog withdraws it (skip it when the dialog will show); a failed `Notify` removes the entry even when
    a later send's id is there; `Notify` waits the default 25 s before falling back to GLib (3 s would do).
- **Preferences' sidebar icons** (Notifications, Appearance, Privacy) come with the app from GNOME's Icon
  Development Kit, under Adwaita's names; where `adwaita-icon-theme-legacy` is installed (the lab VM) the theme's
  own still win, so the app's drawings were checked only side by side with the kit's, not in the window.
- **The app icon's style while Vox Nubis is not running** stays as the window last saw it, by decision
  (ARCHITECTURE.md, "The app icon's choice"): nothing small enough keeps the launcher entry right without a resident
  service. Run in Background (on by default) with Start at Login covers it, from login to Quit.
- **The App Icon choice and the Preferences window** not checked with Orca, nor over a system package's entry
  (`vox_linux::app_icon` tests it with files only).
- Accessibility: the window with Orca heard, not only its accessibility tree read (the rows, messages, chips and
  badges have names since the December 2026 UX round), and touch: long press and the hover actions on a touch screen
  (the lab VM has no touch input).
- **More than one account, merged** (the maintainer's direction, 2026-12-22; they have ideas on how, to be discussed
  before it is designed): several accounts signed in at once, their conversations in one list rather than a switcher
  between accounts. One is signed in at a time today.
- **The account menu's heading with more than one account:** the accounts must be told apart, but how is a design
  question: a UX-minded design pass decides it as part of the merged accounts' design (not simply the server in
  parentheses). With one account it is the person's name alone.

### Left open from the December 2026 UX rounds

What the review (`docs/ux-review-2026-12.md`) and the rounds that followed it did not finish, so it is not forgotten.
The review's other "should fix" and "polish" items not listed here are still open too: go through it again before the
first stable release.

- **Threads and older messages in the timeline:** a run around an older message is not kept in the cache, so
  reopening the conversation shows the newest run alone. The cache holds one run (`Timeline` keeps several spans in
  memory, but what is saved is the newest); keeping more means saving the spans and their gaps and loading an older
  page into the right span (`Timeline::apply_history` takes a page as older than the first span). A smaller step:
  remember the reading place in memory for the session and go to it on reopening, with the context around it. Not
  checked in the VM: a thread renamed while open in place, and going to a message on a server without
  `chat-get-context`. A thread reply deleted leaves the Threads list's count as it was, as Talk's `numReplies` does.
- **Timeline:** others' reactions arrive 6 to 20 seconds late, as Talk's long poll wakes slowly for them. Small marks,
  a pixel or two of a thread summary's text, were seen several times about 40 pixels from the summary (after a reply
  sent into a thread open in place, after a file was posted); they stay at one place on the screen while the
  messages move, and go with the next scroll, so they look like a region GTK did not paint again (not looked into
  further). Right-clicking a picture in a run gives the menu of the run's last picture (Open With… opens that one).
- **Message menu and polls:** the poll card's icon (📊) needs an emoji font, which the lab VM lacks.
- **Sidebar:** the focus ring fades a few seconds after the last key press, refresh or not: GTK's own timeout for
  `focus-visible`, left as GTK has it. A conversation whose unread messages are a call's system messages keeping its
  badge after it is read was not seen again: a group call started and ended, and a missed one-to-one call, left
  Talk's `unreadMessages` at 0 for alice (Talk 25.0.10), and a conversation whose unread messages were pictures
  before a call's messages lost its badge on opening.
- **Archived conversations:** not checked with a server older than Talk 25.0.6 (Unarchive on New Messages hidden,
  the first archive's toast plain), nor with Orca on the Archived page.
- **Header and details:** a conversation's picture changed from the details panel was not checked in the VM (it
  takes the same path as the name, which was). The details panel's dropdowns were seen showing "…" as their value;
  not seen again in the lab VM (Message Expiration, Open Conversation and Messages, each changed, in a maximised
  window, at 1000 points with the panel over the conversation, at 640 and at 360), so the case that shows it is
  still to be found. Their values are short ("Off", "No One"), so the value would be squeezed only in a panel far
  narrower than these.
- **Updates:** a message search's "more" is counted from the hits read, so a hit left out as unreadable can end the
  paging one page early. A conversation deleted elsewhere while the window is in use but another conversation is
  open still waits for the full list (up to 5 minutes); only the open one's and the window's return are sooner.
- **Calls:** hanging up offline was checked in the VM through the HPB only (no toast, as meant); not without it, where
  the toast is to say so. A session that vanishes without leaving (the app killed, the machine gone) stays in Talk's
  list for about 30 seconds over the HPB in the lab, until the HPB expires it and says it left the room, which takes
  its tile out of a Vox Nubis call. The 13 minutes once seen were not reproduced; a client restarted within those 30
  seconds sees its old session as a tile until then. Without the HPB, how long Talk keeps such a session is unchecked,
  and so is how Talk's own clients show it. With Run in Background off, closing the main window during a call leaves
  the open conversation's own session in it until the app quits (with the call window). After a leave that fails
  (offline, server error), the server counts this client's session until the leave gets through or the session times
  out; the call bar leaves it out meanwhile (call_bar.rs). Checked in the VM by dropping the leave's request: the
  count left it out, and the leave went through within 5 s of letting it pass. Hiding the bar where that session is
  all the call holds is unit-tested only. The call bar missing after hanging up while another stays was not seen
  again without the HPB; not tried over it.
- **The Flatpak sends no H.264:** its runtime decodes it (FFmpeg's `avdec_h264`, through codecs-extra) but has no
  encoder the probe takes (no OpenH264), so a call there offers H.264 for receiving only.

### Left open from the Talk compatibility round

From `docs/talk-compat.md` (2026-12-22, against Talk Desktop 2.3.7 and Talk's web client 25.0.10). Screenshots are
in `lab/gnome-vm/evidence/talk-compat/`.

- **Threads:** Vox cannot start a thread (Talk Desktop does, from the composer's "+" menu), and a thread's title is
  not shown in the timeline, only its summary and Reply (62-td-thread-echo).
- **Recording a voice message:** Vox plays them in the timeline but cannot record one (Talk Desktop and the web
  client record from the composer). The recording has to be MP3 or WAV (ARCHITECTURE.md, "Voice messages").
- **Captions:** Vox sends text with a file as a message of its own (SPEC). Talk sends a caption on the file; Vox
  shows those. A design question whether to send them too.
- **Reactions are up to 30 s late** in every client, Talk's web client too: the server's chat cache
  (`docs/talk-compat.md`, "Delays"). Not checked with the HPB. Talk Desktop showing Vox's replies late is Talk
  Desktop's own.
- **Who reacted can be stale:** the names are kept until the message's reaction counts (or one's own) change, so
  one person taking a reaction back while another gives the same one, between two looks, keeps the old names until
  the next change. Talk gives no more than the counts with a message. Fix found (2026-12-23, not applied, waits for
  the Mac timeline's move of the session into the core): a client-only `reactions_seen` on `talk_api::chat::Message`,
  set to the id of the last `reaction`, `reaction_revoked` or `reaction_deleted` system message applied in
  `Timeline::apply_one`, and hashed into both `reactions::fingerprint` and Linux's `fingerprint_message`. It also
  covers an answer that lands under counts that later come back.
- **Own screen share:** Vox shows no preview of what it shares, only the pressed button and GNOME's indicator
  (178-vox-share-1s).
- **End for everyone in a one-to-one:** Talk Desktop offers it there, Vox in groups only (SPEC). Design, kept.
- **Not covered:** the HPB, a larger file from Talk to Vox, Vox's screen to the web client after the fixes, Talk's
  mobile apps, the hand toast and voice messages with Talk Desktop (checked with the web client and the API), a
  voice message in MP3, who reacted with a guest among them.

### Left open from the server versions round

From `docs/talk-compat.md`, "Server versions" (2026-12-23, Nextcloud 34.0.7 with Talk 24.0.11).

- **Not checked on Nextcloud 34:** the HPB (`hpb_contract`, a call through Janus), screen sharing, breakout rooms in
  the window, Talk Desktop, the Flatpak.
- **CI on 34:** the contract job now runs on 34 too; untried on a GitHub runner until its first run.
- **An early Nextcloud 35** (35.0.0 with Talk 25.0.0) was not built: the changelog shows nothing Vox Nubis reads
  apart from the `unarchive` setting, whose absence the run on 34 covered. The lab's build would need Talk pinned.

### Drag and drop (GNOME)

What should work, and how. Built, and checked in the GNOME VM with Files, Epiphany and Loupe beside the app, in the
Flatpak too: several files dropped at once, a link from Epiphany onto the timeline (into the composer), its picture
(sent as a picture), and Loupe's (its file). Still open: drags from Firefox, whose drags carry no data in the lab VM
(lab-desktop-vm's Traps).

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

Steps 1 to 4 are built; the rest is to come. The design is `docs/mac-design.md` (second draft, December 2026, after the UX review; its two open
questions, the merged accounts and the ringtone, are to be settled before the steps they touch). The steps, in order; each is checked on the macOS test VM against the lab
server before the next:

1. **Built: Verso's Mac setup brought over** (ARCHITECTURE.md, "The Mac"): `shared/vox-bridge` with a first slice
   (the product, a server address, the server's status), `mac/build-rust.sh`, `mac/project.yml` (the app, `VoxCore`,
   the login item helper), `mac/check.py`, Vox Nubis Dev with its launch arguments, `ci/mac.sh`, `lab/mac-vm/vm.sh`,
   the `mac-dev` and `mac-test-vm` skills, and CI's `macos` job. Sandboxed, with the design's entitlements. Checked:
   the bridge's tests on Linux; on the maintainer's Mac, the bridge for both architectures, the app built unsigned
   and signed (Apple Development, no profile needed) and `check.py`; on the test VM, Vox Nubis Dev started sandboxed
   in its container, read a typed address through the core and fetched a Nextcloud's status over TLS; Sparkle
   installed an update from inside the sandbox, and failed without its mach-lookup exceptions; the login item helper
   registered and started the app at a real login, where only its URL told the app so.
   Still open from it:
   - **CI's `macos` job has not run on GitHub yet** (it runs on a pull request, weekly or by hand); its runner label,
     `xcode-27`, is Verso's.
   - **Sparkle's release feed, key and `SUFeedURL`** come with the first Mac release (step 15), and with it
     `vm.sh install-release` and a smoke test of the disk image, as Verso's VM helper has them.
   - **At login the app still opens its window;** starting without one is step 10's. The helper's URL is not yet
     limited to the launch (a later open of the same URL would count too).
   - **No app icon yet** (step 9), and the window's texts are English only until the catalogs in `po/` come.
2. **Built: the core made ready for a second app** (the design, "What the Mac needs from the core"; ARCHITECTURE.md,
   "The account's driver"): the account's running logic is `vox_core::driver::AccountDriver` (connecting and its
   back-off, the banner, the list's refreshes on Client Push and timers, the notifications to post, withdraw and
   dismiss, the calls that ring and the missed ones, the status heartbeat, this client's call and its unconfirmed
   leaves, the changes made here and the read marks), with its rules in pure modules (`account_list`, `connection`,
   `ringing`, `presence`, `notifications::posting`); Linux runs on it (`window.rs` from 3464 lines to 2851). The
   platform traits: `account::CredentialStore`, `files::Paths` and `AccountFiles`, `pictures::PictureDecoder`,
   `session::FileReferences` (the outbox's files as opaque references); the network as the driver's input. The draft
   in a row (`conversations::RowPreview`), the gate on opening in passing (`conversations::Passing`), after measuring
   what a join does to the other devices (nothing; ARCHITECTURE.md, "Opening a conversation in passing"); who reacted
   fits as it is (`reactions::WhoReacted` and `names`, which Linux uses). Checked: the gate; the driver and the join
   against the lab (`driver_contract`, `join_contract`); in the GNOME VM against the lab server, signed in from a
   credential file: the list following a new conversation and messages, the unread badge, the banner, read marks
   and Mark as Unread (held after 40 s), a reaction and taking it back, the Offline banner with the network cut and
   the recovery, a ring from Talk's web client dismissed and answered (in the call, the peer hearing its tone), the
   leave confirmed, a missed call's notification, and the heartbeat.
   Still open from it:
   - **The bridge exposes the driver for sign-in, the account and the list** (steps 3 and 4): the notifications, the
     rings and the calls come to Swift with their steps.
   - **Linux's list needs no gate:** its arrow keys move the focus and Enter opens, so `Passing` is the Mac's alone
     until Linux opens as the selection moves.
   - **Two read-mark misses in the VM, not explained:** twice, right after the app started, a conversation opened by
     clicking its row after closing a banner did not send its read marker; it did in two later runs of the same
     steps, in one without the banner, and with the previous build. Watch for it in step 4's checks.

3. **Built: sign-in and the account** (ARCHITECTURE.md, "The account on the Mac", "The Keychain"): the bridge's
   `Account` over the core's driver, with async calls, a `Cancel` for signing in, its events through a foreign
   listener into an `AsyncStream`, and the credential store as a foreign trait; Login Flow v2 in the default browser
   with the server's status read as the address is typed; the app password in the data-protection Keychain, this
   device only, with the access group and Vox Nubis Dev's provisioning profile made from the command line through the
   App Store Connect API key; the certificate sheet with Show Certificate… and trust by fingerprint; Sign Out, which
   revokes the app password; the Open at Login sheet after the first sign-in; a window with the account, its status
   from the heartbeat and the connection's banner with Try Again; `NWPathMonitor` into the driver. The core's
   `PresentedCertificate` carries its DER for the system's panel. Checked: the bridge's tests on Linux; on the
   maintainer's Mac, the bridge, the app unsigned and signed, and `check.py` (with a new `account` check); on the test
   VM against the lab server (`ind-vox-nc-1`, forwarded to the VM's loopback) with a lab user made for it: the first
   start, a bad address, one where nothing answers, the lab's address with its status, Login Flow in Safari, signed
   in and still so after 40 s, signed in again from the Keychain after a restart of the app and after a real login
   with the login item on, the Offline banner with the VM's network cut and gone once it came back (both held after
   40 s), the certificate sheet for a self-signed certificate (a TLS proxy on `localhost`) with Show Certificate…,
   Cancel and Trust This Certificate, Sign Out's alert with Cancel and with Sign Out (the server's app password gone,
   the Keychain item forgotten), and the Open at Login sheet answered Not Now and, after a reset, Open at Login (the
   helper registered).
   Still open from it:
   - **Not checked on the VM:** the server revoking the app password while the app runs (signed out by the server),
     a certificate that changes while signed in, and Client Push's own certificate. The driver does each as on Linux.
   - **The certificate's browser half:** the lab has no HTTPS, so behind the TLS proxy Nextcloud names its Login Flow
     page `http://`, and Safari could not open it. Trusting the certificate did start the flow over TLS.
   - **Sign Out and Open at Login's switch live in the Settings window as step 3's account view** until Settings'
     Accounts and General tabs (step 9).
   - **After the browser, the app asks to come forward;** with the browser in front, macOS 27 bounces its Dock icon
     instead (cooperative activation), so the Open at Login sheet waits for a click on it.
   - **At a real login the app opened its window** and its launch line said "at login false" before the helper's URL
     came; starting without a window is step 10's.
   - **The certificate sheet's details sit on a darker band** (the grouped form's background); to settle with the
     design's other sheets.
   - **A release's provisioning profile** (Developer ID, with the access group) comes with the release (step 15).
4. **Built: the main window and the sidebar** (the design, "The window structure", "The sidebar"; ARCHITECTURE.md,
   "The conversation list on the Mac"): the split view with the conversation's side as a placeholder (its picture,
   name and header line); the toolbar with New Conversation, Threads, the call group and Details there but dimmed
   until their steps; the sidebar's sections from the core (`vox_core::sidebar`), Archived folded with its badge,
   rows with Linux's words for VoiceOver, drafts, the call's handset, a crossed-out bell for notifications off;
   sorting with Manual by dragging, kept per account; the row menu, the Conversation and View menus, swipes; the
   selection opening once the arrow keys rest (`Passing`); rows holding still under the pointer; search by name with
   the server's message results and Mail's From: and In: tokens; Go to Conversation (⌘K) with people; the account
   at the sidebar's foot with status and status message; the connection banner and a notice for a failed action;
   conversation windows; the row actions in the driver (`set_favorite`, `set_archived`, `mark_read`, `mark_unread`,
   `set_notification_level`, `leave`, `one_to_one`); pictures decoded with ImageIO and `NSImage`. Checked: the core's
   and the bridge's tests on Linux; on the maintainer's Mac, the bridge, the app unsigned and signed, and `check.py`
   (with a new `list` check); on the test VM against the lab server (Nextcloud 35, Talk 25) with a lab user in 30
   conversations and more (favourites, archived ones, unread, a mention, a draft, a call on from a browser peer):
   the sections, badges and status dot; a click opening at once, five arrow presses opening once; Favorite, Mark as
   Read and Unread, Archive (⌃⌘A) and Unarchive, the notifications level, each on the server at once and still so
   after 40 s, and back; favourites changed in Talk's web client and a new message arriving; Leave's alert with
   Archive Instead and with Leave; Name and Manual sorting, a row dragged, a new message not moving it in Manual;
   a row holding still while the pointer moves, then moving once it rests; search by name with archived matches,
   message results, From: Alice and In: Hiring, a result opening its conversation; Go to Conversation ranking and
   opening an archived conversation (its section unfolding, the row scrolled into view); a conversation window by
   double click, brought forward by its row, closed with ⌘W; status and status message set and cleared; the banner
   and a failed favourite with the tunnel cut, and the recovery; the rows' labels and actions read through the
   accessibility API; Sign Out from Settings (⌘,), which then says Not Signed In.
   Still open from it:
   - **Linux's window keeps its own row actions** (favourite, archive, read and unread, notifications, leave): moving
     it onto the driver's is a Linux change of its own, with its checks.
   - **Message results show the first page (25);** more on scrolling, and the conversation opening at the message
     found (the timeline can go to a message since step 5), are still to come.
   - **New Conversation, Threads, the call group and Details are dimmed** until steps 8, 5 and 12.
   - **Undo for Archive and Leave** comes with the menu bar's Undo (step 7); Linux's first-archive nudge
     ("Unarchive on New Messages") has no Mac form yet.
   - **Drops on a row** (files, links, a message) come with the composer and the timeline (steps 5 and 6).
   - **Not checked on the VM:** a real two-finger swipe (cliclick cannot make one; the swipes' actions were read
     through the accessibility API), tabbing conversation windows, the sidebar hiding below 760 points, the
     main window growing from the sign-in window's size after a first sign-in, and listening with VoiceOver itself.
   - **Two "cannot be reached" failures in the VM, not explained:** once the list and once Set Status Message failed
     with a network error over the tunnel to the lab, each recovering on its own within 30 s. Watch for it in step 5.
5. **Built: the timeline** (ARCHITECTURE.md, "The conversation's driver", "The timeline on the Mac"; the design,
   "The timeline"). The open conversation's loops moved from Linux's `conversation.rs` into the core's
   `ConversationDriver` (with `rows`, `typing` and `labels`), and Linux runs on it. The bridge's `Conversation` gives
   rows as records and changes as diffs through a listener. The Mac's timeline is an `NSTableView` with SwiftUI cells,
   chosen after a spike with SwiftUI's scroll APIs (the design, "The timeline"). It has tinted bubbles checked at WCAG
   AA for every accent in both appearances, Markdown and mentions in selectable text, pictures, file cards with Quick
   Look, Save to Downloads, Open, Share and drags out, link cards, reactions with who reacted, the reply swipe, folded
   system lines, thread summaries, the pin bar, "New Messages", the jump button with its count, read marks, typing,
   going to a message, gaps, the message menu and a minimal send field. VoiceOver's row label keeps a preview's
   punctuation single. Checked: the gate on Linux, with the driver's contract tests; on the maintainer's Mac, the
   app unsigned and signed and `check.py` (with a new `timeline` check: contrast for the eight accents, Markdown, line
   breaks, lists, mentions, links found in text, wrapping). In the GNOME VM against the lab with a lab user, compared
   with the develop build: opening with unread messages (the pin bar, "New Messages", the jump button's count), a
   message arriving while reading above (the view held, the count grew) and at the foot (followed), the jump button
   and the read marker on the server, a send with its ticks, an edit in place, a reaction held after 40 s and taken
   back, typing from another user, older pages, and a menu held open while a message came. On the test VM against
   the lab: opening at the foot, older pages loaded with the view held, the start of the conversation with a folded
   run opened, Markdown, pictures, a file card, a link card, reactions, a reply's quote, a thread summary, a mention,
   an edited, a deleted and a pinned message, a send echoed by the server, a reaction from the menu held after 40 s
   and taken back by its chip, a message arriving at the foot (followed) and while reading above (held, the count on
   the jump button), the jump button and the read marker on the server, an edit from the menu shown in place, a reply
   from the menu with its parent on the server (sent once the connection came back), the menus for one's own and
   others' messages, and the connection banner when the VM's network dropped.
   Still open from it:
   - **Linux's "New Messages" placement:** opening with unread messages puts the line at the view's top in some runs;
     in most it ends 250 to 300 points above it as link cards fill in. The develop build lost the second step and left
     the line at the foot. The view does not hold while rows above it grow.
   - **Linux's older pages:** after a page loads the view shows the top of the loaded page instead of holding the row
     on screen, in the develop build as well. The Mac holds it.
   - **Linux's pins and read logic** stay in its view; the Mac's come from the driver.
   - **The Mac's texts are English only:** `tr(_:comment:)` and `po/i18n.py apple` are not wired for Swift yet.
   - **Reacting:** the hover bar, the reaction popover with search and ⌘T (step 7). Add Reaction is a submenu of the
     quick reactions until then.
   - **Quick Look's list** holds the clicked message's files, not the conversation's; dragging out gives the
     downloaded file, not a file promise.
   - **VoiceOver:** the rows have labels and actions; rotors (messages, mentions, links) and announcements of new
     messages are still to come, and nothing was listened to with VoiceOver itself.
   - **HEIC without a server preview** is not decoded on the Mac yet (ImageIO, as the design has it).
   - **The thread pane** (step 8), the Message menu in the menu bar and Bigger and Smaller text (step 7), file sending
     and the composer (step 6).
   - **A failed request shows the core's error text** in the problem bar ("cannot reach the server: error sending
     request for url ..."), as on Linux; plain words for it are the core's to give.
   - **Not checked on the test VM** (its network dropped for long stretches during the check): typing from another
     user, Quick Look, Save to Downloads, a conversation window, light mode, opening with unread messages, Delete, the
     text menu with a selection, and a real two-finger swipe (cliclick cannot make one).
5a. **The design pass for macOS 27** (the maintainer, 2026-12-23): the app made native to macOS 27's design language
   in every part built so far (the window, sidebar, toolbar, rows, banners, timeline, sheets), with Apple's own
   components and APIs, every feature kept. Grounded in Apple's Human Interface Guidelines for 27, the macOS 27 SDK
   and its release notes, and the running system on the test VM, not in the models' memory, which predates 27.
   `docs/mac-design.md` revised to match; its PNG mockups are layout references only, drawn in an older style. The
   maintainer looks at the screenshots before it is merged. The steps after it build on this look.
5b. **Keyboard areas and the palette, on both platforms** (the maintainer, 2026-12-23, after 5a): the whole design
   and its decisions so far are in "The palette and keyboard areas (both apps)" below, after this list.
6. **The composer** on `NSTextView`: replies, edits, mentions as tokens, the Character Viewer, attachments, the paste
   shelf, drag and drop, Send Later, drafts and the outbox's states.
7. **The menu bar,** every menu and key of the design, the message menu, the hover bar, Undo for what Linux undoes in
   a toast, Find in Conversation, the help's page of keys.
8. **The rest of M2's chat:** the details inspector (Info, People, Shared) with moderation and conversation settings,
   New Conversation and the people picker, Forward, polls, Scheduled Messages, the thread pane, breakout rooms.
9. **The Mac's app icons** drawn on Apple's grid (Day and Night, an Icon Composer document with its light and dark
   looks, a Dev variant), then **Settings:** the six tabs (General, Accounts, Notifications, Audio and Video,
   Appearance, Privacy), App Icon among them, Accounts with + and −.
10. **Running in the background:** closing the last window, ⌘Q's question during a call, Stay in the Dock without a
    Window, the menu bar item (off by default) and its badges, the Dock badge, Open at Login with its helper, state
    restoration.
11. **Notifications:** communication notifications with Reply and Mark as Read, withdrawing, time-sensitive for
    important conversations, missed calls, the notification's own sound, the ring with the Focus.
12. **Calls on the Mac:** `vox-call`'s platform edges (audio frames, video frames, the codec factory with VideoToolbox
    and libvpx, the Mac's probe), Core Audio with voice processing (designed: ARCHITECTURE.md, "Audio on the Mac"; one
    AVAudioEngine records and plays, so the canceller hears what the call plays; our own processing off while the
    system's is on; its *unconfirmed* points checked on the VM and in `docs/echo-test-plan.md`'s runs), the camera with Continuity Camera, the call window
    with M4's layouts and its basics (the pre-join sheet, "You are muted", push to talk, numbered hands), the ⇧⌘ keys,
    the incoming call panel, the call bar, ScreenCaptureKit's picker with the mini window while sharing, the system's
    video effects, the mini window when the call window closes.
13. **What the Mac adds:** the share extension, Spotlight's conversations, Handoff's link, Translate, drops on the Dock
    icon. App Intents with the Focus filter, and widgets, after the first release.
14. **Accessibility,** heard with VoiceOver (the chat, the ringing panel and a call) and driven with Full Keyboard
    Access on the VM, with Reduce Motion, Increase Contrast and Reduce Transparency on.
15. **The release,** joining Linux's as Verso's does (ARCHITECTURE.md, "Releases"): the signed and notarized disk image
    built in the release workflow and attached to the draft before `publish`, Sparkle's feed, an `on_macos` part in
    both casks that `ci/release.sh publish` moves, and a macOS section in the release's notes
    (`ci/release-notes.sh --platform mac`).

Still open from the design: everything it marks unverified, to be checked on the macOS test VM (it was off while the
design was written): CallKit's absence for native Mac apps in practice, a panel over full-screen apps, the screen
picker without the Screen Recording permission, what `INFocusStatusCenter` reports to a Mac app and whether it asks for permission, the
Dock badge and the system's Badges switch, `inspector` at narrow widths, context menus' icons on macOS 27, which
Talk versions before 25 filter message search by person and conversation (Talk 25 does), whether Talk's push proxy could serve a third-party
Mac app, and how Messages, FaceTime and Mail look on macOS 27. Decided by the maintainer and still to come: more
than one account (M2) and the ringtone.

### The palette and keyboard areas (both apps)

Agreed with the maintainer on 2026-12-23, in conversation, and recorded here so it is not lost. Step 5b above. Not
built. The next step is a design agent that writes `docs/palette.md` from this (see "The design agent" at the end);
nothing is built before the maintainer has read that.

**What it is for:** getting to a place, or starting something done often, in a few keystrokes, faster than the
mouse. Not a second Settings window and not a search engine. Spotlight and VS Code's palette feel fast because what
they return is predictable, not because they hold everything. If everything is in it, it bloats; it has to make sense
and be quick to move through. The maintainer stopped using Raycast's style (everything in sections) quickly, while
VS Code's stuck and became indispensable: that is the model.

**Keyboard areas** (moving between the window's parts):
- F6 and Shift+F6 cycle sidebar, timeline, composer and details on Linux (GNOME's own key). The Mac needs its own key:
  F6 is Do Not Disturb on Apple keyboards and needs fn, and `docs/mac-design.md` already rejects F-keys and says Tab
  moves between areas. Check whether the Linux window has a `GtkPaned`, which binds F6 itself.
- ⌘L / Ctrl+L jumps to the composer (free on both). Escape in the timeline goes back to the composer.
- Typing letters while the timeline has focus sends them to the composer (as Slack and Telegram do).
- Arrows move from message to message (Linux's timeline already does, and Enter opens the message's menu). Bare
  letters acting on a message pull against typing going to the composer, and the Mac design says a bare letter is no
  command, so message actions use modifier keys (the Mac design's ⌘R reply, ⌘T reaction) and Enter for the menu.

**One window, three ways in:**
- ⌘K / Ctrl+K opens it empty: places and commands in one list.
- No ⌘⇧P / Ctrl+Shift+P: the maintainer finds a second key for the same list confusing. The keys stay in one
  family: ⌘K / Ctrl+K for the palette, and ⌘⇧K / Ctrl+Shift+K for message mode (the maintainer, 2026-12-23).
  Raise Hand gives up ⇧⌘K on the Mac (Teams' key in `docs/mac-design.md`) and gets a new key: few use it. Ctrl+Shift+F
  and the Mac's ⌥⌘F may keep working quietly for those used to them.
- ">" typed in the box narrows to commands; nothing else gets a prefix (each extra one is bloat for few people).

**One flat list, as VS Code, no sections.** Ordered by how well it matches and how much it is used. Each row says
what kind of thing it is with a small icon and a dim label (conversation, person, command, setting), and shows its
shortcut, always, on the right (where VS Code and every menu on both platforms put it).

**It learns, on the device.** The order follows what is picked, how often and how recently, for commands as well as
places, so the commands and places used most come first. Typing the same letters and picking the same thing a few
times makes it the top hit for those letters (as VS Code and Raycast do). What it learns stays on the device, is never
sent or synced, and Privacy settings get a Forget button.

**What goes in: the rules** (written generically, so another app can use them):
1. It has a name people would type: a place or a verb in one to three words ("Design review", "Call", "Do Not
   Disturb"). If nobody would type it, it is out.
2. It saves real effort: two or more clicks or a hunt otherwise. Common verbs count even with a visible button, as
   keyboard users cannot see buttons.
3. It applies now: filtered by context, never shown dimmed ("Mute this conversation" only with a conversation open).
4. It is used often, or it is hard to find. Rare and easy to find stays out.
5. Destructive actions are in, always with the same confirmation as elsewhere in the app (Delete Conversation is in,
   and asks first).
6. Aliases, with care: "trash" and "remove" find Delete, but the row always shows the real name. Only words people
   really use, a few per command at most, none too short to mean anything, translated with the name. Too many and
   everything matches.
7. No fixed number as a budget (settings alone would break one): each command passes the rules, and the inventory
   says why each one is in.
- Out: actions on one message (they belong to the focused message), account plumbing such as certificates, debugging.

**Settings are found by name and shown in the list** ("notification sound", "start at login"); picking one opens its
page with the row highlighted, as macOS System Settings' search does. A searchable source like conversations, not
commands. The few daily toggles (Do Not Disturb, status) are real commands.

**Actions on a picked item:** Enter opens it, always the same kind of thing. → (only with the caret at the end of the
text) or Tab (caught on the entry, as the mentions popover does) shows what can be done with it: Chat, Call, Video
Call, Details, Mute; about five at most. Screen readers announce the change.

**Message mode** (the maintainer's idea, 2026-12-23): search, Enter, write. The main list's last row is "Search
messages for 'budget'"; Enter on it, or its own key straight away (see "Open"), turns the same window into message mode, and the
list fills in as one types. Each result: the conversation, who wrote it, when, and the cut-out of what was said with
the words marked; Enter jumps to the message in its conversation. Messages the app has stored come at once, the
server's are added below; requests wait a little while typing and stale ones are cancelled; results never move
under the cursor. One stays in a fast typing flow the whole way. Messages are not mixed into the main list: they come
late from the server and would push the names down and make the list jump.

**Which search bars it takes over** (the rule: what the search is for):
- "Take me somewhere" searches move into it: Linux's Ctrl+K sidebar filter and the Ctrl+Shift+F message search.
- "Narrow what I am looking at" stays where it is: Ctrl+F, Find in Conversation, marks matches in the open timeline
  and steps through them; a floating window would hide what is being read.
- Pickers inside a task (New Conversation, Add People, Forward) stay in their dialogs but use the same matching and
  ranking.
- The Mac's sidebar search field: Apple's guidelines expect one; it may stay as the visible way in and show the same
  results. To be checked against the macOS 27 guidelines, not guessed.

**Finding conversations and people, carefully** (agreed by the maintainer, 2026-12-23; the maintainer asked whether finding a conversation should follow
the message-mode pattern, and noted that a person could also show the conversations they are in):
- It does follow the pattern: the main list fills in as one types, local at once, the server's people below, nothing
  moving under the cursor. Each conversation row shows why it matched where that is not its name (a member's name,
  an alias).
- One person is one row: a person and the one-to-one with them are the same thing, shown once; Enter opens the
  one-to-one, or starts it where there is none.
- A person does not bring every group they are in into the list (someone in 40 groups would flood it and push the
  target down). Their shared conversations are an action on the person's row ("Conversations with Anna"), which
  opens them in the same window.
- Typing two names ("anna bo") finds the conversations with both (unnamed groups are named after their members
  already).
- Two people with the same name are told apart (user id, server for federated users, guest).
- Archived conversations are found, lower and marked.
- Every place that finds conversations (the palette, the Mac's sidebar field, the pickers) uses the one engine, so the
  same text never gives different results in two places.

**A shared Rust crate:** inside this repository first, with no Vox dependencies, moved to its own repository if Verso
takes it up (the maintainer: the use case is much stronger for Vox Nubis than for Verso). In it: the fuzzy matcher
(initials, "dr" finds "Design review", accents and Danish letters), the store of what is picked and when, the
command model (id, translated title and aliases, kind, when it applies, shortcut, destructive), the ranking that
merges sources and keeps the order stable, what shows before anything is typed (the five to eight places used last),
the tests, and types that cross the bridge to Swift. Per app: the sources (Vox: conversations, people, settings,
messages; Verso: albums, people, places, dates), the actions, and the native UI. Matching crates are checked for
licence (nucleo is MPL-2.0, copyleft per file, a decision; fuzzy-matcher is MIT); no GPL.

**Per platform:** Linux draws it with GTK and libadwaita. On the Mac the menu bar is the list of commands: the
palette's commands match the menu items, same names and shortcuts, defined once; the Help menu's search already finds
menu items, the palette adds places and context. The Mac's look follows macOS 27's design language, grounded in the
HIG and the SDK for 27, not memory. VoiceOver and Orca from the start. Linux's shortcuts dialog (`shortcuts.rs`,
Ctrl+K) and `docs/mac-design.md` (⌘K at about lines 170 and 446) change with it.

**Speed:** it opens at once; local results within a frame; about eight to ten rows show; the first letters or initials
hit.

**Later, from the same sources:** conversations and people in the system's search: GNOME Shell's search provider and
Plasma's KRunner on Linux, Spotlight and App Intents on the Mac (step 13). The design keeps its sources usable for it.

**Open:**
- Raise Hand's new key on the Mac.
- Whether the Mac's sidebar search field stays (macOS 27's guidelines).

**The design agent** (next, once the maintainer says go): writes `docs/palette.md` from this section: what VS Code,
Spotlight, Raycast, Slack, Linear and GNOME put in and leave out and why; the rules worked through, generic; every
Vox candidate judged in or out with its reason; the crate's API with its bridge to Swift; the native UI on both
platforms; the keyboard conflicts settled. ROADMAP updated to match. No code, and nothing in `mac/`.

## M4. Calls

Built (ARCHITECTURE.md, "Calls"): Talk's call signaling over the internal signaling and the HPB, the call controller
(mesh and media server), the WebRTC engine on webrtc-rs, Opus audio with RNNoise, VP8 video, typing, reactions,
raise hand, mute and force mute; the `status` data channel (microphone, camera, speaking and name, both ways);
recording consent on joining and the recording's state; live transcription per participant; resuming a dropped
HPB connection, or a new session when it cannot be resumed; ICE restarts on a lost connection, mesh and the media
server's publisher. Vox Nubis calls another Vox Nubis and Talk's own web client, audio and video both ways, over the
internal signaling, through the HPB's Janus, and through TURN alone (`lab/nextcloud-server/call-interop.sh`).

Still open:
- The call window's transcription state: built and checked through the call stack against Talk's web client, not
  looked at in the GNOME VM, as the lab has no live transcription app (`live_transcription` on AppAPI). The
  recording's states, its consent and reconnecting were looked at there, through the HPB with a stand-in recording
  server (a failed recording's warning sign in place of the dot only in code: its label was seen).
- Network changes for real: ICE restarts were checked with a connection cut on our side only; not yet a real
  interface change (Wi-Fi to cable) or the other side's network changing.
- Live transcription against a real transcription service: the lab has none, so the switch and the lines are built
  from Talk's API documentation only. Recording was checked with a stand-in recording server.
- Sharing a screen to Talk's web client: checked to Talk Desktop in a mesh after two fixes (`docs/talk-compat.md`).
  A window shared through the HPB reached Talk's web client in a browser (its frames decoded there), but its picture
  there was not looked at; not yet the web client in a mesh.
- Simulcast layers from the media server (`selectStream`, ARCHITECTURE.md, "Calls"): built, and Janus shows
  subscribers asking for the middle layer in a grid of sixteen, but not traced to Vox Nubis's own requests; pausing a
  tile's video (`update-sdp`) for another page of the grid and resuming it is not checked. Vox Nubis's own publisher
  sends one layer (below, "SVC and simulcast").
- End-to-end encrypted calls (`call-end-to-end-encryption`, Olm and frame keys), HPB only.

### Call layouts

Built (ARCHITECTURE.md, "Calls"; DESIGN.md, "The call window"): the chosen layout holds, a shared screen takes the
stage with the people in a strip beside it or under it, click to stage, pin for oneself, pages of sixteen, hiding
those without video and one's own video, a shared screen in a window of its own with zoom and pan, several shares,
the layout remembered per conversation, and the keys. Checked in the GNOME VM with 2, 5, 9 and 18 people, through
the HPB with Talk's web client as the others. Still open:
- Later, for their cost: background blur or replacement (battery), a small window while minimized (GNOME lets no
  app keep a window on top).
- The first page taking in a camera or a recent speaker was checked in the unit tests only: in the lab every
  browser peer sends a tone, so everyone speaks at once.
- The share window's pinch and finger panning were checked with the VM's virtual touchscreen only, not on a real
  touchscreen or a touchpad's pinch.

### Call basics from Teams (both apps)

From the Mac design's UX review (December 2026). Built for GNOME (ARCHITECTURE.md, "Calls"; DESIGN.md, "The call
window"), with the rules in `vox_core::call_basics` for the Mac to share: the sheet before joining (preview, level,
devices, mute and camera, Enter joins, the recording's consent as a line in it), "You are muted" with Unmute, raised
hands numbered on the tiles and in the participants, the call window shrinking to one tile, "Sharing Your Screen"
and a red Stop while sharing, and Space held as push to talk (a preference, in the shortcuts dialog). Checked in
the GNOME VM against the plain lab server, with Talk's web client as the others: the sheet from Start and from Join
(level moving with speech, camera preview, muted carried into the call, Enter after clicking its buttons, Escape
leaving without joining), answering a ring without it; the toast after two seconds of speech fed to the VM's
microphone, not again within the minute, Unmute, and not after its X; four hands raised in a known order (three
peers and one's own), numbered alike on the tiles and in the participants, after 40 s, and renumbered as they were
lowered; Space held and let go, and ignored in the main window; sharing the screen, stopped by Stop and by GNOME's
own stop in the top bar, the window back at its size each time, and a window, through the HPB. Still open:
- The Mac: all five, with the same core (the mini window saying "Sharing Keynote", and ⌥Space).
- GNOME's ScreenCast portal does not say which window is shared, so the small window says "Sharing a Window"
  rather than its name.
- While push to talk is on, Space does not press a focused button in the call window (Enter does).
- Not checked: the toast's hold-off in its first three seconds after muting, and the five minutes after its X running
  out (unit tests only); the hand order by Talk's timestamp against another client's clock that is off.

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
- **The Flatpak's encoders and decoders** were checked in a VM without a GPU (VP8 both ways, VP9 and AV1 in
  software, H.264 decoding only); its VA-API path on a GPU was not.

Open on Intel's hybrid chips:
- **Runtime-dispatched AVX2 and AVX-VNNI** for our own hot loops (nnnoiseless, the audio level).
- **Fewer timer wakeups,** so the package reaches its deep idle states between frames (the hybrid and low-power
  E-cores).
- **The audio thread realtime through rtkit,** and background work at low priority.

## M5. Audio processing

Built (ARCHITECTURE.md, "Audio"): echo cancellation always on, in every Linux build and release: Google's AEC3
(the `apm` feature, the system's library in the Flatpak and a build of one's own, built into the release tarball with
`apm-bundled`), behind PipeWire's echo-cancel too where the person set it up, then RNNoise, which the person can
turn off. The measurement (`shared/vox-call/tests/audio_measure`): three public-domain voices and four
recorded noises at four SNRs, and simulated echo paths (delays up to 500 ms, a reverberant room, delay steps, two
clocks drifting), scored against the clean voice; the `recording` measurement of a call's own three tracks
(`VOX_NUBIS_AUDIO_DUMP`); and the speakers playing each frame as it comes, so a drifting microphone never silences
them (ARCHITECTURE.md, "Linux"). On the Mac, macOS's voice processing (ARCHITECTURE.md, "Audio on the Mac"; M3,
step 12).

Still open:
- **A real room:** measured on simulated rooms and through PipeWire with virtual devices only; the lab has no
  speakers or microphones. `docs/echo-test-plan.md` is the check, left for the maintainer: a laptop loud with
  someone speaking over the far end, headphones, a USB speakerphone, two sound cards, PipeWire's echo-cancel, a
  reverberant room.
- **Two clocks drifting apart:** with a microphone and speakers on two sound cards, the canceller holds 49 dB at
  100 ppm but in double talk takes only 17 dB off at 300 ppm and falls to 16 dB at 1000 ppm (simulated). Resampling
  the far end to the microphone's clock, from how the speakers' queue moves, would close it. Two real sound cards,
  and PulseAudio itself rather than PipeWire, are unchecked.
- **Double talk:** speaking over a loud echo, the person is 2 to 4.5 dB quieter (STOI 0.10 to 0.15 lower). AEC3's
  longer filters keep up to 1.5 dB of it but lose the echo after a delay step or with drift, so the defaults stay. A
  filter that grows only once the delay has held for a while would need AEC3's code, not its configuration.
- **Reverberant rooms:** a room with a 0.6 s reverberation keeps more of its echo (23 dB off, against 46 dB in an
  office), as AEC3's filter is shorter than the room's tail; a 40-block filter takes 1.6 dB more.
- **PipeWire's echo-cancel below the app:** in the GNOME VM it left the echo only 6 to 18 dB down, and AEC3 after
  it takes only 2 to 18 dB more, as much of what is left does not follow the far end; AEC3 alone on the module's own
  devices takes 45 dB and more. Opening the module's microphone and speakers directly (its masters) would give AEC3
  the clean path, against what the person chose. Worth deciding after a real room (`docs/echo-test-plan.md`, run 7)
  shows whether the module does better there.
- **The aarch64 tarball's audio module** (meson, abseil and the symbol prefix on arm64) is unbuilt: the release
  workflow builds it on GitHub's ARM runner, and the lab's emulated build (`lab/packaging/aarch64.sh`) stopped when
  its VM went down. The aarch64 Flatpak links the runtime's library as x86_64's does, also unbuilt. No aarch64
  machine has run a call with either.
- **Gain control** is off, as it raises what is left of the echo and the noise, so a quiet microphone stays quiet.
  A preference for it (the module's adaptive gain, -40 dBFS to -21 dBFS in the measurement) could come later.
- **More recordings:** three voices, all English read aloud in quiet rooms, and four noises. Other languages,
  children's voices, music and a noisier microphone would make the choice firmer.

Later, and small: **echo cancellation in hardware** (studied December 2026). On Linux the routes are a USB
speakerphone's own DSP (Jabra, Poly), which appears as an ordinary sound card, so the app cannot know to skip AEC3
(with nothing left to cancel it costs 0.6 dB of the voice, as headphones do), and the DSPs of some laptops (Intel's
SOF firmware has a module for Google's canceller, in Chromebooks' topologies only; no desktop distribution's sound
server uses it). PipeWire's echo-cancel runs on the CPU, the same library. On the Mac, voice processing is the
system's and the call's default already; where it runs (CPU or a coprocessor) Apple does not say. The saving is
small either way: the whole audio chain takes 0.7 % of one core with an echo (71 µs per 10 ms), while VP8 at 360p,
30 fps, sent and one stream received, takes 2 % (a still picture) to 21 % (noise, the worst case) of one core in
software on the same machine (Intel Core Ultra 5 235, `vp8enc` and `vp8dec` through GStreamer). Battery is won in
video (its hardware ladders, "Video efficiency") and in fewer wakeups (M4, "Open on Intel's hybrid chips"), not in
the canceller. Worth doing only as a speakerphone list, if real rooms show AEC3 harming one.

## First release

Built: Verso's release tooling for Linux (ARCHITECTURE.md, "Packaging" and "Releases"): `ci/release.sh` and its three
stages, the release tarball with the launcher and the app icons, the release workflow on a tag, the `release` skill,
and the casks in the tap, `vox-nubis@beta` and `vox-nubis` (disabled until a stable release), which the workflow
moves with the tap's deploy key. The beta channel is live since 2026-12-18 (`brew install
jakobhviid/tap/vox-nubis@beta`). And the Flatpak (ARCHITECTURE.md, "Vox Nubis as a Flatpak"): a bundle the release
workflow builds in Flatpak's own image and attaches to each release beside the tarball, held to the tarball by the
`layout` stage, with `<releases>` written at release time and three screenshots from the lab (`docs/screenshots/`).
Built and installed from the file the way the workflow builds it, in the GNOME VM (Fedora 44) and on Ubuntu 24.04
(glibc 2.39, GNOME 46), signed in with a lab user; a newer bundle installs over it.

The tarball (0.1.0-beta.5) on Ubuntu 26.04 (GNOME 50) and Arch (GNOME 51) in lab VMs, installed as README.md says and
from the `vox-nubis@beta` cask with Homebrew: the window, the sign-in kept in GNOME Keyring, messages both ways, a
mention's notification with the window closed, the app grid's entry and icon, the top bar icon (Ubuntu's AppIndicator;
on Arch with `gnome-shell-extension-appindicator`, which README.md names), a call with a browser peer with audio and
video both ways, and a shared file opened; a tarball from `develop` (`ci/release.sh internal`) signed in, sent and
received, and notified the same way. README.md's tarball lines now add the app grid's entry and icons, without which
there are no notifications. The packaging matrix (`lab/packaging/matrix.sh`, the `lab-packaging-matrix` skill) runs
README.md's lines in throwaway containers: the tarball starts on Fedora 44, Ubuntu 26.04 and Arch, Ubuntu 24.04 gets the
launcher's reason, and the Flatpak installs and starts there.

aarch64: the release workflow builds the tarball and the Flatpak on GitHub's arm runners (`ubuntu-24.04-arm`, the
same `fedora:44` container and Flatpak image), a `draft` job makes the release of all four, and `publish` sets a
cask's arm sha256 where the cask has an arm part. `lab/packaging/aarch64.sh` builds the tarball under qemu in a lab VM
in the workflow's `fedora:44` image: built from this tree, it finds every library and says its version, and
README.md's lines install it and start its window in arm64 containers of Fedora 44 and Ubuntu 26.04.

The tarball needs glibc 2.43 and GNOME 49's libraries (Fedora 44, Ubuntu 26.04, rolling distributions). Older systems
are served by the Flatpak alone: no build against an older base, and no rpm or deb packages.

Still open:
- **The website, a priority before the public release** (the maintainer, 2026-12-23): Vox Nubis's page at
  `jakob.hviid.phd/vox-nubis/`, on the pattern of Verso's (`site/` in Verso's repository: `build.py`, `index.html`,
  `style.css`, the screenshots, `llms.txt`, the social preview; Verso's DESIGN.md, "The website"), served from this
  repository's GitHub Pages and rebuilt by `ci/release.sh publish`, and its place on `jakob.hviid.phd` (the
  `jakobhviid.github.io` repository) beside Verso and Immich Mount.
- **The next beta, 0.1.0-beta.6, for the maintainer's own testing** (the maintainer, 2026-12-23): cut once the
  palette (step 5b, ⌘K / Ctrl+K) is in on both platforms and the Mac app works well; the maintainer asks for it to
  start testing, the real room's echo check (`docs/echo-test-plan.md`) among it. The Mac in a release needs M3's
  step 15 too (the signed and notarized disk image, the casks' `on_macos` part), or a Mac build handed over another
  way for this beta. Asked before it is tagged.
- **The first stable release:** what it waits for (the betas used for a while, the checks below), then
  `ci/release.sh stable`, which takes the stable cask out of `disable!`.
- **Each beta in the GNOME VM before its tag** (`ci/release.sh internal --vm`, which unpacks it in tester's
  `~/.local/opt` and leaves `deploy.sh`'s build alone), and on the packaging matrix (`lab/packaging/matrix.sh --dist
  target/dist/internal`); the first betas skipped both.
- **libvpx built in on aarch64:** the tarball builds libvpx 1.17.0 from source (`nasm` on x86_64); built and checked
  on x86_64 only (VP9 sent from Ubuntu 26.04 and Arch; the packaging matrix on Fedora 44, Ubuntu 26.04 and Arch, and
  Ubuntu 24.04 refused by the launcher as meant). `lab/packaging/aarch64.sh` with it is untried. An existing toolbox
  needs `sudo dnf install nasm` to build the tarball.
- **A real webcam through PipeWire:** the camera's pixels are taken as square, which gives the lab's PipeWire camera
  (`1/2147483647`) a picture on Ubuntu 26.04 and Arch. A real webcam is unchecked.
- **The lab's PipeWire camera stalls after the camera is turned off and on in a call:** a dozen or so frames reach
  the peer, then none, with VP8 and VP9 alike; a test picture (`VOX_NUBIS_CAMERA`) does not stall. `pw-top` shows the
  lab camera's node and the app's without a driver, which points at the lab's provider (`devices.sh camera`, a
  `pipewiresink` in provide mode) rather than the app; a real webcam is unchecked. Once on Ubuntu 26.04 VP9 reached
  the peer only after the camera was turned off and on; not seen again.
- **The Flatpak's first run in the release workflow,** at the next beta's tag: the action in its container on
  GitHub's runner, the artifacts handed from the `linux` job, `layout-check.py --bundle` in Flatpak's image, the
  `draft` job, and `publish`'s check of it. Run by hand in the same image only.
- **The screenshots' addresses** point at `main`, which has them only from the next stable release. Until then the
  metadata's screenshots do not load, and `flatpak-builder-lint` reports them.
- **Caches across tags:** a tag's run restores only caches saved on `main`, and the release workflow saves none there,
  so the Flatpak's job (and the `linux` job's cargo cache) builds from nothing on each tag.
- **The manifest for Flathub,** which Flathub's rules want the maintainer to write. Flathub mirrors the screenshots
  itself (`flatpak-builder-lint` reports them as not mirrored on our bundle).
- **aarch64's first run in the release workflow,** at the next beta's tag: the `ubuntu-24.04-arm` runners with a
  `fedora:44` container, the Flatpak action with `arch: aarch64` in the arm64 image, and the bundle's layout check.
  Only the tarball was built here, under qemu, and run without a desktop; the aarch64 Flatpak was not built anywhere
  yet (`lab/packaging/aarch64.sh flatpak` is untried), and neither has run on ARM hardware.
- **The casks' arm part,** in the tap by hand once a release carries aarch64 (until then `publish` says the casks have
  none, and they install x86_64's): in each cask's `on_linux`, after `version` and a blank line, an `on_arm do` block
  with `sha256` and `url ".../vox-nubis-aarch64.tar.gz"` (a blank line between) and an `on_intel do` block the same
  for x86_64, in place of the one `sha256` and `url`, and no `depends_on arch: :x86_64`. `publish` then sets both
  checksums. Checked with Homebrew 7.0.22 on a copy of the beta cask: `brew style` and `brew audit --strict` pass,
  and the `arm64_linux` variation names aarch64's tarball; installing it on an ARM machine is unchecked.
- **Translations:** the rest is below, in "Translations".

### Translations

Built (ARCHITECTURE.md, "Translations"): the catalogs in `po/`, Verso's tool (`po/i18n.py`) and reader
(`vox_linux::i18n`), the hook in the core (`vox_core::i18n`), every text of the Linux app and the core's display
texts marked (818), the desktop entry's description and search words, the catalogs compiled into the tarball and the
Flatpak and held to each other by `layout-check.py`, and `po/i18n.py check` (with `msgfmt --check`) in the gate and
CI. The glossary and the guides are `po/glossary.md` and `po/style/`.

- **Danish needs review.** `po/da.po` is translated in full, by a model following the glossary and `po/style/da.md`;
  no Danish speaker has read it yet (its header says so). A person who speaks Danish reads it in the app, and fixes
  come as a pull request to `po/da.po`.
- **The other eight languages** (German, Spanish, French, Italian, Japanese, Dutch, Portuguese, Chinese (Simplified))
  hold only the texts that are Verso's glossary terms, as Verso's catalogs translate them (22 of 818); the rest shows
  in English. They wait for translators, not for a model: a full translation by a model goes in only with the
  maintainer's say, and is then marked for review as Danish is.
- **How a translator contributes:** `po/style/README.md` says how a translation is made and sent (a pull request to
  `po/<language>.po`, `po/i18n.py check` passing); a language that has none of its own follows Verso's style guide
  for it. A translation platform (Weblate) is not set up.
- **Comments for translators** are on the texts whose words alone do not say what they mean or where they show; 424
  texts have none (`po/i18n.py check` counts them). Verso fails its check on a text without one; Vox Nubis does not
  yet.
- **Dates:** the months' and days' names follow `LC_TIME`, the system's region, not the texts' language, so a
  desktop in English with a Danish region writes Danish months in English sentences. Verso's way
  (`pure-rust-locales`, the locale of the texts' language) would fix it.
- **No language setting** in Preferences (Verso has one); `LANGUAGE` in the environment chooses.
- **The core's errors are English** inside translated sentences (`{error}`); Verso words its errors as kinds in each
  app. The metainfo is English, as Verso's is.
- **The Mac** reads the same catalogs, once it has texts to show: the bridge installs a translator into
  `vox_core::i18n` (`set_translator`) that asks the Mac's lookup through a uniffi callback, keeping each translated
  text once so it can hand out `&'static str`; the Mac's build runs `po/i18n.py apple` into the app's resources (the
  offered languages' `.lproj` tables); and the Mac app has a `tr(_:comment:)` and `tr(one:other:count:comment:)` that
  read them, which `po/i18n.py extract` already finds in `mac/**/*.swift`, as Verso's Mac app does.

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
