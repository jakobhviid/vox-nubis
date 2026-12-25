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
  In a release build from the tree (`feat/linux-plasma`), the chat rounds checked on GNOME before: the bell and the
  emphasis keys (M2's bell and Send Later items), spell checking, the pictures of a run and the reading place, a
  short conversation read when opened, older pages, Attach File's focus and the error words, each marked where it is
  recorded; the toolbox build needed Fedora 44's `libvpx.so.9` beside it on Kinoite 45 (a lab shim, not shipped).
  Not done on Plasma in that round: Orca (accessible names were read through AT-SPI instead), the Danish interface,
  the Flatpak. On Fedora KDE Plasma Desktop 45 (the rpm edition, Plasma 6.8.4, in an ad hoc VM): the tarball signs in, shows its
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
  video; after the ring rings out the popup stayed until the caller hung up (since: a missed call, below); answered on
  another device (the same user joining from a browser) the popup goes within a second and nothing comes back within
  40 s; with the window focused its dialog shows and no popup is sent; quitting while it rings closes it. On GNOME 50 (Fedora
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
  - **A ringing call's popup after it rings out** (built, 2026-12-23, as the maintainer decided): at 45 s the urgent
    ring notification is withdrawn and the missed call is posted in its place, as a call that ends while it rings
    is: "Missed call from Bob", "At 14:05", normal priority, plus Join while the call goes on (`RingEnd::RangOut`
    carries the missed call; the core keeps the rung-out calls until they end, `Ringer::missed_goes_on`). Join joins
    as Answer did and takes the missed call away; a click on it opens the conversation. When the call ends
    (`CallOver` brings the missed call), GNOME gets the same one without Join, at low priority, so no banner comes
    again. Plasma has no quiet way to do that (replaced at normal urgency it pops up again, as `notify-send` showed;
    a low one is kept neither as a popup nor in the history), so there the missed call stays as it was, and its
    Join opens the conversation and says "The call has ended", with no call started. Answered elsewhere: withdrawn,
    nothing posted, as before. With the window focused the dialog closes and the same missed call is posted, as
    missed calls always are. Checked with a browser peer calling, window closed and focused, on GNOME 50 (the
    native build, `ind-vox-gnome-7`, as peer74) and on Kinoite 45 (the Flatpak, `ind-vox-kde-1`, as carol): ring
    out then Join (the call's window opens, the peer has audio both ways, the missed call goes, nothing comes back
    at the call's end); ring out then the caller hangs up (one missed call, no Join on GNOME and no banner; on
    Plasma kept with Join, which says the call has ended); answered elsewhere (nothing within 40 s); the ordinary
    missed call (unchanged, no Join). On Plasma the missed call is not critical (the portal's `normal`), and its
    popup has the timeout bar. Left:
    - **A missed call dismissed by hand on GNOME comes back** quietly (in the list, no banner) when its call ends:
      GNOME does not tell an app that its notification was dismissed. Opening it or joining keeps it away.
    - **Not checked:** the Flatpak on GNOME (the portal on to GNOME Shell, so low priority should hold) and the
      native build on Plasma (GLib's `org.freedesktop.Notifications` path, which skips the replace too, as it is
      Plasma); a group call's missed call ("Missed call in ..."); the Mac app, which shows no ring yet.
    - **Plasma popups of the portal's missed calls** were caught in some screenshots one second after they were
      sent and not in others two seconds after; each was in the history every time.
  - **A Plasma popup left by a stopped app:** when the Flatpak is killed while a call rings, Plasma drops the popup's
    buttons but keeps it on screen until it is closed by hand (Quit closes it; a crash cannot).
  - **The window hung once as a ring rang out,** in the Kinoite VM with only PipeWire's `auto_null` sink, the main
    thread waiting in `libgstplay` (a GTK media file). Sounds and voice messages change GStreamer state only off
    the main thread (ARCHITECTURE.md, "Voice messages"), so a sink that never answers cannot stop the window. The
    hang itself never came back with only `auto_null` (four ring-outs on the old build, two on the new), so its
    cause was not confirmed by a backtrace.
  - **Quitting within moments of a ring on Plasma:** a ring whose `Notify` id has not come back yet is closed once
    the id comes (the main loop runs up to 500 ms more). Not checked in the VM: the id comes back too fast to quit
    in between.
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
The review was gone through again on Linux on 24 December 2026: it keeps the 18 items still open, each with its state
(all polish but the videos' length), and what is done is in `docs/ux-review-2026-12-done.md`. Go through it again
before the first stable release.

- **From the Linux pass of 24 December 2026:** not checked in the VM: calls, notifications, Orca, Join, the call
  window's items and the incoming call dialog (judged from the code); a video's play mark (the lab's server makes no
  preview of a WebM, so videos there are file cards); the picture viewer's pinch and Ctrl+wheel zoom (Ctrl+plus was
  tried), and the viewer, file cards and mention popover at 360 px. Opening a file in its app was seen as far as
  GNOME's Open With chooser (the lab VM has no app for text). The sign-in page's Open Again was not tried (the lab VM
  has no browser). The notification for an old message after the app started and after it reconnected (the 49th,
  then the 48th of 60) is explained and covered by a test in the second Linux sweep (below). Open from the
  review, as decided or for later: the poll card's 📊, bubble corners in a run, a floating date, a video's length, a
  picture's placeholder, the editing bubble's mark, the reply bar's quote, the read-only bar, Scheduled Messages'
  empty page, the details panel's width and Shared Items' square tiles, the microphone's level meter, the corner
  tile's size, Mark as Read on a notification, the composer's paging keys, the mention popover's transition.

- **Threads and older messages in the timeline:** not checked in the VM: a thread renamed while open in place, and
  going to a message on a server without `chat-get-context`. A thread reply deleted leaves the Threads list's count as
  it was, as Talk's `numReplies` does.
- **The cache keeps runs and gaps, and the place outlives the app** (`feat/timeline-cache`): the cache holds up to
  three runs of 100 messages with their gaps (the newest, the one the conversation was left in, one more), restored
  into the live timeline and asked again of the server (ARCHITECTURE.md, "A cache, not a store"); an older page goes
  into the run it is older than; the place is saved with the cache on Linux and forgotten on signing out
  (ARCHITECTURE.md, "Where a conversation was left"). Checked in the GNOME VM (`ind-vox-gnome-2`) against the lab: a
  search hit 240 messages up read and left, the app started again and the server cut off, the conversation opened at
  the place from the cache; a gap shown offline as "Loading Messages" without retrying in a loop (four tries in 20 s),
  filled when the server came back; the place kept across a restart within a pixel; a message from another person
  while the app was closed opening it at the "New Messages" line instead, and the place file gone; with nothing
  unread, the newest; develop's cache (one run) read offline, then written as runs; Orca reading the timeline's
  messages after F6. Left open:
  - **The Mac keeps places in memory** (the bridge's `ReadingPlaces` without `keep_in`), so after a restart it opens
    at the newest, and its cache keeps the newest runs, not the one it was left in. Recommendation: call `keep_in`
    when the bridge's account signs in, and check it in the macOS VM (`docs/parity.md`, gap 18). The core's driver
    changes (runs in the cache, the refresh, writes every 10 seconds and on close) reach the Mac; not run there.
  - **Started without the server**, Linux shows no conversation list (it is not cached), so cached runs are reached
    only once the app has connected and lost the server again. Not new; a cached list is its own step.
  - **The Mac asks a gap once** (`gapsAsked`), so a gap whose fill failed offline is not asked again there until the
    conversation is opened again; the core offers it again on the next 10-second tick, which Linux follows.
  - **Not checked:** a cached run refreshed against edits, deletions and expired messages on a live server (the unit
    tests cover them), a history cleared while the app was closed, and a cache written by a newer build read by an
    older one (dropped, by design, as any unknown version).
  - **Orca on opening** says the conversation's name and the composer; the place's message is heard only after F6
    into the timeline, at a message in view rather than the top one.
- **Timeline:** others' reactions arrive 6 to 20 seconds late, as Talk's long poll wakes slowly for them. Small marks,
  a pixel or two of a thread summary's text, were seen several times about 40 pixels from the summary (after a reply
  sent into a thread open in place, after a file was posted); they stay at one place on the screen while the
  messages move, and go with the next scroll, so they look like a region GTK did not paint again (not looked into
  further). A run's picture menu opened with the Menu key in a window 800 pixels tall is squeezed and scrolls.
- **Message menu and polls:** the poll card's icon (📊) needs an emoji font, which the lab VM lacks.
- **Sidebar:** the focus ring fades a few seconds after the last key press, refresh or not: GTK's own timeout for
  `focus-visible`, left as GTK has it. A conversation whose unread messages are a call's system messages keeping its
  badge after it is read was not seen again: a group call started and ended, and a missed one-to-one call, left
  Talk's `unreadMessages` at 0 for alice (Talk 25.0.10), and a conversation whose unread messages were pictures
  before a call's messages lost its badge on opening.
- **Archived conversations:** not checked with a server older than Talk 25.0.6 (Unarchive on New Messages hidden),
  nor with Orca on the Archived page and its pinned row.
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

- **Recording a voice message:** Vox plays them in the timeline but cannot record one (Talk Desktop and the web
  client record from the composer). The recording has to be MP3 or WAV (ARCHITECTURE.md, "Voice messages").
- **Captions:** Vox sends text with a file as a message of its own (SPEC). Talk sends a caption on the file; Vox
  shows those. A design question whether to send them too.
- **Reactions are up to 30 s late** in every client, Talk's web client too: the server's chat cache
  (`docs/talk-compat.md`, "Delays"). Not checked with the HPB. Talk Desktop showing Vox's replies late is Talk
  Desktop's own.
- **Own screen share:** Vox shows no preview of what it shares, only the pressed button and GNOME's indicator
  (178-vox-share-1s).
- **End for everyone in a one-to-one:** Talk Desktop offers it there, Vox in groups only (SPEC). Design, kept.
- **Not covered:** the HPB, a larger file from Talk to Vox, Vox's screen to the web client after the fixes, Talk's
  mobile apps, the hand toast and voice messages with Talk Desktop (checked with the web client and the API), a
  voice message in MP3, who reacted with a guest among them.

### Left open from the second Talk compatibility round

From `docs/talk-compat.md`, "Second round" (2026-12-24, Talk Desktop 2.3.7 and Talk's web client 25.0.10 in
`ind-vox-gnome-1`). Screenshots are in `lab/gnome-vm/evidence/talk-compat-2/`. Fixed in it and checked in the VM: a
thread's open page follows others' replies and a rename; the poll window says when a poll is anonymous; Breakout
Rooms in the conversation's menu follows a role changed from another client. All three are Linux only. Left open:

- **Renaming a thread** and **Reply Privately:** **Decided** (the maintainer, 2026-12-24): Vox offers both, on both
  apps. Built on both ("Thread rename and Reply Privately (GNOME)" below; the Mac's in M3, "Thread rename and Reply
  Privately on the Mac").
- **An open list of scheduled messages** (134 to 136) and **the poll window under Orca** (271): done in the fourth
  Linux sweep (below).
- **Notifications without Client Push** came 26 s and once 65 s after the message (194 to 197); the ring about 30 s
  after the call started (204 to 206). Vox's 30 s timers; Client Push was not on in the lab.
- **"Message deleted"** in its bubble (269) and **a message scheduled for today** confirmed as "today at 11:00"
  (120): done in the fourth Linux sweep (below).
- **Not covered:** the HPB (breakout rooms moving people in a call, calls), editing or cancelling a scheduled message
  from the web client (its actions did not open under the VM's synthetic pointer), a guest's permissions, H.264
  playback (the VM has no decoder), Orca beyond the conversation's menu and the poll window, the Mac.

### Left open from the server versions round

From `docs/talk-compat.md`, "Server versions" (2026-12-23, Nextcloud 34.0.7 with Talk 24.0.11).

- **Not checked on Nextcloud 34:** the HPB (`hpb_contract`, a call through Janus), screen sharing, breakout rooms in
  the window, Talk Desktop, the Flatpak.
- **CI on 34:** the contract job now runs on 34 too; untried on a GitHub runner until its first run.
- **An early Nextcloud 35** (35.0.0 with Talk 25.0.0) was not built: the changelog shows nothing Vox Nubis reads
  apart from the `unarchive` setting, whose absence the run on 34 covered. The lab's build would need Talk pinned.

### Polls, threads and breakout rooms on the core (GNOME)

Linux's polls, threads and breakout rooms run on the core's rules (`vox_core::polls`, `threads`, `breakout`), as the
Mac's do. On top of them (DESIGN.md, "Threads", "Polls", "Breakout rooms"): who voted, under each result once a
public poll has ended; Most Choices for a poll with several choices; Create Poll dim with the core's reason, and the
dialog staying open on a refusal; starting a thread on a page of the Threads dialog, from Add's Thread…, the
dialog's plus and Go To's New Thread… (a core command, which the Mac's Go To and Message menu run too).

- **Checked in the GNOME VM** (`ind-vox-gnome-6` against `ind-vox-nc-1`, with users made for the round; Orca 50.3
  heard through its debug log; the screenshots are kept outside the repo): a poll with four options and up to two
  choices, voted, a third choice refused ("Choose at most 2 options."), the vote changed (the server agreed), ended
  with who voted under each option and "3 people voted"; an anonymous single-choice poll with its results hidden
  until it ended, then counts without names; the Threads list, a thread opened and replied to, its count and place
  following; a thread renamed through the API followed within seconds, and renamed back; a thread started from the
  dialog's plus, Add's Thread… and Go To, the page giving way to the thread, the timeline at its foot and the list
  showing it; a thread's first message deleted (the thread stays, "Message deleted"); breakout rooms as a moderator
  in each mode (Automatic, Free, Manual with Who Goes Where), a room renamed and back, opened, a person moved to the
  other room and back with Apply Changes (the server agreed, and still after 40 s), Message All Rooms (in both rooms
  on the server), a room joined and left with Back to Main Room, closed, opened again, removed; as a participant, Go
  to Your Room, Choose a Room in Free mode, Ask for Help (the room's status 2 on the server, held after 40 s),
  Withdraw Request, Back to Main Room, the bar following the rooms made again in another mode and going when they
  closed, and no Breakout Rooms in the menu; what `Here` does not allow: a one-to-one's Add without Poll… and its
  menu without Breakout Rooms; a read-only conversation without the composer, calls, Breakout Rooms, the Threads
  dialog's plus, and Go To's New Poll… and New Thread…; the lobby with Go To's New Poll… and New Thread… dim with the
  lobby's words, and a toast when one is chosen. Orca said the New Poll dialog and the New Thread page as they
  opened ("New Poll, dialog, grouping, List with 1 item, Question, text"), "Most Choices, combo box, Up to 2",
  "Create Poll, button grayed", and in a breakout room "You asked a moderator for help" and "You are in a breakout
  room".
- **Fixed on the way, found on the VM:** a new poll or thread was not followed into view (the timeline goes to its
  foot); the Threads list did not follow a thread renamed or started while it was open (Talk's `thread_renamed`
  notice is a message of the thread, which the timeline folds away: the core's `ThreadList::apply_title` and
  `apply_message`); a dialog opened from a menu was not announced (`util::focus_once_shown`); the breakout dialog
  drew its page again every 10 seconds, losing where it was scrolled to, the focus and a choice being made; the
  bar's new line after Ask for Help or Withdraw Request was not said; a participant's bar offered a removed room
  ("Go to Your Room", then "This conversation is gone.") or "you stay in the main room" after the moderator made the
  rooms again, as an incremental list neither brings the main conversation again nor says that rooms went (the bar
  fetches the main conversation and asks for the whole list where it differs).
- **Not checked:** the Mac's side of Go To's New Thread… (`GoTo.swift`, `MenuCommands.swift` and the Message menu's
  item in `Commands.swift` were edited but not built: the Mac was not used in this round); a reply by someone else
  seen live in an open thread; Orca on a poll's results after Vote and End Poll (nothing is said as the dialog draws
  again, below); Danish on the VM; a participant's bar when rooms are first made in Free mode while the main
  conversation is open (nothing in the list changes until the whole list, every 5 minutes); light mode; touch.
- **Still open:** a moderator has no bar in the main conversation while its rooms are open (the dialog says it).
  The poll dialog's four items are built ("Linux follow-ups", below).
- **Decisions taken in the round, for the maintainer to confirm:** (1) New Thread on Linux is a page of the Threads
  dialog, opened from Add's Thread… (beside Poll…), the dialog's plus and Go To's New Thread…; the conversation menu
  keeps Threads alone (recommended: keep; it is one more click from there); (2) Go To's New Thread… is a core
  command for both apps, and the Mac's Message menu item takes its title and key from it (recommended: keep, and
  build and check it on the Mac); (3) Most Choices is a combo row under Allow Several Choices, "Any Number" or "Up to
  N" for the options filled (recommended: keep); (4) the new poll dialog stays open on a refusal, with the core's
  sentence in red (recommended: keep); (5) who voted is the names joined with commas under each result
  (recommended: keep); (6) a dialog opened from a menu takes its focus again a moment after it shows, so Orca says
  it (recommended: keep until GTK announces it itself); (7) the bar of a participant fetches the main conversation
  on each list while it has breakout rooms (one request per 30 seconds while it is open; recommended: keep).

### Linux follow-ups: the poll dialog, Forward to several, the background count (GNOME)

Built (`feat/linux-followups`; DESIGN.md, "Polls", "Forward Message", "Running in the background"):
- **The poll dialog** reads an open poll every 10 seconds while it shows (one timer, from shown to hidden) and
  changes the counts in place; End Poll… asks first (an alert, End Poll destructive, Cancel the default); a refused
  vote shows one line under the poll and is announced once; after Vote the focus stays on Vote (or the same option),
  after End Poll it goes to the poll's heading, as nothing else in an ended poll takes the focus.
- **Forward Message** picks several conversations (a search over check rows, the ticks kept while the search
  changes) with a note; the core's `forward::send_each` sends to each (the bridge uses it too, the Mac's behaviour
  unchanged) and one toast says the outcome, each failure in words (`forward::said_together`).
- **The top bar icon and the launcher's count** come from `vox_core::background`, as the Mac's menu bar item does: a
  breakout room's unread message counts in its main conversation, once; the menu gains "New Messages in N
  Conversations", opening the newest. The launcher's count is new (`com.canonical.Unity.LauncherEntry`, a broadcast
  signal, so no Flatpak permission). Linux's own copy of the rule is gone.
- **Checked in the GNOME VM** (`ind-vox-gnome-1` against `ind-vox-nc-1`, three users made for the round and deleted;
  Orca 50; shots in `Default/shots/linux-followups/`): another user's vote and its change appearing within 10 seconds
  and held after 40; End Poll… cancelled, then confirmed, by mouse and keyboard, Orca saying the alert; a vote the
  server refused said once by Orca, after the heading; the focus on Vote after Change Vote; a message forwarded to
  three conversations with a note, the toast, and each conversation showing the note then the message (also read
  through the API); the tray menu and Dash to Dock's badge at 1 for a breakout room's mention, still 1 with a mention
  in its main conversation too, the menu item opening the main conversation, and both gone once the room was read
  (the launcher signal seen with `dbus-monitor`).
- **Not checked:** the Mac (the core's background rule changed: a breakout room counts in its main conversation
  and the menu opens that; the bridge's forward calls `send_each`; neither built on the Mac); the launcher's
  count in the Flatpak, on Ubuntu's dock and in Plasma's task manager; a choice refused by the app itself (too many
  options) said once; the same refusal twice in a row; Danish on the VM; light mode.
- **Seen, not followed up:** with the launcher's count at 0, Dash to
  Dock shows how many of the app's notifications GNOME keeps (its own rule), so a stale "Vox Nubis is still running"
  notification shows as a count.
- **Decisions taken in the round, for the maintainer to confirm:** (1) a breakout room counts in its main
  conversation, once, and New Messages opens the main conversation (recommended: keep; the room is reached from the
  main conversation's bar); (2) the launcher's count was built here, as the brief's "launcher's counts" asked for one
  (recommended: keep); (3) the top bar icon's tooltip says "New Messages in N Conversations" in place of "Unread
  messages" (recommended: keep, one sentence for both); (4) after End Poll the focus goes to the poll's heading, a
  group named by the question (recommended: keep); (5) the toast joins the outcome and each failure, "Forwarded to 2
  conversations. Cannot forward to …" (recommended: keep); (6) Forward's button says "Forward to N" for more than
  one, the note is a "Note (Optional)" row under the list, and Enter in the search ticks the first row (recommended:
  keep); (7) `send_each` moved into the core so both apps send alike (recommended: keep).

### The second Linux sweep (GNOME)

Built (`fix/linux-sweep-2`; DESIGN.md, "Breakout rooms"; `docs/palette.md`, "Message mode"):
- **The old notification at start and after reconnecting** (the Linux UX pass: "Long history", the 49th of 60, then
  the 48th): reading a conversation dismisses its notifications on the server, as does another device, and the
  server lists only its newest 25, so the next older one comes up from below the full list. The pass's build alerted
  it as new; the core's `Inbox` alerts only an id above the newest seen (since the Mac round's notifications
  commit). A test holds the case (`older_ones_brought_up_from_below_a_full_list_do_not_alert`); the rule is unchanged.
- **A breakout room's unread messages in its main conversation's row:** the core's `sidebar::row_unread`, with
  `row_token` shared with `background`, so the row, the top bar icon and the launcher's count agree. Linux's rows,
  Go To's conversation rows (and what they say) and the bridge's rows (the Mac's) take it.
- **Go To's Search Messages** switches Go To to message mode in place, with an empty entry. Go To vanished before:
  with animations on, the closing dialog still counted as showing and the reopen was lost. Every close goes through
  one `close()` (a closing flag, then `force_close`), and a `show()` asked while it closes opens it once it has
  closed.
- **Go To's Add People…** opens the details panel on the Add People page (it stopped at Participants).
- **Escape closes New Conversation** and the dialogs that hold the people picker: their search field took the key.
- **`lab/gnome-vm/deploy.sh`** lays `/opt/vox-nubis` out as the tarball does, so the top bar icon's unread, call and
  ringing drawings are found.
- **Checked in the GNOME VM** (`ind-vox-gnome-6`, Fedora 44 with the AppIndicator extension added, against
  `ind-vox-nc-1`; four users made for the round and deleted; Orca 50.3; shots in `Default/shots/linux-sweep-2/`): no
  old notification at start nor after the network came back, with the server's list full and the open
  conversation's notification dismissed (only its withdrawal on the bus); a burst of 30 messages with a mention
  waiting: 25 alerts, one each, nothing withdrawn, and nothing alerted again when the server's list shrank to older
  ones; a new message after it alerted; a call hung up and started again 1.5 s later while it rang: the first a
  missed call, the second ringing afresh past the first's 45 seconds; a breakout room's mention as 1 with the
  mention accent on its main conversation's row, the tray's "New Messages in 7 Conversations" agreeing, gone once
  the room was opened from the bar and still gone 40 s later, then a plain message there as a grey 1; Orca saying
  "Breakout test, 09:09: Ben Holm added Cleo Dahl. 1 unread message."; the tray's unread, ringing and in-call
  drawings; every Go To command chosen from Go To, compared with its menu item or key.
- **Not checked:** the Mac (the bridge's rows take `row_unread`: build it); Camera Off (the VM has no camera) and
  Open in Browser (no browser); Danish on the VM.
- **Seen, not fixed:**
  - A burst larger than the server's list (25) between two refreshes alerts the newest 25; the rest never reach the
    app. A summary ("and 5 more") would need the server's count.
  - After Search Messages is chosen in Go To, Orca 50.3 says "Search messages, Type two letters to search", then
    "Search messages Go to a conversation, person, command or setting": the main list's placeholder, which it had
    cached. AT-SPI gives the new one ("Search messages"); setting it by hand as well changed nothing, so it was left
    out. Ctrl+Shift+K into message mode is said without it.
- **Decisions taken in the round, for the maintainer to confirm:** (1) a room counts in its main conversation's row
  only where its unread messages alert, as the top bar icon counts (recommended: keep); (2) Search Messages from Go To
  starts empty, as the text typed was the command's name (recommended: keep); (3) Add People… from Go To opens the
  add page, as its name says (recommended: keep); (4) Escape in a dialog's search field closes the dialog at once,
  text or not (recommended: keep; clearing the text first is the other choice); (5) the deploy script mirrors the
  tarball, with a link where the program was (recommended: keep).

### The third Linux sweep (GNOME)

Built (`fix/linux-sweep-3`; ARCHITECTURE.md, "Client Push"; SPEC.md, "Updates"; DESIGN.md, "Go To", "Ringing",
"Breakout rooms", "The people picker"):
- **Late messages and rings, found:** the lab's Nextcloud names its push server `ws://127.0.0.1:8282/ws` (set up for
  this host's tunnel) and makes `pre_auth` from the request's host, so an app in a VM signed in at
  `http://ind-vox-nc-1.incus:8280` was told to dial its own loopback. Its WebSocket failed, and the app fetched
  notifications and the list every 30 seconds: a message outside the open conversation, or a ring, came 0 to 30
  seconds late (16 and 26 s were seen). The open conversation's long poll was never late (about 1 s). The app also
  asked for `pre_auth` again and again, 5 times in 32 s after the network came back.
- **Ours, fixed in the core** (so the Mac has it once built): a loopback WebSocket named by a server that is not on
  one is not tried, and the log says why once (`PushEndpoints::refusal`); when the network comes back, requests go
  out on new connections with the cookies kept (`Client::reconnect`: a kept-open connection from before could hang a
  request for its whole deadline, 25 s, seen in the VM with a build in between), and the open conversation's wait asks
  again at once (`driver::NetworkWatch`); while offline that wait retries every 30 s rather than every 3.
- **The lab's, recorded** (`lab/nextcloud-server/docker-compose.push.yml`, the lab server skill's Traps):
  `lab/gnome-vm/exp/forward.sh start` (socat, 8280 and 8282 to the instance) and signing in at
  `http://127.0.0.1:8280` give a VM Client Push without changing the server. The server is unchanged; the change
  that would make the instance's name work is in "Left open" below.
- **Timeline, seconds from the send** (Cat's message or call to Ann, two trials each, the app in `ind-vox-gnome-6`,
  internal signaling, Talk 25.0.10; the POST was answered at 0.15 to 0.34; before: the old build signed in by name,
  polling; after: this build through the forward, Client Push; web: Talk's web client in the lab browser peer):

  | Step | Before | After | Web |
  |---|---|---|---|
  | One-to-one, not open: push event | none | 0.76, 0.62 | |
  | One-to-one, not open: fetched | 4.54, 16.42 | 0.80, 0.65 | |
  | One-to-one, not open: on screen | 4.84, 16.61 | 0.89, 0.97 | 1.04, 0.82 |
  | Group, not open: on screen | 3.44, 28.65 | 0.85, 1.04 | 0.84, 0.96 |
  | Open conversation: on screen | 1.36, 0.82 | 1.24, 0.72 | 0.79, 0.27 |
  | Call: push event | none | 0.77, 0.79 | |
  | Call: notifications fetched | 26.16, 2.24 | 0.80, 0.83 | |
  | Call: ring dialog on screen | 26.37, 2.27 | 1.17, 1.12 | 0.89 |
  | Call stopped: dialog gone | 1.21, 11.9 | 10.7, 10.6 | |
  | Message sent while offline, network back after 27 s: on screen | 0.45 | 0.27 | |

  The old build's 0.45 after the network came back was its 3 s retry happening to fire; the build in between, with
  the wait but without new connections, hung about 25 s.
- **Ctrl+K in the call window** opens Go To over it; the call's commands (Mute, Camera, Raise Hand, Share Screen,
  the layouts, Leave and End Call, Show Call) leave the call in front, and a place picked opens in the main window,
  brought forward. The call window's one-key shortcuts leave a focused text field's letters alone.
- **Escape in the Add People search** goes back to Participants; in any people picker on a page pushed onto a
  navigation view (New Conversation's Join Open Conversation too) it goes back, and elsewhere it closes the dialog.
- **A ring while one types** (the focus in a text field, a key pressed or the text changed in the last 3 s) rings
  with the notification, which takes no focus, and the dialog comes once the typing pauses. Letters typed on GNOME's
  Wayland come through the input method as text, not keys, so the field's changes count.
- **A breakout room open** selects its main conversation's row (`sidebar::row_token`), also after the list refreshes.
- **Checked in the GNOME VM** (`ind-vox-gnome-6` against `ind-vox-nc-1`; three users made and deleted; Orca 50.3
  through its debug log with a silent speech module; shots in `Default/shots/linux-sweep-3/`): the timeline above; the
  log line for the loopback push signed in by name, and none at 127.0.0.1; "cat sw" typed in Go To while Cat's call
  came: the banner only, Return opened Cat Sweep, the dialog 3 s later with Decline focused, gone 1 s after Cat
  stopped and still gone 40 s later (Orca: "notification, Vox Nubis Just now Cat Sweep is calling", then "Incoming
  Call, dialog, Decline, button."); Escape in Add People with text and empty (Orca: "Participants, grouping, Add
  People, button."), and Escape still closing New Conversation; Ctrl+K in the call window (Orca: "Go To, dialog"),
  "mute" typed without muting, Mute chosen with the call kept in front, Ben Sweep chosen with the main window brought
  forward, Show Call back, a plain M unmuting; Room 1 joined from Breakout Rooms with Sweep group's row selected, and
  still after a list refresh 40 s later, then Back to Main Room.
- **Not checked:** the Mac (build it: the core's push refusal, reconnect and wait reach it through the bridge; its
  `NetworkWatch.swift` already feeds `networkChanged`; its sidebar's selection in a breakout room); the HPB (port
  8290); this build signed in by name in the VM timed (it polls as the old one did, without the repeated
  `pre_auth`); the hung request on a dead connection seen only with the build in between, not made to happen on
  purpose since; Danish on the VM.
- **Seen, not fixed:**
  - A ring stopping 10 to 11 s after the caller hangs up, and Go To's pick read with the sidebar's list by Orca:
    fixed in the fourth Linux sweep (below).
  - With the call stopped and the window not typed in, a GNOME banner ("Missed call from Cat Sweep") stays up for
    over 40 s in the VM: the shell keeps banners while the session is idle.
- **The lab, done** (the maintainer agreed; 1702e80): `ind-vox-nc-1.incus` is 127.0.0.1 in this host's `/etc/hosts`,
  and the server's push endpoint is `http://ind-vox-nc-1.incus:8282`, so a VM signed in by the instance's name has
  Client Push, as this host does, without the forward.
- **Decisions taken in the round, for the maintainer to confirm:** (1) Go To over the call window, the call's
  commands keeping the call in front and everything else bringing the main window forward (recommended: keep); (2) a
  ring while typing waits for a 3 s pause, the notification ringing meanwhile (recommended: keep; a shorter pause is
  the other choice); (3) Escape in a people picker on a pushed page goes back rather than closing, which changes New
  Conversation's Join Open Conversation page as well as Add People (recommended: keep, as Escape does elsewhere on
  such pages); (4) a loopback push server not tried from another machine (recommended: keep); (5) new connections
  when the network comes back, and a 30 s retry of the open conversation's wait while offline (recommended: keep);
  (6) the lab served by the VM's forward, not by a server change (decided since: the server change, 1702e80).

### The fourth Linux sweep (GNOME)

Built (`fix/linux-sweep-4`; SPEC.md, "Calls" and "The composer"; ARCHITECTURE.md, "Client Push"; DESIGN.md,
"Polls" and "The timeline"; `docs/palette.md`, "Orca"):
- **A ring stops as the call ends** (the core, so the Mac has it once built): Talk 25 sends no Client Push event when
  a call ends or is answered elsewhere, but writes `call_left`, `call_missed`, `call_ended` or `call_joined` into the
  chat at once. While a call rings, the core waits on the conversation's chat (`driver::follow_ring_chat`, a 30 s
  long poll) and asks `notification-state` at once on a call's message; the 5 s check stays as the fallback.
- **Go To's pick under Orca:** the open conversation's row selected while the focus is elsewhere is not told to
  screen readers as the list's selection (told only on the row with the focus), so Orca says the conversation and
  the composer, not "Conversations, grouping, List with 8 items" and the row. A step down the sidebar reads the row
  stepped to only, not the open conversation's row after it (the selection put back there is not told either).
- **The poll window under Orca:** it shows once the poll is read (1 s at most), with the dialog's own focus on the
  first option, so Orca says the dialog, the question, the byline and the anonymous note once each, then the option;
  the heading is not a group named by the question (Orca left the question out). An ended poll focuses the question
  (a label made selectable then, its selection let go), said once after the byline and the results.
- **An open list of scheduled messages** is read again every 60 s while it shows (decided, reversible; the core's
  `send_later::SCHEDULED_READ_EVERY`), drawn again only when what it shows changed (`ScheduledShown`), the focus kept
  on the same message; a failed reading keeps the list.
- **"Message deleted"** keeps its bubble, its side and its time.
- **"Scheduled for today at 15:00"** and **"Scheduled for tomorrow at 09:00"**, else the date and time, in the core
  (`send_later::scheduled_for`, Danish too), for Send Later's toasts and Save in Scheduled Messages; the bridge's
  `scheduled_notice` has them for the Mac.
- **Timeline, seconds** (Cat to Ann, the app in `ind-vox-gnome-6` signed in by the instance's name with Client Push,
  internal signaling, Talk 25.0.10; before: `develop`; after: this branch):

  | Step | Before | After |
  |---|---|---|
  | One-to-one message, not open: notification shown | 0.63, 0.65 | 0.80, 2.59 (that POST took 2.01) |
  | Call: ring notification shown | 0.65 | 0.67, 0.66 |
  | Call: ring dialog shown | | 0.68, 0.69 |
  | Caller hung up: ring gone | 2.59, 4.01, 3.59 | 0.62, 0.21 |
  | Answered on another device: ring gone after the join's answer | up to 5 | 0.06 |

- **Checked in the GNOME VM** (`ind-vox-gnome-6` against `ind-vox-nc-1`; three users made and deleted; Orca 50.3
  through its debug log; Talk's web client in Firefox; shots in `Default/shots/linux-sweep-4/`): the timeline above;
  "cat" typed in Go To while Cat's call came, Return within the typing pause (Orca: "Cat Four Busy · In a call Call
  in progress · 1 person Message Cat Four, grouping, Message Cat Four, text."; on `develop` it went on with
  "Conversations, grouping, List with 8 items, Cat Four, 12:50: Incoming call..."); Alt+1 and two steps down (Orca:
  "Four team ... not selected", then "Ben Four ... not selected", the open conversation's row not read again); the
  open anonymous poll (Orca: "Poll, dialog, Which day suits the team best? By Ben Four · Pick one Anonymous: the
  results show when the poll ends, without who voted. Monday"; before: the byline and the note twice, no question),
  the ended one (Orca: "Poll, dialog, By Ben Four · Closed 0 votes · 0% ... 0 people voted, Where should the team
  lunch be?"), and Escape back to the poll's row; a message scheduled in the web client appearing in Vox's open list
  within the minute, then its edit, then its cancellation (the list empty again); "Scheduled for today at 15:03" and
  "Scheduled for tomorrow at 09:00", both in the list, both cancelled (the server's list empty after 40 s); one's own
  and Ben's deleted message in their bubbles, still so 40 s later.
- **Not checked:** the Mac (build it: the core's ring change, `send_later`'s new words and timer, the bridge's
  `scheduled_notice`); the Mac's Swift does not use `scheduled_notice` yet (its notice still says the date); Danish
  on the VM; the Up step in the sidebar under Orca; the ring's end with the HPB.
- **The lab's, recorded** (lab-desktop-vm's Traps): Orca's debug log is written through a buffer it never flushes,
  which looked like Orca stopping after a few events (parity's accessibility note said so); `orca --replace` kills
  the old Orca with SIGKILL, and the shell crashed once with it.

### The fifth Linux sweep (GNOME)

Built (`fix/linux-sweep-5`; DESIGN.md, "The timeline"):
- **The jump button has its lane in a narrow window:** others' bubbles end as far from the column's end as one's own
  (the inset and the avatar's column), so a full-width bubble from someone else keeps its time clear of the button.
- **The top bar menu raises the window it shows** (Show Call, Open Vox Nubis, New Messages, Preferences…): the item
  takes the activation token GNOME's AppIndicator extension sends before each click (`ProvideXdgActivationToken`,
  kept 5 s, used once), and GTK raises the window with it rather than GNOME saying "'Call: …' is ready". Not
  checked: KDE Plasma's tray (it sends a token before `Activate`; whether before a menu item's click is unknown), an
  older AppIndicator extension without the method (the menu then works as before, the window not raised), the
  Flatpak. Answer takes the token too (the sixth Linux sweep).
- **Back to Full View fits its monitor:** the size it returns to is at most the monitor's less 64 pixels each way
  (`SCREEN_ROOM`, room for GNOME's top bar or Ubuntu's dock; GDK has no work area on Wayland), so a size from a larger
  monitor stays within this one's edges. Not checked: two monitors (the case the clamp is for; the VM has
  one, where GNOME already keeps a window within the work area), KDE Plasma, a compact window dragged partly off
  screen (GNOME then keeps only part of the full one on screen).
- **A "raised a hand" toast goes once the hand is down** (the core's `HandToast::all_lowered`, for the Mac's hand
  toast when it is built; parity, "Raised hands numbered, hand toast"): one waiting behind another toast ("You are
  muted") is dropped, and one showing goes. Not checked: a showing toast taken away by a hand lowered within its four
  seconds (the browser peer's Lower takes longer than that).
- **A message's notification opens at the message,** as the Mac's does: its target is `app.open-message` with the
  conversation and the message (the core's `Posted::message_id`), and the timeline goes to it as Go To's message
  hits do; one without a message opens the conversation. Not checked: a message older than those the window can
  load (Go To opens the browser there; a notification has no link, so it opens the conversation), the main window
  closed into the background, KDE Plasma, the Flatpak.
- **Closing the details panel gives the focus back to its button** (the December UX review's item, picked for this
  sweep): closed while the focus was in it (Escape over the conversation, or the window narrowing), the focus goes to
  the details button; closed for a message it went to, the message keeps it. Not checked: Orca's words after the
  close, the window narrowing with the focus in the panel.

### The sixth Linux sweep (GNOME)

Built (`fix/linux-sweep-6`; `docs/parity.md`'s Linux gaps):
- **Mark as Read on a message's notification,** as the Mac's (DESIGN.md, "A message's notification"): the button
  activates `app.mark-read` with the conversation's token, which reads it up to its last message as the row's Mark as
  Read does, the window left as it is; its notifications go with it. Reply stays out: the portal takes buttons only,
  and whether its newer button purposes or Plasma's own field could take text is unclear. Not checked: KDE Plasma, the
  Flatpak, the app started by the button while not running (it then signs in and marks nothing), a notification about
  a message newer than the list's last (read up to the list's last only, until the list catches up).
- **The open conversation at the next launch** (SPEC.md, "The window"), as the Mac's main window: the token is kept
  in the settings file (the core's `Settings::open_conversation`, so the Mac could keep it there too; it keeps its
  own in its defaults), also while the window is closed into the background, and forgotten when the conversation
  closes for good (left, deleted, gone from the list) and at sign-out. It opens once the first list from the server
  has it, at its reading place; started at login, with the window; a conversation opened before that list (a
  notification's) wins. Not checked: that last race (a notification clicked before the list), KDE Plasma, the
  Flatpak, the Mac (a build for the core's new key, which it does not read).
- **Answer in the top bar menu takes the click's activation token** (DESIGN.md, "Running in the background"): with
  the main window shown behind another app's, Answer raised nothing and GNOME said "'Vox Nubis' is ready" (the call's
  window, new, took the focus by itself); the token now raises the main window, and the call's window opens over it
  with the focus. With the main window closed the call's window takes it. Not checked: KDE Plasma's tray, the
  Flatpak.
- **The lab's `browser-peer.sh users`** merges `.env.peers.local` rather than writing it anew, refuses a first number
  above the last, asks the server whether each user exists and whether it takes the kept app password (rather than
  trust `state.env`), takes users by name for an agent's own (`users ls6-ann`), and `drop` deletes users with their
  lines (`lab-nextcloud-server` skill, "Many peers"). Not checked: `--hpb` (the same script, another instance).
- **The controls hide over video** (DESIGN.md, "The call window"), as designed for the Mac's call window: the stage
  reaches under the bar while video shows, and the bar goes three seconds after the pointer last moved; it stays with
  a menu open, the keyboard in it, or GNOME's screen reader on, and lifts the toasts and the corner tile while it
  shows. The rule is the core's (`call_basics::controls_hide`), for the Mac's step 12. Not checked: the slide itself
  (the lab VM runs with animations off, so only the reduced-motion case was seen), Orca started by hand rather than
  by GNOME's switch (not seen as a screen reader), the Flatpak (whether its sandbox reaches `org.a11y.Bus`; without
  it the controls hide), KDE Plasma, a shared screen and live transcription's line over video. A tile's name at the
  foot, covered while the bar showed, is lifted since the seventh Linux sweep, and the bar is a floating pill since.

### The seventh Linux sweep (GNOME)

Built (`feat/linux-sweep-7`):
- **GNOME Shell's search provider** (`docs/parity.md`'s Linux gap; DESIGN.md, "The desktop's search"): conversations and
  people from Go To's places and ranking (`vox_core::palette::system`), five at most, the last message's preview as
  the dim line (none for a sensitive conversation), a click opening the conversation, the app's icon opening Go To
  with the words; the app started by the bus for a search, hidden, and quitting after three quiet minutes with Run in
  Background off. Left open from it:
  - **A shown window behind another app's is not raised** by a click on a result: the Shell passes no activation
    token (`ActivateResult` has none), and GNOME says "'Vox Nubis' is ready". Recommend: keep, and ask GNOME for a
    token in the interface; unmapping and mapping the window again would raise it but lose its place on screen.
  - **The Homebrew casks cannot install it:** GNOME reads providers from the system's data folders only, and the
    casks install into `~/.local/share`. The tarball carries the files for an install under `/usr/local`, and the
    Flatpak exports them. Recommend: say so in README's install section once a user asks; nothing to build.
  - **A group's picture** shows only where the app has fetched it (a conversation with a picture of its own, or a
    one-to-one); a group without one shows the app's icon rather than its initials.
  - Not checked: the Flatpak (its exported files and the `flatpak run` the export writes), Ubuntu's and Arch's
    sessions, the app started by a search while signed out (it should find nothing at once), and Danish (no new text).
- **KRunner's runner** (`org.kde.krunner1`), the same answers (DESIGN.md, "The desktop's search"), declared in
  `krunner/dbusplugins` by the tarball and the Flatpak. Left open from it:
  - **Not seen in Plasma:** called with `gdbus` on the GNOME VM (Match from a stopped app started it and answered;
    Run opened the conversation from the background), not in KRunner itself. Recommend: a look on Plasma's lab VM
    (`lab-kde-vm`): the rows, Enter, and the app started by KRunner.
  - **The casks could install it** (KRunner reads `~/.local/share/krunner/dbusplugins`, and the bus
    `~/.local/share/dbus-1/services`), with the service's `Exec` written as the desktop entry's is. Recommend: add both
    artifacts to the tap's casks at the next release (the tap is outside this repository).
  - **Its Comment goes through `po/i18n.py desktop`** in the tarball and the Flatpak, as the launcher entry's does,
    with a comment for translators of its own; Danish has it. Not checked: Plasma's search settings showing it.
- **A tile's name lifts above the controls** while they show over video (DESIGN.md, "The call window"): each tile's
  name, one's own too when it is not the corner tile, rises just above the bar where the bar would cover it, and goes
  back to the tile's foot when the bar hides. Checked in the GNOME VM with a browser peer's camera: the name above the
  bar, at the foot once the bar went, the same 40 seconds on. Not checked: the grid's pages (the bar sits under the
  stage there) and a shared screen.
- **The controls over video float in a dark pill** (DESIGN.md, "The call window"; `docs/parity.md`, Calls, note 15),
  GNOME's on-screen display (`.osd`) in both styles in place of sweep 6's pale strip: centred over the stage's foot,
  no fade across the window, Leave still red, its lines (live transcription's, the status line, what is shared) small
  pills of their own. Hiding is sweep 6's, plus the pointer resting on the pill holding it up
  (`call_basics::ControlsHeld::pointer_on`, a core change); it fades rather than slides. The toasts, the corner tile and
  the names lift only where the pill would cover them, a name never out of its tile. Checked in the GNOME VM with a
  browser peer's camera: light, dark and high contrast, hidden, the pointer resting on it for 40 seconds, the video
  going (the controls back under the stage) and coming back. Left open from it:
  - **Built: while the strip is under the stage** (a tile clicked onto the stage, or a shared screen with the strip
    below), the controls sit under the stage, as with the grid's pages (`call_basics::controls_float`, for the Mac's
    call window too).
  - Not checked: a line in the pill (live transcription, a status line, what is shared; the lab had none to show),
    the fade itself (the VM runs with animations off), KDE Plasma's Breeze, and the Flatpak.
- **The status message without an emoji sends none**, as the Mac's does (DESIGN.md, "The sidebar's foot";
  `docs/parity.md`, Accounts, note 2): the emoji button shows a face until one is chosen, and No Emoji beside it takes a
  chosen one away; Linux sent 💬 before. Also fixed: a suggestion picked over a message already typed went as one's own
  message, as replacing the text emptied it on the way and forgot the pick. Checked in the GNOME VM against the server
  (`user_status` read back): a message with no emoji (no icon), an emoji chosen (sent), No Emoji (no icon), In a
  meeting picked over a message (sent as the server's own, `messageIsPredefined`), still so after 40 s, then Clear
  Message. Not checked: the emoji drawn in colour (the VM has no colour emoji font) and Orca on the dialog.

### The eighth Linux sweep (GNOME)

Built (`fix/linux-sweep-8`), each checked in the GNOME VM against the lab with a browser peer, light and dark:
- **The Chat button's unread count is the list's accent capsule** (DESIGN.md, "The call window"): it read grey over
  the floating controls, as `.osd` turns `--accent-bg-color` into a translucent white inside the pill. It takes
  libadwaita's named accent colours (`@accent_bg_color`), which follow the system's accent and which `.osd` leaves
  alone. Checked: 4 and 2 unread over a camera's video, the panel opened (gone), 40 s on.
- **Beside a strip at the side, the floating controls and the toasts are centred on the stage alone** (DESIGN.md,
  "The call window"; `docs/parity.md`, Calls, note 15), rather than kept under the stage as with the strip below: the
  pill stays over the picture it belongs to, hides over a shared screen, where room counts most, and never covers the
  strip. Where the pill would not fit beside the strip it is centred on both together. Checked with a shared screen:
  At the Side in a 900-wide window and maximized (Automatic), a raised hand's toast, hidden and back 40 s on, then
  Below (under the stage). Not checked: a window just wide enough for the strip at the side (the fallback), right to
  left.
- **"You left the call" shows once after SIGTERM** (ARCHITECTURE.md, "The call controls follow this client's own
  call"): a leave sent beside the call's own raced it, and Talk posts the line for every leave that finds the session
  still in the call. One leave goes, the call's (`Call::leave_answered`), its answer confirming it
  (`AccountDriver::leave_through_call`), on Quit too; the bridge does the same, so **the Mac needs a build**. Checked:
  SIGTERM in a call three times and a Leave once, one line each, where the build before showed two at one SIGTERM.
  Not checked: the Mac, the HPB (its goodbye tells Talk too, after the leave).
- **A voice message's player drags as its file** (DESIGN.md, "Drag and drop"): a drag that started on it went as the
  message, its file name quoted as text. Forward… and a drag of the player onto a row, for a voice message another
  user sent through Talk's attachments (read only), say "voice.mp3 was not shared: its owner does not let it be
  shared." and send nothing; Forward… of one with a caption sends the caption and says the file was not shared.
  Left open from it, and built in the core sweep ("The core sweep (both apps)", M3): a drag elsewhere on a bubble
  that is only a file forwarded its name as quoted text.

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

### Thread rename and Reply Privately (GNOME)

**Built** (`feat/thread-rename-reply-privately`; checked in `ind-vox-gnome-6` against the lab server, Talk 25, with
Talk's web client in Firefox beside the app; Orca 50.3 heard through its debug log, with no speech server):
- **Renaming a thread** (`PUT .../chat/{token}/threads/{id}`, the `threads` capability): Rename Thread… in a thread's
  row menu in the Threads dialog and in its page's header bar, for the author of its first message or an owner or
  moderator, where they may write and not in a Matrix room (`Here::rename_thread`). The dialog dims Rename until the
  title is new and not empty (`threads::new_title`). Checked: renamed from the row, the web client showed it after the
  server's echo; renamed in the web client (Edit thread details), Vox's open list followed within 2 s; both renamed
  back, from the page's header by keyboard, and rechecked after 40 s on both sides. Ben's thread showed no menu to
  Ann on its row or its page. Found and fixed in the VM: the focus fell to the list's first row after a rename (it
  stays on the renamed row's menu button), and Orca was not told of the dialog until Tab (the field takes the focus
  again once the dialog shows). Orca said "Actions for “Budget”, toggle button not pressed. Thread Actions. opens
  popup", "menu, Rename Thread…", then "Rename Thread. Title, text, Budget, selected", and after the rename
  "Actions for “Budget Q1”".
- **Reply Privately** (the `private-reply` capability, Talk 24 and 25): in a message's menu and in Go To's actions on
  a message found, on another user's message in a group or public conversation, not for a guest account, not in a
  classified conversation (`Here::reply_privately_to`, `MessageActions::reply_privately`). It opens the one-to-one with
  the author (made if there is none), starts a reply bar ("Replying privately to Ben Reply: ...") and sends with
  `replyToToken`; the quote names the group ("Ben Reply in Budget team") and opens it at the message when clicked.
  Checked: sent from Vox, seen by Ben in the web client with the group's name on the quote, his answer seen in Vox;
  the action absent on Ann's own message and in the one-to-one; from Go To (Tab on the message found) and cancelled.
  Orca said "Reply Privately." in the menu, and in Go To "Actions for Ben Reply: Ann, could you send me the draft
  privately?, 2 actions, Show in Conversation", then "Reply Privately". Found and fixed in the VM: Go To's heading
  avatar took its initials from the whole line ("BP"); it is the author's.
- Contract tests against the lab: `a_private_reply_quotes_the_group_message_in_the_one_to_one` and
  `threads_are_started_followed_and_renamed`.

**Not done or not verified:**
- **Send Later** of a private reply schedules its text without the quote: Talk's schedule endpoint takes no
  `replyToToken` (Talk 25's `ChatController::scheduleMessage`). Not tried in the VM.
- **A file sent as a private reply** (`talkMetaData` with `replyToToken`): unit tested, not tried in the VM.
- **Federated conversations:** not told apart from local ones for either action. Not tried.
- **Without the capability** (servers before Talk 24): the action is not offered; Talk's web client opens the
  one-to-one there instead. Not supported servers anyway.
- **Talk Desktop** was not used in this round (the web client was); its rename and its private quote were not
  checked against Vox.
- **The one-to-one made by Reply Privately:** Ann and Ben's existed already, so making a new one from the action was
  not seen in the VM (the same call as New Conversation's, `people::start`).
- **A rename refused by the server** (403, 406): shown as a toast with the core's words; not tried in the VM.

### Proposed from the feature parity list (GNOME)

What the Mac has or plans and Linux has not, nothing planning it (`docs/parity.md`, "The gaps"), **for the maintainer
to decide**:
- **Whether a reply field is possible on a message's notification** (the notification portal's newer button
  purposes, Plasma's own), unclear; Mark as Read is built (the sixth Linux sweep).
- **Conversation windows** stay the Mac's: proposed as a difference on purpose, GNOME's chat apps keeping one window.

**Built** (`feat/linux-parity-small`; checked in the GNOME VM against the lab server, in English and Danish): the
composer's emphasis keys, Ctrl+B, Ctrl+I and Ctrl+Shift+X (`vox_core::composer::Emphasis`; listed in the shortcuts
dialog, kept out of Go To as the composer's own); the crossed-out bell after a row's name while its notifications are
off, with "Notifications off" for the screen reader, following a change in the app at once and one on the server with
the list's refresh (`vox_core::conversations::notifications_off`); and Send Later's Custom Time…, a dialog with
`time_picker` starting at tomorrow 9:00 whose Schedule refuses a time already gone (`vox_core::send_later`, which
Scheduled Messages' Save uses too). Left open from it:
- **Checked on KDE Plasma** (`feat/linux-plasma`, the release build in `ind-vox-kde-2`, Kinoite 45 with Plasma 6.8.4,
  against the lab): the bell is Breeze's crossed-out bell, small and dim after the name (GTK takes Breeze's
  `notifications-disabled-symbolic`; the app carries no copy), the row's accessible name ends "Notifications off"
  (read through AT-SPI), and it goes within 40 s of the level set back on the server; Ctrl+B, Ctrl+I and
  Ctrl+Shift+X wrap the selection; Custom Time… opens at tomorrow with a 12-hour picker, refuses a past day with
  "Choose a time still to come", and the message scheduled says "Scheduled for 25 December 2026, 9:00 AM", the
  server's `sendAt` the same.
- **Fixed on Linux, not yet released:** Send Later's "Send Tomorrow at 9:00" and Remind Me's "Tomorrow at 9:00" were
  fixed words, so a 12-hour desktop read "9:00" beside Custom Time…'s "9:00 AM"; both take the desktop's clock
  (`util::clock`). Seen on Plasma: "Send Tomorrow at 9:00 AM" and "Tomorrow at 9:00 AM". The Mac's menus take the
  same words through the core with the Mac's clock (M3 step 9), checked by `mac/check.py`, not on screen. Not
  checked: the Danish words on screen ("Send i morgen kl. {time}", "I morgen kl. {time}").
- **Not checked:** the bell in the Flatpak; the emphasis keys on a non-Latin keyboard layout (GTK's shortcut matching
  should find them by key position); Orca reading the bell (the accessible label was read through AT-SPI, not heard,
  on GNOME and on Plasma).
- **The emphasis keys only wrap,** as the Mac's Format menu does: pressing Ctrl+B again on a bold selection adds a
  second pair rather than taking the marks off. Toggling (unwrap when the marks sit just outside the selection) is a
  small change for both apps, for the maintainer to decide.
- **The Mac's Send Later sheet** could take `vox_core::send_later` through the bridge (it has its own Swift today).
- **Fixed, not yet released:** cancelling the last message in Scheduled Messages left an empty list's outline until
  the dialog was opened again; the list is loaded again after a cancel, so it says "Nothing scheduled". Seen in the
  lab (`feat/linux-plasma`): in the GNOME VM two scheduled, one cancelled, then the last, "Nothing scheduled" at once
  and after 40 s with the server listing none; one scheduled again and cancelled, "Nothing scheduled" again. On
  Plasma, cancelling the only one, after the editor's spell check (below), left "Nothing scheduled" too.

**Built** (`feat/linux-spell-orca`; checked in the GNOME VM against the lab server, in English and Danish, Orca 50.3
heard through its debug log): spell checking in the composer with libspelling, loaded at run time (ARCHITECTURE.md,
"Spell checking"), with corrections, Add to Dictionary, Ignore, Check Spelling and Languages in the composer's menu,
the language chosen there kept, Check Spelling in Preferences, and mentions, shortcodes, links, mail addresses and
code spans left unchecked (`vox_core::composer::unchecked_spans`); and new messages said to Orca as they arrive in the
open conversation while the window is active, a burst said once (`vox_core::arrivals`). Orca said "Anna Holm: Har du
proevet den nye stavekontrol i beskedfeltet endnu", "3 new messages from Anna Holm and Bo Berg", a long message cut
at a word with "…", and in Danish "2 nye beskeder fra Anna Holm og Bo Berg"; nothing for one's own message, an edit,
a reaction, opening a conversation with unread messages (rechecked after 40 s), or a message while the overview had
the focus. The Flatpak, built with `build.sh` and installed in the VM with GNOME's runtime 51, checks English and
Danish (the Danish dictionary from `org.gnome.Platform.Locale`, which a user installation there has for every
language), keeps the language chosen, writes Add to Dictionary in `~/.var/app/dev.hviid.VoxNubis/config/enchant`, and
its announcements reach Orca; `ci/release.sh layout` with that bundle agrees with the tarball. Left open from it:
- **Checked on KDE Plasma** (`feat/linux-plasma`, `ind-vox-kde-2`): the composer and the Scheduled Messages editor
  underline a misspelt word, and the menu offers corrections, Add to Dictionary, Ignore, Check Spelling and
  Languages; a correction replaces the word, and the edited scheduled message is saved on the server. Kinoite 45
  ships neither libspelling nor a Danish dictionary, so they were layered in the VM for the check (`rpm-ostree install
  --apply-live libspelling gtksourceview5 hunspell-da`); on a stock Kinoite the tarball and the Homebrew cask
  find no spell checker to load (ARCHITECTURE.md, "Spell checking"), not looked at on screen. Recommendation: say so in the Kinoite notes of the
  install docs, or point Kinoite users to the Flatpak, which brings its own.
- **Not checked:** spell checking on Ubuntu and on Arch; the Flatpak on a system installation whose
  languages leave Danish out (`flatpak config --set languages`); older messages loaded by scrolling up staying unsaid in the VM (the lab conversation
  had too few messages; the unit tests cover it); Low priority heard through a real voice (Orca's log shows the
  announcement spoken, with a silent speech-dispatcher module in the VM; Medium was not needed).
- **libspelling 0.4.10** (Fedora 44's) does not underline the word the caret is in until the caret leaves it, as
  GNOME Text Editor does; and its language menu needs the window's help to be kept and checked again (fixed in 0.4.11,
  which the Flatpak builds).
- **Not spell-checked:** the one-line fields (libspelling checks text views only).
- **Thread replies** arriving in the open conversation are said like any other message; once threads have a pane of
  their own (parity gap 1), a reply in a thread not shown could be left out.
- **The toolbox** has `libspelling-devel`, `gtksourceview5-devel` and `hunspell-da` (installed with `podman exec -u
  root`), for trying spell checking there: none is needed to build, as the window loads libspelling at run time.
- **The GNOME VM** (`ind-vox-gnome-1`) has `orca`, `libspelling`, `gtksourceview5`, `hunspell-da`,
  `glibc-langpack-da` and `flatpak`, with GNOME's runtime 51 for tester (`--user`, Flathub); its image installs only English translations (`%_install_langs en_US`), so GTK's and
  libspelling's own menu items stay English under a Danish locale there. Orca's debug log (`orca --replace
  --debug-file FILE`) is written in blocks, so the newest lines show only once more has happened (a few Tab presses);
  a stall at its end is not a hang.

**Built** (`feat/linux-polish`; checked in the GNOME VM against the lab server, Orca heard through its debug log):
the scheduled messages' editor spell-checked with the composer's choices (Check Spelling and the language, kept in the
settings both share); an arrival not said while the open conversation's sidebar row has the focus (Orca said "Polish
group, 01:19: Anna Holm: Are you coming to the meeting at ten." once, the row's name; with the composer focused, "Anna
Holm: I will bring the coffee"); each picture of a run with its own menu, reached with Tab and opened with Enter or
Space; and a conversation opened again where it was left in the session (DESIGN.md, "The timeline"), the place
checked older than the cache, just above it, inside it, and after the window was closed and shown again. Left open
from it:
- **Unread wins as the server shows it** (`feat/linux-plasma`): the server's first run of messages decides too
  (`vox_core::reading_place::settle`), so a message that arrived after the conversation was left, opened again before
  the list's next refresh, opens at the "New Messages" line. Checked in the GNOME VM against the lab: the list without
  a count, opened again at once, the line above the new message, still there after 40 s; nothing new, the place kept to
  the pixel. **Fixed with it:** a conversation whose messages were all in the cache did not open at its place (at the
  top or at the newest instead), as the place was asked of a view not laid out yet; the view brings the row into view
  again until it is laid out, and the cached run's placing gives way to the server's. On Plasma (`ind-vox-kde-2`):
  scrolled up, another conversation opened and this one again, the place kept to the pixel at once and after 2 s; a
  message from Mads while it was left opened it at the line above that message (the list had its count by then, so
  the server-only case was seen on GNOME alone). Not checked: the Mac.
- **Checked on Plasma** (`feat/linux-plasma`, `ind-vox-kde-2`): each picture of a run has its own menu on a right
  click; F6 reaches the sidebar, then the timeline; Tab moves from picture to picture with a focus ring; Space opens
  the viewer at "2 of 3", Escape gives the focus back to that picture, and the Menu key opens its menu, whose items
  the arrow keys walk down to Delete….
- **Linux asks before removing a person** (`feat/linux-plasma`), as the Mac does: Remove from Conversation… opens
  "Remove {name}?" with "They can come back only if someone adds them again, or it is open to join." and Cancel and a
  red Remove (DESIGN.md, "Participants"). Checked in the GNOME VM: Escape keeps the person, Remove removes them (two
  left on the server after 40 s), Add People brings them back (three); on Plasma the alert as above, AT-SPI showing an
  alert named "Remove Nora Dahl?" with the sentence and the two buttons, and Escape keeping her with the focus back on
  her menu button. Not checked: the Danish words on screen ("Fjern {name}?"), Orca hearing the alert.
- **A stale sliver after a name on Plasma:** when a list row's name went from bold (unread) to regular, a sliver of
  the bold name stayed past its end until the row was drawn again (a hover cleared it), and once after the header's
  name; seen in `ind-vox-kde-2`'s screenshots only, never on GNOME. Likely the headless KWin's or GTK's redraw of the
  damaged area. Recommendation: look on a real Plasma desktop before chasing it.
- **Not checked:** the person scrolling while a place's messages are on their way (the place gives way to them), and a
  server without `chat-get-context` (the place is dropped and the conversation opens at the newest).

### Parity follow-ups (GNOME)

What the Mac has and Linux should have too, small, from reading `docs/parity.md` against both apps before
1.2.0-beta.2:
- **The design pass (spacing, the favourites grid, Paste from Clipboard), what is not checked:** Orca reading a
  favourite tile (its accessible line is the row's); dragging a tile in Manual order, and files or a message dropped
  on a tile; Paste from Clipboard after a copy in Files itself (`x-special/gnome-copied-files`; checked in the GNOME
  VM with a copied file list and with image data); the foot beside right-to-left text or in a right-to-left desktop
  (it goes under there, by the code, not seen); all of it in the Flatpak.
- **Found in the design pass, for a decision:** read rows' last message and the rows' time are libadwaita's dimmed
  text, 3.1:1 on the sidebar in the light style (AA asks 4.5:1; the same before the pass, and in GNOME's own
  sidebars).

## M3. Chat on the Mac

**A feature parity list** (the maintainer, 2026-12-23: "at some point we need to make a list of features to ensure
feature parity and know what differs"): written, `docs/parity.md`, from the code on `develop` (last read at
eecb9b2, before 1.2.0-beta.2) with SPEC.md, DESIGN.md, `docs/mac-design.md` and this file. Every user-facing feature of both apps by area, each row with
Linux's state, the Mac's, and why they differ: on purpose, not yet (the step that brings it), gap (nothing plans it),
or in work. Kept current: a change that adds or changes a user-facing feature updates its rows in the same commit
(each step below updates the rows it builds), and before each release the list is read against both apps. Its gaps,
with a recommendation each, are at its top; those proposed as items are below ("Proposed from the feature parity
list") and in M2 and M4, for the maintainer to decide.

**The way to 1.2.0** (the first stable release with the Mac; agreed with the maintainer on 2026-12-25), in order:
1. **Built: the Mac's texts in Danish from the shared catalog** (`feat/mac-translations`, 2026-12-25; ARCHITECTURE.md,
   "Translations"): the bridge's translator, Swift's `tr()` over every text of the app, `po/i18n.py apple` in the
   build with `InfoPlist.strings`, and Danish for the Mac's own 302 texts (349 of its 651 reuse Linux's). Checked on
   the test VM under `-AppleLanguages (da)`, dark and light: the menu bar's menus, the sidebar, a conversation, the
   composer and its + menu, the message menu, the conversation menu, Settings' six panes, the details inspector, Go
   To, the New Poll and status message sheets, the sign-out question, the ringing panel, the call window, a missed
   call's notification, the sign-in page and About; then English without the argument. Open: "Translations" below.
2. **Built: a round on the test VM over the Mac's rows marked "(unchecked)"** in docs/parity.md (`fix/mac-checks`,
   2026-12-25), with the whole version in Sparkle's window and About (step 15) and Swift 6's three warnings gone. Of
   the 30, 21 were checked; five were fixed on the way (who reacted in a reaction's tooltip, ⌘⌫ in Go To, the call
   window's full screen and Escape, "No camera connected", a sensitive conversation's row showing its last message),
   with two Danish texts and the fn key in Keyboard Shortcuts. Forwarding a read-only voice message is refused.
   Still open, 9 rows:
   - **Recording consent and recording state:** need the HPB lab (Talk refuses recording on the internal signaling).
   - **Switching devices mid-call, USB cameras, Continuity Camera, background blur, Video Effects… and Mic Mode…:**
     the test VM has one audio device and no camera, and shows nothing for the system's effects; on real hardware.
   - **Swipes on a row:** the actions were checked through accessibility; the VM's List ignores a synthetic swipe.
   - **Certificate changed, Client Push's own:** needs an HTTPS account on the lab.
   Found on the way: the first request after a launch or a sign-in failing as "cannot be reached", and a ring
   through Client Push announced without the caller's name, are in the core sweep (below, "The core sweep"). Fixed
   with step 14 (`feat/mac-voiceover`, checked on the test VM): the sign-in page's address after a sign-out, the
   person's or the server's; the untrusted certificate sheet's server with its port ("127.0.0.1:8443"); the forward
   log counting the conversations reached ("1 of 1").
3. **Built: the call window's chat panel on both apps** (M4, "Where a call lives"): the core's rules, Linux's panel,
   and the Mac's Chat inspector (`feat/mac-call-chat`, 2026-12-25; docs/mac-design.md, "Calls", "As built"), its
   bridge the core's one driver for both views. Checked on the test VM against the lab with a browser peer, in
   English and Danish, light and dark, and with VoiceOver (step 14). Open on the Mac: full screen, another Space, and a window covered long enough for the mini window; Mark Unread across the two
   views, checked by the bridge's tests only.
4. **Built: Communication Notifications and Time Sensitive Notifications** (2026-12-25): the maintainer turned both
   on for `dev.hviid.VoxNubis` in the developer portal and regenerated its Developer ID profile; `mac/release-profile.py
   fetch` saved it on the build Mac (it grants both), and it is the `MAC_APP_PROFILE` secret. Both entitlements are in
   `Config/VoxNubis.entitlements`; a signed Vox Nubis Dev build took them through automatic provisioning and ran.
   Checked with 2.0.0-beta.1 on the test VM: the export took the new profile (an entitlement it lacked would have
   stopped it), the installed app's signature carries both, and a lab user's message to a signed-in account arrived
   as a communication notification (the sender's picture with the app's icon as its badge, in Notification Center).
   Not checked: an important conversation breaking through a Focus.
5. **Built: accessibility, VoiceOver** (step 14, `feat/mac-voiceover`, 2026-12-25): below, step 14, with what is open.

**Released: 1.2.0** (2026-12-25, from `9e6cf8b`, 1.2.0-beta.5's commit), with items 1, 2, 3 and 5; item 4 goes to
1.2.1, as the maintainer's portal step at the Mac had not happened (agreed beforehand: release without it). Step 15
has how it was checked.

After 1.2.0: step 13, threads' titles and following, recording a voice message, a preview of one's own screen share.

**The way to 2.0.0** (agreed with the maintainer on 2026-12-25): item 4 above, the fixes the maintainer found (the
hover bar left on an earlier message, Unarchive on New Messages and the large favourites on by default, the Mac's
app icon picker as Verso's), and the design review's approved items
(`Default/shots/design-review-2026-12-25.md` outside the repo): threads' attention, following and look (1.1 to 1.5,
2.1 to 2.3), then archived conversations and the details sidebar (4.1 to 4.4, 3.1 to 3.3; built in
`feat/archive-details`, "Archived conversations and the details sidebar" below). Then 2.0.0-beta.2 and the
stable 2.0.0. Left for later from the review, not started:
- 1.6: a conversation row's preview names the thread ("Carol in Release date: Friday works"), both apps.
- 2.4: a Threads view across conversations (followed threads, the API wrapped), both apps; large.
- 3.4: a one-to-one's details show the person (status, status message, profile), not "Participants · 2", both apps.
- 3.5: the newest shared pictures and the first avatars on the details' first page, Linux mainly.
- The search field on the Mac stays fixed above the list (Messages and Mail do so; the HIG puts a sidebar's search
  there); a pull-down field was considered and dropped.

Each step below says what of it is built and what is still open. The design is `docs/mac-design.md` (second draft, December 2026, after the UX review; its open
question, the merged accounts, is to be settled before the steps it touches). The steps, in order; each is checked on the macOS test VM against the lab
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
     `xcode-27`, is Verso's, on which Verso's own `macos` job runs.
   - **Sparkle's feed, key and `SUFeedURL`** are step 15's (built); `vm.sh judge` and `install-release` show
     Gatekeeper's verdict on a disk image. A smoke test that signs a release in on the VM, as Verso's has, is not built.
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
   - **Sign Out and Open at Login's switch** live in Settings' Accounts and General tabs (step 9).
   - **After the browser, the app asks to come forward;** with the browser in front, macOS 27 bounces its Dock icon
     instead (cooperative activation), so the Open at Login sheet waits for a click on it.
   - **The certificate sheet's details sit on a darker band** (the grouped form's background); to settle with the
     design's other sheets.
   - **A release's provisioning profile** (Developer ID, with the access group) is step 15's: the maintainer makes it.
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
   - **The call group is dimmed** until step 12.
   - **Built since: drops on a row** (`feat/mac-gaps-2`; the design, "The sidebar"), as on Linux: a message or a file
     dragged from a timeline onto a row or a favourite's tile is forwarded there at once (the bridge's `pass_on`, on
     `forward::send`; the note in the conversation it came from says where it went); files, a picture, a link or text
     open the conversation and go as a drop on its composer does. The row lights in the accent while the drop is over
     it; a drag in Manual order still moves the row (no light, the list's own line). A message is dragged from the
     room beside its bubble (the table's row gives it), a voice message by its length (a drag on its waveform moves the playing place). Finder offers a file as its own kind rather than as a
     file URL; the row takes it in place, so it goes by its name ("Bridge.png", not "Picture.png"). Checked on the test
     VM: a file card, a message and a voice message onto rows, a message onto Note to self's tile, a PNG and a text
     file from Finder (sent as files), text selected in TextEdit (into the message field, not sent), each lit while
     over the row, in light and dark, still so after 40 s; the forwarded message deleted again; a row moved in Manual
     order.
     Still open from it:
     - **Fixed: a file its owner did not let be shared on** (a voice message sent through Talk's attachment endpoint
       comes to others with read permission only) failed to forward with "you cannot write in this conversation", in
       both apps and from Forward… too. Now `talk-api`'s `FileRef` reads the file's `permissions` (Talk 25 gives
       them, as `SystemMessage::getFileFromShare` does), and the core's `forward::Forwarded` withholds a file without
       the share bit: the rest goes, and "{file} was not shared: its owner does not let it be shared." is said (a
       toast on Linux, the Mac's forward problems), alone when nothing else was to go; Linux's dragged file card
       carries whether it may be shared. Checked by the tests (talk-api, the core, Linux's drag payload), and on Linux
       against the lab in the internal build before 1.2.0-beta.4 (a read-only file withheld and said, a shareable
       one forwarded; Linux's dragged bubble in the core sweep). The Mac's not checked against the lab. Fixed for
       1.2.1: Forward… on a message whose only file is withheld opened the dialog with nothing named in it and said
       why only after Forward; both apps say the withheld words under the preview as the dialog or sheet opens,
       and Forward stays dim while nothing else would go.
     - **Not checked:** VoiceOver (a drop has no accessible path but Forward…, as on Linux), several files at once, a
       picture or link dragged from Safari, a row in a conversation window's sidebar (none has one), a drop while the
       account is signed out.
   - **People's statuses** are the core's on the Mac (`vox_core::statuses` through the bridge), busy orange apart from
     Do Not Disturb's red. Still open: Participants asks for the people when its tab shows, so a status that changes
     while it shows is seen only when the tab is shown again (the rows and the header follow the list).
   - **The reading place, fetched again:** where the place's message is not in the cache at launch and is loaded
     around it, the Mac's view lands some rows off the place (seen once, eight rows lower, on the macOS test VM); from
     the cache it lands exactly. Not explained yet.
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
   - **Linux's pins and read logic** stay in its view; the Mac's come from the driver.
   - **The Mac's texts are English only:** `tr(_:comment:)` and `po/i18n.py apple` are not wired for Swift yet.
   - **Quick Look's list** holds the clicked message's files, not the conversation's; dragging out gives the
     downloaded file, not a file promise.
   - **VoiceOver:** the rows have labels and actions; rotors (messages, mentions, links) and announcements of new
     messages are still to come, and nothing was listened to with VoiceOver itself.
   - **A failed request shows the core's error text** in the problem bar ("cannot reach the server: error sending
     request for url ..."), as on Linux; plain words for it are the core's to give. The core and the bridge give them
     now (`vox_core::failure`, `feat/errors-permissions`), and the Mac uses them (`feat/mac-allowed`): the problem bar,
     sign-in and the Swift side's own failures go through `failure_words` and its kin.
   - **Not checked on the test VM** (its network dropped for long stretches during the check): typing from another
     user, Quick Look, Save to Downloads, a conversation window, light mode, opening with unread messages, Delete, the
     text menu with a selection, and a real two-finger swipe (cliclick cannot make one).
5a. **The design pass for macOS 27** (the maintainer, 2026-12-23): the app made native to macOS 27's design language
   in every part built so far (the window, sidebar, toolbar, rows, banners, timeline, sheets), with Apple's own
   components and APIs, every feature kept. Grounded in Apple's Human Interface Guidelines for 27, the macOS 27 SDK
   and its release notes, and the running system on the test VM, not in the models' memory, which predates 27.
   `docs/mac-design.md` revised to match; its PNG mockups are layout references only, drawn in an older style. The
   maintainer looks at the screenshots before it is merged. The steps after it build on this look.
   **Built** on `feat/mac-27-design` (`docs/mac-design.md`, "macOS 27's look", has each change and its Apple source):
   the conversation on the text background with the timeline under the toolbar's scroll edge effect, the toolbar in
   three groups with the call pair folding last, no app name as a title, the connection banner and notices as list
   rows, the pin and problem bars in one glass container, the reply and edit line inside the send field's glass,
   Open at Login as an alert, no default button for Sign Out, Leave and the untrusted certificate, a titled Set Status
   sheet, and Go to Conversation's chosen row drawn as a selected row. Checked: `check.py`, the app unsigned and signed,
   and on the test VM in light and dark against the lab: sign-in by Login Flow, the Open at Login alert (Not Now, no
   login item made), the list, a conversation with pictures, a link card, reactions, a pin, code and big emoji, search
   with a message hit, Go to Conversation, the status message set and cleared on the server, a reply and a reaction
   from the message menu reaching the server, an edit opened and cancelled, the row menu, a conversation window, Quick
   Look, the connection banner and Try Again, Settings, Sign Out's alert, the certificate sheet, and the sidebar hiding
   in a narrow window.
   Still open from it:
   - **Go to Conversation's look** was only restyled; the palette (5b) replaced it on the Mac (Go To, steps 10 to 12).
   - **Not checked on the test VM:** a real two-finger swipe (the sidebar's and the reply's), VoiceOver, Increase
     Contrast and Reduce Transparency, and a conversation window in dark mode.
   - **The mockups** (`docs/mac-design/*.png`) are not redrawn in macOS 27's look.
5b. **Keyboard areas and the palette, on both platforms** (the maintainer, 2026-12-23, after 5a): designed in
   `docs/palette.md`, built in the order its section 9 gives; what is open is in "The palette and keyboard areas
   (both apps)" below, after this list. **Built on the Mac:** steps 10 to 12 (ARCHITECTURE.md, "Go To on the Mac").
6. **Built: the composer** on `NSTextView` (ARCHITECTURE.md, "The composer on the Mac"; the design, "The composer"):
   replies, edits, mentions as tokens, the Character Viewer, attachments (Photos, Files, File > Attach Files…), the
   paste shelf, drag and drop with the "Send to" highlight, Send Later (In an Hour, Tomorrow at 9:00, Custom…),
   drafts and the outbox's states, laid out as Messages' compose field on macOS 27. The composer's rules moved from
   Linux's `conversation.rs` and `message.rs` into the core's `composer` module (parts and mentions, the reply or edit
   and its line, drafts with their tokens, what Return sends and in which order, what Escape ends, Up's message) and
   `labels` (the outbox's states), and Linux runs on them. Checked: the gate on Linux (eight new core tests);
   `check.py` with a new `composer` check (tokens, parts round trip, sent and readable text, a token deleting as one,
   the core's parts and query, Send Later's times, a bookmark opened, a pasted picture written and deleted); the app
   unsigned and signed on the maintainer's Mac. On the test VM against the lab, in dark and light, each on the server:
   a send; a reply from the menu, its line ended by Escape, then sent with its parent; an edit by Up and from the menu,
   ended by Escape, then saved (edited on the server); a mention picked from the list sent as a proper mention of
   bob; an emoji from the Character Viewer; a file by + Files…, by paste (Escape dropping the shelf, then a file and
   text in order, and a picture with no file, its copy deleted once sent) and by a drag from Finder onto the timeline
   and onto the field (and a drag taken away again, nothing sent); Send Later by In an Hour and by Custom… on the
   server's scheduled list (then deleted), and Custom… cancelled keeping the text; a draft with its reply and token
   kept across switching conversations and an app restart, then sent with both; a message sent with the tunnel cut,
   shown as not confirmed, and sent once when it came back; a file sent with the tunnel cut, failed with Retry, kept
   across a restart and sent by Retry (its bookmark opened again); Escape with a reply and a shelf, dropping the shelf
   first; Up passing over one's own file. Found and fixed in the check: Paste dimmed for files and pictures, a drop on
   the field doing nothing, the mention list over the field, a token drawn in the appearance the app started in, the
   focus lost after a sheet, a document's white page lost in the shelf, and Up (on both apps) and Linux's Edit
   offering one's own file, whose edit would have replaced it with its name. On Linux in the GNOME VM (gnome-6)
   against the lab: an edit by Up ended by Escape, then saved with its mention kept; a reply from the menu with a
   mention picked from the list, kept as a draft with its reply across switching conversations, then sent with its
   parent and the mention; Edit no longer in a file's menu.
   **Follow-ups built** (`feat/composer-followups`): a send refused at the connection (nothing reached the server:
   `talk_api::Error::nothing_sent`) waits to send again rather than showing "Not confirmed"; a file offline waits in
   order with the texts around it and goes by itself when the connection is back (by the step it failed at,
   `AttachFailure`: refused at the connection it waits; lost on the way up it goes again, three times at most; lost
   while posting it waits for its echo), with Retry and Discard kept for real failures; a check for echoes the network
   refuses no longer adds a problem every flush; the list's draft reads a mention by name ("Draft: Hi @Bea Probe"), from
   the names the draft keeps (Linux keeps them now); the mention list leaves oneself out
   (`composer::mention_choices`, in the bridge too). Checked: the gate, with new tests for each rule (a refused and a
   lost answer, a file waiting in order, a file lost on the way and while posting, names in the draft line, oneself
   left out), the session and conversation contract tests against the lab; on Plasma (kde-2, the release tarball of
   the tree) against the lab with throwaway users: the mention list without oneself (the server offered them); a
   mention picked, the draft line by name, held after 40 s, then sent as a proper mention; with port 8280 refused by
   an nftables rule in the VM, a text, a file (File...) and a text each "Waiting to send", held after 40 s, then sent
   by themselves once the rule was gone, in order and once each on the server; a file dropped offline and removed
   before the connection came back, "Not sent: the file cannot be read" with Retry and Discard, then discarded.
   Checked on Linux too, after the move into the core: a file pasted from Dolphin waits in the bar; with a reply,
   Escape drops the file first and the reply next; a reply, a pasted file and text sent by Return as the file (with
   the reply) then the text; a file dropped from Dolphin onto the timeline sent at once.
   Still open from it:
   - **The Mac's half of the follow-ups is unbuilt and unverified:** no Swift changed (the draft line and the mention
     list come through the bridge, the outbox's states through the core), but the bridge was built on Linux only, and
     a file waiting offline (its security-scoped bookmark opened again at each try) is not checked on the test VM.
   - **A cut that answers nothing** (packets dropped, not refused) was not checked: each try waits the connect timeout
     (10 s), a file shows Sending meanwhile, and a text sent on a kept-alive connection is "Not confirmed" (truly
     unknown), settled by its echo once the connection is back.
   - **A second Attach File dialog on Plasma** (after File... and a name typed and Return in KDE's file dialog, the
     file was queued and a second dialog stood open, which took the next text typed). **Fixed on Linux, not yet
     released:** the dialog gave the keys back to the Add button, so a Return after it closed (pressed twice, or
     held) opened the Add menu with File... selected, and the next one a second dialog; the keys go to the composer
     as the dialog closes. Checked on Plasma (Kinoite VM, KDE's portal dialog): before, two Returns after the dialog
     opened the second one; after, they did nothing and the typing went into the composer. With a draft in the
     composer a stray Return sends it, as a Return there always does. Checked again on Plasma (`feat/linux-plasma`,
     `ind-vox-kde-2`): a file chosen with a click and Return in KDE's dialog was sent, the composer had the focus
     ring, and the text typed next went into it and was sent with Return; no second dialog.
   - **The problem bar keeps the core's raw error** ("cannot reach the server: error sending request for url ...",
     the conversation's token in it) and stays after the connection is back (step 5's item above). The core now gives
     words only (the address in the log, cut to its host) and `TimelineEvent::ProblemOver` once the server answers
     (asked every ten seconds while a failure is told); `TimelineModel` clears the bar with it. Not built or run on the
     Mac yet.
   - **"Cannot reach the server" for about 30 s twice** on the test VM, each just after a send, with the lab answering
     at once from Linux (as step 4 saw). Not explained, and not reproduced: the banner shows when the list's refresh
     fails with no answer at all (a network error; an error the server answered is not the connection's), and goes
     with the next refresh, every 30 s, which fits "about 30 s". Ruled out by reading and in the lab: the send itself
     (it never touches the banner), the list failing to read (a conversation that does not read is skipped, the list
     goes on), and the core's sending with the list around it: a new ignored contract test
     (`driver_contract::sending_does_not_take_the_server_away`, the account's driver and an open conversation on one
     client, twelve sends with refreshes, through this machine's tunnel) saw no banner, nor did the sends on Plasma
     going to the lab directly. Step 4 saw a network error on Set Status Message too, so a request through the test
     VM's path stalled or broke: the VM reaches the lab through `ssh -R` into this machine's tunnel, which starts one
     `incus exec` per connection against Erebus's API, and that tunnel's log has such connections reset after
     `incus exec` timed out ("context deadline exceeded"). To settle it: note the time when it shows and read the
     tunnel's log (`$XDG_RUNTIME_DIR/vox-lab-tunnel/ind-vox-nc-1/8280.log`) for it.
   - **Not built yet:** files dropped on the Dock icon (step 13), the placeholder
     naming the account (step 9).
   - **Photos… checked on the test VM** (2026-12-23): seven CC0 photos from Wikimedia Commons imported into the VM's
     Photos library, one and then two picked in Photos… and sent; all three reached the lab's server (`photo-1.jpeg`,
     `photo-7.jpeg`, `photo-3.jpeg`, with their sizes). The picker offers "Private Access to Photos", as the system's
     own picker does, and asks for no permission.
   - **Not checked on the test VM:** the upload's progress bar (the lab answers too fast), the Format menu's marks
     other than ⌘B and Link… (step 7),
     Option-Return, copying tokens out and back in, and VoiceOver on the tokens and
     the mention list.
   - **Fixed: pictures sent in a row** joined one gallery bubble drawn at the full width with the tiles in its middle.
     The bubble hugs them (`Gallery.swift`): two in one row at their proportions, three as one across and two
     under it, four and more as a grid of squares, never wider than a single picture (320 points), on the sender's
     side; checked on the VM with free photos (portrait, landscape, mixed; light and dark). Messages' own layout of
     several photos was not seen on macOS 27 (the VM has no Apple Account to send with); the layout follows Photos'
     grid and the chat apps' rows.
7. **Built: the menu bar,** every menu and key of the design, the message menu, the hover bar, Undo for what Linux
   undoes in a toast, Find in Conversation, the page of keys (the design, "The menu bar", "The message menu", "The
   hover bar"; ARCHITECTURE.md, "The menu bar on the Mac"). macOS 27's Messages, Mail, Notes and Finder menus, Notes'
   find bar and the Tips app's user guides were looked at on the test VM first. File, Edit with Find, Format, View,
   Conversation, Message, Call, Window's Show Call and Help, each Go To command with the table's title and key, the
   ones of later steps dimmed. The context menu, the Message menu and the hover bar offer what the core's
   `Conversation.actions(id)` allows (`feat/errors-permissions`), decided in one place (`MessageOffers.swift`).
   Undo for Archive, Leave's Archive Instead and Mark Unread from Here, with Redo. Find in Conversation as a find bar
   over the server's search. A reaction popover with an emoji search, Make Text Bigger, Smaller and Normal Size, Next
   and Previous Conversation and Unread through the core's `sidebar::step` (Linux's too), ⌘1 to ⌘9 for the
   favourites, the Format menu on the composer, Send Later in the Message menu, and Keyboard Shortcuts as a window read
   from the menus. Checked: the Linux gate; on the maintainer's Mac, the app unsigned and signed and `check.py` (the
   `palette` check compares a hand key's modifiers exactly now). On the test VM against the lab, with a lab user made
   for it, dark and light: every menu opened and read; the hover bar beside others' and one's own bubbles, by pointer
   and by focus, and in a read-only conversation (More only); Add Reaction from the hover bar and by ⌘T with the
   composer focused (the newest message from someone else), the search finding 🪨 and 🚀 for "rock", the reaction on
   the server; Find by menu and ⌘F ("hello": 1 of 3, Return and ⌘G to 3 of 3, the marks, Escape back to the
   composer); Mark Unread from Here by ⌥⇧⌘U, Undo Mark Unread, Redo and Undo again, each read back from the server's
   read marker; Archive by ⌃⌘A, Undo Archive, Redo Archive offered; Leave's Archive Instead and its Undo; ⌘C on a
   focused message (its whole text), Copy Link to Message enabled with a focus; Edit and Delete… (the sheet) on one's
   own, both dimmed on others'; ⌘⌫ in the composer deleting text, not the message; ⌘B and Link… in the composer;
   Quick Look (⌘Y), Save As… (⇧⌘S), Open With's apps, Share… at the message; Send Later's Custom… from the menu;
   ⌃Tab, ⌃⇧Tab, ⌥⌘↓, ⌘1; Make Text Bigger (⌘+ and ⌘=), Normal Size; Keyboard Shortcuts with its search; Copy
   Troubleshooting Information; VoiceOver on a focused message (read as its row, the hover bar not read) and on the
   find bar's field and buttons by their names.
   Still open from it:
   - **VoiceOver's actions on a message:** on the row VoiceOver lands on, its Actions menu has only Show Menu (which
     opens the message menu with everything); the bubble's own actions are inside the row, and VO-Command-Space there
     listed one oddly named item. The row's own custom actions (`NSTableRowView`) did not show either. To look into
     with step 14.
   - **Undo's name** read "Undo" once instead of "Undo Mark Unread", when the menu was used with SwiftUI's focus
     elsewhere; with the timeline or the composer focused it is named.
   - **Not in the Edit menu:** the system's Spelling and Grammar, Substitutions, Transformations and Speech (the design
     lists them): SwiftUI's `TextEditingCommands` brings them only with Find items that take ⌥⌘F and ⌘J. The composer's
     context menu has them.
   - **No Apple Help Book:** Help has no Vox Nubis Help; Keyboard Shortcuts is a window, not a help page. Whether the
     Tips app shows a third-party help book on macOS 27 is unchecked. Recommended: keep the window until a help book
     is written, then make Keyboard Shortcuts its page.
   - **Window > Show Call** sits at the Window menu's end, not beside Vox Nubis (⌘0); it comes alive with calls.
   - **Not checked on the test VM:** Jump to New Messages (⇧⌘J) in a long conversation, Remind Me reaching the
     server (Talk's notification at the time), Pin for Everyone (the lab user was no moderator), Retry and Discard on
     a failed send, Use Selection for Find, Report an Issue… and Open Talk in Browser opening the browser, a
     conversation window's menus, narrow windows (no hover bar below 520 points), and the Format menu's other marks.
   - **Once, "Unarchiving failed. The server cannot be reached."** on Undo after Leave's Archive Instead; the next
     try and every other unarchive worked. The VM's tunnel to the lab, as step 4 saw.
8. **The rest of M2's chat:** the details inspector (Info, People, Shared) with moderation and conversation settings,
   New Conversation and the people picker, Forward, polls, Scheduled Messages, the thread pane, breakout rooms, and
   a conversation opened again where it was left in the session (`vox_core::reading_place`, which Linux uses).
   - **Built: the details inspector** (the design, "The details inspector"): the split view's `inspector`, 300 points,
     shown per window (⌥⌘I, the toolbar's Details, View > Show Details, Go to Details ⌃4); the picture, name and
     description with Edit… for moderators; Info (notifications, Conversation Settings with Read-Only, Message
     Expiration, Lobby with its start time, Only Moderators Mention Everyone, Open Conversation, Permissions…, Guests
     with Password and Copy Link, then Clear History…, Leave Conversation…, Delete Conversation…), People (search,
     Add People… as a sheet with the people picker, each person's menu: Make Moderator or Remove as Moderator,
     Permissions…, Send Invitation Again, Remove…, Ban…; banned people last with Unban) and Shared (pinned messages,
     Photos and Videos as a grid opening in Quick Look or the player, Files, Links, Polls and Talk's other kinds, each
     with Show All as a sheet). Conversation > Add People…, Rename Conversation… and Delete Conversation… open it.
     What is offered comes from the core's `vox_core::details::Offers` (Linux's details panel runs on it too, with
     the tables, the participant line and the people picker's sources moved into the core); the bridge's
     `details.rs` gives records, the changes and the shared items. Moderator items are hidden for members; the menu
     bar's items are dimmed. Failures are the core's words (`failure::say`) in the conversation's problem bar.
     Remove, Ban, Clear History and Delete ask with an alert as a window sheet with no default button; Leave uses
     step 4's sheet. Checked: the gate on Linux; on the maintainer's Mac the app unsigned and `check.py` (with a new
     `details` check: the choices' titles and order, permission bits, a signed-out account failing in words); on the
     test VM against the lab (Nextcloud 35, Talk 25) with three throwaway users: the inspector by ⌥⌘I and the
     toolbar button, each tab, the notification level to Mentions Only and back, Read-Only on and off, the lobby on
     with a start time and off, a person made moderator and back, a person removed (the sheet) and added again with
     Add People…, the Ban sheet, the photo grid opening Quick Look, Files and the pinned message, a member's Info
     and People without moderator items and the menu bar's items dimmed, Leave confirmed, Delete confirmed; each
     change read from the server and still so after 40 s.
   - **Built since:** Choose Emoji… in the picture's menu (`feat/mac-gaps-2`; the design, "The details inspector"), a
     sheet with the emoji and macOS's accent colours or Talk's default, the server drawing it through the bridge's
     `set_emoji_picture`. Checked on the test VM: 🚀 on Purple (the server's SVG filled `#af52de`), 🥳 on Default in
     dark, then Remove Picture, each read from the server and still so after 40 s. Not checked: a refused emoji (the
     server's words; the bridge's check covers a call that fails), VoiceOver on the sheet.
   - **Not built in the inspector:**
     Archived (the row menu and the Conversation menu have it); drops on the picture; the description's links are plain text.
   - **Copy Link gives no visible confirmation** (the pasteboard gets the link).
   - **Seen once on the test VM, not followed up:** the Shared tab's screenshot (`32-shared-tab`) shows "Cannot reach
     the server" in the sidebar and a message's pending mark; likely a short network drop in the VM, worth watching.
   - **Not checked on the VM:** Links in Shared (Talk 25's overview has no link kind, so the section stays empty on
     the lab), Show All (no kind had more than seven items), a video opening in the player from the grid, Message
     Expiration, Only Moderators Mention Everyone, Open Conversation, Permissions…, Guests and the password, Send
     Invitation Again (needs an email guest), Unban, Clear History confirmed, Edit… saved, a breakout room's offers,
     View > Show Details and Go to Details (⌃4), the inspector at narrow widths, VoiceOver.
   - **The inspector's texts are English only,** as the Mac's others (no `tr` in Swift yet); the Rust side's new
     failure words have their Danish.
   - **Built: New Conversation, Forward…, Scheduled Messages and the conversation's picture** (the design, "Other
     parts, briefly", "Send Later", "The details inspector"). File > New Conversation… (⌘N, and the sidebar's
     button), New Group… (⇧⌘N) and Join Open Conversation… open one sheet: Mail's tokens in To:, Talk for one person,
     Next to name a group of several, New Group… with nobody, the open conversations with a search and Join.
     Forward… from the message menu, the hover bar (a Forward button; the bar's room is 140 points) and Message >
     Forward…: several conversations, a search, an optional note. Conversation > Scheduled Messages: the list with
     Edit… (text and time) and Cancel Message, "Nothing scheduled" when empty. The inspector's picture menu for
     moderators: Change Picture… (the open panel or a dropped file), Choose from Photos…, Remove Picture.
     The rules are the core's: `send_later::morning_in` and `next_monday_morning` take the platform's UTC offset at an
     instant (the core holds no time zone data; Linux asks GLib, the Mac answers the bridge's `LocalClock` from
     Foundation), and `change_refusal` refuses an empty or past change; `forward::send` sends the note, the files as
     files and the quoted text, with `done`, `failed` and `said` for the outcome; `people::open_line` gives an open
     conversation's line. Linux runs on them (Remind Me's Next Monday, the scheduled dialog's Save, Forward). The
     bridge's `starting.rs`, `forward.rs` and `scheduled.rs`, and `details.rs`'s `set_picture` and `remove_picture`,
     are thin, and failures are the core's words. The Mac keeps no Send Later rules of its own (`Later` asks the
     bridge).
     Checked: the gate on Linux (667 tests, Danish 100 %); on the maintainer's Mac the app unsigned and signed
     and `check.py` with a new `sheets` check (each new call failing in words when signed out, Send Later's times in
     three zones, the refusals); on the test VM against the lab with three throwaway users (a moderator, a member, a
     third): a one-to-one from New Conversation; a group of two from Next with its name, both members on the server;
     New Group with nobody; Join Open Conversation with its search (no match, then "Book") and Join (a member on the
     server), then Leave and the conversation offered again; a text forwarded with a note to two conversations, and a
     file to the same two from the hover bar (the note, the quote and the file share on the server), then one
     deleted; a message sent later with Custom… (a past day refused in the core's words, then a later day), edited
     (text and day) and cancelled, each read from the server, and "Nothing scheduled"; the picture set from a HEIC
     file and from Photos and removed (`isCustomAvatar` on the server each time); as a member of the joined
     conversation, no pencil and no moderator settings; in a read-only conversation Scheduled Messages dimmed. Each
     still so after 40 s.
     Fixed on the way, found on the VM: starting a group hung (the picker's lock held through a `match` while the
     members were read, a deadlock); Return chose Talk instead of the person highlighted once someone was chosen;
     Delete in the empty To: field did nothing (the field's editor takes it before SwiftUI's `onKeyPress`; a key
     monitor takes Delete and Return while the field has the focus).
   - **Not checked on the VM:** the keys (⌘N, ⇧⌘N, ⇧⌘F, Escape in the sheets): on the test VM keys typed just after
     the focus moves are lost before the app sees them (its key monitor logged none; the sidebar's older search field
     loses them too), and ⌘K failed the same way, so the menus were used; In an Hour and Tomorrow at 9:00 reaching
     the server (their times are in the `sheets` check); Remind Me's Next Monday on the Mac; a scheduled message in a
     thread, silent or failed; a person who cannot be added to a group (the sidebar's notice); phone numbers and email
     guests in the picker; an image dropped on the inspector's picture; a forward failing for one of its targets;
     signing in as the member (a member's view was seen in a joined open conversation); VoiceOver on the tokens and
     the sheets; light mode.
   - **Seen on the VM, not followed up:** once, "Cannot start the conversation: the server cannot be reached" on a
     search, the next search fine (the VM's tunnel, as steps 4 and 7 saw); a Keyboard Shortcuts window restored at
     launch, invisible yet holding the keys, until brought forward from the Window menu and closed; the Edit
     Scheduled Message sheet has empty room above its title; a sidebar row grows when its last message wraps.
   - **Not built:** the sheets' texts are English only, as the Mac's others (Linux's emoji and colour picture is
     built since, above).
   - **Decisions taken in the round, for the maintainer to confirm:** (1) the core takes the platform's UTC offset
     instead of a time zone library (recommended: keep; no time zone data shipped twice); (2) Forward's note goes
     first as its own message, then each conversation in turn (recommended: keep; Talk has no caption on a forward);
     (3) the hover bar has Forward, as the round's brief asked, where the design listed Reply in Thread only
     (recommended: keep; Mail's toolbar has it); (4) Scheduled Messages is offered wherever one may write, so
     "Nothing scheduled" can show (Linux always offers it); (5) the picture's menu is a pencil on the picture, as
     Linux's, and other image types become PNG in Swift with ImageIO (recommended: move that into the bridge's
     platform `prepare_file` with step 9); (6) a group may have one person (New Group, or Next and then a token
     taken back), its tokens editable while it is named; (7) the bridge's record of an open conversation is
     `JoinableConversation` (the app has a view named `OpenConversation`).
   - **Built: polls, threads, breakout rooms and the reading place** (the design, "Threads", "Polls", "Breakout
     Rooms…", "Opened again where it was left"). Polls: the card opens the poll sheet (vote, Change Vote, results,
     who voted once a public poll has ended, End Poll… asked first), as do Open Poll in the message menu and a poll in
     the inspector's Shared; New Poll… from the + menu, the Message menu and Go To, with options added, removed and
     put in order, anonymous, several choices and a maximum. Threads: the toolbar's Threads popover (View > Threads,
     Go To), the thread pane in the inspector's place with its own field, Reply in Thread (⇧⌘R, the hover bar, the
     menus) opening it focused, New Thread… with a title where Talk allows. Breakout rooms: Conversation > Breakout
     Rooms… for moderators (create, assign, open, close, move people, message all rooms, rename, remove) and the
     breakout bar (Go to Your Room, Choose a Room, Ask for Help, Withdraw Request, Back to Main Room). The timeline
     opens again where it was left in the session, unread messages winning. Each follows `Here` (`threads`,
     `start_thread`, `breakout_rooms` are new); `MenuCommand.notBuilt` keeps only the call's. The rules are the
     core's, moved from Linux where Linux had them (`polls::byline`, `result_line`, `voters_line`, `card_line`,
     `new_poll`; `threads::replies_line`, `first_message`, `reply`; `breakout::fetch`, `apply`, `Place::banner`,
     `MODES`), and Linux runs on them; the bridge's `polls.rs`, `threads.rs`, `breakout.rs` and `reading.rs` are thin,
     with `Action::CreatePoll` for the new failure. Checked: the gate on Linux (688 tests, Danish 100 %); on the
     maintainer's Mac the app unsigned and signed and `check.py` with a new `threads-polls` check (each new call
     failing in words when signed out, the refusals); on the test VM against the lab with three throwaway users (a
     moderator, a member, a third): a conversation left part-way up and opened again at the same rows, and with
     unread messages opened at "New Messages" instead; a poll made with three options put in order and at most two
     choices, voted by the moderator in the app and the member through the API, the second vote seen after 40 s,
     the moderator's vote changed, the member's change seen in the open sheet, ended from the inspector's Shared with
     who voted shown, each read from the server; a thread started with a title, replied to from the pane and through
     Reply in Thread, the member's reply through the API seen in the pane, the summary and the Threads list after
     40 s; breakout rooms made with manual assignment, opened, a person moved to the other room and back, a message
     to all rooms (in both rooms on the server), closed, opened again, joined by the moderator, removed; as the
     member, Go to Your Room, Ask for Help (Room 1's status 2 on the server, still so after 40 s), Withdraw Request,
     Back to Main Room; the member's inspector without moderator settings, Breakout Rooms…, Add People…, Rename
     Conversation… and Delete Conversation… dimmed, and the poll without End Poll.
     Fixed on the way, found on the VM: the breakout bar never showed (its loading hung on a view that is empty until
     the banner comes; the banner is kept on the timeline's model, loaded from the timeline's background); the open
     poll sheet did not follow others' votes; a new poll or thread was not followed into view; the breakout bar
     covered the first message (the timeline's top inset makes room for it); the Threads popover was a fixed 380
     points tall.
   - **Seen once on the VM, not repeated:** the first round trip of the reading place came back about 20 points
     lower than it was left (the name over the top message cut off); every later one, on a later build, came back to
     the point.
   - **Not checked on the VM:** Free and Automatic modes (Choose a Room's menu), Rename… of a room, an anonymous
     poll, "Any number of choices" voted, ⇧⌘R and the other keys (keys typed on the VM are lost, as step 8's first
     part saw), the hover bar's Reply in Thread button (synthetic pointer moves did not bring the bar up; the menu
     was used), New Thread… from the popover and the Message menu, View > Threads and Go To's commands, a reply in a
     read-only conversation's pane, VoiceOver, light mode, the pane at narrow widths. Linux on the core was checked
     on the lab VM afterwards (M2, "Polls, threads and breakout rooms on the core").
   - **Not built:** a call moving with the breakout rooms on the Mac (step 12, with calls); mentions, files and Send
     Later in the thread pane's field; a thread's title in the timeline and following a thread (both apps). The sheets' and the pane's texts
     are English only, as the Mac's others; the core's new texts have their Danish.
   - **Decisions taken in the round, for the maintainer to confirm:** (1) "End Poll…" with an alert first, Linux's
     and the core's word where Talk says "close" (recommended: keep; it cannot be taken back); (2) who voted shows
     once a public poll ends, from the core (Linux's dialog shows it too); (3) the
     thread pane's field is plain text (recommended: keep until mentions are wanted there; the main composer has
     them); (4) Reply in Thread opens the pane focused, where Linux replies in its composer (recommended: keep; the
     pane is where the thread is); (5) New Thread… on both apps, on the same core call; (6) the poll sheet and the breakout sheet read the server every 10 seconds while open
     (recommended: keep until Talk's signalling events are followed); (7) a vote fetches the poll first so the core
     can check the choice (one request more; recommended: keep); (8) the breakout sheet's summary lines ("2 rooms ·
     Manual", "Nobody yet", what was done) are Swift's texts, translated with the Mac's others (recommended: into
     the core when the breakout rooms move there).
9. **The Mac's app icons, drawn** (`feat/mac-icons`, 2026-12-24; DESIGN.md, "The icon"): `mac/make-icons.py`
   writes `AppIcon.icon` and `AppIconDev.icon` from the Linux cloud, rendered with Icon Composer's `ictool` in all six
   looks (light, dark, tinted and clear); the light fill (grey, or the sky alternative) is the maintainer's to
   confirm. Not yet seen in a built app's Dock or Finder. Then **Settings, built** (`feat/mac-settings`; docs/mac-design.md,
   "Settings"): a `Settings` scene (⌘,) with six tabs in its toolbar (General, Accounts, Notifications, Audio and
   Video, Appearance, Privacy), each a grouped form, the window's height following the tab (animated in the tab's
   transaction, so the window grows and shrinks with it) and the last tab remembered. The settings file and its
   defaults per platform are the core's (`vox_core::settings`, Linux's `store::Settings` re-exports it); the tabs, the
   rows' titles and groups come from `settings_rows` (the Mac's own rows: Stay in the Dock without a Window, Ring in
   a Panel, Video Effects…, Mic Mode…; its own names for shared ones), and `mac/check.py`'s `settings` check holds the
   views to the catalog. The bridge keeps the settings (`SettingsKeeper`) and does Talk's own settings, the trusted
   certificates and the account's page. Built:
   - **General:** Open at Login (SMAppService, with the row for Login Items Settings when macOS wants approval), Stay
     in the Dock without a Window, Send Pictures Smaller (in the core, as Linux's, through ImageIO for HEIC: the
     bridge's `PictureReader`), Look Up Link Previews Here, Unarchive on New Messages (Talk's, where the server has
     it) and Count Every Unread Conversation.
   - **Accounts:** the list with + (dimmed while signed in) and − (Sign Out's alert); the picture, name, server,
     login, Status and Status Message (Edit… opens a sheet), Trusted Certificates with Remove, Open Account Settings in
     Browser; Sign In… while signed out.
   - **Notifications:** whether macOS allows them, with Open Notification Settings…; Ring; Ring in a Panel.
   - **Audio and Video:** Microphone with an input level meter, Speakers with Play Test Sound, Camera with a preview
     ("No camera connected" without one), System Default first and a kept device that is away listed as Not
     Connected; Noise Suppression, Mic Mode… and Video Effects… (the system's panels), People Strip.
   - **Appearance:** Show in Menu Bar and Show in Color. App Icon is left out until the icons are drawn.
   - **Privacy:** Share Read Status and Share When You Are Typing under the line that they are Talk's (hidden where
     the server has neither), and Forget What Go To Has Learned.
   - **Times in the Mac's format:** Tomorrow at and Next Monday at (Send Later, Remind Me) take the core's words and
     the Mac's clock (`Later.words`, `Date.FormatStyle`), not a fixed "9:00".

   Checked on the test VM against the lab with throwaway users: each tab; Status (Away) and a Status Message set and
   seen on the server, held after 40 s, then reversed; Share Read Status off and on, Unarchive on New Messages to
   Mentions Only and back, each seen on the server; Sign Out's alert cancelled; the pickers with the VM's devices
   (Apple Virtual Sound Device; no camera); a microphone chosen and kept after quitting and reopening, then back to
   System Default; the window's height caught midway between Privacy and Audio and Video. Still open:
   - **Stored and shown, not acted on yet:** Ring in a Panel, the devices, Noise Suppression and People Strip in a
     call (step 12).
   - **App Icon** waits for the drawings (this step's first half).
   - **Not checked on the VM:** a trusted certificate listed and removed (the lab has no HTTPS; the bridge's tests
     cover the list and Remove); the meter moving (the VM's input is silent); the camera preview (the VM has no
     camera); Play Test Sound heard; Send Pictures Smaller on a HEIC photo; the Mac's Later words on screen in the
     composer's menus (`mac/check.py` checks them against the core).
   - **Built since:** Set Status Message…'s emoji, the server's suggestions and Clear After, in the same sheet
     (`feat/mac-gaps-2`; docs/mac-design.md, "Settings"), on the core's `vox_core::user_status` rules, which Linux's
     dialog runs on too, with 15 Minutes added to both for Nextcloud's Be right back. Checked on the test VM: a custom
     message with an emoji and 1 Hour, a suggestion (Be right back, 15 minutes, set as the server's own), a
     suggestion with its emoji changed (sent as one's own, Today ending at the VM's local midnight), Clear Message,
     from Settings and from the sidebar's foot, dark and light, each read from the server and still so after 40 s.
     Not checked: No Emoji, VoiceOver on the sheet.
   - **Not built:** Go To's settings rows and Forget row on
     the Mac; the certificates as a table (they are rows with Remove).
   - **The microphone and camera prompts:** a denial kept by the VM's privacy database from an earlier build outlives
     `vm.sh reset`; `tccutil reset Microphone dev.hviid.VoxNubis.Dev` on the VM asks again.
10. **Running in the background, built** (`feat/mac-background`; docs/mac-design.md, "Running in the background"):
    closing the last window does not quit, and the Dock icon, ⌘0, the menu bar item's Open Vox Nubis and opening the
    app again show the main window with its conversation; while it is closed the list follows no conversation and the
    open one's view is told it is not shown (`session-state` inactive). ⌘Q quits at once. Stay in the Dock without a
    Window takes the app out of the Dock (`.accessory`) while no window is open and the menu bar item shows. The menu
    bar item (`MenuBarExtra` with a menu, off by default): Linux's symbolic cloud as a template or its blue cloud,
    rendered from Linux's icons by `mac/menu-bar-icons.sh`, with the unread dot; Open Vox Nubis, New Messages in N
    Conversations (opening the newest), Status as radio items, Set Status Message…, Settings…, Quit Vox Nubis. The
    Dock badge through `UNUserNotificationCenter.setBadgeCount`, macOS asked once signed in (badges, alerts and
    sounds together). What counts, and the menu's words, are the core's (`vox_core::background`, the bridge's
    `Account.background`, Linux's count of conversations whose messages alert); `mac/check.py`'s `background` check.
    Open at Login starts without a window: the helper's URL counts only early in a run, before a window was seen,
    and the helper quits without opening the app when it runs already. The main window's conversation is kept
    across launches; the windows come back with the system's restoration, and none after a login launch. Checked on
    the test VM against the lab with throwaway users: the offer after the first sign-in answered Open at Login (the
    helper registered, listed in System Settings' Login Items as Background App Activity), turned off and on in
    Settings; notifications allowed, the Dock badge set (5, 4, 1, 0 as messages came and were read, one sent with no
    window open); the window back by a Dock click and by ⌘0 with its conversation; the menu bar item in template and
    colour, its dot gone when all was read and back within 5 s of a new message; Away and Online from its menu seen
    on the server, held after 40 s; New Messages in 1 Conversation opening it; Set Status Message… and Settings…;
    Stay in the Dock off (the app a `UIElement` with no window, `Foreground` again with one) and on again; Quit Vox
    Nubis from the menu; the helper's launch and a real login with no window, the Dock click then showing the kept
    conversation; ⌥⌘Q restoring both windows, ⌘Q the main window's conversation only. Still open:
    - **The ringing and in-call badges and the menu's call rows** wait for step 12's second half
      (`Account.background` passes no call yet; their images are in the asset catalog). ⌘Q's question during a call is
      built (step 12).
    - **Built, not run on the VM:** the closed main window's view told it is not shown, so Talk notifies
      (`ConversationList.mainWindowShown`; without it the hidden view stayed active and Talk posted nothing), and the
      helper quitting when the app runs (without it, turning Open at Login on in Settings put the main window over
      Settings, as SwiftUI answers the helper's URL).
    - **A login while the app runs:** loginwindow reopens it itself (Reopen windows when logging back in), with its
      windows, before the helper starts; Open at Login's no-window start applies only when the app was not running at
      logout.
    - **The Dock badge's own switch:** System Settings' Badges switch for the app was not tried; a badge set before
      notifications were allowed did not show, so the app sets it again once they are.
    - **Notifications are asked for at the first connection,** for the badge; step 11 asks only for the Focus status,
      right after.
11. **Notifications, built** (`feat/mac-notifications`; docs/mac-design.md, "Notifications"): the core decides what
    notifies, as on Linux (`vox_core::notifications`), and the bridge passes it on (`AccountEvent::Notify`,
    `Withdraw`, `Ringing`, `RingEnded`). Each message's notification is grouped by conversation, donates an
    `INSendMessageIntent` with the sender, has Reply (through the open conversation or `vox_core::replying`, then read)
    and Mark as Read, opens the window at the message when clicked, and goes when the conversation is read here or
    elsewhere. An important conversation's is time-sensitive. A ring is a time-sensitive notification with Decline;
    a missed call is a quiet one with Call Back. Settings' Message Sound and Ring act, Ring with the Focus status
    (`INFocusStatusCenter`). The core keeps notifications that fall below the server's 25, so a burst of messages
    neither withdraws unread ones nor alerts them again, and rings for a call that follows another between two lists.
    `mac/check.py`'s `notifications` check. Checked on the test VM against the lab with throwaway users: a message's
    banner with its sender; Reply seen on the server and the conversation read, held after 40 s; Mark as Read and
    Mark as Unread from the row; withdrawn after reading through the API and in Talk's web client; a mention in a
    Mentions Only conversation notifying, and none at Off (the server makes none); an important conversation's
    notification and the same after unmarking it; a ring, a missed call when the caller hung up and one that rang out
    while the call went on, Call Back opening the conversation; a click opening the closed window at a mention 20
    messages above the newest and 20 below the first unread; 30 messages in a row without withdrawing an older
    mention; the menu bar item and Dock badge agreeing (3) on the rebased build. Still open:
    - **Calls:** Ring in a Panel is not read (`Notifier.ring` is the hook for the panel and the ringtone); Answer
      and Call Back begin the call (step 12).
    - **Entitlements:** without Communication Notifications there is no sender picture (`usernoted` turns the content
      type back to default), and without Time Sensitive an important conversation's notification is active. Both
      need a signed build with the entitlements, not tried.
    - **A reply that waits** (not connected) is kept in the conversation's outbox and goes when the conversation is
      opened, not by itself.
    - **The Focus prompt** is a second prompt, right after the notifications', at the first connection.
    - **A burst** posts every notification the server lists (up to 25 banners at once in a conversation set to All).
    - **Not seen on the VM:** a ring silenced by a Focus, the Reply notice for a reply that could not go, a sensitive
      conversation's notification, a guest sender. Once, right after the first sign-in, two notifications came two
      minutes late; not seen again.
12. **Calls on the Mac.** First half, audio calls, built (`feat/mac-calls-audio`; docs/mac-design.md, "Calls";
    ARCHITECTURE.md, "Audio on the Mac"): the bridge runs `vox-call` (`shared/vox-bridge/src/calls.rs`: `CallSession`
    with 10 ms frames in and out, `CallListener` for what changes) on the core's `CallControls` and `call_basics`, as
    Linux does; AEC3 is built in for the Mac (`apm-bundled`, with build-local cmake, meson and ninja in
    `mac/build-rust.sh`). One `AVAudioEngine` records and plays (`CallAudio.swift`) with macOS's voice processing on
    where Settings' Noise Suppression asks for it (macOS's choice and RNNoise), the call's echo cancellation then
    `Platform`, AEC3 otherwise and whenever voice processing will not start; the devices chosen in Settings or the
    window's menu are used, and a device change restarts the engine. The pre-join sheet (microphone, level, speakers,
    Join Muted), the call window (tiles with names and who speaks, mute, "You are muted" with Unmute, ⌥Space to talk
    while muted, Leave), the call bar with Join, the toolbar's call button with the call's length, the Call menu's
    Start, Mute, Leave and Window > Show Call, Join or Answer and Dismiss or Decline on the ring's notification, Call
    Back on a missed call's, and ⌘Q asking during a call. `mac/check.py`'s `calls` check; `-testTone HZ` sends a sine
    in place of the microphone and `-audioDump folder` records a call's tracks (Dev builds). Checked on the test VM
    against the lab, without and with the HPB, with a browser peer sending a tone: the sheet; joined, the peer's tile
    lit by its tone and the Mac's by its own, each side hearing the other (the peer measured 1001 Hz for the Mac's
    1000, the Mac's speakers at -28 dBFS, packets counted each way in the log); mute and unmute seen on the peer's
    page, held after 40 s; "You are muted" while the muted tone went on, nothing reaching the peer, Unmute from it;
    Leave seen on the server; the call bar and Join from it; Join on a group call's ring, Decline on a one-to-one's,
    Call Back on a missed call; ⌘Q's Cancel keeping the call and Quit leaving it on the server; the log naming the
    echo cancellation (`audio: echo cancellation ...`). The VM's virtual sound device refuses voice processing
    (`AVAudioEngine` error -10875 at start), so every call there ran AEC3. Still open:
    - **Not seen, only real hardware shows it:** voice processing running and its echo cancellation, ducking of other
      apps, the muted-speech listener, a device change during a call (USB or Bluetooth headset, AirPods' microphone
      switching to its call profile), the microphone choice and the speakers' menu with more than one device, ⌥Space to
      talk (held keys cannot be sent to the VM). `docs/echo-test-plan.md`'s Mac part is for the maintainer.
    Second half, video, screen sharing, the mini window and the incoming call panel, built (`feat/mac-calls-video`;
    ARCHITECTURE.md, "Video on the Mac"): the bridge builds `vox-call` with `video` and libvpx 1.17.0 from source;
    VideoToolbox's H.264 runs through the bridge's probe (`set_platform_video`, `vox_call::video::probe`, shared with
    Linux's probe), libvpx below it; the camera through `AVCaptureSession` with Settings' camera and the system's video
    effects; `-testCamera YES` sends colour bars and `-codecs h264,vp8` forces the offer (Dev builds). The call
    window draws the core's layout (waiting, one other with one's own tile in a corner, grid, one on the stage with a
    strip at its side or below; a click puts a tile on the stage, a peer's share takes it, fitted), with video tiles,
    numbered hands, the camera's button with its cameras and Video Effects…, Share Screen (`SCContentSharingPicker`,
    `SCStream`), Raise Hand, Grid or Speaker View in the title bar, More (Video Effects…, Show Mini Window), and Leave
    with End Call for Everyone… for moderators; the sheet before joining has the camera's preview and switch. Closing
    the call window during a call, or starting a share, leaves the mini window (who speaks with their video, mute,
    camera, back to the call, Leave; Stop while sharing); before joining it is Cancel. The incoming call panel rings
    with the app's own tone, from `Notifier.ring`, with Answer, Answer with Video and Decline (Join, Join with Video
    and Dismiss for a group's); the ring's notification gained Answer with Video. The Call menu runs every call command
    with the table's keys (⇧⌘O, ⇧⌘E, ⇧⌘Y, ⌥⌘1, ⌥⌘2), and Go To offers them (the bridge's `PaletteContext.call`) and
    runs a row's Call and Video Call. The call bar's green Join has a chevron menu beside it with Join with Video, and
    the toolbar's video button starts or joins with the camera on (in a call it turns the camera on and off).
    `mac/check.py`'s `video` check (the test picture, I420 to NV12 and back, H.264 encoded and decoded through
    VideoToolbox, the probe's lines, the sharing titles). Checked on the test VM against the lab with browser peers
    (`--video --camera 640x360@15`), on the internal signaling and through the HPB: the group ring's panel with Join
    with Video and Dismiss, the one-to-one's with Answer and Decline; the peer's video in its tile and the Mac's colour
    bars decoded on the peer's page (H.264 at 640x360 on the internal signaling, VideoToolbox in hardware both ways on
    the VM; VP8 through libvpx through the HPB, which offers no H.264); Camera off and on as the peer saw it, held
    after 40 s; the Mac's share of the whole display decoded by the peer (H.264 at 1108x720, VP8 through the HPB),
    the app's own windows, the mini window too, left out of it; starting it leaving the mini window, Stop from there;
    a peer's share large on the stage with the strip beside it, gone at once when it stopped; numbered hands; Grid and
    Speaker View with ⌥⌘1 and ⌥⌘2; the call window closed into the mini window, back to the call and Leave from it,
    seen on the server; End Call for Everyone… asking first and ending the call for all on the server; the call bar's
    Join and its Join with Video; the sheet's camera preview; a missing camera said in the sheet. Still open:
    - **Not checked on the test VM:** Show Mini Window from More; the window hidden rather than closed; Answer with
      Video on the ring's notification and the ring in the background; the call commands from Go To; Video Effects…;
      switching cameras, Continuity Camera and a real camera (the VM has none); full screen; the recording's state.
      After a Decline, a call started again at once does not ring until the list has seen the first end (the core's
      rule; it rang after about 50 s).
    - **The lab's large test cameras lag:** a peer's 1920x1080 camera over TURN on TCP, through the tunnel and the SSH
      forward to the VM, builds a queue, and its pictures arrive minutes late, even after it left (`--camera
      640x360@15` keeps it live). A late picture from a session that left no longer brings its tile back (the bridge
      drops what arrives from a session not in the call).
    - **Not built:** reactions in a call; the hand's toast; the grid's pages (the bridge hands the page and the count,
      the window shows the first page only); a share in a window of its own and zoom; the in-call and ringing Dock badges and menu bar rows (`Account.background` passes no call yet);
      calls following breakout rooms; live transcription; the controls hiding over video (built on Linux, with the
      rule in the core's `call_basics::controls_hide`).
    - **Copies:** each picture is copied between I420 and NV12 once each way; the decoder's own pixel buffers handed to
      the view, and the camera's to the encoder, without the copy, are open. VP9 and AV1 through VideoToolbox are not
      offered (H.264 alone; libvpx and the core's AV1 cover them in software).
    - **The ring** is the chosen ringtone ("Ringtones (both apps)", below). While the app is active the panel rings
      alone; in the background the notification is posted too, silently, so the call waits in Notification Center if
      the panel is missed.
    - **Settings changed during a call** apply to the next one, except devices, which apply at once.
    - **Without Ring in a Panel the ring is a banner** under the system's default style and goes after a few seconds;
      it stays in Notification Center with its actions until the ring ends. The ringtone rings with it, from the app;
      the banner itself is silent.
    - **The sandbox needs `network.server`** for WebRTC's UDP sockets; macOS asks for Local Network access at the
      first call that reaches a LAN address.
    - **macOS 27 deprecates** `installTap`, `connect(_:to:format:)` and `auAudioUnit` for throwing forms
      (`withAUAudioUnit`) that macOS 26, the app's oldest, lacks: `CallAudio.swift` keeps the old ones (warnings)
      until the oldest macOS is 27 or an `#available` branch is worth it.
13. **What the Mac adds:** the share extension, Spotlight's conversations, Handoff's link, Translate, drops on the Dock
    icon. App Intents with the Focus filter, and widgets, after the first release.
14. **Built: accessibility** (`feat/mac-voiceover`, 2026-12-25; docs/mac-design.md, "Accessibility"): new messages
    said as they arrive, from `vox_core::arrivals` through the bridge (its wording and gathering, which Linux uses with
    Orca), at low priority, for the conversation shown in the main window or the call's Chat inspector while the app
    is active and that window key, never one's own; the timeline's rotors (Messages, Unread, Mentions, Links, Files,
    AppKit's custom rotors). Heard with VoiceOver on the test VM, its caption panel read: the sign-in page, the
    sidebar's rows, a conversation, the composer (a reply, a file, sending), the message's actions in the
    accessibility tree, Go To, Settings, the details inspector, the ringing panel, a call with its Chat inspector, and
    the mini window. Fixed on the way: the ringing panel's captions read twice, the call window's chevron menus read as
    "Go Up", mute and "You are muted" not said, the reply and edit bar not said, files joining the shelf not said, Go
    To leaving the focus at the window, the details' and the sign-in page's headings, the account at the sidebar's
    foot three elements (and three Full Keyboard Access stops), and the pictures of the last account shown after a
    sign-out and a sign-in as someone else. Full Keyboard Access, Reduce Motion, Increase Contrast and Reduce
    Transparency on the VM: Tab's round in the main window; the call bar and the muted notice fade without sliding,
    the swipe snaps back at once, and the pills over call video are solid. Open:
    - **Fixed for 1.2.1: the sign-in page under VoiceOver:** Tab seemed to stay in the address field. The page opened
      with no control focused (seen with the address filled in at launch), so the first Tab only went into the field,
      where VoiceOver's cursor already was; the field has the focus as the page shows, and the first Tab goes on to
      Sign In….
    - **The composer's order for VoiceOver:** checked for 1.2.1 and not seen again: the accessibility tree and
      VoiceOver's own steps read the reply bar, its Cancel, the shelf, Attach, the field, Send and Emoji & Symbols in
      that order, with a reply and a file on the shelf or without; back from the field is Attach, forward is Send.
      Nothing changed; reopen with the steps if it comes back.
    - **Fixed for 1.2.1: long previews in the sidebar's rows** were read whole before "3 unread messages", and a
      preview ending in a full stop read "them.,". The core's row label (both apps) says the preview cut on a word
      after about 80 characters, with "…", and without its closing stop (`spoken_preview`, tested in the core).
    - **Call tiles:** fixed for 1.2.1, a tile's label says "camera on" while the person's camera is on ("Carol Weber,
      speaking, camera on"). Open: the stage's changes ("Carol Weber is sharing her screen") and the mini window's
      line beyond mute (a share, the end) are not said or not checked.
    - **Not driven on the VM:** VO-Command-Space (the actions menu; the VM's synthetic keys open the Character Viewer
      instead), so a message's actions were read from the accessibility tree; Reduce Motion's fades were not filmed.
    - **Fixed for 1.2.1: Go To choosing a conversation** left the focus at the window; the conversation opens with the
      focus in its composer, as ⌘L puts it (its messages where the person may not write).
    - **Seen once, not followed:** a "Cannot reach the server" banner for 13 s after Finder came forward.
15. **The release: the first Mac beta, 1.2.0-beta.1, is out** (2026-12-24; ARCHITECTURE.md, "Releases";
    the `release` skill). Apple silicon alone (the maintainer, 2026-12-24: Intel Macs are not supported), so the
    bridge, the app and the disk image are arm64. Built: `mac/release.sh` (the Release build signed with Developer ID
    under the hardened runtime, the login item helper inside, notarized with the App Store Connect key, stapled, in
    `vox-nubis-VERSION.dmg`, signed, notarized, stapled and checked); the release workflow's `macos` job, as Verso's
    (the secrets checked first, Linux alone without them; the signing keychain; the disk image signed for Sparkle and
    attached to the draft before `publish`; `dry_run` honoured) and its `pages` job; `ci/release.sh mac`, and
    `publish` writing and moving each cask's `on_macos` part; the macOS section of the notes; Vox Nubis's own Sparkle
    key (`VOX_UPDATE_KEY`; its private half the `SPARKLE_KEY_PEM` secret), `SUFeedURL` on
    `https://jakob.hviid.phd/vox-nubis/appcast.xml` with Sparkle's beta channel, and the page and feed
    (`site/build.py`, `pages.yml`); `mac/release-profile.py`, which makes the App IDs and the Developer ID profiles
    through the API key; `vm.sh judge` and `install-release`; `layout` holding the casks' Mac part to the build.
    - **Set:** all of the release's secrets, Verso's certificate, API key and team, and Vox Nubis's own
      `SPARKLE_KEY_PEM`, `MAC_APP_PROFILE` ("Vox Nubis Provisioning Profile", for the App ID `dev.hviid.VoxNubis`
      with App Groups) and `MAC_LOGIN_ITEM_PROFILE` ("Vox Nubis Login Item", for `dev.hviid.VoxNubis.LoginItem`),
      made in the developer portal, until 2027-12-07 with their certificate.
    - **Proven by 1.2.0-beta.1** (2026-12-24): GitHub Pages on, with the `github-pages` environment allowing `main`
      and the `v*` tags; the `macos` job on GitHub's runner (keychain, both profiles, notary, attach); the `pages`
      deploy at the tag, the feed at `https://jakob.hviid.phd/vox-nubis/appcast.xml` holding the item on Sparkle's
      beta channel with its signature; the `vox-nubis@beta` cask's `on_macos` part at 1.2.0-beta.1; on the test VM
      (macOS 27.2.1) `vm.sh install-release` judged the disk image and the app "accepted, Notarized Developer ID",
      macOS's first-open question said Apple had checked it, and the app opened at its sign-in page.
    - **Proven by 1.2.0-beta.2** (2026-12-24): an update through Sparkle on the test VM. 1.2.0-beta.1 from
      `install-release`, run from Applications, asked to check automatically, offered 1.2.0-beta.2, fetched and
      checked it, and relaunched as build 20261224.1341 with the drawn icon and the menu bar item. Found on the way:
      - **Check for Updates was always dimmed** in a release: the menu read `Updates.enabled` once, before the launch
        started the updater. Fixed after 1.2.0-beta.2 (the menu follows the model's observed `updatesOn`; checked
        with a Dev build given `-updateFeed`); the next beta carries it.
      - **The feed's notes for 1.2.0-beta.2 were 1.2.0-beta.1's** ("The first release of Vox Nubis for the Mac"):
        Sparkle's window shows them. Fixed for the next beta: a beta's macOS notes reach back to the last Mac
        release, beta or stable (`ci/release.sh mac`), not only to the last stable one, which there is none of yet.
        1.2.0-beta.2's published notes stay as they are.
      - **Sparkle named the running copy "1.2.0"**, without "-beta.1", as `CFBundleShortVersionString` holds only the
        numbers. Built as the maintainer decided on 2026-12-25 (ARCHITECTURE.md, "Updates with Sparkle"):
        `CFBundleShortVersionString` stays numbers only; the whole version is in the Info.plist's `VoxFullVersion`,
        which Sparkle's window (its version displayer) and About show; on the test VM a Dev build read `1.2.0-dev` in
        About and in Sparkle's window, offered an update and up to date.
    - **Proven by 1.2.0-beta.3** (2026-12-24): the two fixes above, on the test VM. 1.2.0-beta.2 from `install-release`
      offered 1.2.0-beta.3 with only what changed since 1.2.0-beta.2 in its notes, installed it and relaunched as build
      20261224.2106, where Check for Updates is enabled in the app menu. The first launch after `install-release` still
      asked Gatekeeper's "created by the app Safari" question once, although the quarantine was removed; a click on
      Open went on.
    - **1.2.0 released** (2026-12-25). 1.2.0-beta.4's `macos` job stopped after attaching its disk image: macOS's awk
      in a UTF-8 locale refused the subject "⌘⌫ forgets a Go To row" in `ci/release-notes.sh`, so `publish` was held
      back; fixed (awk in the C locale, checked on the build Mac), its draft deleted, its tag left. 1.2.0-beta.5 passed
      every job. Before it: the internal build on the GNOME VM against the lab (sign-in, a withheld forward and a
      shared one, a group's ring named, a call with its Chat panel, leaving and 40 s on). On the test VM, 1.2.0-beta.3
      from `install-release` was offered 1.2.0-beta.5 with the Mac's notes since 1.2.0-beta.3, installed it,
      relaunched, and About read "Version 1.2.0-beta.5 (20261225.0634)"; Check for Updates enabled. Then 1.2.0 from
      the same commit: Latest on GitHub, both casks on 1.2.0 with the stable cask's first `on_macos` part, the page's
      pages job "the Mac 1.2.0, 1 update(s)". The casks then took KRunner's plugin and the search's D-Bus service
      (Exec rewritten to the prefix's `vox-nubis --search-provider`), checked in the GNOME VM from a tap of the
      change: installed, the README's GNOME provider file added, GNOME's and KRunner's D-Bus calls both found a
      conversation through the activated provider, and uninstall took both files away. They reach a 1.2.0 already
      installed only at the next release or a reinstall.
    - **Fixed for 1.2.1, found on the way:** `install-release` copied the app by shell, so its first run was
      translocated (quarantine without a Finder move): `vm.sh quit` and `start` missed it and Sparkle's Check for
      Updates was greyed. `judge` clears the copy's quarantine once Gatekeeper accepted the image and the app (the
      verdicts printed first), and `quit` and `start` also match a translocated copy. Open: the update window's
      and the release's notes are the commit subjects, and some read as the developers' ("Every text of the app
      through tr()", "One open conversation shown in two places runs on one driver"); recommend subjects written for
      users where they reach the notes, or a scope that keeps them out.
    - **Not proven yet:** signing in and a conversation on the released build (only the Dev build has); the login item from
      the released build; the stable cask's `on_macos` part (written at the first stable release with the Mac). A
      `workflow_dispatch` dry run needs the workflow on `main`, which it reaches with the next stable release.
    - **The app's icon** was the blank placeholder in 1.2.0-beta.1; the drawn icons (M3 step 9, Grey and Sky) ship from
      1.2.0-beta.2.
    - **Not built:** a smoke test that signs the release in on the test VM, as Verso's `vm.sh smoke`; `SHA256SUMS`
      holds Linux's files alone (the disk image is signed and notarized, and its digest is on the release).
16. **Built: videos and sound files** in a player of the app's own (docs/mac-design.md, "Videos"; ARCHITECTURE.md,
    "Playing videos"): an `AVPlayerView` window opened by a click or Space on the card or Play in the message menu,
    with Save to Downloads, Save As… and Open With… in its toolbar; an `AVURLAsset` on `vox-file://` whose resource
    loader answers from the bridge's `FileSource` (ranged reads, a recent-bytes cache, a few readers kept open); the
    core's `playing` rules for the rest. WebM, Matroska and Ogg are said on the card ("Opens in another app") and in
    the window with Open With… (option 1; one switch, `playing::plays_here`).
    - **Checked on the test VM** (2026-12-24, Big Buck Bunny, CC-BY): an H.264 MP4 and an HEVC MOV playing; a
      1.45 GB MP4 with its index at the end ready in 0.4 s after 3.8 MB, a drag to 18 minutes playing within 2 s
      (one range from byte 1,289,420,800, nothing between read), 241 MB read in 58 ranges by its close; an MP3
      playing; WebM and MKV saying why with Open With…; Save to Downloads from the window; closing mid-play leaves
      no read running.
    - **Decision open for the maintainer:** WebM, MKV and Ogg (option 1 built; recommended: keep it, no second media
      stack).
    - **Not checked:** a video's preview tile from the server (the lab makes none), a server without ranges (the
      lab answers 206; the fetch-first path is in a unit test only), picture in picture, full screen, media keys,
      AirPlay, VoiceOver in the window, Open With… on WebM with an app that plays it (the VM has none, so it lists
      "No Apps"), and the microphone prompt the VM shows on the first play (its one audio device records and plays;
      not seen on a real Mac).
    - **Not built:** a first-frame picture where the server has no preview; Open With… and a drag out of a large
      video still fetch it whole (trimmed at the next start to the core's limits).
    - **Built since: a voice message's player in its bubble** (`feat/mac-gaps-2`; docs/mac-design.md, "Videos"), as
      Messages draws one, on the core's `playing::voice_message`. Checked on the test VM with voice messages posted
      as lab users through Talk's attachment endpoint (an MP3 and a WAV spoken by macOS's `say`): the waveform and
      length showing as the rows came, playing with the time left counting down, back to its length at the end, a
      second one stopping the first, pause and a click on the waveform moving it while paused, one's own in light
      (white on the accent), Play from the message menu, an M4A and an Ogg as file cards (Talk sent them as plain
      files), each still so after 40 s. With the drops round: one playing stops as another conversation opens, and
      shows its length again on coming back.
    - **Not checked:** VoiceOver on the player, Space on a focused voice message (keys on the VM are lost), the sound
      itself (the VM's audio is virtual), a voice message in a conversation window of its own.
17. **The first beta's review: the chat drawn as Messages' on macOS 27, and its bugs** (`feat/mac-imessage-design`,
    2026-12-24; docs/mac-design.md, "The sidebar", "The timeline", "Reactions", "The hover bar", "The composer"; the
    maintainer's reference shots of Messages). Built: the favourites as a grid of pictures, rows with the name in bold
    and two lines of preview (their unread mark is step 18's count); the conversation's picture and name centred in the toolbar, opening the
    details; one's own bubbles solid in the accent under white text (each accent darkened to 4.5:1), tails, runs packed
    close, 15-point text; times outside the bubbles (a centred line after a 15-minute pause, the hover bar's time, the
    tooltip, atop the message menu) with Read and Delivered under one's own; reactions as badges on the bubble's
    corner; the composer's 30-point buttons and 36-point field; the Character Viewer opened at its button; the
    timeline's first row clear of the toolbar. The bugs: the time cut off at a bubble's foot; ⌘K's field without the
    focus; setting a status on a server without user_status said "no longer on the server" (the core's, so Linux has
    the fix: "No statuses on this server"); Paste from Clipboard in the + menu and the conversation's picture menu;
    the menu bar item on by default; the app ending itself with its window closed (automatic termination); Settings'
    Video Effects… showing nothing; and the App Icon choice, Grey or Sky. Checked on the test VM, light and dark:
    each of these but Video Effects.
    - **Not checked:** Video Effects… and Mic Mode… (the VM has no camera); "Describe an Emoji" in the Character
      Viewer (the VM shows "Search", likely as it has no Apple Intelligence); VoiceOver over the favourites grid and
      the centred title; Increase Contrast's outline on the solid bubbles.
    - **Not built:** the soft edge Messages draws where the timeline runs under the toolbar (macOS 27's scroll edge
      effect does not reach the `NSScrollView` inside SwiftUI; a mask and a gradient drawn over it showed nothing);
      reordering favourites by dragging outside Manual sorting.
    - **Seen, not fixed:** after a scroll, a row the pointer crossed can keep its hover bar until the pointer moves
      again; the App Icon tile and the Dock show Grey's light rendition in dark mode (the bundle's icon as Finder
      draws it); once, Go To showed one person's picture on a group (a picture cache question older than this round).

18. **Presence dots and unread capsules, the same on both apps** (`feat/presence-unread`, the maintainer's decision
    of 2026-12-24; DESIGN.md, "Presence and unread"; docs/mac-design.md, "The sidebar"). A dot on a picture is
    presence only; unread is a count. Built in the core: the palette (light and dark, each dot at 3:1 or more on both
    apps' backgrounds, its mark at 3:1 on it, held by tests), the marks from 14 points, busy red like do not disturb
    with the bar telling them apart (`vox_core::statuses`), the capsule (`vox_core::sidebar::Capsule`: the count,
    "99+", "@"; the accent while it alerts), the status said after the name (`row_label`), and the statuses Go To
    knows for people (`palette::sources::Members::status_of`). Linux: the dots' colours as style rules from the core
    (`statuses::css`), rings in the colour behind (sidebar, card, dialog, popover), dots in the people picker and Go
    To, the capsule and the bold last message in rows and Go To, the conversation's picture in the header bar (a
    one-to-one's with the dot), and the read state on one's own newest message alone (`vox_core::rows::state_shown_on`;
    the pending clock and the failed mark stay on each). Bold differs on purpose: on Linux it means unread; on the
    Mac every name is bold, as in Messages, and Messages' gutter dot marks unread. The Mac: the core's palette and marks
    (`status_look`), the picture cut away as the ring, unread as Messages' gutter dot (the maintainer, 2026-12-24,
    after the capsule was first built: blue while it alerts, grey otherwise, "@" for a mention, no count in rows; at
    the grid's upper left, the call's handset moved to its upper right), dots in Add People, New
    Conversation and Go To. Checked on the GNOME VM against the lab, light and dark: each colour in rows, a group
    without a dot, the capsules (blue, grey on Mentions Only and with notifications off, "@", "99+"), Participants,
    Add People, New Conversation, Go To's one-to-ones and a person from the server's search, the account's dot
    (invisible grey, do not disturb's bar), a peer's change to Do Not Disturb and back followed within 20 s, and
    what Orca reads for a row ("Cai Berg, Busy, 14:12: ..."); Talk sets busy with "In a call" while one is in a call.
    Also on the VM: the header's picture with a one-to-one's dot and a group's without, one tick on one's own newest
    alone, two once read, the tick moving to a new message sent, and Orca saying "Sent" on the newest alone.
    Checked on the macOS test VM against the lab, light and dark (`check.py` passing): the grid's marks (check,
    handset, bar), groups without a dot, unread as the capsule first built (since replaced by the gutter dot, below;
    Mark as Unread brought it back), the cut-out ring over the sidebar and a chosen row, the toolbar picture's dot (a group's
    without), Participants, New Conversation and a Go To person, a peer's change to Do Not Disturb and back within
    40 s, and VoiceOver's words for the grid and the rows ("Cai Berg, Busy, 6.12: ... 1 unread message").
    - **The Mac's unread as Messages' dot** (the maintainer, 2026-12-24): reviewed against the code (the badge counts
      conversations, not messages; an inactive selection is light, so the dot is white only on a highlighted one; the
      accent is the person's, so the quiet state is a hollow ring, told apart by shape; the grid's mark is cut into the
      picture); `check.py` passing. Checked on the macOS test VM against the lab, light and dark: the gutter's
      filled dot while a conversation alerts and hollow ring otherwise (Mentions Only with plain messages,
      notifications off), "@" for a mention, the grid's marks at the upper left cut into the picture beside a presence
      dot and a call's handset, white only on a highlighted selection (the accent on an unfocused or inactive one),
      the count in the tooltip, Mark as Read and Mark as Unread holding after the server's echo, and VoiceOver's
      words ("Design review, 8.09: ... 2 unread messages, mentioned").
    - **Not checked yet:** on the Mac, Add People, Go To's "@" and "99+" capsules, the account's invisible and do not
      disturb dots; on Linux, the pending clock (sending was too quick to catch).
    - **Open:** a person's status in Go To is as last told (their conversations' participants, the server's search),
      not followed live.

Still open from the design: everything it marks unverified, to be checked on the macOS test VM (it was off while the
design was written): CallKit's absence for native Mac apps in practice, a panel over full-screen apps, the screen
picker without the Screen Recording permission, what `INFocusStatusCenter` reports to a Mac app and whether it asks for permission, the
Dock badge and the system's Badges switch, `inspector` at narrow widths, context menus' icons on macOS 27, which
Talk versions before 25 filter message search by person and conversation (Talk 25 does), whether Talk's push proxy could serve a third-party
Mac app, and how Messages, FaceTime and Mail look on macOS 27. Decided by the maintainer and still to come: more
than one account (M2).

### Thread rename and Reply Privately on the Mac

**Built** (`feat/mac-thread-reply`; docs/mac-design.md, "Threads" and "The message menu"), on the bridge's calls, with
`ThreadItem.renamable` added so the Threads popover knows each row's rename without a request per thread. Checked on
the test VM (macOS 27.2.1) against the lab server (Talk 25), with a second lab user driven through the API:
- **Renaming a thread** in place: Rename… in the pane's Thread Menu and in the popover row's context menu, a double click
  on the pane's title. Checked: renamed from the pane (the server had the new title), the core's "Give the thread a
  title." under an emptied field with Return keeping it, Escape leaving the title as it was, renamed back from the
  popover's row (the open pane following), the peer's rename followed by the open pane within 4 s and still right
  after 40 s, and no menu on the peer's thread for a member who is not a moderator (row and pane); light and dark.
- **Reply Privately** in the message menu and the Message menu (dimmed on one's own message): the one-to-one, which did
  not exist, made and opened with "Replying privately to Ben Thread: ..."; the reply sent with the group's message as
  its parent; the quote "Ben Thread in Budget team", whose click opened the group at the message; the peer's answer
  seen after 40 s.

**Not done or not verified:**
- Not tried on the Mac: VoiceOver on the rename field and Reply Privately, a click outside the field renaming, a rename
  refused by the server, a private reply from a conversation in a window of its own, Send Later and a file as a
  private reply (as on Linux, Talk's schedule takes no `replyToToken`).

### Proposed from the feature parity list

Gaps `docs/parity.md` found, each proposed for a step, **for the maintainer to decide**:
- **Both apps:**
  - Recording a voice message (MP3 or WAV), after the video player, the recording's rules in the core.
  - Captions on files: whether to send them as Talk does (M2, "Left open from the Talk compatibility round"); fine to
    keep as is until decided.

### Parity follow-ups on the Mac

What Linux has and the Mac should have too, small, from reading `docs/parity.md` against both apps before
1.2.0-beta.2:
- **Settings in Go To:** the Mac's Settings rows (the core's `settings_rows`, which name them alike on both) and
  Privacy's Forget What Go To Has Learned as Go To's rows, a row opening Settings at its tab with the row in focus.
- **Copy Link while the browser signs in,** beside Open the Page Again and Cancel, as Linux's waiting block has it,
  for a browser on another device.

### Mac follow-ups: message hits, HEIC, scheduled, Go To, a call's end

**Built** (`fix/mac-followups`), each checked on the test VM (macOS 27.2.1, signed Dev) against the lab server
(Talk 25), with lab users driven through the API, a recheck after about 40 s and the reverse action:
- **The sidebar's message hits** page on past 25 as the list reaches its last hit; a hit (click or arrows coming to
  rest) opens its conversation at the message. Checked with 40 hits; clearing the search selects the open
  conversation's row again.
- **A HEIC the server cannot preview** shows as a picture: the bridge downloads and decodes it (up to 40 MB,
  `vox_core::pictures::heif_without_preview`), in the bubble, Quick Look and Shared.
- **The open list of scheduled messages** reads the server again every 60 s (`scheduled_read_every`), so another
  device's new or cancelled message shows; not while editing or cancelling.
- **Reply Privately and Show in Conversation** in Go To's actions on a message hit; a private reply taken back while
  waiting to send comes back to the composer still private.
- **A call ended for everyone** on the internal signaling ends on both apps when the signaling's list has everyone out
  of the call after being in it (`vox_call::controller::Controller::ended_for_everyone`). Measured on the Mac: 1.5 s
  after the moderator's request, the internal signaling's poll answering after about 1.5 s; it took 8 to 25 s before,
  waiting for the room's refresh.

**Not done or not verified:**
- VoiceOver on Go To's message actions.
- From a conversation in a window of its own: a message hit, a HEIC, Go To's Reply Privately.
- Paging the hits by keyboard alone (paging was checked by scrolling); a HEIC over 40 MB (should stay a file card);
  the scheduled list's re-read while editing; Reply Privately from Go To on one's own message.
- The call fix on Linux: the shared code's tests pass, but no call was ended on the GNOME VM. Under 1 s would need the
  internal signaling's poll to answer sooner, which is the server's.
- Once, during the HEIC check, "Cannot reach the server" showed for 30 s and went by itself: the known, unexplained
  banner.

### Archived conversations and the details sidebar (both apps)

The design review's items 4.1 to 4.4 and 3.1 to 3.3 (agreed with the maintainer on 2026-12-25).

**Built** (`feat/archive-details`), checked against the lab server (Talk 25) on the GNOME VM and on the macOS test VM
(27.2.1, signed Dev), light and dark, English and Danish, with lab users driven through the API, a screenshot after
each step, a recheck after about 40 s and the reverse action (pictures in `Default/shots/archive-details/`, outside
the repo):
- **One feedback for every archive** (4.3): Linux toasts "Archived" with Undo; the Mac shows nothing and offers
  Edit > Undo Archive (⌘Z), as Mail. No archive turns a setting on or shows a note (`archivedBefore` is read for the
  connect default alone). Unarchive on New Messages is in Preferences (General) on both.
- **The Mac's filter** (4.1), as Messages for Mac: a toolbar button over the sidebar beside New Conversation (All
  Conversations, Unread, Archived, each with its symbol) and the same in View under Show; Unread or Archived list
  their rows under a title with Show All; Archived's attention badge rides on the button; nothing folds at the list's
  foot. ⌃⌘A archives. `ConversationSections.unread` comes from the core (`sidebar::Sections`).
- **Linux's Archived row pinned** (4.2) under the list, above the account, with its attention badge; it opens the
  Archived page as before.
- **An open archived conversation says so** (4.4): Linux's header subtitle starts "Archived ·"; the Mac has a glass
  bar under the toolbar with Unarchive. Sending a message there unarchives through Talk's endpoint, in the core
  (`conversations::unarchives_on_send`, from `AccountDriver::timeline_newest`), so both apps do it alike.
- **Archive Conversation beside Leave** (3.3) at the details' foot (Unarchive Conversation when archived), on Linux
  in the place of a switch.
- **Moderation apart** (3.1, 3.2): the Mac's inspector has a fourth tab, Settings, for moderators only (the
  conversation's settings, guests, Clear History and Delete); Info keeps notifications, the link for members while
  guests may join, Archive and Leave. Linux's first page has Conversation Settings for moderators only, and for members
  Copy Link while guests may join, then Archive and Leave; Clear History and Delete stay on the moderators' page.
  Shared rule: `details::Offers::moderation`.

**Not done or not verified:**
- VoiceOver on the Mac's filter button and its badge, and Orca on Linux's pinned row (their names are set, not heard).
- A message of one's own sent from another device while the archived conversation is open here also unarchives it
  (the rule sees a newer message of one's own); not tried.
- Unarchive on New Messages set to Mentions Only was not tried (Off and All Messages were, on both).
- The Mac's Archived list emptying while its conversation stays open (after Unarchive or a sent message) keeps the
  filter on Archived; Show All is the way back. Not changed.
- Narrow windows: Linux's pinned row with the sidebar collapsed, the Mac's filter with the sidebar at its narrowest.

### Threads that are never missed (both apps)

The design review's items 1.1 to 1.5 and 2.1 to 2.3 (agreed with the maintainer on 2026-12-25).

**Built** (`feat/threads-attention`), checked against the lab server (Talk 25.0.10) on the GNOME VM and on the macOS
test VM (27.2.1, signed Dev), with lab users (one signed in, one replying through the API), a screenshot after each
step, a recheck after about 40 s and the reverse action (pictures in `Default/shots/threads/`, outside the repo):
- **Read when seen** (1.1): a thread's reply is read when its summary is on screen or its thread view is open in the
  window in front (`threads::Seen`, `newest_at_foot`; ARCHITECTURE.md, "What is new in a thread is the view's"). An
  off-screen reply stayed unread and marked; the sidebar row kept its count while a newer main message was read.
- **The mark** (1.2): a dot and "2 new replies" on the summary (`ThreadItem.unread`), and the thread's title on it
  and on an "In thread" reply (2.3).
- **The pill** (1.3): "New reply in Release date" at the timeline's foot, given room so it covers no message; a click
  goes to the summary and opens it there, which reads it.
- **The entry point** (1.4): the Mac's toolbar Threads button counts in an accent capsule, its popover's rows bold
  with a dot; Linux's details panel has a Threads row with the count.
- **Following** (1.5): a bell on the Mac's pane and on Linux's thread page, Default, All Messages, Mentions Only and
  Off (`set_thread_notification_level`). Checked by notifications through the API: Off kept a thread reply from
  notifying while a main message did; Mentions Only notified only the mention; Default notified again.
- **Linux's threads in the details panel** (2.1): Threads row, Threads page, a thread's page, pushed in the panel's
  navigation view; the conversation menu's Threads opens it there.
- **The thread view draws messages as the timeline does** (2.2): Linux reuses the timeline's rows, the Mac
  `MessageRow`; neither quotes the thread's first message; older replies past 100 load at the top.
- **Fixed on the way:** the thread page opened at its top (it opens at its newest); the Mac's toolbar count missed a
  conversation opened after the window drew (it reads an observed store, `ThreadCounts`); the Linux list row lost a
  thread's count when a newer message was read (`AccountList::threads_unread` keeps a floor).

**Not done or not verified:**
- What was seen is kept in memory: reopened, Talk's marker decides (a reply passed by it reads as read).
- Talk 25 notifies a thread set to Off or Mentions Only anyway where the conversation's level is Default and the
  server's group default is all messages (ARCHITECTURE.md, "Pins and threads are messages too"); a server issue, not
  reported upstream yet.
- Narrow windows (Linux's panel as an overlay, the Mac's pane at its narrowest), Orca and VoiceOver on the pill and
  the counts (their names are set, not heard), the Mac in Danish, and the Mac's "In thread" line on screen.
- Linux's view went back to the foot a few seconds after a pill click twice, early in the round; its cause was not
  pinned down. It did not come back in three later runs, nor in one after the click was made to count as the
  person's own move (`go_to_thread` sets `handled`), opened without any input as those two were.
- Proposed next: a conversation row's preview naming the thread (design review 1.6) and a view of threads across
  conversations (2.4).

**Decisions taken in the round, for the maintainer to confirm:** (1) the thread view does not move Talk's read
marker, only the view's `Seen` (recommended: keep; moving it would read every main message under the thread's newest
reply); (2) a thread set to Off still shows its marks in the app (recommended: keep; Off is about notifications);
(3) the Mac's count sits inside the toolbar button, as the call window's Chat button, not as a `.badge` (recommended:
keep).

### The palette and keyboard areas (both apps)

Agreed with the maintainer on 2026-12-23 (step 5b above). Being built on Linux (`feat/palette-linux`), steps 1 to 9
of the build order; the Mac's part (steps 10 to 13) after it. The design, with the agreed decisions at its top, is
`docs/palette.md`: prior art, the generic guidelines, Vox's inventory judged entry by entry, behaviour, the shared
crate (`quickpick`), both platforms, the keyboard areas, the system's search later, and the build order.

**Decided by the maintainer** (2026-12-23, on the design's questions; `docs/palette.md` follows them):
1. **Enter on a person with no one-to-one opens an empty composer** for them; the conversation is made with the first
   message. No conversation is created from the search list.
2. **Destructive commands learn like any other**, not pinned low: a hard "never rises" rule would sink Delete under
   anything else that matches "trash". The safety is the confirmation, always. They stay out of the list shown before
   anything is typed.
3. **Call commands show only while in a call** (the "applies now" rule), with their keys.
4. **What the palette learns is per device, not per account:** it is one person, with the same habits. Sign Out keeps
   it (places of a removed account are dropped); Forget in Privacy clears it.
5. **The English title also matches in a translated app** (not the aliases).
6. **⌥⌘F on the Mac,** left to my judgement: focuses the sidebar's field where it shows (Mail's and Messages' key for
   their search field), and opens message mode where it does not.
7. **The search button opens the palette:** on Linux, the sidebar's search button (and type to search) opens Go To,
   so mouse users reach the same thing in the right context. On the Mac the sidebar field stays, because macOS's own
   Messages and Mail search in their sidebar, in place; it shows the palette engine's own rows (the same results for
   the same text, "Search messages for" included) in the sidebar, while ⌘K opens the card. One engine, two
   presentations on the Mac, each native; a field that turns into a pop-up card would not be. To be looked at again
   with the macOS 27 design pass's screenshots.
8. **The name is "Go To".**
   Also decided: **Alt+1 to Alt+4 jump to the sidebar, messages, composer and details on Linux** (F6 is a bad key on
   laptops, behind Fn), with Ctrl+L kept for the composer, F6 kept as the secondary, and "Go to Sidebar" and the rest
   as palette commands showing their keys. The Mac picks its own in its palette step (⌘1 to ⌘9 are favourites there;
   ⌃1 to ⌃4 likely).
9. **Raise Hand on the Mac: ⇧⌘Y.**

**Built:** step 5, keyboard areas on Linux (`areas.rs`; DESIGN.md, "Keyboard shortcuts"): F6 and Shift+F6 round the
sidebar, the messages, the composer and the details; Ctrl+L to the composer; Escape in the messages to the composer;
a character typed in the messages goes into the composer with the focus. No message keys added: `docs/palette.md`
lists none for Linux. The shortcuts dialog lists the new keys. Checked on the GNOME VM (GNOME 50, libadwaita 1.9.4),
a screenshot after each key: F6 round all four areas and back with Shift+F6, the timeline coming back to the message
focused last; Ctrl+L from the sidebar, the messages and the details; Escape from a message; "Hello" typed on a
message, its first letter kept; collapsed to one page, F6 skips the hidden sidebar and Ctrl+L brings the conversation
forward; F6 and Ctrl+L do nothing over the shortcuts dialog. Not broken: Enter on a message opens its menu (a letter
typed in that menu stays there, Escape closes it onto the message), Up in an empty composer edits, the mentions
popover's Down and Escape, Alt+Up and Down, F9, the find bar's and the sidebar search's Escape. Orca 50 (its debug
log) says each area as it enters it: "Conversations, List with 67 items, Lab group, 14:54...", "Messages, List with
11 items, Alice, 14:51. Who reacted check...", "Message Lab group, text", "Conversation Details, List with 3 items,
Participants".

**Step 7's groundwork, built on Linux** (`feat/settings-rows`; ARCHITECTURE.md, "Settings found by name"): the
catalog of settings in `vox_core::settings_rows` (23 rows over the six pages, each with its id, page, title, keywords
in English and Danish, platforms and when it shows), Preferences' rows named by it and held to it by a test both
ways, and the action `app.preferences-row` that opens Preferences at a row, scrolled to it, focused and lit for two
seconds, whether Preferences were open or not. Checked in the GNOME VM. Still open for step 7:
- **Forget What Go To Has Learned** (step 9) gets its row and id in Privacy when it is built.
- **The Mac's rows and titles, done** with its Settings (M3 step 9): its own rows (Stay in the Dock without a Window,
  Ring in a Panel, Video Effects…, Mic Mode…), its own names for shared ones (Open at Login, Show in Menu Bar, Show
  in Color, Ring, Allow Notifications), its tab names (Accounts, Audio and Video) and its group (Menu Bar Icon).
- **Titles that say little alone, done** (`feat/goto-fixes`): the catalog names the group of a row whose title says
  little alone (`SettingRow::group`: Sounds for New Messages and Incoming Calls, Top Bar Icon, System Tray Icon on
  Plasma, for Colour), Go To shows it before the page ("Top Bar Icon · Appearance", "Sounds · Notifications"), and
  Preferences titles those groups from the same `Group`; the Mac's own group names are `Group::mac_title`.

**Built on Linux** (build order, `docs/palette.md` section 9):
1. `quickpick`'s folding and matching (ARCHITECTURE.md, "The palette's engine"), checked by unit tests: Danish and
   German names both ways, initials, words in any order, aliases as word starts, members for two words, highlights.
2. Ranking and the store, checked by unit tests with a fixed clock (tiers, frecency and its decay, learned picks,
   destructive entries learning but out of the empty list, the stable order, appending, the file's atomic write, an
   unreadable file set aside, the limits) and a speed test: 2,300 entries in under 1 ms per keystroke.
3. Vox's sources in `vox_core::palette` (conversations, one row per person, members for two names, same names told
   apart, the server's people), and `sidebar::matches`, `quick_switch`, `forward::targets` and the people picker's
   order on the engine, the bridge's API unchanged; checked by unit tests. What Go To learned is kept on Linux in
   `$XDG_DATA_HOME/vox-nubis/quickpick.json` (0600), through Sign Out.
4. The command registry (`vox_core::palette::commands`, `quickpick::Registry`): the inventory's commands with their
   keys per platform and "applies when"; unit tests hold the alias rules for both platforms and what applies in a
   few contexts. Linux's accelerators and shortcuts dialog read the table; Ctrl+Shift+K is Search Messages.
6. Go To on Linux (`palette.rs`; SPEC.md and DESIGN.md, "Go To"): Ctrl+K, the sidebar's Search and type to search
   open it (the sidebar's own filter is gone); places, people, the server's people below the rest, `>` for commands,
   "Search messages for" last; a person without a one-to-one opens an empty composer (`person_composer.rs`); each
   Linux command runs as its menu item does (a test checks each has a case). Checked by the gate's unit tests (bold
   letters, type to search's keys, every command runs). Checked on the GNOME VM (GNOME 50, Orca 50.3) as `peer80`
   with 37 conversations named in Danish (æ, ø, å), two users named Jens Hansen and three archived conversations,
   a screenshot after each step: the empty list (recent first, the open conversation left out, the two Jens Hansens
   told apart by user id); "aarhus" finding Århus kontoret; "soren bjorn" finding Ærø sommerhus with "Søren Ærø Kjær
   and Bjørn Aagaard are in it"; type to search from the list ("aero", its first letter kept); "jens" with the second
   Jens Hansen added from the server below the one-to-one, the selection not moving; Enter on him opening the empty
   composer, and the first message creating the one-to-one, opening it and sending (the sidebar showing it at once and
   after 40 s); `>` listing the commands, Go to Sidebar first once used; Add to Favorites and back with Remove from
   Favorites, both rechecked after the server's echo and after 40 s. Orca (its debug log, with a silent speech server:
   speech-dispatcher hangs in the VM) said, the focus staying in the field: "Go To dialog", "Go to a conversation,
   person or command entry.", then "Mette Østergaard, Conversation, 1 unread message" for the first row, each row as
   Down moved ("Jürgen Größe, Conversation, 1 unread message"), the top row after typing ("Jens Hansen, Conversation,
   1 unread message"), "1 more result" when the server's person came, and "Jens Hansen, Person, peer85" on Down.
   Found and fixed in the VM: the first opening's focus was not told to Orca (the entry is now focused again once it
   shows), the first row's announcement was cut off by the focus change (now said 300 ms after opening), and letters
   scattered across words matched too much ("jens" found Jürgen Größe, "karo" Keyboard Shortcuts).
- Alt+1 to Alt+4 on Linux (the maintainer's addition): straight to the sidebar, the messages, the composer and the
  details (`areas.rs`, `Window::go_to_area`), read from Go To's table, where they are Go to Sidebar, Go to Messages,
  Go to Message Field and Go to Details; listed under General in the shortcuts dialog. F6 and Ctrl+L stay. The Mac
  picks its own area keys in its palette step (⌘1 to ⌘9 are favourites there; ⌃1 to ⌃4 is the likely choice).
  Checked on the GNOME VM, a screenshot after each key: Alt+1 onto the open conversation's row, Alt+2 onto the last
  message, Alt+4 opening the closed details onto Participants, Alt+3 into the composer (Orca: "Message Jens Hansen
  text"); Go To's "side" showing Go to Sidebar with Alt+1, and Enter on it focusing the row. Alt with a digit binds
  nothing else in the window (no tabs; mnemonics are Alt with a letter). Checked later in a narrow window (420 px,
  collapsed): Alt+1 bringing the sidebar forward onto the open conversation's row, Alt+2 the conversation onto its
  last message, Alt+4 the details over it onto their first control.
7. The settings in Go To (`palette::sources::settings` over `settings_rows`, `feat/settings-rows`'s catalog): the
   rows `preferences::shows` says show now, the page as the detail line, the English title matched too; picking one
   opens Preferences at it (`preferences::show_row`). Commands and the catalog share one `Platform`, and the
   commands' aliases moved into the catalog's "keywords" context; a test holds the alias rules over both (it caught
   Go to Details' "panel", Top Bar Icon's keyword, now "pane"). The detail line is the page, where the window opens,
   after the group for a title that says little alone ("Colour" says "Top Bar Icon · Appearance", above). Checked on
   the GNOME VM: "mic" showing Microphone with Calls under it (Orca: "Microphone, Setting, Calls"), and Enter opening
   Preferences on Calls with the Microphone row focused and lit (Orca: "Microphone combo box System Default.").
8. Message mode on Linux (`vox_core::palette::messages`, `Mode::Messages` in `palette.rs`; `search.rs`'s dialog is
   gone): Ctrl+Shift+K (the timeline's selected text as the term), Ctrl+Shift+F unlisted, and the main list's last row
   carrying the text over; the "Messages" chip; the open timeline's messages at once, the server's below after 250 ms,
   pages of 25 as the selection nears the end, each message once; Enter going to the message with the composer
   focused; the notes for too little typed, none found and not connected; Backspace in the empty field back to the
   main list. Unit tests: words found at word starts and anywhere (`Pattern::find`), newest first, the excerpt cut
   around the first word with the words marked, threads said, system and deleted messages left out, the server's
   author and excerpt, each message once, two letters. Checked on the GNOME VM against the lab's Nextcloud (36
   messages posted by the conversations' members: "budget" in six, "kvartal" thirty times), a screenshot after each
   step: Ctrl+Shift+K empty ("Type two letters to search", not selectable); "budget" with Design review's two loaded
   messages first, "Searching the server…", then the server's below, the word bold in "Budgettet"; "kvartal" with 25
   rows, Page Down near the end bringing the next page (punkt 6 to 2) below, no message twice; Enter on a server
   result opening Økonomi og budget with the composer focused, and on a loaded one lighting it in Design review;
   "zzqx" saying "No messages found"; a word selected in a bubble and Ctrl+Shift+K searching it; Backspace twice
   back to the main list; "budget" in the main list, then its last row, in message mode with the text; Ctrl+Shift+K
   from the main list to message mode with the text, Ctrl+K back, Ctrl+K again closing; the network turned off in
   the VM (the Offline banner) showing the loaded messages and "Not connected: only messages already loaded are
   searched", and the server answering again once it was back. Orca said "Search messages" on the switch, each
   result as one line ("Design review, Søren Ærø Kjær · 17:00, Budgettet for Q3 er godkendt."), "24 more results"
   and "4 more results" as pages came, "Type two letters to search" and "No messages found". Found and fixed in the
   VM: messages outside threads said "In a thread" (the server sets a thread id on every message; `Message::thread`
   decides now); the note row was selected (rows with only words cannot be now); Ctrl+K and Ctrl+Shift+K did nothing
   while the dialog showed (it handles them itself now). Rechecked with step 9's build: Orca says "Not connected:
   only messages already loaded are searched" after the first result.
9. Actions, filters, confirmation and Forget on Linux: Tab, or → at the field's end, shows a row's actions under its
   name (`sources::row_actions`: a conversation's Open, Call, Video Call, Details, Search Messages Here; a person's
   Chat, Call, Video Call, Conversations with, Messages from); ←, Shift+Tab or Escape go back, the row still
   selected. Search Messages Here and Messages from narrow message mode with an "In:" or "From:" chip, gone with
   Backspace at the field's start. Conversations with lists the one-to-one and the groups seen with the person,
   then asks the 30 most recently active groups not seen for their members and adds those holding them. Leave and
   End Call for Everyone now name the conversation ("Leave “Design review”?"), as Delete did. Ctrl+Delete forgets
   a row of the empty list. Preferences, Privacy has Forget What Go To Has Learned (asks, then empties the store;
   `settings_rows`' `ForgetGoTo`, so Go To finds it), and Privacy always shows. The shortcuts dialog has an "In Go
   To" section. Unit tests: the actions per kind of row (calls only where one can start), the conversations with
   someone, the groups asked about. Checked on the GNOME VM, a screenshot after each step: Tab on Økonomi og budget
   (its five actions; Orca: "Actions for Salg Nord, 5 actions, Open" on another); ← back with the row kept; → on
   the Jens Hansen one-to-one (Chat, Call, Video Call, Conversations with Jens Hansen, Messages from Jens Hansen);
   Conversations with Jens Hansen showing the one-to-one at once and, after "Searching the server…" (3 to 8 s for 26
   groups on the lab server), Julefrokost, IT support, Århus kontoret, Fredagsbar, Salg Syd and Kantinen below;
   Search Messages Here on Frokostklubben with "kvartal" (its two messages only; Orca: "Search messages, In: Salg
   Nord" on another), Home and Backspace taking the chip away (every conversation's again); Messages from Jens
   Hansen with "kvartal" (four, all his); Details opening Team design with its details shown; Ctrl+Delete taking
   Økonomi og budget out of the empty list, still out at the next opening; "leave" asking "Leave “Design review”?"
   with Cancel, cancelled; "forget" finding the setting, Enter opening Privacy on it, Forget asking and emptying the
   file (1,187 bytes to 39, mode 600; toast "Go To has forgotten what it learned"), the empty list in the first
   run's order after. Found and fixed in the VM: the list's single-click mode selected the row under a pointer
   resting over the window whenever the rows changed, taking the selection from the keys (a click on a row now does
   its thing, and the pointer only highlights). Checked later: Call and Video Call from a group's actions opening the
   conversation and the call's join sheet as the header's buttons do (the camera off, then on), the video call
   joined and left; End Call for Everyone from Go To in a call asking "End the Call in “Fix group 4” for
   Everyone?", and ending it.

**Decided while building** (the doc did not settle them; the maintainer may change them):
- **Aliases that would collide were changed:** "mute" and "unmute" on Notifications: Off and All Messages would equal
  the call's Mute and Unmute, so they are "mute conversation" and "unmute conversation" (typing "mute" still finds
  Off, as an alias's start, outside a call). Start Call's "ring" would equal Sounds' keyword, so its aliases are
  "phone, dial"; Start Video Call has no "video" or "camera" alias (its title has "video"; Camera is a setting).
- **Alternatives share aliases:** commands of which only one applies at a time (Mute and Unmute, Start Call and Join
  Call, the statuses) are a group in the registry and may share aliases.
- **The keyboard shortcuts dialog drops the "…"** of a command's title (New Conversation, not New Conversation…).
- **Every place opened counts as use,** from the list, a notification or Go To alike: frecency is what is used, not
  only what is picked in Go To. The text typed is learned only when picked in Go To.
- **Matching details:** letters in order (a subsequence) need three letters and start at a word's start; a group's
  members match only for two words or more, not all on one member; an exact alias ranks above a title's start;
  archived conversations sort after the rest only where frecency ties. Letters found inside a word match from three
  letters on, below the starts of words (`docs/palette.md`, "Ranking"), so one or two letters do not match inside
  every title; the starts of words and initials match from the first letter. "end" still finds Send Pictures Smaller
  (seen in use, 2026-12-23), as Danish and German compounds need inside-word matches ("opkald" finds Start
  videoopkald). Decided in away mode on the sweep's recommendation, easy to undo.
- **Home and End stay the field's own** (the caret), not the list's first and last row as the doc has it: the focus
  is in a text field, and GNOME's fields keep them. Page Up and Page Down move 8 rows.
- **Before typing, 8 rows;** the server is asked for 10 users. People found on the server are announced as "2 more
  results" at a low priority, not read out one by one.
- **Add People… opens the details' participants page,** where the people picker is; Scheduled Messages applies in any
  open conversation (the list may be empty, and the page says so).
- **The window is built once and kept;** what it searches is gathered as it opens, so a list changing behind it shows
  at the next opening and no row moves under the selection meanwhile.
- **Message mode's local messages are the open conversation's,** the only timeline the app holds in memory; the
  newest messages cached on disk per conversation (`AccountFiles::cached_messages`, shown while a conversation
  loads) are not searched. They match at a word's start, as names do; the server matches anywhere in a word, so
  its results can hold "udget" in "budget". Two letters before anything is searched, local ones too.
- **A one-to-one's row offers the person's actions** (Chat, Conversations with, Messages from), not the
  conversation's: it is the person's one row. Someone without a one-to-one has no Call or Video Call there, since
  nothing is made from the list. The actions list has a bold heading row with the picture and cannot be filtered:
  typing goes back to results for the new text.
- **Conversations with Anna asks the server** for the members of up to 30 groups not seen yet (the doc said the app
  does not fetch members to search; this is a list asked for, not a search), and keeps them for two-name matching.
  Each group holding the person is added as its answer comes, at the end: sorting each in by activity would move
  rows already shown under the selection or the pointer. The groups are asked most recently active first, so the
  answers come mostly in that order.
- **Ctrl+Delete forgets what was learned** about a row; the row may come back by its unread count or activity, as on
  a first run, since the empty list fills with those after the recent ones.
- **Privacy always shows** now, with Forget at its foot; the Talk settings group above only where the server has them.
- **Message mode's keys while it shows:** Ctrl+K goes back to the main list with the text, Ctrl+Shift+K closes; in the
  main list Ctrl+Shift+K goes to message mode with the text typed. "Searching the server…" is the footer in both
  modes, not "Searching…". A message row's second line is "author · when", and "In a thread" for a thread's message.

**Open:**
- Keyboard areas, not checked: a dead key or an input method typed on a message (forwarded to the composer's own
  handling, by the code), the Archived page's list as the sidebar's place. Checked on the GNOME VM since: in a
  read-only conversation, letters typed on a message, Escape and Alt+3 do nothing, the focus staying on the message.
- Checked when built, on the VMs: that an app's ⇧⌘Y wins over the Stickies service's; how the glass card looks over
  the timeline's glass on macOS 27 (over the bubbles it was seen; the pin bar and the jump button not); whether
  SwiftUI's `Form` can scroll to and highlight a row. VoiceOver follows the selected row from the text field on the
  Mac (the announcement is heard).
- Apple's HIG pages read for the Mac part carry no macOS 27 changes (their change logs run to June 2026); no new
  macOS 27 search or palette API was found. Rechecked when the Mac palette is built.
- Two names finding a named group work only with members the app has seen; whether that is enough is seen in use.
- **Built on the Mac** (`feat/mac-palette`, steps 10 to 12): the bridge's `Palette` (records, UTF-16 marks,
  generations, `Cancel` on the server's calls; tested on Linux with the workspace), Go To's glass card in every window
  (⌘K; ⇧⌘K message mode with local results first and the server's pages; → and Tab actions; Conversations with; In:
  and From:; ⌘⌫ forget; ⌘Return a new window), the commands from the core's table with `check.py`'s `palette` check
  holding the menus to it (Conversation > Go To…, Search Messages, Add to and Remove from Favorites in place of the
  Favorite toggle; View > Go to Sidebar, Messages, Message Field; the app menu's Status from the table), the sidebar's
  field on the engine (Conversations, People, Commands, Messages, "Search messages for"), an empty composer for
  someone with no one-to-one, ⌥⌘F's two meanings, ⌃1 to ⌃3 and ⌘L, typing in the timeline going to the composer and
  Escape back to it, focus sections. Checked on the test VM against the lab with a throwaway user, light and dark,
  VoiceOver's caption panel read (the field, the selected row, nothing matched).
- **Not done on the Mac:** settings rows and the Forget row in Go To (the Mac's Settings has the rows, step 9, and
  Privacy's Forget; Go To opening Settings at a row is not built); a row's Details (step 8); the call's
  commands and a row's Call and Video Call (step 12; the row's actions open the conversation meanwhile); New
  Conversation, New Group, Join, New Poll, Threads, Scheduled Messages, Breakout Rooms and
  Find in Conversation as commands (`MenuCommand.notBuilt` names each one's step). The people with no one-to-one come
  from the server and from Conversations with; the members of every group are not gathered when Go To opens.
- **Not checked on the Mac:** ⌃4; ⇧⌘Y against the Stickies service (no Call menu yet); Go To over the pin bar's and
  the jump button's glass; the sidebar field's People and Commands rows with the keyboard only (a click was checked);
  ⌘⌫ forget; Full Keyboard Access's Tab between the focus sections; message mode's In: and From: from a row's actions
  against the server's filter; Increase Contrast and Reduce Transparency over the card. The test VM's input tool types
  ⌃ and ⌘ with a digit or a letter wrongly while a text field has the focus; real key codes (System Events) were used.
- **The sidebar's Messages section** keeps the bridge's `search_messages` (both tokens at once); message mode takes one
  filter, the first token, so "Search messages for" with both tokens narrows by the conversation only.
- **Fixed** (`feat/goto-fixes`), what was seen in the VM; checked on the GNOME VM (GNOME 50, libadwaita 1.9.4) as a
  throwaway user with a one-to-one with one Jens Hansen (peer85), the other (peer84) only on the server, twelve
  groups, a screenshot after each step:
  - A one-to-one's row gets its user id line as soon as the server's person of the same name is added below it
    (`sources::told_apart`): "jens" showed the one-to-one alone, then "peer85" under it with "peer84" below, the
    selection kept on it and not said again.
  - The statuses say "Status" on their second line (the command table's `detail`, both apps): "busy" showed Busy
    with Status (Orca: "Busy, Command, Status"); Enter set Busy, still Busy after 40 s; Online set it back.
  - Go To's unread counts follow the list while it shows (`Palette::list_changed` from `render_list`): a message from
    Jens while "jens" showed turned 3 into 4 in place. Once, a conversation opened from Go To and covered by Go To at
    once stayed unread after Go To closed, until another was opened. Go To's closing has the open conversation look
    again (`ConversationView::look_again`), which did not find the cause: **fixed on Linux, not yet released.** Any
    conversation that fits in the view stayed unread when opened (from Go To or the sidebar alike): the timeline's
    look before its rows were laid out read nothing, and as such a view cannot move, nothing looked again. The
    timeline looks once more as it settles where it opens. Reproduced in the GNOME VM before (four short
    conversations, from Go To and from the sidebar, with `look_again` turned off); after, one opened from the sidebar
    and one from Go To with the dialog over it were read, and still read after 40 s; marked unread and opened again,
    read at once and after 40 s. On Plasma (`feat/linux-plasma`, `ind-vox-kde-2`) the same from the sidebar: a short
    conversation with an unread message read when opened, the server's count 0 after 40 s; marked unread, opened
    again, read again. Not checked on Plasma: one opened from Go To.
  - "Type two letters to search" once: the entry's active descendant is let go before the rows are replaced (the
    recycled row's new name was said too), and a first row is said once (it was said by the selection's change
    and again after it, also as message mode opened on a text). Checked with the accessibility events logged in the
    VM (Orca 50.3 stopped answering after a few events there, in an AT-SPI call to the app, with espeak and with a
    silent speech server alike): message mode opening announced "Type two letters to search" once, and the first
    message found once as message mode opened from the main list on a text. The double was not seen again before
    the fix, as the listener came after it; the cause given is the one the code shows.
  - Conversations with Anna adds each group as its members come, below the rows shown, never above them; "Searching
    the server…" stays until the last answer and the count is said once then (`ask_members`): four groups showed
    with "Searching the server…", then six, the selection on the one-to-one throughout; announced "Conversations
    with Jens Hansen, 1 conversation, Jens Hansen, Conversation", then "6 more results".
  - The composer reached by a key is ringed as libadwaita rings a focused entry (DESIGN.md, "Keyboard shortcuts"):
    ringed after Alt+3, Ctrl+L, F6 and Escape from the messages, in light and dark; not after a click, nor while
    typing after one; Tab onto the emoji button moves the ring to the button.
- Checked on the GNOME VM since: Alt+1 to Alt+4 in a narrow window, Call and Video Call from a row's actions, End Call
  for Everyone's heading (step 6 and 9 above). The lab VM's input tool drops text after a comma and types `>` only as
  Shift with "greater"; it also loses a word after a space at times (type the words with `key space` between).
- Orca in the lab VM stops answering after a few events (the speech log ends inside an AT-SPI call to the app, with
  espeak and with a silent speech server). Not looked into: whether the app or Orca waits, and whether it happens
  on a real desktop. Until then a passive AT-SPI listener logs what the app tells a screen reader.
- When built, these change with it: DESIGN.md ("Search", "Keyboard shortcuts"), `docs/mac-design.md` (⌘K in
  "Conversation windows", "The sidebar" and the menu bar; Raise Hand in the Call menu and both key tables), and
  `shortcuts.rs`.

### The core sweep (both apps)

Built (`fix/core-sweep`, December 2026), each checked in the GNOME VM against the lab; the core changed, so **the Mac
needs a build** and a check on the test VM:
- **What is asked while connecting waits for the session** (ARCHITECTURE.md, "The account's driver"; SPEC.md,
  "Updates"): a request made before the account had connected was refused as "not connected", which both apps say
  as "the server cannot be reached" (the Mac: the Shared tab, "Cannot open the conversation"). The driver's
  `ready_session` waits for the connecting under way and the first list; the bridge's requests use it, and Linux's
  notification click, Mark as Read and desktop search did nothing when they started the app, and act once
  connected. A sign-in the server ended takes the list with it, so the Mac's next sign-in does not show the old rows
  (and open one) before its session is there. Checked: a conversation opened by `open-conversation` 0.4 s after
  launch, before and after, 40 s on, and another opened after. On the Mac (the test VM, `feat/mac-voiceover`): the
  Shared tab opened 2.5 s after a launch showed the conversation's file, though the lab connects in 0.5 s, so the
  tab was not opened while connecting (it is not kept across launches, and a click inside 0.5 s was not managed);
  after "signed out by the server", a sign-in as another lab user showed only that user's rows, and the address
  field held the server. Not checked: the Shared tab asked during the connecting itself; the bridge's synchronous
  `open_conversation` still refuses without a session, which the cleared list leaves no row to reach.
- **A ring names its caller however the list came** (ARCHITECTURE.md, "The account's driver"; SPEC.md, the window's
  rings): "A call has started" came where the group's last message, when the list came, was not Talk's "started a
  call" (someone joined first). The driver reads the chat's newest messages for the call's start before telling
  the ring, 3 s at most; the missed call keeps the name. Checked with Client Push: a call started by one lab user and
  joined by another at once rang "cs1-ben started a call" where the build before said "A call has started", and its
  missed call 40 s on named cs1-ben; a call started alone still named its caller. On the Mac (the test VM,
  `feat/mac-voiceover`): a group call started by a lab user rang with "Cy Lund started a call" in the panel, and its
  missed call named Cy Lund. Not checked: the sequence the Mac saw, a ring 1.3 s after the call started, as such (in
  the lab Talk writes "started a call" before the call shows in the list).
- **A session left in a call does not answer the next one** (ARCHITECTURE.md, "The account's driver"; SPEC.md,
  the desktop's rings): an app killed in a call leaves its session there; when that call ends without it, Talk keeps
  the session flagged in a call for minutes (about 4.5 in the lab) and says stop for the next call at once, so its
  ring stopped as answered elsewhere, with no missed call. The driver believes a stop only where the chat shows the
  account started, joined or left this call. Checked against the lab with a session that joined the group's call and
  never left (as a killed run's does, the server's answers the same as after a SIGKILL earlier): before, the next
  call's ring went within 15 s with no missed call; after, it rang on 40 s, ended as "Missed call in CS1 Group",
  and a call answered here past the old session joined and left as ever; a call joined on another device (by the
  API) still stopped the ring within 4 s. Not checked: the Mac; whether Talk says stop for a decline on another
  device with nothing in the chat (that ring would then ring out here rather than stop). Left for the
  maintainer: leaving the old session on the next start, which needs the call's Nextcloud session cookie kept
  across runs, a secret where the credential is kept (recommended: not, while this holds).
- **Linux: a bubble that is only a file drags as the file** (DESIGN.md, "Drag and drop"; the eighth Linux sweep's
  open item): a drag elsewhere on it forwarded "Forwarded from Ben: > quarter.txt" as text. Checked with two files a
  lab user shared into a group, dragged by the bubble's foot onto a one-to-one's row: the shareable one was shared
  ("Shared quarter.txt in cs1-ben"), the read-only one said "private-notes.txt was not shared: its owner does not let
  it be shared." and sent nothing (the chat read back 40 s on), and a text message's bubble still forwarded its text.
  The Mac drags a file by its card alone; not changed there.

### Ringtones (both apps)

Built (December 2026, SPEC.md, "Sounds"): the Ringtone choice on both apps, with Play and Stop, the sound theme's
(Linux's default), the system's ringtones on the Mac (Opening by default), four tones of our own
(`shared/assets/ringtones/`), and one imported sound file of at most 30 seconds, with the fallback to the sound
theme's (Linux) or the first own tone (the Mac). A new own tone is a pair of files there and an entry in the list on
each platform (its README, "Adding a tone").

Not done:
- **Tones made with Stable Audio Open** (approved by the maintainer, December 2026; dropped for now by the maintainer
  on 2026-12-24, so not started unless the maintainer brings it back; the plan is kept here): the model is Stable Audio
  Open Small (`stabilityai/stable-audio-open-small`, about 340M parameters, on the CPU, clips of up to 11 s, under
  the Stability AI Community License), run locally, so nothing is hosted. Its Hugging Face repository is gated: the
  download needs an account that has agreed to its terms and a read token, which waits for the maintainer. Then: 30
  to 50 candidates across styles (marimba, bells, plucks, soft chimes, a classic double ring),
  several seeds each, into `~/developer/Private/Default/shots/ringtone-candidates/`, trimmed to a few seconds and set
  to the same loudness, with a manifest of each file's prompt, seed and model version; only broken ones (silent,
  clipped, cut off) dropped. The maintainer listens and picks; only the picked tones are converted and added, marked
  CC0, with their origin in the tones' README.
- **FaceTime's own default not seen:** FaceTime's and Phone's settings on the test VM need an Apple Account. "Opening"
  is the default named in ToneLibrary's table (`RINGTONE_PICKER_DEFAULT_RINGTONE_NAME`); iPhones have rung with
  Reflection by default since 2017, so the maintainer may prefer that one.
- **Apple's names for its tones** come from the file names, in English. ToneLibrary keeps localized names (Danish
  too) in its private tables, not read; a system of another language shows the English names.
- **Linux's Danish of the ringtones' texts** is complete but was not looked at in the app.
- **A long menu on the Mac:** macOS 27 has 78 ringtones, so the Ringtone menu scrolls. A sheet with a list, as
  iPhone's Sounds settings have, would fit better if it bothers.
- **Not checked:** an import in the Flatpak (the file chooser portal; the GNOME VM runs the plain build); the Mac's
  ring on speakers other than the default (the test VM has one output); the Mac's banner without the panel on screen
  (logged as posted, silent, while the tone rang). Decline in the Mac's panel stops the ring (checked on the test VM
  with a plain click; Answer with Video, Join with Video and Answer through the accessibility API's press answer too).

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

### Where a call lives, and its chat: decided, a window of its own with a chat panel (both apps)

**Decided** by the maintainer on 2026-12-25: option 1 below, a call in a window of its own with the chat in a side
panel, on both apps. Why: both apps already put a call in its own window, and the mini window, Compact View, the top
bar's menu and the global mute key are built around it; the call and the chat can sit on two monitors; Teams, Zoom
and FaceTime work so; option 2 needs a mini call kept on top, which GNOME cannot do. "Try both, then choose" is
dropped: it was twice the work. Calls inside the main window stay possible later as a pop-in, only if using option 1
shows a need. Built: the core's two views of one open conversation (ARCHITECTURE.md, "One conversation in two
places": one driver for both views, read marks, the draft and the reply being written, the outbox, the "New Messages"
line, no alert for the conversation beside a call), with unit tests and a contract test against the lab; Linux's
panel (DESIGN.md, "The call window": the Chat button before Leave Call, F9, Go To's Show Chat and Hide Chat, the
unread pill, over the stage under 880 pixels, closed in Compact View); the Mac's Chat inspector (docs/mac-design.md,
"Calls", "As built": the title bar's Chat button, ⇧⌘C, Go To, the unread pill, closed with the window into the mini
window and back with it), through the bridge's `OpenConversations`, `Account.openConversationBesideCall` and
`Account.setBeside`. Linux's panel was checked in the GNOME VM against the lab with a browser
peer (the draft both ways, sends, the badge, no alert while it shows and the alert withdrawn as it opens, Go To,
Compact View, over the stage in a narrow window, Space and the single keys in its composer). Still open on Linux:
- Orca in the panel (its header, the badge's description on the button) is unchecked.
- Mark Unread and its Undo in one view, seen in the other, are checked by the contract test only.
- The controls with Live Transcription's button may be wider than the stage beside the panel in a window just over
  880 points; the lab has no transcription service.
The Mac's inspector was checked on the test VM against the lab with a browser peer (the draft both ways, a send from
each view, the badge, no alert while it shows and the alert withdrawn as it opens, ⇧⌘C from the main window, the mini
window and back, Danish, light and dark). Still open on the Mac:
- VoiceOver in the inspector and on the button's count (step 14).
- Full screen, another Space, and a window covered long enough for the mini window.
- Mark Unread and its Undo in one view, seen in the other, are checked by the bridge's tests only.
- A narrow call window: whether the inspector lies over the stage or squeezes it, as Linux's panel does under 880
  pixels.
The options as they were weighed:
1. **A call window with the chat in a side panel** (Teams, Zoom; Talk's own clients show the chat beside the call):
   a Chat button (Linux: in the controls at their end, beside People; the Mac: the title bar, the inspector's place),
   the panel the main window's own timeline and composer for the same conversation, an unread count on the button
   while hidden, no notifications for the conversation while it shows.
2. **The call inside the main window,** in the conversation's place with the chat beside it (Element, Discord, Talk's
   web client): needs a floating mini call while another conversation is open, which GNOME cannot keep on top.
3. **Both** (inside, with a pop-out): twice the work and the testing; only if trying 1 shows a need.
Whichever is chosen, two views of one open conversation (read state, the draft, the outbox) need checking in the
core first.

### Call layouts

Built (ARCHITECTURE.md, "Calls"; DESIGN.md, "The call window"): the chosen layout holds, a shared screen takes the
stage with the people in a strip beside it or under it, click to stage, pin for oneself, pages of sixteen, hiding
those without video and one's own video, a shared screen in a window of its own with zoom and pan, several shares,
the layout remembered per conversation, and the keys. Checked in the GNOME VM with 2, 5, 9 and 18 people, through
the HPB with Talk's web client as the others. Still open:
- Later, for its cost: background blur or replacement (battery). The call kept in view while working elsewhere is
  its own section below.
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
- **Proposed from the feature parity list, for the maintainer to decide** (`docs/parity.md`): a preview of one's own
  screen share, in both apps (Linux's small sharing window, the Mac's mini window; M2, "Own screen share"); and on
  Linux the chat inside the call window, as the Mac's call window has it (M3 step 12), or kept as a difference on
  purpose. The controls hiding over video are built on Linux (the sixth Linux sweep).

### The call kept in reach (both apps)

The maintainer's decisions (2026-12-24): the Mac's mini window also shows for a call window minimised, hidden,
covered or on another Space (Show When the Call Is Hidden, on by default); Linux keeps closing the call window as
leaving the call and gets a Compact View instead of a floating window; Raise Hand in the small controls, on hover;
the chat as an unread badge only, whose click opens the call's chat; no larger four-person layout now.

Built on `feat/mini-window`: the shared rules in `vox_core::mini_call` (when the mini window shows, with the covered
window's one second; the active speaker, 1.5 s of speech to take the stage and 3 s held; the line and the badges;
what a screen reader hears; the corner snapping and the 16:9 sizes), `LayoutState::mini_stage`, and the bridge's
`MiniWindowRule` and friends for the Mac. The bridge's `CallUpdate::Ended` now says how the call ended
(`CallEnding`), and a screen's tile is named once its sharer's name is known ("'s screen" with the name missing was
a race). On Linux (DESIGN.md, "The call window"): the Compact View, by its header button and by itself while
sharing (replacing the 400 by 400 window), with the unread badge; Mute in the top bar icon's menu; the global mute
key through the GlobalShortcuts portal. Checked on GNOME 50.6 (`ind-vox-gnome-2`, xdg-desktop-portal-gnome 50.0)
with browser peers: GNOME's own "Add Keyboard Shortcuts" dialog on the first join, Ctrl+F9 chosen there muting the
call from the main window, and bound again without the dialog on the next call; the top bar menu's Mute and Unmute;
the Compact View from its button (one tile, the first-time toast), the controls on hover and gone 3 s after, the
tile's name stepping aside for them, dragging by the picture, the muted badge, a peer's raised hand (badge, 40 s,
lowered), Back to Full View; sharing one's screen (Compact View by itself with the red line and Stop, 40 s, Stop
giving the full view back); a peer's shared screen taking the picture, named "Peer 197's screen"; a second peer
who started speaking later taking the picture; the unread badge (4, a click opening the conversation, following the
list's count); and "Peer 198 ended the call" for 3 s before the window closed.

Still open:
- **The Mac, not checked:** another Space and full screen (`.canJoinAllApplications` not added until that shows a
  need), resizing from the panel's edges, Show When the Call Is Hidden off, the place across launches, VoiceOver's
  announcements. Stage Manager's strip is not detected (no API), so the panel shows there too. Built and checked on
  the test VM (macOS 27.2.1) with a browser peer: minimised, closed, hidden and covered (after its second), Back to
  Call and unhiding taking it away, 320 by 180 at first, the hover capsule (Raise Hand among it) hiding after 3 s,
  the muted, hand and unread badges, the unread click opening the conversation, dragging and settling into a
  corner, and "Peer 197 ended the call" for 3 s in place of the silent vanish.
- **Back to Full View grows the window from where the compact one was** (on Wayland an app cannot place its window):
  GNOME keeps a window that fits on screen, moving it in from the corner, but one dragged partly off screen comes
  back partly off screen. The size it returns to is made to fit its monitor (the fifth Linux sweep, M2).
- **Plasma's real floating window,** later: a layer-shell surface or the `xx-pip` protocol where KWin offers it, so
  the compact call can float there without Always on Top.
- Not checked: Orca hearing the line in the Compact View (announced through `gtk::Accessible::announce`, as the
  share and hand toasts are); the recording badge and "Reconnecting…" (no recording server or dropped HPB in this
  round); the controls staying while the keyboard is in them; the double click back to the full view;
  the global key in the Flatpak and on Plasma (KDE's portal has GlobalShortcuts too); a desktop without the portal
  (the log says "no global mute key", nothing else should change).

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

Built (ARCHITECTURE.md, "Audio"): echo cancellation on by default, in every Linux build and release: Google's AEC3
(the `apm` feature, the system's library in the Flatpak and a build of one's own, built into the release tarball with
`apm-bundled`), behind PipeWire's echo-cancel too where the person set it up, then RNNoise. Each has its own switch
in Preferences (Echo Cancellation, the maintainer's escape hatch for rooms where it misbehaves, speakerphones and
studios; Noise Suppression), read as a call starts. The measurement (`shared/vox-call/tests/audio_measure`): three public-domain voices and four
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

Released (2026-12-23): 0.1.0-beta.6, Linux only, for the maintainer's own testing once Go To worked, and then 1.0.0,
the first stable release, from the same commit (21f132f), at the maintainer's word ("1.0 today"): pushed to `main` and
tagged by hand (`ci/release.sh tag 1.0.0 21f132f`), as `stable` takes its version from the last beta. Both are the
release workflow's first runs of the Flatpak and of aarch64; each release carries the tarball and the Flatpak for
x86_64 and aarch64. `publish` took the stable cask out of `disable!`, and the casks have their arm part since (an
`on_arm` and an `on_intel` block in `on_linux`; the tap's `gen-readme.py` reads it). `main` has the metadata's
screenshots now. Not checked before the release: the real room's echo check (`docs/echo-test-plan.md`).

Still open:
- **Found in use, collected for the next release** (the maintainer, 2026-12-23: bugs are collected, then a release
  is cut):
  - **The camera on the maintainer's desktop (atlas), fixed on `develop`, to confirm there:** an Insta360 Link 2
    (USB, UVC) that sends MJPEG and H.264 alone (720p to 4K), which the camera's pipeline asked for raw pictures
    only, so it failed to start ("no more input formats"), and said nothing. The camera is asked by the modes it lists
    (ARCHITECTURE.md, "Video efficiency", "The camera"), MJPEG decoded by `jpegdec` (`vajpegdec` where the probe finds
    it working), and a camera that cannot start or stops says so in the call, under the sheet's preview and in the log
    ("A camera that does not start says so"). Checked in the GNOME VM with a PipeWire camera that offers MJPEG alone
    (`devices.sh camera mjpeg`): the sheet's preview, the call by default and from both menus, video to a browser
    peer at 640x360 and 30 a second; the camera unplugged mid-call (its provider stopped: the message within a second,
    the camera turned off), turned on with none ("No camera found" at once), and plugged back and turned on (video to
    the peer again).
    Not checked: a real UVC camera (atlas, after this lands), `vajpegdec` with a real camera (the tests ran it on this
    host's Arrow Lake), H.264 from a real camera (tested with OpenH264's encoder as the camera), a camera another
    program holds (reasoned from the errors' "busy"; no way to hold the lab's), and the Flatpak with an MJPEG camera
    (its GNOME 51 runtime has `jpegdec`; the portal's camera is asked by its caps as outside).
  - **A camera named by its path, fixed on `develop`, to confirm there:** GStreamer's own libcamera provider listed
    the Insta360 again as `\_SB_.PCI0.GPP7.UP00.DP60.XH00.RHUB.POTA-3.1.4:1.0-2e1a:4c04`, and started libcamera each
    time the devices were listed. The cameras are PipeWire's alone where it lists any; a name that is a path or an id
    gives way to one from the device's properties; cameras of one name are numbered (two lab cameras of one name
    showed as "lab-mjpeg-camera" and "lab-mjpeg-camera (2)" in the VM, each chosen and sent); an infrared camera is
    offered only alone. A choice kept by the libcamera id finds nothing and takes the system's default, the same
    camera there. Not checked on hardware: libcamera's provider (neither the toolbox nor the VM has it), an infrared
    camera beside a webcam, two identical webcams (unit tests only).
  - **Open from the camera round:** the OBS virtual camera (`v4l2loopback`) on atlas is not offered: PipeWire lists
    its device but no source for it (likely as a loopback device has no capture format while nothing feeds it, and
    PipeWire looks when the device appears; not checked). Offering V4L2 devices PipeWire does not list, opened with
    `v4l2src` beside PipeWire's, is the maintainer's call (it would bring the loopback back, and with it V4L2's view of
    every camera PipeWire leaves out). A camera with no caps behind the portal's default is asked raw, then MJPEG, then
    H.264, opening it up to three times; unseen in the lab, as the portal lists its cameras with their caps.
  - **Videos open in the browser instead of playing** (MP4, MOV, WebM and MKV alike). **Fixed on Linux, not yet
    released:** a video or sound file plays in the app's own player (DESIGN.md, "The video player"; ARCHITECTURE.md,
    "Playing videos"), streamed by range requests through the core's client, never a whole file first unless the
    server sends no parts and the file is 50 MiB or less; a codec the system lacks is named with Open With…. The
    maintainer's requirement, kept: a video of any size starts within seconds and seeks without fetching what lies
    between, and nothing keeps gigabytes on disk. Checked in the GNOME VM (Fedora 44, against the lab server):
    - Plays, picture and sound: MP4 H.264+AAC (with `gstreamer1-plugin-openh264`), MOV H.264, WebM VP9+Opus, WebM
      AV1+Opus, MKV VP9+Opus, MP4 with no sound, portrait 1080x1920, portrait stored turned with a rotation tag (shown
      upright), a 417 MB MOV, Ogg and M4A sound files (the small window). Space, the arrows, J and L, Home, F, a click
      on the timeline, full screen and back, Escape, close and open again.
    - The multi-gigabyte check: a 2.4 GB MP4 (1080p H.264 at 40 Mbit/s, 8 minutes, its index at the end) shows its
      first picture within two seconds, seeks to 7:19 in under two, plays on to its end with the app's memory steady
      (about 120 MB above the app without it, within 15 MB over half a minute) and `~/.cache/vox-nubis` unchanged.
      The streaming itself is in a unit test (`vox_linux::player`: the index read at the end, a seek opening a new
      range, no part read twice).
    - "A Codec Is Missing" with the codec's name and Open With…: H.264 in MKV and MOV without a decoder (before
      `openh264` was installed, and with `GST_PLUGIN_FEATURE_RANK=openh264dec:0`), HEVC in MOV (Fedora has no HEVC
      decoder without RPM Fusion).
    - Found and fixed on the way: pixels that are not square are shown at their aspect (they were squeezed), and a
      small Ogg file is fetched whole (streamed in parts, its length and times were wrong).
    Not checked: **the Flatpak** (the VM has no Flatpak; whether the runtime's codecs extension arrives with it and
    plays H.264 and VP9 is open); **Install…** for a missing codec (the VM has no PackageKit GStreamer helper, so
    the button stays hidden as meant); HEVC playing where a decoder exists; a server that ignores ranges (the lab's
    answers 206, so the fetch-first path ran only for Ogg); a sound-only missing codec's banner; the play mark on
    a video's preview (the lab's server makes no video previews: its Movie preview provider is off, so videos show as
    file cards). Open on Linux: **a first-frame thumbnail made by the app** where the server has no video preview;
    zero copy (dmabuf) for VA-API decoders; Open With… and a drag out of a large video still fetch it whole (trimmed
    at the next start to 1 GiB and three days); the window does not take a portrait video's shape; an MP3 with no
    Xing header shows an estimated length that settles as it plays.
    **The Mac** plays with AVFoundation, streamed in ranges (M3 step 16). It opens no WebM, MKV or Ogg; the card
    and the window say so with Open With… (option 1 built; the maintainer's decision, recommended: keep it).
  - **`vox-linux`'s tests aborted as the process exited** ("double free or corruption", SIGABRT, about once in seven
    runs after all 73 passed). **Fixed on Linux, not yet released:** a pipeline stopped on a thread of its own (a
    closed player's, a sound's, a failed camera's, an encoder's) could still be stopping, or dropping its last
    reference with the VA driver its decoder loaded, while `exit` ran the libraries' destructors. Each stop is counted
    until it is done, the window's `main` waits for them (up to 2 s, then `_exit`), and the tests that stop pipelines
    wait at their end (ARCHITECTURE.md, "Voice messages"). Not reproduced on this host: no abort in 150 runs before
    the fix nor in 60 after, so the fix rests on the threads seen at `exit` under gdb (a player's thread in `dlclose`
    before, none after), not on a count of aborts. The app's own exit with a stop under way is reasoned, not seen.
  - **Older messages moved the view on Linux** (M3 step 5's open list): a page landing as one scrolled up showed
    the top of the loaded page, or carried the view up by the page's height while a fling went on. **Fixed on Linux,
    not yet released:** a page is asked for a view's height before the top (as the Mac), the list keeps the rows on
    screen where they are as it lands, a fling under way stops there (GTK's deceleration sets positions from where
    it started, so it undid the list's hold), and a page landing at the very top holds the lowest message on screen
    for its first frames (DESIGN.md, "The timeline"). Checked in the GNOME VM against a 350-message conversation:
    scrolled from the foot to the first message by hand and by flings, with screenshots before and after each page
    (no jump; the rows on screen moved by 0 px as each page landed). On Plasma (`feat/linux-plasma`,
    `ind-vox-kde-2`), the same conversation scrolled up three wheel steps at a time from message 202 to 117, across
    a page landing at 131: one or two messages a step and no jump (`111-kde-pace-*`), and on to the first message.
    **Fixed with it, not yet released:** a fast wheel (40 steps at once, just after the conversation opened at its
    "New Messages" line) left the view at the very top of the page that had landed (message 231), and further wheel
    turns loaded nothing, as at the very top a wheel moves nothing and neither the view's move nor the edge asked
    again; a wheel turned up at the very top asks for the next page. Before: stuck at 231 after three more turns;
    after: on to 170, 166, 162, 157. Still open: during such a burst the view shows the top of the page that landed
    rather than holding the rows that were on screen (the wheel lets go of the hold at the edge, `edge_hold`); worth a
    look with a real wheel and touchpad before changing it. Not checked: a touchpad's kinetic
    scrolling on hardware (the VM's flings are synthetic). Between the shots before and after a page lands
    (`older-pages-3`, `-4`) the same rows sit about 100 px lower; the sweep puts it down to the scroll's own
    momentum, worth a look on a real touchpad.
  - **A reaction refused with "403"** (the maintainer reacted where he had no permission; likely a read-only
    conversation such as Talk updates). Done on Linux and in the core (`feat/errors-permissions`), checked in the lab
    GNOME VM against Talk 25: `vox_core::allowed` answers what may be done per conversation and message, and
    `vox_core::failure` turns an action and the server's answer into the person's sentence, the reason in the log with
    addresses cut to their host (SPEC.md, "What may be done" and "Errors in words"; DESIGN.md, "What cannot be done"
    and "Errors"). Checked: Talk updates and a read-only conversation show no reactions, Reply, Edit, Delete or call
    buttons, the composer gives way to "This conversation is read-only.", chips do not toggle; without the chat
    permission "You cannot write in this conversation." and the calls stay; in the lobby the call buttons are
    disabled, the line says the lobby, and the history comes once a moderator opens it (about ten seconds); read-only
    and the lobby set while open are followed within seconds; a reaction raced against a permission taken while its
    menu was open says "You cannot react in this conversation." and the menu follows at once; offline, "Cannot change
    the reaction: the server cannot be reached. Try again when the connection is back." and the banner "Cannot reach
    the server", gone about ten seconds after the connection is back; a non-moderator's Settings hold only Leave.
    On Plasma (`feat/linux-plasma`, `ind-vox-kde-2`): a reaction picked from a menu opened before the conversation
    was locked through the API said "You cannot react in this conversation.", the composer gave way to "This
    conversation is read-only." and the call buttons went; unlocked, both came back within 40 s. With port 8280
    refused by nftables, "Cannot change the reaction: the server cannot be reached. Try again when the connection is
    back."; with it dropped, "Cannot change the reaction: the server did not answer in time. Try again in a moment.",
    both with the banner "Cannot reach the server" and Retry, gone within 15 s of the rule's removal.
    Still open:
    - **The Mac follows it** (`feat/mac-allowed`), built and checked on the macOS 27 test VM against the lab's Talk:
      each row carries the core's `Here`; the composer gives way to the core's line (read-only, no chat permission,
      the lobby) within ten seconds of a system message, and the reverse the same; the call group hides in a note to
      self and a read-only conversation, and in the lobby is disabled with the lobby's words as tooltip and
      accessibility help (seen); chips do not toggle and the hover bar has no reaction button where reacting is not
      allowed, and the message row's VoiceOver hint says "You cannot react in this conversation."; File > Attach
      Files… and View > Go to Message Field dim in a read-only conversation. Not done or not seen on the Mac: a
      permission taken without a system message (chat, reactions) is followed on the next list refresh (up to about
      30 s), as on Linux; the + menu without Photos and Files where `Here.attach` is false, and without Poll… where
      `polls` is false, was not seen (the lab allows both; code only); the video call button stays disabled even on Yes
      until step 12's second half; VoiceOver itself was not listened to (accessibility attributes read instead);
      the draft kept while the composer is away was not checked; a failure's sentence on screen (offline, a refusal)
      was not provoked on the Mac, only checked in `mac/check.py bridge`.
    - **The tooltip of a disabled call button** (the lobby's reason) is seen on the Mac; on Linux it is set but was not
      seen: the lab's pointer did not bring tooltips up on a disabled button.
    - **Not checked:** a guest (the app signs in as a user only), a moderator deleting another's message (new: the
      menu offers it in group conversations, as Talk allows it), a 429, a full storage, a file too large, and a
      certificate refused, each only by unit test of its sentence.
    - **The places left with their own words are moved** (`fix/errors-leftovers`), checked in the lab GNOME VM
      against Talk 25: Open With… offline says "Cannot open “Budget 2027.pdf”: the server cannot be reached. Try again
      when the connection is back."; Save As to a folder that cannot be written says "Cannot save “Budget 2027.pdf”:
      that folder cannot be written to. Choose another folder." and leaves no empty file (offline, from the picture
      viewer, the same in the viewer's own toast, no longer under the dialog); the picture viewer says "Cannot Show
      the Picture" where a picture does not load; adding a banned person says "Cannot add Bo Errl: they are banned
      from this conversation." (the panel's toast wraps), and once unbanned they are offered again and added; Go To in
      a read-only conversation has no Start Call, Attach File…, New Poll…, Scheduled Messages or Go to Message Field,
      and in the lobby shows them dim with the lobby's words, choosing one says them, and once a moderator opens the
      lobby they are offered as usual. The player's "cannot play" words, the certificate's problem (now a kind,
      `talk_api::tls::Distrust`, worded by the core), a poll's refused choice and the camera's lines hold no technical
      text (the camera's were already plain). **Not checked in the VM:** the player's words (no video uploaded; unit
      tests only), "no app on this computer opens it" (the VM has the portal, so the chooser asks), the certificate
      dialog, the Mac's Go To rows (the bridge marks held commands not selectable; unbuilt). The Mac's Swift strings are
      moved onto the core's words (`feat/mac-allowed`). **Still with their own words:** on the Mac, "Its text is on the
      clipboard." after a failed edit and the sign-out and Keychain notices (English, no core sentence yet), and a
      status message's failure uses `SetStatus`'s words ("status" for both); the server's own prose (a password
      policy's reason) does not cross the bridge; the player window's Save As toast shows in the main window, not the
      player's.
    - **The edit and delete windows** (a day and six hours, Talk's own) hide Edit and Delete once passed; a clock that
      is wrong hides them too early or too late.
- **The website, a priority before the public release** (the maintainer, 2026-12-23): Vox Nubis's page at
  `jakob.hviid.phd/vox-nubis/`, on the pattern of Verso's (`site/` in Verso's repository: `build.py`, `index.html`,
  `style.css`, the screenshots, `llms.txt`, the social preview; Verso's DESIGN.md, "The website"), served from this
  repository's GitHub Pages and rebuilt by `ci/release.sh publish`, and its place on `jakob.hviid.phd` (the
  `jakobhviid.github.io` repository) beside Verso and Immich Mount.
- **Each beta in the GNOME VM before its tag** (`ci/release.sh internal --vm`, which unpacks it in tester's
  `~/.local/opt` and leaves `deploy.sh`'s build alone), and on the packaging matrix (`lab/packaging/matrix.sh --dist
  target/dist/internal`); the first betas skipped both.
- **libvpx built in on aarch64:** the tarball builds libvpx 1.17.0 from source (`nasm` on x86_64); built and checked
  on x86_64 only (VP9 sent from Ubuntu 26.04 and Arch; the packaging matrix on Fedora 44, Ubuntu 26.04 and Arch, and
  Ubuntu 24.04 refused by the launcher as meant). `lab/packaging/aarch64.sh` with it is untried. An existing toolbox
  needs `sudo dnf install nasm` to build the tarball.
- **A real webcam through PipeWire:** the camera's pixels are taken as square, which gives the lab's PipeWire camera
  (`1/2147483647`) a picture on Ubuntu 26.04 and Arch. A real webcam is unchecked (atlas's, with the MJPEG fix).
- **The lab's PipeWire camera stalls after the camera is turned off and on in a call:** a dozen or so frames reach
  the peer, then none, with VP8 and VP9 alike; a test picture (`VOX_NUBIS_CAMERA`) does not stall. `pw-top` shows the
  lab camera's node and the app's without a driver, which points at the lab's provider (`devices.sh camera`, a
  `pipewiresink` in provide mode) rather than the app; a real webcam is unchecked. Once on Ubuntu 26.04 VP9 reached
  the peer only after the camera was turned off and on; not seen again.
- **Caches across tags:** a tag's run restores only caches saved on `main`, and the release workflow saves none there,
  so the Flatpak's job (and the `linux` job's cargo cache) builds from nothing on each tag.
- **The manifest for Flathub,** which Flathub's rules want the maintainer to write. Flathub mirrors the screenshots
  itself (`flatpak-builder-lint` reports them as not mirrored on our bundle).
- **aarch64 on ARM hardware:** the release workflow builds the tarball and the Flatpak for aarch64 (first at
  0.1.0-beta.6), and the casks install aarch64's tarball on ARM; neither has run on an ARM machine with a desktop yet.
- **Translations:** the rest is below, in "Translations".

### Translations

Built (ARCHITECTURE.md, "Translations"): the catalogs in `po/`, Verso's tool (`po/i18n.py`) and reader
(`vox_linux::i18n`), the hook in the core (`vox_core::i18n`), every text of the Linux app and the core's display
texts marked, the desktop entry's description and search words, the catalogs compiled into the tarball and the
Flatpak and held to each other by `layout-check.py`, and `po/i18n.py check` (with `msgfmt --check`) in the gate and
CI. The Mac reads the same catalogs: every text of its app through `tr()` (651, of which 349 are Linux's too), the
bridge's translator for the core's texts, the tables and `InfoPlist.strings` written by its build. 1477 texts in all.
The glossary and the guides are `po/glossary.md` and `po/style/`.

- **Danish needs review.** `po/da.po` is translated in full, by a model following the glossary and `po/style/da.md`;
  no Danish speaker has read it yet (its header says so). A person who speaks Danish reads it in the app, and fixes
  come as a pull request to `po/da.po`.
- **The other eight languages** (German, Spanish, French, Italian, Japanese, Dutch, Portuguese, Chinese (Simplified))
  hold only the texts that are Verso's glossary terms, as Verso's catalogs translate them (22 of 1477); the rest shows
  in English. They wait for translators, not for a model: a full translation by a model goes in only with the
  maintainer's say, and is then marked for review as Danish is.
- **How a translator contributes:** `po/style/README.md` says how a translation is made and sent (a pull request to
  `po/<language>.po`, `po/i18n.py check` passing); a language that has none of its own follows Verso's style guide
  for it. A translation platform (Weblate) is not set up.
- **Comments for translators** are on the texts whose words alone do not say what they mean or where they show; 406
  texts have none (every Mac text has one) (`po/i18n.py check` counts them). Verso fails its check on a text without one; Vox Nubis does not
  yet.
- **Dates:** the months' and days' names follow `LC_TIME`, the system's region, not the texts' language, so a
  desktop in English with a Danish region writes Danish months in English sentences. Verso's way
  (`pure-rust-locales`, the locale of the texts' language) would fix it.
- **No language setting** in Preferences (Verso has one); `LANGUAGE` in the environment chooses. The Mac follows
  macOS's per-app language (System Settings, Language & Region, Applications), with no setting of its own.
- **The core's errors are English** inside translated sentences (`{error}`); Verso words its errors as kinds in each
  app. The metainfo is English, as Verso's is.
- **The Mac, not seen in Danish:** macOS's own questions for the camera, the microphone, Focus and the local network
  (`InfoPlist.strings`) follow the language of the whole Mac, not the app's launch argument, so the test VM in English
  showed them in English; a check with the VM's language set to Danish would show them. Not opened in Danish either:
  the threads pane, the breakout rooms sheet, the certificate sheet, the Keyboard Shortcuts window, the player, the
  mini window, Scheduled Messages, the menu bar item's menu, VoiceOver's words.
- **Apple's names for its ringtones** are its file names, in English ("Opening"), in every language.
- **Fixed: Linux's sign-in page showed the non-affiliation notice in English** (`product::NOTICE` went to the label
  without `tr()`, as the Mac's did); both look it up now, as the About window does.

## Parked on purpose

- **The iPhone and the iPad:** Talk's own iOS app is native already. Evaluated on 2026-12-25 against the Mac app at
  1.2.0 and Verso's iOS app; parked, to be weighed again after 2.0.0. What it would take:
  - **Carries over:** the Rust core and the bridge (no macOS-only code; HTTP, WebSockets and WebRTC are pure Rust).
    Verso's `mac/build-rust.sh --ios` builds the iPhone and Simulator targets into the xcframework; copy that. To find
    out: libvpx (VP8) cross-built for iOS; Opus and the VideoToolbox coders should go. About half of
    `mac/VoxNubis/App` (models, settings, pictures, keychain, notification content, VoiceOver) has no AppKit and
    joins an iOS target as sources, as Verso's `ios/project.yml` lists the Mac's AppKit-free files. Verso's App Store
    and TestFlight release (`ios/release.sh`, `appstore.py`) carries over.
  - **Written anew:** the views (54 of the Mac's 82 Swift files use AppKit; the timeline is an `NSTableView`), menus
    and commands, toolbar, inspector, mini window, Go To, Settings; Sparkle and the login item have no place. The iPad
    reuses more (split view, inspector) than the iPhone. Calls: CallKit, AVAudioSession in place of the Mac's device
    ids, background audio, picture in picture; a screen share needs a ReplayKit broadcast extension (left out at
    first). In Verso the iOS app's own Swift came out larger than the Mac's (55k lines against 47k).
  - **Push, the deciding part:** iOS suspends a backgrounded app within seconds, so Client Push's WebSocket stops; no
    message notifications or rings without APNs. Every server's notifications app already supports it for any app:
    the device registers with `POST /ocs/v2.php/apps/notifications/api/v2/push` (`pushTokenHash`, `devicePublicKey`,
    `proxyServer`), and the app chooses the proxy; the server checks only for a valid https URL (http for localhost,
    `.local`, `.internal`) and its remote-host check, with no allowlist or admin setting
    (`notifications/lib/Controller/PushController.php`). Nextcloud's hosted proxy cannot be used: APNs takes only a
    push signed with the receiving app's own key (bundle id and team), and the proxy's software is not published
    (Enterprise customers get a binary for branded apps). So: our own proxy, written from the documented protocol
    (`notifications/docs/push-v2.md`; no AGPL code copied): the device registers its token at `POST /devices`
    (`pushToken`, `deviceIdentifier`, `deviceIdentifierSignature`, `userPublicKey`), servers send to `POST
    /notifications`, the proxy checks the server's signature and forwards to APNs with our key. By the docs the content
    is encrypted with the device's public key, so the proxy sees tokens, not messages (not seen in the code). A few
    hundred lines of Rust, on public HTTPS that users' servers reach, run for good; plus a Notification Service
    Extension to decrypt. The docs name no push type for calls: a ring arrives as a Talk notification, so a
    time-sensitive notification at first; CallKit's incoming call screen from it is more work.
  - **Size:** chat while the app is open, iPhone and iPad, about the Mac's (three days of agent rounds on an existing
    core) or a little more; calls a few rounds more; push after the decision to host the proxy. Order if taken up:
    decide the proxy first, then chat on the iPad (most reuse), then the iPhone, calls, push.
- **A Plasma interface:** a Kirigami frontend over the same core, if a maintainer who uses Plasma comes.
- **Windows.**
- **Noise suppression on the NPU** (Intel's Core Ultra): RNNoise costs little on the CPU, and the NPU's runtimes
  (OpenVINO, Level Zero) would be a large dependency for it.
- **Administration Talk's web client does well:** bots, Matterbridge, conversation presets, importing participants
  from emails or CSV, dial-out, and policies set by an administrator. An "Open in Browser" item reaches them where it
  helps.
