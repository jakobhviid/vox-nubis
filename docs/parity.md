# Feature parity: Linux and the Mac

Every user-facing feature of the GNOME app (`linux/`, released as 1.0.0) and the Mac app (`mac/`, M3), side by side,
and why they differ where they do. Read from the code on `develop` at 45e8a45 (2026-12-23), with SPEC.md, DESIGN.md,
`docs/mac-design.md`, `docs/palette.md` and ROADMAP.md; a doc's "planned" is not counted as built.

**States:** Built; Partly (what is missing is in the notes); Not built; N/A (not applicable on that platform); In
work (on a branch now); Unclear (the note says why). "(unchecked)" after Built: built, but not checked on that
platform's lab VM.

**Why they differ:**
- **on purpose:** the platform's own way (Ctrl and ⌘, a share extension, the top bar icon).
- **not yet (step N):** a step of ROADMAP.md, M3 (or the milestone named) brings it.
- **gap:** nothing plans it yet. Gaps are listed together below, each with a recommendation.
- **in work:** a branch is building it now.
- **unclear:** the code and the docs do not settle it; the note says what is open.

A blank "why", or a milestone in brackets, means both apps are the same there.

**Kept current:** a change that adds or changes a user-facing feature on either app updates its row here in the same
commit (each M3 step updates the rows it builds), and before each release the list is read against both apps, as
part of the release's checks (ROADMAP.md, M3, "A feature parity list").

## Summary

| State | Linux | Mac |
|---|---|---|
| Built | 201 | 101 |
| Partly | 2 | 14 |
| Not built | 21 | 124 |
| N/A | 35 | 18 |
| In work | 2 | 2 |
| Unclear | 0 | 2 |
| Of the built, unchecked | 2 | 12 |

Of the 262 rows, 79 are the same on both apps; of the rest, 109 are **not yet** (a step brings it), 46 **on
purpose**, 24 **gaps**, 3 **in work** and 2 **unclear**. The 24 gap rows make the 19 items below.

### The gaps, with a recommendation

Both apps:
1. **A thread's title and following a thread** (notifications per thread): both apps start threads with a title on
   the core's `threads::first_message`, but neither shows a thread's title in the timeline or follows a thread.
   Talk Desktop does both, and `talk-api` has following. Recommend: the title and following as one item for both.
2. **Recording a voice message:** neither (ROADMAP.md, M2, "Left open from the Talk compatibility round", has no
   milestone). Recommend: one item for both after the video player, the recording (MP3 or WAV) in the core's terms.
3. **Captions on files** (Talk's `media-caption`): both send the text as a message of its own. A design question
   already in M2's Talk compatibility list. Recommend: the maintainer decides; fine to keep as is meanwhile.
4. **A preview of one's own screen share:** neither. Recommend: M4, "Call basics from Teams" (Linux's small sharing
   window, the Mac's mini window).

Linux only:
5. **Mark as Read on a message's notification** (the Mac has Reply and Mark as Read). Recommend: M2. Reply
   in the notification depends on the desktop (unclear: the notification portal's newer button purposes, Plasma's own
   reply field); look into it with Mark as Read.
6. **GNOME Shell's search provider and KRunner:** designed in `docs/palette.md`, section 8, on no milestone, while the
   Mac's Spotlight is step 13. Recommend: an M2 item after 1.x, built on Go To's sources.
7. **The chat inside the call window, and the controls hiding over video** (both designed for the Mac's call window,
   step 12). Recommend: M4, "Call basics from Teams"; fine to differ if the maintainer prefers the main window for
   chat.
8. **Conversation windows** (the Mac opens a conversation in a window of its own). Recommend: fine to differ;
   record as on purpose (GNOME's chat apps keep one window).

Mac only (open items or designed parts that no step owns):
9. **Pictures sent smaller, and HEIC sent as JPEG:** built with step 9's Send Pictures Smaller (the core's
    `pictures::smaller` through the bridge's ImageIO `PictureReader`); a HEIC photo sent is unchecked on the VM.
10. **HEIC with no server preview** is not decoded for the card (the decoder exists since step 9). Recommend: step 8,
    or a follow-up of step 5.
11. **A voice message player:** a voice message is a file card whose click plays it in the player's sound window
    (step 16; not checked with a voice message), not in the bubble. Recommend: step 8.
12. **Drops on a sidebar row** (files, a link, a message to forward), open from step 4. Recommend: a follow-up of
    step 8, on Forward's `forward::send`.
13. **The first archive's nudge** (Unarchive on New Messages), open from step 4. Recommend: step 7, with Undo.
14. **The status message's emoji, the server's suggestions and when it clears:** the Mac sets text only (Settings,
    Accounts, Edit…). Recommend: a follow-up of step 9, in the same sheet.
15. **The sidebar's message hits:** the first 25 only, and a hit opens the conversation, not the message (step 4's
    open item). Recommend: step 7.
16. **The Mac's texts in other languages:** planned in ROADMAP.md, "Translations", with no M3 step. Recommend: a step
    of its own before the release (step 15), as Linux's catalogs exist.
17. **Settings in Go To:** the Mac's Settings rows are the catalog's, but Go To neither lists them nor opens Settings
    at a row. Recommend: a follow-up of step 9 (the Mac's Settings has no row focusing yet).
18. **The place a conversation was left at, across launches:** closed. Both give the core's places the account's
    files (`ReadingPlaces::keep_in`, on the Mac in the bridge at the connection and as a conversation opens), and both
    tell the place and wait for the cache at Quit (two seconds at most), so the run around it is kept.

Linux only, found since:
19. **Paste from Clipboard in the Add menu and the conversation's picture menu** (the Mac's, from the first beta's
    review). Recommend: the same item on Linux from the clipboard's formats (GDK's texture or a file list), a small
    follow-up.

The rows behind each are marked **gap** in the tables below.

## Chat: the timeline

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Bubbles, runs, days, big emoji | Built | Built [14] | on purpose (Messages' look) |
| Markdown, mentions, links | Built | Built | |
| Cached runs and gaps at once on opening | Built | Built (unchecked) | |
| Link preview cards | Built | Built | |
| Pictures and picture groups | Built | Built | |
| System lines, folded runs | Built | Built | |
| Typing line, and telling others | Built | Built (unchecked) | |
| Read ticks | Built | Built (Read, Delivered) [14] | on purpose |
| "New Messages" line, jump button | Built [1] | Built | |
| Jump keys (⌘J, ⇧⌘J) | N/A | Built | |
| Older pages keep the view still | Built [2] | Built | |
| Going to a message, gaps filling | Built | Built | |
| Opening again where it was left | Built (across starts) | Partly (the session) [11] | gap |
| Reactions shown, who reacted | Built | Built (unchecked) [3] | on purpose (on the corner) [14] |
| Adding any reaction | Built | Built [4] | |
| Hover bar on a message | Built | Built [14] | on purpose (with the time) |
| Reply | Built | Built | |
| Reply by a two-finger swipe | N/A | Built (unchecked) | on purpose |
| Reply Privately | Built [12] | Not built (the bridge's calls are ready) | not yet |
| Edit, Up edits the last | Built | Built | |
| Delete | Built | Built | |
| Copy, copy link, open in browser | Built | Built | |
| Forward | Built | Built [9] | |
| Pin and unpin | Built | Built (unchecked) [5] | |
| Pin bar, hide | Built | Built | |
| Mark Unread from Here | Built | Built | |
| Its Undo | Built (toast) | Built (⌘Z) | on purpose |
| Remind Me | Built | Built (unchecked) | |
| Message menu complete | Built | Built [6] | |
| A message's menu by keyboard | Built | Built (the Message menu) | on purpose |
| Pending message: Retry, Edit, Discard | Built | Built | |
| Threads summarised in place | Built | Built | |
| Threads list and a thread's view | Built (dialog) | Built (popover, pane) | on purpose |
| Reply in Thread | Built (composer) | Built (the pane) | on purpose |
| Start a thread | Built [10] | Built | |
| Rename a thread | Built [13] | Not built (the bridge's calls are ready) | not yet |
| A thread's title in the timeline | Not built | Not built | gap |
| Following a thread | Not built | Not built | gap |
| Poll card | Built | Built | |
| Voting, results, ending a poll | Built | Built [7] | |
| Find in Conversation | Built | Built | |
| Look Up, Translate, Services on text | N/A | Built | on purpose |
| Translate a whole message | N/A | Not built | not yet (step 13) |
| Message hits paging in the sidebar | N/A | Partly [8] | gap |

1. Linux's "New Messages" placement: opened with unread messages the line sometimes ends 250 to 300 points above the
   view's top as link cards fill in (M3 step 5's open list).
2. Linux stops a fling under way where a page lands (GTK's deceleration would otherwise carry the view up by the
   page's height); the Mac's momentum goes on.
3. The Mac asks for the names again by the core's fingerprints, as Linux; not checked on the Mac (M2, "Who reacted on
   the Mac").
4. The Mac's Add Reaction (the hover bar, the menus, ⌘T) opens a popover with the quick reactions and a search of
   every emoji. A chip's click adds or takes back as on Linux.
5. Both apps offer what the core's `allowed` answers; the Mac's pinning was not tried with a moderator.
6. The Mac's Message menu also has New Poll… and New Thread…, as its composer's + menu does (Linux has them in the
   composer's + menu, as Poll… and Thread…, and in Go To).
7. Both name who voted for each option once a public poll has ended (Talk sends the names only then; the core's
   `polls::OptionView::voters`), ask before End Poll, and read an open poll again every 10 seconds while it shows.
8. The Mac's sidebar shows the server's first 25 message hits, and a hit opens the conversation, not the message
   (step 4's open item); "Search messages for" goes on in Go To's message mode, which pages.
9. Both apps forward through the core's `forward::send_each`, to several conversations at once, with an optional note
   sent first. Linux says the outcome in one toast, the Mac in the conversation.
10. Linux starts a thread from the composer's + menu (Thread…), the Threads dialog's plus and Go To's New Thread…,
   on a page of the Threads dialog; the Mac from its + menu, Message > New Thread…, the popover's foot and Go To.
11. Both keep the place across starts, with the cache. The cached runs and gaps come from the core's driver on both,
   and both ask a gap again once the core answers an ask that failed for the connection.
12. Linux offers it in the message menu and on a message found in Go To (→ or Tab), where the core's `allowed` does,
   and its quote opens the group. The Mac's bridge has `Conversation::private_reply`, `Account::one_to_one`,
   `Conversation::start_private_reply` and `Conversation::quoted_place`; its menu, composer and quote do not use
   them yet.
13. Linux renames from the Threads dialog: a thread's row menu and its page's header menu. The Mac's bridge has
   `Account::can_rename_thread`, `Account::rename_thread`, `thread_rename_refusal` and `thread_new_title`.
14. The Mac draws the chat as Messages on macOS 27 does (`docs/mac-design.md`, "The timeline"; the maintainer's
   decision, December 2026), Linux as GNOME's chat apps do (DESIGN.md, "The timeline"). On the Mac: one's own bubbles
   solid in the accent under white text, each accent darkened until white reads at 4.5:1, where Linux tints them;
   a tail on a run's last bubble; no time in the bubbles, but a centred line over a message after a 15-minute pause
   and over a day's first row, the exact time on the hover bar (at the bubble's lower corner), in the tooltip and atop
   the message menu, where Linux has the time in each bubble's foot; "Read" under one's own newest that everyone has
   read and "Delivered" under one's own newest that nobody has, from Talk's common read, where Linux has ticks;
   reactions as badges on the bubble's upper corner, where Linux has chips under it. What each shows is the same.

## Chat: the composer

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Send, new line | Built | Built | |
| Mentions with suggestions | Built | Built (tokens) [1] | |
| Emoji picker | Built (GTK's chooser) | Built (Character Viewer, at its button) | on purpose |
| Reply and edit bar, Escape's order | Built | Built | |
| Drafts per conversation, with reply | Built | Built | |
| Draft shown in the sidebar row | Built | Built | |
| Outbox states, Retry, Discard | Built | Built [1] | |
| Waiting offline, sent when back | Built | Built (unchecked) [1] | |
| Send later: in an hour, tomorrow 9:00 | Built | Built | |
| Send later: a custom time | Built | Built | |
| Scheduled messages list, edit, cancel | Built | Built | |
| Keys for bold, italic, struck | Built (Ctrl+B, Ctrl+I, Ctrl+Shift+X) | Built (unchecked) (⌘B, ⌘I, ⇧⌘X) | on purpose (keys) |
| Format menu | N/A | Built | |
| Spell checking | Built (libspelling) | Built (system's) | |
| Writing Tools, dictation, substitutions | N/A | Built (system's) | on purpose |
| Captions sent with a file | Not built | Not built | gap |
| Placeholder names the account | N/A | Not built | not yet (step 9, with accounts) |

1. The composer's follow-ups (waiting to send, a file waiting offline, the draft line naming mentions, oneself left
   out of mentions) are in the core and reach the Mac through the bridge, but no Swift changed and the Mac's half is
   not checked (M3, step 6).

## Files and media

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Attach files | Built (Ctrl+O) | Built (⇧⌘A) | on purpose (keys) |
| Photos library picker | N/A | Built | on purpose |
| Paste files and pictures (a shelf) | Built | Built | |
| Paste from Clipboard in picture menus | Not built | Built [6] | gap |
| Drop files on the conversation | Built | Built | |
| Drop on a sidebar row | Built | Not built | gap |
| Drag a message to a row (forward) | Built | Not built | gap |
| Drop on the Dock icon | N/A | Not built | not yet (step 13) |
| A link or text dragged in | Built | Built | |
| Drag files out | Built | Built [1] | |
| Large files in chunks, with progress | Built | Built (unchecked) | |
| Picture viewer | Built (its own) | Built (Quick Look) | on purpose |
| HEIC with no server preview | Built | Not built | gap |
| Pictures sent smaller | Built | Built [2] | |
| HEIC sent as JPEG | Built | Built (unchecked) [2] | |
| Save a file | Built (Save As…) | Built (to Downloads) | on purpose |
| Save As… on the Mac | N/A | Built | on purpose |
| Open With (choose the app) | Built | Built [3] | |
| Share a file (system's share menu) | N/A | Built | on purpose |
| Videos play | Built [4] | Built [4] | |
| Voice messages play | Built | Partly [5] | gap |
| Recording a voice message | Not built | Not built | gap |

1. Linux fetches the file as the drag starts (a link above 20 MB); the Mac gives the downloaded file, not yet a file
   promise (M3 step 5's open list).
2. With Send Pictures Smaller on (the default), the Mac's bridge makes the smaller copy with the core's
   `pictures::smaller`, decoding through ImageIO (the bridge's `PictureReader`); off, the file goes as it is.
3. The Mac's message menu and the player's toolbar have Open With… with the apps that open the file; QuickTime Player
   is left out for WebM, MKV and Ogg, which it claims but cannot open.
4. Both play a video or sound file in the app, streamed with range requests (`vox_core::playing`). Linux was checked
   in the GNOME VM (the Flatpak not yet); the Mac (AVKit, M3 step 16) on the macOS test VM. The Mac opens no WebM,
   MKV or Ogg: the card and the window say so with Open With… (ROADMAP.md, M3 step 16, for what is not checked).
5. The Mac shows a voice message as a file card; a click plays it, streamed, in the player's sound window (step 16).
   No step names a player in the bubble.
6. The Mac's composer + menu and the conversation's picture menu offer Paste from Clipboard while the pasteboard
   holds an image (a picture, or an image file copied in Finder): the composer's waits on the shelf as ⌘V puts it, the
   picture is set as a dropped one. Linux pastes with Ctrl+V only. Neither app chooses the account's own picture.

## Conversations

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The list: favourites, sections | Built | Built (a grid) [11] | on purpose |
| Sort orders, Manual by dragging | Built | Built | |
| Rows hold still under the pointer | Built | Built | |
| Unread badge, mention accent, status dot | Built | Built (a dot) [10] | on purpose |
| A call on, in the row | Built | Built | |
| Notifications-off mark in the row | Built | Built | |
| Row menu | Built | Built [1] | |
| Swipes on a row | N/A | Built (unchecked) | on purpose |
| Arrow keys open after a rest | N/A [2] | Built | on purpose |
| Archived | Built (a page) | Built (a folded section) | on purpose |
| Archive's Undo | Built (toast) | Built (⌘Z) | on purpose |
| The first archive's nudge | Built | Not built | gap |
| Leave, with Archive Instead | Built | Built | |
| Next and previous conversation keys | Built | Not built | not yet (step 7) |
| Favourites by number (⌘1 to ⌘9) | N/A | Not built | not yet (step 7); on purpose |
| Conversation windows | Not built | Built | gap |
| One page at a time when narrow | Built | N/A | on purpose |
| Connection banner, Try Again | Built | Built | |
| Header: name, status, people online | Built | Built (centred) [12] | on purpose |
| New Conversation, people picker | Built | Built (tokens) | |
| New Group, Join Open Conversation | Built | Built | |
| First message to someone new | Built | Built | |
| Details panel or inspector | Built (pages) | Built (tabs) | on purpose |
| Edit name, description, picture | Built | Partly [5] | gap |
| Participants, moderation, bans | Built | Built | |
| Add People | Built (a page) | Built (a sheet) | on purpose |
| Conversation settings [3] | Built | Built [6] | |
| Notification level | Built | Built | |
| Calls switch, important, sensitive | Built | Built | |
| Shared items | Built | Built [7] | |
| Clear History, Delete Conversation | Built | Built [8] | |
| Breakout rooms: dialog and bar | Built | Built (a sheet) [9] | on purpose |
| Only what may be done is offered | In work | Built [4] | in work |
| Failures said in words | In work | Built [4] | in work |

1. The Mac's row menu adds Open in New Window, Copy Link and Open in Browser; Linux has the last two as Go To's
   commands for the open conversation.
2. Linux moves the keyboard's focus and Enter opens, as GNOME's lists do; the Mac's source list selects at once and
   opens after 300 ms (`conversations::Passing`).
3. Read-only, message expiration, the lobby and its start time, who may mention everyone, open conversation,
   permissions, guests with a password and the link.
4. The core's `allowed` and `failure` for both apps. On the Mac each row carries `Here`: the composer gives way to
   the core's line, the call group hides or shows disabled with why, chips do not toggle where reacting is not
   allowed, and the + menu, File > Attach Files… and drops follow; its failures are the core's sentences through the
   bridge (`failure_words`). Poll…, New Thread… and Breakout Rooms… follow `Here` too. Both apps' details
   follow the core's `vox_core::details::Offers`.
5. The Mac's Edit… changes the name and the description; the picture's menu sets an image (a file, a dropped file or
   a photo) and removes it. Linux's emoji and colour picture is not built on the Mac.
6. On the Mac Message Expiration, Only Moderators Mention Everyone, Open Conversation, Permissions… and Guests are
   unchecked on the VM; Read-Only and the lobby with its start time were checked.
7. The Mac shows the pinned messages and Talk's kinds with Show All as a sheet; a poll opens the poll (its menu also
   goes to the message). Links and Show All are unchecked (Talk 25's overview has no link kind).
8. Both apps ask before Remove, with the same words ("Remove {name}?", a red Remove). Clear History is unchecked
   on the VM.
9. Both run on the core's `breakout` (the rooms fetched and changed, the bar's words). A call does not move with the
   rooms on the Mac yet (step 12, with calls).
10. People's statuses are the core's on both (`vox_core::statuses`: the words, with "Another status" for one the
   client does not know; which statuses show a dot and in which colour role, busy orange apart from do not disturb's
   red; the line beneath one's own name, "Connecting…" and "No status yet" until it is known, "No statuses on this
   server" where its user_status app is off, with the status items dimmed). The Mac reads them
   through the bridge (`status_words`, `status_dot`, `own_status_dot`, `own_status_line`, `statuses_offered`) and maps the roles to the
   system's colours. A breakout room's unread messages that alert count in its main conversation's badge, by the
   core's `sidebar::row_unread`; the bridge's rows take it, so the Mac has it too (unchecked on the Mac). While a
   room is open, Linux selects its main conversation's row (`sidebar::row_token`); the Mac's selection then is not
   checked. The Mac's row shows an unread dot (in the accent where Linux's count is) and no count, as Messages does;
   VoiceOver still says the count, in Linux's words.
11. The Mac shows the favourites as Messages shows its pinned conversations: a grid three across of round pictures
   with names, an unread dot on the picture, no section headers above them or the other conversations; Archived stays
   a folded section. Linux keeps titled sections, as GNOME's sidebars do. The row menu, VoiceOver's actions and Manual
   sorting by dragging are the same on both.
12. The Mac's toolbar centres the conversation's picture and name, a click opening the details, as Messages heads a
   conversation; the subtitle (people, online, a status, "In a call") is its tooltip and VoiceOver's value. Linux's
   header bar shows the name and the subtitle as its title.

## Search and Go To

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Go To (Ctrl+K, ⌘K), from every window | Built [6] | Built | on purpose (keys) |
| Sidebar search | Built (opens Go To) | Built (in place) [1] | on purpose |
| Message mode (Ctrl+Shift+K, ⇧⌘K) | Built | Built | |
| In: and From: filters | Built | Built [2] | |
| A row's actions (→, Tab) | Built | Partly [3] | not yet (steps 8, 12) |
| Commands | Built | Partly [4] | not yet (steps 7, 12) |
| Settings found by name | Built | Not built | gap |
| Forget a row (Ctrl+Delete, ⌘⌫) | Built | Built (unchecked) | |
| Forget What Go To Has Learned | Built | Built [5] | |
| Learned order kept on the device | Built | Built | |
| Open in a new window (⌘Return) | N/A | Built | on purpose |

1. The maintainer's decision 7 (`docs/palette.md`): on Linux the search button and typing in the list open Go To; on
   the Mac the sidebar's field shows the same engine's rows in place, and ⌘K opens the card. ⌥⌘F focuses the field,
   or message mode where the field does not show.
2. The Mac's sidebar takes Mail's tokens, both at once; message mode takes the first.
3. The Mac lacks a row's Call and Video Call (step 12; they open the conversation meanwhile) and Details (step 8).
4. On the Mac `MenuCommand.notBuilt` names each missing command's step: the call's (step 12).
5. In Settings, Privacy on the Mac, as Forget… with a question first; not in Go To.
6. Linux's other window is the call's: Go To opens over it, the call's commands leave it in front, and a place picked
   opens in the main window, brought forward.

## Calls

The Mac has audio calls, step 12's first half (the core's `vox-call` with the Mac's audio edges); video, screen
sharing and the mini window are its second half.

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Audio and video calls | Built | Partly (audio) | not yet: video (step 12) |
| Mesh, HPB, TURN, ICE restarts | Built | Built [8] | |
| Sheet before joining | Built | Built | |
| Recording consent | Built | Built (unchecked) | |
| Ringing: dialog or panel | Built (dialog) [10] | Partly (notification) | not yet: panel (step 12); panel on purpose |
| Call bar in a conversation, Join | Built | Built | |
| Mute, camera, device menus | Built | Partly (mute, microphone, speakers) | not yet: camera (step 12) |
| Switching devices mid-call | Built | Built (unchecked) [9] | |
| USB cameras (MJPEG, H.264), named | Built [1] | Not built | not yet (step 12) |
| A camera's failure said | Built [1] | Not built | not yet (step 12) |
| Continuity Camera | N/A | Not built | not yet (step 12); on purpose |
| Screen sharing | Built (portal) | Not built | not yet (step 12) |
| Small window while sharing | Built | Not built | not yet (step 12) |
| A preview of one's own share | Not built | Not built | gap |
| Grid, speaker view, pages, pin | Built | Not built | not yet (step 12) |
| A share in its own window, zoom | Built | Not built | not yet (step 12) |
| Raised hands numbered, hand toast | Built | Not built | not yet (step 12) |
| Reactions in a call | Built | Not built | not yet (step 12) |
| "You are muted" | Built | Built | |
| Push to talk | Built (Space) | Built (⌥Space, unchecked) | key on purpose |
| Call keys | Built (M, V, R) | Partly (⇧⌘M, ⇧⌘H) | not yet (step 12); ⇧⌘ on purpose |
| Full screen | Built (F11) | Not built | not yet (step 12) |
| End Call for Everyone (groups) | Built | Not built | not yet (step 12) |
| Recording state shown | Built | Built (unchecked) | |
| Live transcription | Built (unchecked) [2] | Not built | not yet (step 12) |
| Calls follow breakout rooms | Built [3] | Not built | not yet (step 12) |
| Echo cancellation, noise suppression | Built [4] | Built [4] | system's on purpose |
| Video on the GPU | Built [5] | Not built | not yet (step 12) |
| Mini window when hidden or closed | N/A [6] | Not built | not yet (step 12); on purpose |
| Closing the call window hangs up | Built | Built [6] | until the mini window (step 12) |
| Chat inside the call window | Not built | Not built | not yet (step 12); gap on Linux |
| Controls hide over video | Not built | Not built | not yet (step 12); gap on Linux |
| Background blur, video effects | Not built | Not built | on purpose [7] |
| End-to-end encrypted calls | Not built | Not built | (M4) |
| Dial-out to a phone | Not built | Not built | (parked) |
| Start or stop a recording | N/A | N/A | on purpose (web client) |

1. On `develop` after 1.0.0, checked with the lab's PipeWire camera; a real UVC camera, `vajpegdec` with one, and the
   Flatpak with an MJPEG camera are unchecked ("Found in use").
2. Built from Talk's documentation; the lab has no transcription service.
3. Checked on the internal signaling; the HPB's `switchto` is unchecked (M2).
4. AEC3 and RNNoise, each with a switch; checked on simulated rooms only (`docs/echo-test-plan.md`, M5). The Mac uses
   macOS's voice processing, below the app, by Noise Suppression's choice, and AEC3 where it is off or will not start
   (ARCHITECTURE.md, "Audio on the Mac"); only AEC3 has run, on the test VM, whose sound device refuses voice
   processing.
5. VA-API on Intel; AMD, NVIDIA and H.264 in hardware unchecked (M4, "Video efficiency"). The Mac's is VideoToolbox.
6. GNOME lets no app keep a window on top, so Linux has no mini window and closing the call window hangs up; the Mac
   is to keep the call in its mini window (`docs/mac-design.md`, "The mini window"), and hangs up until it has one.
7. The Mac's are the system's (Control Center), at no cost of ours; Linux's background blur is M4's "later, for
   their cost".
8. Mesh and the HPB checked on the test VM against the lab with a browser peer; TURN and ICE restarts are
   `vox-call`'s, unchecked on the Mac.
9. The engine restarts on a device change; the VM has one sound device, so no change was tried.
10. While someone types in a text field, Linux rings with the notification and shows the dialog once the typing
   pauses, so the dialog does not take a Return meant for the field. The Mac's panel (step 12) is to take no focus.

## Notifications

Both take what notifies from the core (`vox_core::notifications`).

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| A message's notification | Built | Built | |
| A picture on it | Built [1] | Not built [1] | entitlement |
| Important: urgent, time-sensitive | Built | Built [5] | |
| Sensitive: no text | Built | Built (unchecked) | |
| Withdrawn when read elsewhere | Built | Built | |
| Reply in the notification | Not built [2] | Built | unclear on Linux |
| Mark as Read in the notification | Not built | Built | gap on Linux |
| A click opens it at the message | Partly [6] | Built | |
| Grouped by conversation | N/A | Built | system's |
| Missed calls, with Join | Built | Built [7] | |
| A message's sound | Built (a setting) | Built [3] | on purpose |
| The ring's sound | Built | Partly [4] | not yet (step 12) |
| Do Not Disturb or a Focus | Built (the status) | Built (the Focus) | |
| A notification while not running | Not built | Not built | (M1: push proxy) |

1. Linux shows the conversation's picture; the Mac's communication notifications show the sender's, with the app's
   icon small, which needs the Communication Notifications entitlement: a Dev build shows the app's icon, with the
   sender as the title.
2. GNOME's notifications through the portal take buttons only; whether a reply field is possible through the portal's
   newer button purposes, or Plasma's own, is unclear.
3. On the Mac a message's sound is its notification's, played as the core decides and under System Settings' switches;
   Settings has only the ring.
4. The Mac rings with the notification's sound until its ringtone and panel (step 12; `docs/mac-design.md`, "Open
   questions", 2).
5. Time-sensitive needs its entitlement: a Dev build's are active.
6. Linux opens the conversation, not the message.
7. The Mac's missed call has Call Back, which opens the conversation and the call's sheet.

## Settings

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The window | Built (pages) | Built [1] | tabs on purpose |
| The account and Sign Out | Built | Built | |
| Trusted certificates, Remove | Built | Built (unchecked) | |
| Run in Background | Built | N/A | on purpose |
| Start or Open at Login | Built | Built [2] | |
| Send Pictures Smaller | Built | Built | |
| Look Up Link Previews Here | Built | Built | |
| Unarchive on New Messages | Built | Built | |
| Count Every Unread Conversation | Built | Built | |
| Show Notifications | Built | Partly [8] | on purpose (System Settings) |
| Sounds for messages and calls | Built | Partly [3] | on purpose |
| Ring in a Panel | N/A | Partly [3] | not yet (step 12) |
| Echo and noise switches | Built | Partly [4] | not yet (step 12); on purpose |
| Push to talk switch | Built | N/A [5] | on purpose |
| Devices | Built | Partly [9] | not yet (step 12) |
| People strip | Built | Partly [9] | not yet (step 12) |
| Video Effects…, Mic Mode… | N/A | Built (unchecked) [10] | on purpose |
| App icon | Built [6] | Built [6] | on purpose |
| Top bar or menu bar icon | Built (on) | Built (on) | |
| Stay in the Dock without a Window | N/A | Built | on purpose |
| Read status, typing privacy | Built | Built | |
| A language setting | Not built | N/A [7] | on purpose |

1. Six tabs in the toolbar (General, Accounts, Notifications, Audio and Video, Appearance, Privacy), the window's
   height following the tab, the last tab remembered; the rows named by the core's catalog, as Linux's pages are.
2. The Mac offers Open at Login once, in an alert after the first sign-in, and General has its switch (SMAppService);
   it starts without a window.
3. The Mac has one sound setting, Ring, with Ring in a Panel; a message's sound is the system's
   (`docs/mac-design.md`, "Settings"). Ring acts, with the Focus; Ring in a Panel is stored for the panel (step 12).
4. The Mac's Noise Suppression is a choice (macOS, RNNoise, WebRTC's, Off), the system's by default, read as a call
   starts: macOS's voice processing for the first two (with RNNoise after it for the second), AEC3 with WebRTC's or
   no noise suppression for the others.
5. Push to talk on the Mac is ⌥Space held in the call window, always there; the catalog's switch is Linux's only.
6. Not offered in the Flatpak (ARCHITECTURE.md, "The app icon's choice"). The Mac's offers Grey and Sky, each in the
   light and dark appearance, in the Dock while it runs (`docs/mac-design.md`, "Settings").
7. Linux has none (`LANGUAGE` chooses; ROADMAP.md, "Translations"); the Mac gets the system's per-app language once it
   has catalogs.
8. The Mac says whether macOS allows its notifications, with Open Notification Settings…; the switch is the system's.
9. The pickers (System Default first, the microphone's level meter, the camera's preview, Play Test Sound) are built;
   a call uses the microphone and speakers chosen, the camera with step 12's second half.
10. The system's menus, for the camera and microphone Settings' preview runs. The preview's camera runs on a format
   that takes the effects (the menu lists only what the active format supports), and the app is made active first.
   Not checked: the test VM has no camera.

## Accounts and sign-in

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Login Flow v2 in the browser | Built | Built | |
| Untrusted certificate, trust by fingerprint | Built | Built [1] | |
| Certificate changed, Client Push's own | Built | Built (unchecked) | |
| Where the app password is kept | Built (keyring) | Built (Keychain) | on purpose |
| Sign Out revokes the app password | Built | Built | |
| Signed out by the server | Built | Built (unchecked) | |
| Status | Built | Built [3] | |
| Status message | Built | Partly [2] | gap |
| Presence heartbeat | Built | Built | |
| The account at the sidebar's foot | Built | Built | |
| More than one account | Not built | Not built | (M2, to be designed) |

1. The Mac adds Show Certificate… (the system's panel). Its browser half is unchecked: the lab has no HTTPS.
2. The Mac sets a text, or clears it; Linux also takes an emoji, the server's suggested messages and when it clears.
3. Both show one's own status as a dot on the account's picture at the sidebar's foot, its words beneath the name;
   both from the core (Conversations, note 10). A server whose user_status app is off answers Talk's 404 with the OCS
   status 998; `talk-api` reads it as not offered and the core says "No statuses on this server", dims the status
   items and sends no heartbeat there, where it said the status message was "no longer on the server". The fix is the
   core's, so Linux has it too.

## Running in the background

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Closing the window keeps it running | Built (a setting) | Built [1] | on purpose |
| The first close's notification | Built | N/A | on purpose |
| Top bar icon or menu bar item | Built (on) | Built (on) | |
| Its badges and menu | Built | Partly [2] | not yet (step 12) |
| Unread count on the Dock or launcher | Built [3] | Built [3] | |
| Starting at login, hidden | Built | Built | |
| Stay in the Dock without a Window | N/A | Built | on purpose |
| Quitting during a call asks | N/A | Built | on purpose |
| State restored at the next launch | Partly [4] | Built [4] | |

1. Always, as Mac apps do, with no setting: Linux's Run in Background is a setting (on by default), and with it off
   Linux quits with its window. The main window comes back with its conversation from the Dock icon, ⌘0, the menu bar
   item or opening the app again. Automatic termination, which SwiftUI turns on, is off for the run, so macOS does not
   end the app while no window shows.
2. The unread dot and the menu (Open Vox Nubis, New Messages in N Conversations, Status, Set Status Message…,
   Settings…, Quit); a ringing call and the call this client is in, with their badges and rows, come with calls.
3. The count of conversations whose unread messages alert, a breakout room's in its main conversation, the core's
   (`vox_core::background`), which both apps' menus also say ("New Messages in 3 Conversations"). Linux's is Unity's
   launcher count, which Ubuntu's dock, Dash to Dock and KDE Plasma's task manager show; GNOME's own dash shows none.
4. Linux keeps the window's size and maximised state, not the open conversation across a restart. The Mac reopens
   the main window's conversation at every launch, and restores its windows with the system's (after ⌥⌘Q, or with
   System Settings' "Close windows when quitting an application" off); a launch at login restores none.

## Accessibility

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Rows and messages named for a reader | Built [1] | Built [1] | |
| A message's actions as reader actions | N/A | Built | on purpose |
| New messages announced | Built | Not built | not yet (step 14) |
| Rotors (messages, mentions, links) | N/A | Not built | not yet (step 14) |
| Heard end to end with a screen reader | Not built [2] | Not built | (Linux: M2; Mac: step 14) |
| Reduced motion | Built [3] | Not built | not yet (step 14) |
| High or increased contrast | Built [3] | Not built | not yet (step 14) |
| Text size | Built (the system's) | Built (View menu) | on purpose [4] |
| Touch: long press | Built (unchecked) | N/A | on purpose |

1. Read through the accessibility tree (AT-SPI, the Mac's accessibility API); Orca was heard for Go To and the
   keyboard areas only, VoiceOver's caption panel read for Go To only.
2. M2's open accessibility item; Orca in the lab VM stops answering after a few events.
3. Linux follows GTK's animations switch (the call's reactions, Preferences' row light) and libadwaita's high
   contrast (the composer's ring).
4. GNOME scales text for every app; macOS has no system text size for Mac apps, so the Mac's View menu has Make Text
   Bigger, Smaller and Normal Size, as Messages.

## Keyboard

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Ctrl or ⌘ for the common keys | Built | Built | on purpose |
| Every command in the menu bar | N/A | Built [1] | |
| A list of the keys | Built (dialog) | Built (window) [2] | on purpose |
| Straight to an area | Built (Alt+1 to 4) | Built (⌃1 to ⌃4) [3] | keys on purpose |
| Round the areas | Built (F6) | Built (unchecked) [4] | on purpose |
| Message field from anywhere | Built (Ctrl+L) | Built (⌘L) | |
| Typing in the messages goes to the field | Built | Built | |
| Undo for what a toast undoes | Built (toast) | Built (⌘Z) | on purpose |

1. Every menu of the design; the commands of later steps (calls) are there, dimmed, with their keys.
2. Linux's shortcuts dialog (Ctrl+?); the Mac's menus show each key, and Help > Keyboard Shortcuts lists them in a
   window read from the menus (no Apple Help Book yet).
3. ⌃4 (the details) is unchecked on the VM.
4. Full Keyboard Access's Tab between the Mac's focus sections, unchecked.

## Localisation

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The app's texts translated | Built [1] | Not built | gap |
| Launcher entry translated | Built | N/A | on purpose |
| Clock format followed | Built [2] | Built (the system's) | on purpose |
| Dates in the texts' language | Partly [3] | Unclear | unclear |
| What the server says, in its language | Built | Built | |

1. Danish in full, not yet read by a Danish speaker; eight more languages hold Verso's 22 glossary terms (ROADMAP.md,
   "Translations"). The Mac's English only: the catalogs and `tr(_:comment:)` are designed there, with no M3 step.
2. GNOME's clock format, Plasma's clock or region; in the Flatpak on Plasma, the region's.
3. Month and day names follow `LC_TIME`, not the texts' language (ROADMAP.md, "Translations"). Not looked at on the
   Mac.

## Packaging and updates

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Release tarball, x86_64 and aarch64 | Built [1] | N/A | on purpose |
| Flatpak bundle | Built | N/A | on purpose |
| Flathub | Not built | N/A | on purpose; Linux: First release |
| Homebrew cask | Built | Built, unreleased [3] | in work (step 15) |
| Signed, notarized disk image | N/A | Built, unreleased [3] | in work (step 15) |
| In-app updates | N/A | Built [2] | on purpose |
| Release notes per platform | Built | Built, unreleased [3] | in work (step 15) |
| Sandboxed | Built (Flatpak) | Built | |
| About with the non-affiliation notice | Built | Built | |
| Troubleshooting information | Built (About) | Built (Help) | on purpose |

1. aarch64 is built by the release workflow but has not run on ARM hardware with a desktop.
2. Sparkle installs from inside the sandbox (checked), from the feed on Vox Nubis's page, checked against Vox Nubis's
   own key. Linux updates through Homebrew or Flatpak.
3. The release workflow's `macos` job, the casks' `on_macos` part and the macOS section of the notes are built; the
   first Mac release waits for the maintainer's last steps (ROADMAP.md, M3, step 15). Apple silicon alone.

## The desktop's own integration

Each platform's own; a row only one platform can have is N/A on the other.

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| AppIndicator top bar icon | Built | N/A | on purpose |
| Plasma's system tray, critical ring | Built | N/A | on purpose |
| GNOME's background apps (Flatpak) | Built | N/A | on purpose |
| Portals: files, camera, screen, secret | Built | N/A | on purpose |
| App icon following the style | Built [1] | Not built | not yet (step 9) |
| GNOME Shell search provider | Not built | N/A | gap |
| KRunner | Not built | N/A | gap |
| Spotlight: conversations | N/A | Not built | not yet (step 13) |
| Share extension | N/A | Not built | not yet (step 13) |
| Handoff | N/A | Not built | not yet (step 13) |
| Quick Look | N/A | Built | on purpose |
| Login item helper | N/A | Built | on purpose |
| App Intents, Focus filter, widgets | N/A | Not built | not yet (after the release) |
| Talk links open in the app | Not built | Not built | (later, both) |

1. Outside the Flatpak; the Mac's sets the Dock's icon while it runs.
