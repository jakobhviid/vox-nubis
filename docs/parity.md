# Feature parity: Linux and the Mac

Every user-facing feature of the GNOME app (`linux/`, released as 1.0.0) and the Mac app (`mac/`, M3, in beta since
1.2.0-beta.1), side by side, and why they differ where they do. Read from the code on `develop` at eecb9b2
(2026-12-24), with SPEC.md, DESIGN.md, `docs/mac-design.md`, `docs/palette.md` and ROADMAP.md; a doc's "planned" is
not counted as built.

**States:** Built; Partly (what is missing is in the notes); Not built; N/A (not applicable on that platform); In
work (on a branch now); Unclear (the note says why). "(unchecked)" after Built: built, but not checked on that
platform's lab VM.

**Why they differ:**
- **on purpose:** the platform's own way (Ctrl and ⌘, a share extension, the top bar icon); the Mac's are listed in
  `docs/mac-design.md`, "Where the Mac differs from Linux, on purpose".
- **not yet (step N):** a step of ROADMAP.md, M3 (or the milestone or section named) brings it.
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
| Built | 288 | 304 |
| Partly | 1 | 6 |
| Not built | 12 | 11 |
| N/A | 38 | 18 |
| In work | 0 | 0 |
| Unclear | 0 | 0 |
| Of the built, unchecked | 5 | 14 |

Of the 339 rows, 200 are the same on both apps (an empty last column, or only a later step named there); of the rest,
15 are **not yet** (a step brings it), 121 **on purpose**, 2 **gaps** and 1 **unclear**, counted from the rows' first
words and last column. The 2 gap rows make the 2 items below.

### The gaps, with a recommendation

Both apps:
1. **Captions on files** (Talk's `media-caption`): both send the text as a message of its own. A design question
   already in M2's Talk compatibility list. Recommend: the maintainer decides; fine to keep as is meanwhile.

Linux only:
2. **Conversation windows** (the Mac opens a conversation in a window of its own). Recommend: fine to differ;
   record as on purpose (GNOME's chat apps keep one window).

Mac only (open items or designed parts that no step owns):
The rows behind each are marked **gap** in the tables below.

## Chat: the timeline

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Bubbles, runs, days, big emoji | Built | Built [14] | on purpose (Messages' look) |
| Markdown, mentions, links | Built | Built | |
| Cached runs and gaps at once on opening | Built | Built | |
| Link preview cards | Built | Built | |
| Pictures and picture groups | Built | Built | |
| System lines, folded runs | Built | Built | |
| Typing line, and telling others | Built | Built | |
| Read ticks | Built | Built (Read, Delivered) [14] | on purpose |
| "New Messages" line, jump button | Built [1] | Built | |
| Jump keys (⌘J, ⇧⌘J) | N/A | Built | on purpose (the menu bar) |
| Older pages keep the view still | Built [2] | Built | |
| Going to a message, gaps filling | Built | Built | |
| Opening again where it was left | Built (across starts) | Built (across starts) [11] | |
| Reactions shown, who reacted | Built | Built [3] | on purpose (on the corner) [14] |
| Adding any reaction | Built | Built [4] | |
| Hover bar on a message | Built | Built [14] | on purpose (with the time) |
| Reply | Built | Built | |
| Reply by a two-finger swipe | N/A | Built | on purpose |
| Reply Privately | Built [12] | Built [12] | |
| Edit, Up edits the last | Built | Built | |
| Delete | Built [15] | Built [15] | |
| Copy, copy link, open in browser | Built | Built | |
| Forward | Built | Built [9] | |
| Pin and unpin | Built | Built [5] | |
| Pin bar, hide | Built | Built | |
| Mark Unread from Here | Built | Built | |
| Its Undo | Built (toast) | Built (⌘Z) | on purpose |
| Remind Me | Built | Built | |
| Message menu complete | Built | Built [6] | |
| A message's menu by keyboard | Built | Built (the Message menu) | on purpose |
| Pending message: Retry, Edit, Discard | Built | Built | |
| Threads summarised in place | Built | Built | |
| Threads list and a thread's view | Built (details panel) | Built (popover, pane) | on purpose |
| Reply in Thread | Built (composer) | Built (the pane) | on purpose |
| Start a thread | Built [10] | Built | |
| Rename a thread | Built (dialog) [13] | Built (in place) [13] | on purpose |
| A thread's title in the timeline | Built | Built | |
| Following a thread | Built (bell menu) | Built (bell menu) | |
| New thread replies marked (summary, pill, entry point) | Built | Built [16] | |
| A reply not seen stays new after closing and a restart, one mark for both windows | Built | Built [16] | |
| Poll card | Built | Built | |
| Voting, results, ending a poll | Built | Built [7] | |
| Find in Conversation | Built | Built | |
| Look Up, Translate, Services on text | N/A | Built | on purpose |
| Translate a whole message | N/A | Built [17] | on purpose |
| Message hits paging in the sidebar | N/A | Built [8] | on purpose |

1. Linux's "New Messages" placement: opened with unread messages the line sometimes ends 250 to 300 points above the
   view's top as link cards fill in (M3 step 5's open list).
2. Linux stops a fling under way where a page lands (GTK's deceleration would otherwise carry the view up by the
   page's height); the Mac's momentum goes on.
3. The Mac asks for the names again by the core's fingerprints, as Linux, at each hover over a reaction (the
   bridge fetches them only when the reactions changed).
4. The Mac's Add Reaction (the hover bar, the menus, ⌘T) opens a popover with the quick reactions and a search of
   every emoji. A chip's click adds or takes back as on Linux.
5. Both apps offer what the core's `allowed` answers; on the Mac a moderator's Pin for Everyone and Unpin were
   checked on the test VM.
6. The Mac's Message menu also has New Poll… and New Thread…, as its composer's + menu does (Linux has them in the
   composer's + menu, as Poll… and Thread…, and in Go To).
7. Both name who voted for each option once a public poll has ended (Talk sends the names only then; the core's
   `polls::OptionView::voters`), say before one votes that an anonymous poll shows its results only when it ends and
   without names, ask before End Poll, and read an open poll again every 10 seconds while it shows.
   Linux's poll window is heard in order with Orca as it opens: the dialog, the question, the byline and the
   anonymous note, each once, then the first option; an ended poll's question takes the focus. VoiceOver on the
   Mac's sheet is not checked.
8. The Mac's sidebar shows the server's message hits, the next page as the last one shows, and a hit opens its
   conversation at the message, as Go To's do; "Search messages for" goes on in Go To's message mode. Linux's search
   is Go To's (decision 7), so it has no sidebar hits.
9. Both apps forward through the core's `forward::send_each`, to several conversations at once, chosen as tokens in a
   field completed by the core's `forward::targets` (docs/palette.md, rule 6), with an optional note sent first. Linux says the outcome in one toast, the Mac in the conversation. Both say a file that will not go (its
   owner did not let it be shared on) as the dialog or sheet opens, Forward dim when nothing else would go. The Mac's
   thread pane forwards a reply older than the timeline holds, from the pane's own pages.
10. Linux starts a thread from the composer's + menu (Thread…), the Threads page's plus and Go To's New Thread…,
   on a page in the details panel; the Mac from its + menu, Message > New Thread…, the popover's foot and Go To.
11. Both keep the place across starts, with the cache: the core's reading places get the account's files
   (`ReadingPlaces::keep_in`, on the Mac in the bridge at the connection and as a conversation opens), and both tell
   the place and wait for the cache at Quit (two seconds at most), so the run around it is kept. The cached runs and
   gaps come from the core's driver on both, and both ask a gap again once the core answers an ask that failed for
   the connection. Unread messages win over the place on both.
12. Both offer it where the core's `allowed` does (another user's message in a group or public conversation, not for
   a guest account, not in a classified conversation): Linux in the message menu and on a message found in Go To (→
   or Tab), the Mac in the message menu, the Message menu, VoiceOver's actions and on a message found in Go To (→ or
   Tab). A pending private reply taken back comes back private on both. Both open the one-to-one with the author (made if there is none) with the
   reply started, and the quote names the group and opens it at the message.
13. Both offer it to the first message's author, or an owner or moderator, where they may write (the core's
   `Here::rename_thread`), with the core's words for a title it refuses, and the open thread follows a rename and
   others' replies. Linux renames in a dialog from the details panel's Threads pages (a thread's row menu and its page's header menu);
   the Mac in place, as Finder and Notes rename, from the thread pane's Thread Menu, a double click on its title, and a
   row's context menu in the Threads popover. Both show the new title and level at once, from the store's intents
   (`store::threads`), and the server's again after a refusal; Linux says the refusal in a toast, as its other
   intents do, the Mac in red under the popover's list or in the pane, where the field was, since a popover and a
   pane have no toast.
14. The Mac draws the chat as Messages on macOS 27 does (`docs/mac-design.md`, "The timeline"; the maintainer's
   decision, December 2026), Linux as GNOME's chat apps do (DESIGN.md, "The timeline"). On the Mac: one's own bubbles
   solid in the accent under white text, each accent darkened until white reads at 4.5:1, where Linux tints them;
   a tail on a run's last bubble; no time in the bubbles, but a centred line over a message after a 15-minute pause
   and over a day's first row, the exact time on the hover bar (at the bubble's lower corner), in the tooltip and atop
   the message menu, where Linux has the time in each bubble's foot, trailing a text's last line where it fits; "Read" under one's own newest that everyone has
   read and "Delivered" under one's own newest that nobody has, from Talk's common read, where Linux has GNOME's ticks
   in the newest's foot alone (one: the server has it; two: read by everyone). Neither marks each older message, as
   Talk keeps one read marker: Linux marks its own newest, the Mac, as Messages, the newest read and the newest
   delivered (two lines while newer messages wait to be read); a pending clock and a failed mark stay on each
   message that has one;
   reactions as badges on the bubble's upper corner, where Linux has chips under it. What each shows is the same.
15. Both draw a deleted message in its bubble, on its side, with "Message deleted" in italics; Linux has its time at
   the foot, as every bubble there does, and the Mac on the hover bar, as for every message.
16. Both mark a thread's replies not seen the same way, from the core's store (one `threads::Seen` per conversation in
   `store::read`, its `Reading`, `attention_line`): a dot and "2 new replies" on the summary, the pill at the timeline's foot, the conversation's
   row counting them, and the threads' entry point. Linux's entry point is the details panel's Threads row with the
   count beside its arrow (it has no Threads button in the header bar); the Mac's is the toolbar's Threads button with
   an accent count inside it, as the call window's Chat button counts (a `.badge` on a toolbar item is cut off by its
   glass), and bold rows with a dot in its popover. Each pill follows its platform: GNOME's OSD pill, a glass capsule
   on the Mac.
17. The system's Translation panel over the message (SPEC.md, "The Mac's own integration"). GNOME has no system
   translation for an app to call.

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
| Waiting offline, sent when back | Built | Built [1] | |
| A message sent with its conversation closed, and after a restart (one outbox, the store's) | Built [5] | Built [5] | |
| Edits, deletions and reactions shown at once, waiting offline, sent when back | Built [5] | Built [5] | |
| Send later: in an hour, tomorrow 9:00 | Built [4] | Built [4] | |
| Send later: a custom time | Built | Built | |
| Scheduled messages list, edit, cancel | Built | Built | |
| The open scheduled list follows other devices | Built [3] | Built [3] | |
| Keys for bold, italic, struck | Built (Ctrl+B, Ctrl+I, Ctrl+Shift+X) | Built (⌘B, ⌘I, ⇧⌘X) | on purpose (keys) |
| Format menu | N/A | Built | on purpose (the menu bar) |
| Spell checking | Built (libspelling) [2] | Built (system's) [2] | |
| Writing Tools, dictation, substitutions | N/A | Built (system's) | on purpose |
| Captions sent with a file | Not built | Not built | gap |
| Placeholder names the account | N/A | Not built | not yet (M2, more than one account) |

1. The composer's follow-ups (waiting to send, a file waiting offline, the draft line naming mentions, oneself left
   out of mentions) are in the core and reach the Mac through the bridge. Of the Mac's half, a text waiting to send
   while the server could not be reached, and sent once it could, was checked on the test VM; the rest was not.
2. Linux's Check Spelling is in Preferences and the composer's menu, with the language kept; the Mac's is the
   system's, in the composer's context menu, so Settings has no row for it.
3. Linux reads the open list again every 60 seconds, so a message scheduled, changed or cancelled on another device
   comes in; it draws again only when what it shows changed, keeping the focus, and a failed reading keeps the list.
   The Mac's sheet does the same on the core's timer (the bridge's `scheduled_read_every`), not while a message in it
   is being edited.
4. Linux confirms in the core's words: "Scheduled for today at 15:00", "Scheduled for tomorrow at 09:00", or the
   date and time further off (`send_later::scheduled_for`). The bridge's `scheduled_notice` gives the Mac the same
   words; its notice still says the date and time ("Scheduled for 24 Dec 2026 at 15:00").
5. Since the store took the outbox (docs/store.md, 3.6, "As built"), every message, edit, deletion and reaction is an
   intent in its conversation's messages lane, run by the account's driver, so both apps behave alike by
   construction; a reply from the Mac's notification goes the same way. A failure is said once: in the open
   conversation, else as Linux's toast or the Mac's line at the sidebar's top.

## Files and media

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Attach files | Built (Ctrl+O) | Built (⇧⌘A) | on purpose (keys) |
| Photos library picker | N/A | Built | on purpose |
| Paste files and pictures (a shelf) | Built | Built | |
| Paste from Clipboard in picture menus | Built [6] | Built [6] | |
| Drop files on the conversation | Built | Built | |
| Drop on a sidebar row | Built | Built [7] | |
| Drag a message to a row (forward) | Built | Built [7] | |
| Drop on the Dock icon | N/A | Not built | not yet (step 13) |
| A link or text dragged in | Built | Built | |
| Drag files out | Built | Built [1] | |
| Large files in chunks, with progress | Built | Built | |
| Picture viewer | Built (its own) | Built (Quick Look) | on purpose |
| HEIC with no server preview | Built | Built | |
| Pictures sent smaller | Built | Built [2] | |
| HEIC sent as JPEG | Built | Built [2] | |
| Save a file | Built (Save As…) | Built (to Downloads) | on purpose |
| Save As… on the Mac | N/A | Built | on purpose |
| Open With (choose the app) | Built | Built [3] | |
| Share a file (system's share menu) | N/A | Built | on purpose |
| Videos play | Built [4] | Built [4] | |
| Voice messages play | Built | Built [5] | on purpose (Messages' look) |
| Recording a voice message | Built [8] | Built [8] | on purpose (each platform's encoder) |

1. Linux fetches the file as the drag starts (a link above 20 MB); the Mac gives the downloaded file, not yet a file
   promise (M3 step 5's open list).
2. With Send Pictures Smaller on (the default), the Mac's bridge makes the smaller copy with the core's
   `pictures::smaller`, decoding through ImageIO (the bridge's `PictureReader`); off, the file goes as it is. On the
   test VM a 6016-pixel HEIC photo went as a 1600-pixel JPEG, and as itself with the setting off.
3. The Mac's message menu and the player's toolbar have Open With… with the apps that open the file; QuickTime Player
   is left out for WebM, MKV and Ogg, which it claims but cannot open.
4. Both play a video or sound file in the app, streamed with range requests (`vox_core::playing`). Linux was checked
   in the GNOME VM (the Flatpak not yet); the Mac (AVKit, M3 step 16) on the macOS test VM. The Mac opens no WebM,
   MKV or Ogg: the card and the window say so with Open With… (ROADMAP.md, M3 step 16, for what is not checked).
5. Both play a voice message in its bubble, one at a time, fetched as its row shows for its length
   (`vox_core::playing::voice_message` decides which files): Linux with Play, a progress bar and "0:03 / 0:07"; the
   Mac as Messages, a play button, the recording's waveform filling as it plays (a click or drag moves it) and the
   length, then the time left. A kind the Mac does not play (Ogg, WebM) stays a card saying so; Talk takes only files
   named `.mp3` and `.wav` as voice messages (an `.m4a` or Ogg sent so arrives as a plain file), and both play the
   three kinds sent so: MP3, WAV, and AAC in MPEG-4 named `.mp3` (the Mac's and Talk's mobile apps'), which Linux
   plays where GStreamer has an AAC decoder (README.md).
6. Both apps' composer + menu and the conversation's picture menu offer Paste from Clipboard while the clipboard
   holds an image (a picture, or an image file copied in Finder or Files): the composer's waits on the shelf as ⌘V
   or Ctrl+V puts it, the picture is set as a dropped one. Linux watches the clipboard (`clipboard.rs`) and hides the
   items while it holds no image. Neither app chooses the account's own picture.
7. Both take a drop on a conversation's row (and the Mac on a favourite's tile), the row lit while the drop is
   over it: a message or a file dragged from a timeline is forwarded there at once (`forward::send`, a note in the
   conversation it came from says where it went); files, a picture, a link or text open the conversation and go
   as a drop on its composer does (files sent, a link or text put in the message field). The Mac drags a message
   from the room beside its bubble, a file by its card, a voice message by its length; dragging on the waveform
   moves the playing place instead. Linux drags a voice message by its player, a file by its card, the message from
   elsewhere on its bubble, and a bubble that is only a file as that file. A message dropped on another account's
   row is not taken, and both say why (Linux in a toast, the Mac in passing in the conversation it came from), as
   Talk forwards within one server (docs/store.md, D62).
8. Both record from the composer's microphone button (2.1): a click records until Stop, a press held past 0.4 s
   records until let go; the level and the time show, then it is played back, sent or deleted (Escape, the bin).
   The rules are the core's (`vox_core::voice_recording`: 1 s to 10 min, the file's name, the words, refused during
   a call), the file named `.mp3` on both; what is in it is each platform's (ARCHITECTURE.md, "Voice messages"): Linux
   MP3 at 64 kbit/s with GStreamer (WAV where it has no MP3 encoder), the Mac AAC in MPEG-4 at 64 kbit/s with
   `AVAudioRecorder`, as Talk's iOS app records (macOS has no MP3 encoder), which asks for the microphone the first
   time. Linux records from the call's chosen microphone, the Mac from the system's input.
   Checked in the GNOME VM (a synthesized voice as the microphone) and on the macOS test VM (whose input is silent):
   click and hold, review and play, Send, Delete and Escape sending nothing, the refusal in a call, each app showing
   and playing the other's as a voice message (with the formats named `.mp3`: Linux's MP3 and its WAV fallback, the
   Mac's AAC, each also in Talk's web client); on the Mac the first press's prompt, allowed and refused.

## Conversations

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The list: favourites, sections | Built (a grid by default, rows as an option) [11] | Built (a grid) [11] | on purpose |
| Sort orders, Manual by dragging (each account's own; among another account's rows it stays, and is said why, D61) | Built | Built | on purpose (Linux drops onto a row, before it; the Mac between rows, so the end of an account's rows too) |
| The list at a start without the server, from the cache [17] | Built | Built | |
| Rows hold still under the pointer | Built | Built | |
| Presence dots | Built | Built [10] | |
| Unread in the list | Built (bold, a count capsule) | Built (a gutter dot, "@") [10] | on purpose (each platform's own mark) |
| Bold in the list | Built (unread) | Built (names always) [10] | on purpose (each platform's meaning of bold) |
| A call on, in the row | Built | Built | |
| Notifications-off mark in the row | Built | Built | |
| Row menu | Built | Built [1] | |
| A row's change shows at once, back and said where refused [16] | Built | Built | |
| A change waiting for the server marks its row or tile (a clock) [16] | Built | Built | |
| Swipes on a row | N/A | Built (unchecked) [14] | on purpose |
| Arrow keys open after a rest | N/A [2] | Built | on purpose |
| Archived | Built (the filter) [15] | Built (the filter) [15] | |
| The list's filter: Unread, Mentions, Favorites | Built [15] | Built [15] | |
| Archive's Undo | Built (toast) | Built (⌘Z) | on purpose |
| An open archived conversation says so | Built (the subtitle) | Built (a bar) [15] | on purpose |
| Sending a message unarchives | Built | Built | |
| A message scheduled here, posted while the app was closed, unarchives at the next start [17] | Built | Built (unchecked) | |
| Someone writing in an open archived conversation brings it back at once [16] | Built | Built | |
| Leave, with Archive Instead | Built | Built | |
| Next and previous conversation, unread | Built (Alt+↑, Alt+↓) | Built (⌃Tab, ⌥⌘↓) [13] | on purpose (keys) |
| Favourites by number (⌘1 to ⌘9) | N/A | Built | on purpose (Alt and a number are the areas on Linux) |
| Conversation windows | Not built | Built | gap |
| One page at a time when narrow | Built | N/A | on purpose |
| Connection banner, Try Again | Built | Built | |
| Header: name, status, people online | Built | Built (centred) [12] | on purpose |
| New Conversation, people picker | Built | Built (tokens) | |
| New Group, Join Open Conversation | Built | Built | |
| First message to someone new | Built | Built | |
| Details panel or inspector | Built (pages) | Built (tabs) | on purpose |
| Archive beside Leave in the details | Built | Built | |
| Moderators' settings apart from one's own | Built (a page, no row for members) | Built (a Settings tab) | on purpose |
| Edit name, description, picture | Built | Built [5] | on purpose (the colours) |
| Participants, moderation, bans [18] | Built | Built | |
| Add People | Built (a page) | Built (a sheet) | on purpose |
| Conversation settings [3] | Built | Built [6] | |
| Notification level | Built | Built | |
| Calls switch, important, sensitive | Built | Built | |
| Shared items | Built | Built [7] | |
| Clear History, Delete Conversation | Built | Built [8] | |
| Breakout rooms: dialog and bar | Built | Built (a sheet) [9] | on purpose |
| Only what may be done is offered | Built [4] | Built [4] | |
| Failures said in words | Built [4] | Built [4] | |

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
   follow the core's `vox_core::details::Offers`. Linux's conversation menu follows a role changed from another
   client (Breakout Rooms shows and hides with it).
5. The Mac's Edit… changes the name and the description; the picture's menu sets an image (a file, a dropped file, a
   photo or the clipboard's), an emoji on a colour (Choose Emoji…, drawn by the server, as Linux's), and removes it.
   The colours are each platform's own: GNOME's accent colours on Linux, macOS's on the Mac, with Talk's default on
   both.
6. On the Mac Message Expiration, Only Moderators Mention Everyone, Open Conversation, Permissions… and Guests are
   unchecked on the VM; Read-Only and the lobby with its start time were checked.
7. The Mac shows the pinned messages and Talk's kinds with Show All as a sheet; a poll opens the poll (its menu also
   goes to the message). Links and Show All are unchecked (Talk 25's overview has no link kind).
8. Both apps ask before Remove, with the same words ("Remove {name}?", a red Remove). Clear History is unchecked
   on the VM.
9. Both run on the core's `breakout` (the rooms fetched and changed, the bar's words). On both, a call moves with the
   rooms (the core's `breakout::Follower`, Calls, 3) and with the bar's Back to Main Room and Go to Your Room.
10. The same on both (DESIGN.md, "Presence and unread"): a dot on a picture is presence only. Unread differs on
   purpose: Linux has GNOME's bold and a count capsule; the Mac has Messages' and Mail's dot in the row's leading
   gutter (at a favourite's upper left), filled in the accent while it alerts and a hollow grey ring otherwise, "@" in
   its place for a mention, and no count in rows (the row's tooltip and VoiceOver say it; the Dock's badge counts the
   conversations that need the person; Go To keeps the capsule). Its place, not its colour, tells it from presence. People's statuses are the core's (`vox_core::statuses`: the words, with "Another status" for one the
   client does not know; which statuses show a dot, its palette in light and dark, contrast checked by the core's
   tests, and its mark; the line beneath one's own name, "Connecting…" and "No status yet" until it is known, "No
   statuses on this server" where its user_status app is off, with the status items dimmed). Linux takes the palette
   as style rules (`statuses::css`), the Mac through the bridge (`status_look`, `status_dot`, `own_status_dot`,
   `status_colour_words`, the rows' `presence`). Dots on one-to-one rows, Participants, the people pickers, Go To's
   one-to-ones and people, the conversation header's picture and the account. The capsule is the core's
   `sidebar::Capsule` (the count, "99+", "@"; the accent while it alerts). Bold differs on purpose: on Linux it means
   unread, as in GNOME's apps (a read row's name and last message are regular); on the Mac every name is bold, as in
   Messages, and the gutter dot marks unread. Screen readers hear the status after the name and the
   count in words. A breakout room's unread messages that alert count in its main conversation's capsule, by the
   core's `sidebar::row_unread`; the bridge's rows take it, so the Mac has it too (unchecked on the Mac). While a
   room is open, Linux selects its main conversation's row (`sidebar::row_token`); the Mac's selection then is not
   checked.
11. The Mac shows the favourites as Messages shows its pinned conversations: a grid three across (fewer, never
   overlapping, in a sidebar too narrow for three) of round pictures
   with names, a one-to-one's presence dot with its mark at the lower right and the unread capsule at the upper right
   as an app's badge, no section headers above them or the other conversations; Archived is
   the filter's (note 15). Linux keeps titled sections, as GNOME's sidebars do, and with Show Favorites as a Grid
   (Preferences, Appearance, on by default) its favourites are such tiles at the top too, under the Favorites
   heading, with the core's dot and capsule as on a row; off, they are rows. On both the open tile sits on an accent
   rounded rectangle behind picture and name, its name white, as Messages marks a chosen pin (on the Mac grey while
   the list has not the focus, as its rows go). The row menu, VoiceOver's actions and Manual sorting by dragging are
   the same on both.
12. The Mac's toolbar centres the conversation's picture and under it a glass pill with the name and, under the name,
   a one-to-one's status message or status or "A call is on", a click opening the details, as Messages heads a
   conversation; a group's people and who is online are not there (the details have them). Linux's header bar
   centres the conversation's picture beside the name and the subtitle. On both the picture carries a one-to-one's
   presence dot from the core's roles (a group's has none). New Conversation is on purpose in each platform's place:
   the Mac's at the leading edge of the toolbar over the conversation, as Messages', with the filter alone over the
   sidebar and no sidebar button; Linux's in the sidebar's header bar beside the filter, as GNOME's sidebars have it.
13. Both step through the core's `sidebar::step`. Linux: Alt+↑ and Alt+↓, with Shift for the unread ones; the Mac's
   Conversation menu: ⌃Tab and ⌃⇧Tab, ⌥⌘↓ and ⌥⌘↑ for the unread ones.
14. The Mac's swipe actions (Read or Unread, Archive with its Undo) were checked on the test VM through each row's
   accessibility actions; the gesture itself needs a trackpad, which the VM has not (its scroll events do not reach a
   list's swipes).
15. One filter on both, the core's rule (`vox_core::store::views` on `vox_core::list_filter`; SPEC.md, "The
   conversation list's filter"): a
   button at the sidebar's top whose menu has Show (All Conversations, Unread, Mentions, Favorites, Archived where the
   server archives) and Sort By; the list titled with Show All while it narrows, each filter's empty state, Archived's
   badge on the button, the row one opened kept in Unread and Mentions once read, remembered across launches except
   Archived, a search over everything. Each in its platform's way: Linux a GNOME menu button at the header's end,
   filled as a toggle that is on, the Mac Messages' glass button with its symbols, filled, and View > Show. An open
   archived conversation has a bar under the toolbar with Unarchive on the Mac, as its title's second line holds only a
   status and a call; Linux says "Archived" in the header's subtitle.
16. Both through the store (ARCHITECTURE.md, "The store"; store stage 1): each row action is an intent the core runs,
   shown at once (Leave and Mark as Unread once answered), the row put back where the server refuses, said in a toast
   on Linux and at the sidebar's top on the Mac, and only that conversation fetched again. A message from someone else
   in an open archived conversation, or a notice that changes a conversation, has the core fetch it at once. One made
   while the server is out of reach waits for it, and its row (or favourite's tile) shows a small clock before the
   time, "Waiting for the server", until it went (the core's `waiting_for_server`).
17. Both through the store's database (ARCHITECTURE.md, "The store"; store stage 2): the core reads the list last
   kept and the messages scheduled here before it connects, and keeps them as they change.
18. Both draw the participants and the details' settings from the store (store stage 4a, `store::participants`): fetched
   once shown, again after a membership notice from any device or a change made here, so someone added, removed or
   promoted elsewhere, or a description or level changed elsewhere, shows in the open details without reopening.

## Search and Go To

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Go To (Ctrl+K, ⌘K), from every window | Built [6] | Built | on purpose (keys) |
| Sidebar search | Built (opens Go To) | Built (in place) [1] | on purpose |
| Message mode (Ctrl+Shift+K, ⇧⌘K) | Built | Built | |
| In: and From: filters | Built | Built [2] | |
| The best match's calls as rows below it | Built | Built | |
| The open conversation's lists (Search Messages Here, Conversations with, Messages from) [3] | Built | Built | |
| "›" on the rows that open a list in place | Built | Built | |
| Commands | Built | Built [4] | |
| Settings found by name | Built | Not built [5] | not yet (M3, "Parity follow-ups on the Mac") |
| Forget What Go To Has Learned | Built | Built [5] | |
| Learned order kept on the device | Built | Built | |
| Messages found without the server, from the cache [7] | Built | Built | |
| Open in New Window, a command (no ⌘Return) | N/A | Built | on purpose |

1. The maintainer's decision 7 (`docs/palette.md`): on Linux the search button and typing in the list open Go To; on
   the Mac the sidebar's field shows the same engine's rows in place, and ⌘K opens the card. ⌥⌘F focuses the field,
   or message mode where the field does not show.
2. The Mac's sidebar takes Mail's tokens, both at once; message mode takes the first.
3. Go To's commands on both (`palette::commands`), opening their list in place; on the Mac also items of the
   Conversation menu, under Search Messages. Enter is the only key on a row on both (docs/palette.md, rule 1).
4. On the Mac `MenuCommand.notBuilt` would name a missing command's step; it is empty, the call's commands run from Go
   To with the call's state (the bridge's `PaletteContext.call`).
5. In Settings, Privacy on the Mac, as Forget… with a question first; not in Go To, which neither lists the Mac's
   Settings rows (the core's catalog names them) nor opens Settings at one.
6. Linux's other window is the call's: Go To opens over it, the call's commands leave it in front, and a place picked
   opens in the main window, brought forward.
7. The core's index of the account's cached messages (`vox-disk`, FTS5), sensitive conversations and those not in the
   list left out, shown with the open conversation's and the server's results, connected or not (SPEC.md, "What it
   keeps").

## Calls

Both run the core's `vox-call` and its layout; the Mac adds its audio, video and screen edges (ARCHITECTURE.md,
"Audio on the Mac", "Video on the Mac"). The Mac's video, screen sharing, mini window and incoming call panel
(step 12's second half) were checked on the test VM against the lab with browser peers, on the internal signaling
and through the HPB (ROADMAP.md, M3, step 12, for what was not); so were its reactions both ways, others' raised hands
(the notice and the tile's hand), the grid's pages (with `-callPageSize 2`), the controls floating and hiding over
video, the Dock's bounce while ringing and the menu bar item's ring and call rows, on the internal signaling.

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Audio and video calls | Built | Built | |
| Mesh, HPB, TURN, ICE restarts | Built | Built [8] | |
| Sheet before joining | Built | Built [11] | |
| Recording consent | Built | Built [16] | |
| Ringing: dialog or panel | Built (dialog) [10] | Built (panel) | panel on purpose |
| A ring stops as the call ends or is answered elsewhere | Built [14] | Built [14] | |
| No ring for a call the account started, is in elsewhere, silent, or a file's | Built [14] | Built [14] | |
| A moderator's Ring Again rings a call again | Built [14] | Built [14] | |
| Call bar in a conversation, Join | Built | Built | |
| Call bar: in the call on another device, Join Here | Built [14] | Built [14] | |
| Call waiting: Decline, End & Answer, Hold & Answer, a soft tone | Built | Built | |
| A call on hold: muted, its devices let go, the "On hold" bar, Resume | Built | Built | |
| The held call's conversation: On Hold with Resume in its call bar and header, a pause on its row | Built | Built | |
| Tiles with names, who speaks | Built | Built | |
| The call's length shown | Built (the window's subtitle) | Built (the toolbar, the window) | |
| Mute, camera, device menus | Built | Built | |
| Switching devices mid-call | Built | Built (unchecked) [9] | |
| USB cameras (MJPEG, H.264), named | Built [1] | Built (unchecked) [13] | |
| A camera's failure said | Built [1] | Built | |
| Continuity Camera | N/A | Built (unchecked) [13] | on purpose |
| Screen sharing | Built (portal) | Built (ScreenCaptureKit) | |
| Small window while sharing | Built (Compact View) | Built (the mini window) | |
| A preview of one's own share | Built [18] | Built [18] | |
| Grid, speaker view, pages, pin | Built | Built | |
| A share in its own window, zoom | Built | Built [17] | |
| Raised hands numbered, hand toast | Built | Built (a notice) | |
| Reactions in a call | Built | Built | |
| "You are muted" | Built | Built | |
| Push to talk | Built (Space) | Built (⌥Space) | key on purpose |
| Call keys | Built (M, V, R) | Built (⇧⌘M, ⇧⌘O, ⇧⌘E, ⇧⌘Y, ⌥⌘1, ⌥⌘2, ⇧⌘C, ⇧⌘H, ⇧⌘0) | ⇧⌘ on purpose |
| Full screen | Built (F11) | Built (the window's own) | |
| End Call for Everyone (groups) | Built | Built | |
| Recording state shown | Built | Built [16] | |
| Live transcription | Built (unchecked) [2] | Built (unchecked) [2] | |
| Calls follow breakout rooms | Built [3] | Built [3] | |
| Echo cancellation, noise suppression | Built [4] | Built [4] | system's on purpose |
| Video on the GPU | Built [5] | Partly [5] | not yet: no copies (step 12) |
| The call kept in reach | Built (Compact View, top bar menu, global mute key) [6] | Built (the mini window) [6] | on purpose |
| Closing the call window hangs up | Built | N/A [6] | on purpose |
| Quitting during a call | Built (leaves it) | Built (asks first) | on purpose |
| Chat inside the call window | Built (a side panel, F9) [12] | Built (an inspector, ⇧⌘C) [12] | key on purpose |
| Controls hide over video | Built [15] | Built [15] | |
| Background blur, video effects | Not built | Built (the system's, unchecked) [7] | on purpose |
| End-to-end encrypted calls | Not built | Not built | (M4) |
| Dial-out to a phone | Not built | Not built | (parked) |
| Start or stop a recording | N/A | N/A | on purpose (web client) |

1. On `develop` after 1.0.0, checked with the lab's PipeWire camera; a real UVC camera, `vajpegdec` with one, and the
   Flatpak with an MJPEG camera are unchecked ("Found in use").
2. Built from Talk's documentation; the lab has no transcription service.
3. Checked on the internal signaling, on the Mac's test VM, as the rooms open and close (a moderator through the API;
   closing turns the rooms' lobby on, which ends their calls first, and the call still goes back); the HPB's
   `switchto` is unchecked (M2).
4. AEC3 and RNNoise, each with a switch; checked on simulated rooms only (`docs/echo-test-plan.md`, M5). The Mac uses
   macOS's voice processing, below the app, by Noise Suppression's choice, and AEC3 where it is off or will not start
   (ARCHITECTURE.md, "Audio on the Mac"); only AEC3 has run, on the test VM, whose sound device refuses voice
   processing.
5. VA-API on Intel; AMD, NVIDIA and H.264 in hardware unchecked (M4, "Video efficiency"). The Mac's is VideoToolbox
   for H.264 through the same probe, libvpx below it; each picture is copied between I420 and NV12 on its way.
6. GNOME lets no app float a window or keep it on top, so Linux keeps the call in reach with the call window itself:
   its Compact View (one tile, 384 by 216, controls on hover, by itself while sharing), Mute, Show Call and Leave Call
   in the top bar icon's menu, and a global mute key through the GlobalShortcuts portal (DESIGN.md, "The call
   window"; the desktop's question cancelled is kept until Preferences, Calls asks again); closing the call window
   still leaves the call. The Mac keeps the call in its mini window, a floating panel (`docs/mac-design.md`, "The
   mini window"); showing it while the call window is minimised, hidden, covered or
   on another Space, checked on the test VM but for another Space and full screen. Both choose the picture and say the
   state by `vox_core::mini_call`. Plasma's floating window (layer shell or `xx-pip`) is for later (ROADMAP.md).
   Quitting leaves the call on both; the Mac asks first (`docs/mac-design.md`, "Where the Mac differs", 3).
7. The Mac's are the system's (Control Center), applied before the app sees the camera's pictures, at no cost of
   ours; Video Effects… in Settings and in the call shows them. Linux's background blur is M4's "later, for their
   cost". Not checked on the Mac: the test VM has no camera.
8. Mesh and the HPB checked on the test VM against the lab with a browser peer; TURN and ICE restarts are
   `vox-call`'s, unchecked on the Mac.
9. The engine restarts on a device change; the VM has one sound device, so no change was tried.
10. While someone types in a text field, Linux rings with the notification and shows the dialog once the typing
   pauses, so the dialog does not take a Return meant for the field. The Mac's panel takes no focus until clicked.
11. Both: the camera's preview and switch, the microphone and its level, the speakers, joining muted, the
   recording's line where the server asks for consent.
12. A call lives in a window of its own with its chat in a side panel, on both apps (decided 2026-12-25; ROADMAP.md,
   M4, "Where a call lives, and its chat"). The two views of one open conversation are the core's (ARCHITECTURE.md, "One
   conversation in two places"). Linux's panel: the Chat button before Leave Call, F9, the list's accent unread capsule
   on the button while hidden (DESIGN.md, "The call window"). The Mac's Chat inspector (`docs/mac-design.md`, "The call
   window"): the title bar's Chat button, ⇧⌘C (F-keys are media keys on Mac keyboards; ⌥⌘I is the details
   inspector's), the unread count in an accent pill on the button while hidden; closed with the window into the mini
   window and back with it. On both, no alert for the conversation while the chat shows, and those shown withdrawn as
   it opens; checked on the test VM against the lab with a browser peer, and on the Mac with VoiceOver (new messages
   said in the inspector, the button's count as its value).
13. The Mac takes the cameras AVFoundation lists, by name, with System Default following the system's choice
   (Continuity Camera included); a camera's own encoding is the system's concern. Linux decodes MJPEG and H.264
   cameras itself. Not checked on the Mac: the test VM has no camera (with none, the sheet and the window say "No
   camera connected", which was checked).
14. The core checks each new call before it rings (`ringing::ring_decision`: who started it, the account in it on
   another device, silent, a file's conversation), so neither app rings for the account's own call, nor posts a
   missed call for it. While a call rings, the core's driver asks `notification-state` every 2 s and waits on the
   ringing conversation's chat, asking at once when a message about the call comes: in the Linux VM a ring stopped
   0.2 to 0.6 s after the caller hung up. On the Mac's test VM a ring stopped within 0.1 s of the caller hanging up
   (and became a missed call), and within 0.3 s of the account joining the call from elsewhere (Linux: within 1.2 s).
   Checked on both against the lab, with the same account on another device: a call started there, or started and
   ended within seconds, neither rang nor left a missed call; a silent call did not ring; the call bar said "You're
   in this call on another device" with Join Here, and "with 1 other" once the caller was in it. Declining stays on
   the device: the server still rang the account's other devices. A file conversation's call is checked by the
   core's tests alone. Where the server has the notifications app, both ring from Talk's call notification
   (`store::calls`, the core's), which brings a moderator's Ring Again and stops a ring at once as the account joins
   elsewhere. Both draw the rings and missed calls from the store's take (`AccountEvent::Calls`), so neither stops a
   ring itself, and a ring that stops by any path (Decline, a call started here, answered elsewhere) leaves the
   screen. A missed call whose call ends is posted again without Join on Linux only; the Mac's stays as it was.
15. The same feature in each platform's material: over video the controls float over the stage's foot, on Linux in a
   dark pill of GNOME's on-screen display (libadwaita's `.osd`, in both styles), on the Mac as its glass buttons; both
   hide by `vox_core::call_basics::controls_hide`, which also holds them while the pointer rests on them.
   Linux's tile names and corner tile lift where the pill would cover them (the seventh Linux sweep). They float only
   where nothing at the stage's foot would sit under them, the grid's pages or the strip of people under the stage
   (`call_basics::controls_float`); there they sit under the stage. Beside a strip at the side, Linux centres the pill
   and its toasts on the stage alone, so they never cover the strip (the eighth Linux sweep); the Mac centres its
   controls and notices the same way, and lifts its own corner tile and the tiles' names above them by the same rule
   as Linux's (8 points clear, a name beside the controls staying put), checked on the test VM.
16. Both show the core's states (`call_basics::Recording`): a mark in the call window's header (Linux, at its start)
   or title bar (the Mac, in its centre, the toolbar's status place) with "Recording Soon", "Recording" or "Recording
   Failed" and a tooltip, a dot on the Compact View or the mini window while it records or starts, and an
   announcement for screen readers at each change, joining a recorded call included. Neither shows a toast when a
   recording starts mid-call: the mark stays for as long as the state holds, and the Mac has no toasts (its
   differences, 2). Where the server asks for consent, the sheet before joining says so and its button is Agree and
   Join; Talk refuses a join without it. Checked on both against the HPB lab with a stand-in recording server; on the
   Mac in English and Danish, light and dark, with VoiceOver hearing each change. Orca's announcements on Linux are
   unchecked.
17. A screen share in a window of its own, opened from the share's tile menu (Open in New Window; on the Mac also a
   double-click on the tile, as a Mac opens an item in a window), the share leaving the stage while it is open; it zooms by the core's steps (`call_basics::ZOOM_STEPS`,
   25% to 400% with the fit among them), pans by dragging, and closes as the share stops. Linux: a window with the zoom
   at its header's end, Ctrl and the scroll wheel, a pinch, F11 (DESIGN.md, "The call window"). The Mac: a window with
   the zoom in its toolbar, ⌘+, ⌘−, ⌥⌘0 and Actual Size in the View menu while it is in front, a pinch
   (`docs/mac-design.md`, "Calls", "A shared screen's window"). Checked on the test VM with a browser peer's share; the
   pinch is not (the VM takes no synthetic magnify gesture).
18. While one shares (2.1), a small picture of the share, as the others get it, sits in the small window's upper
   right corner (`vox_core::mini_call::own_share_size`, five pictures a second): Linux's Compact View, the Mac's mini
   window under the call's length and its call window's stage. Linux's full call window has none; it goes when the
   share stops. Checked on both VMs, each sharing to the other app, the preview gone once the share stopped.

## Notifications

Both take what notifies from the core (`vox_core::notifications`).

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| A message's notification | Built | Built | |
| A picture on it | Built [1] | Not built [1] | not yet (step 11's open items) |
| Important: urgent, time-sensitive | Built | Built [5] | |
| Sensitive: no text | Built | Built | |
| A reaction worded as a reaction | Built | Built | |
| Withdrawn when read elsewhere | Built | Built | |
| Looking or not, for Talk's notifications elsewhere (hidden at once, unfocused a minute) | Built [10] | Built [10] | |
| Reply in the notification | Not built [2] | Built | unclear on Linux |
| Mark as Read in the notification | Built | Built | |
| A click opens it at the message | Built [9] | Built [9] | |
| Grouped by conversation | N/A | Built | on purpose (the system's) |
| A ring's Answer and Decline | Built [7] | Built [7] | |
| Missed calls, with Join | Built | Built [6] | |
| A message's sound | Built (a setting) | Built [3] | on purpose |
| The ring's sound: a ringtone | Built [4] | Built [4] | on purpose (the default) |
| Do Not Disturb or a Focus | Built (the status) | Built (the Focus) | |
| An important conversation's ring through Do Not Disturb | Built | Built (unchecked) [5] | |
| Messages and rings at once (Client Push) | Built | Built [8] | |
| A notification while not running | Not built | Not built | (M1: push proxy) |

1. Linux shows the conversation's picture; the Mac's communication notifications show the sender's, with the app's
   icon small, which needs the Communication Notifications entitlement. The app's entitlements do not have it, so a
   Mac build shows the app's icon, with the sender as the title.
2. GNOME's notifications through the portal take buttons only; whether a reply field is possible through the portal's
   newer button purposes, or Plasma's own, is unclear.
3. On the Mac a message's sound is its notification's, played as the core decides and under System Settings' switches;
   Settings has only the ring.
4. Linux rings by default with the sound theme's `phone-incoming-call`, the Mac with Opening, FaceTime's default
   among the system's ringtones. Both offer the app's four own tones and one sound file of one's own, and fall back
   (Linux to the sound theme's, the Mac to Driftwood) when the chosen one is gone or will not play (SPEC.md, "Sounds").
   The Mac rings with the tone with the panel or without it; its notification is silent.
5. An important conversation's notification, and a ring's, is time-sensitive (the app's entitlement). On the test
   VM, with Do Not Disturb's Time Sensitive Notifications switch on, an important conversation's message broke
   through and another's stayed quiet. Its ring rang aloud there, but the VM could not tell the app a Focus was on
   (sharing the Focus status needs an Apple account), so that the Focus silences another conversation's ring is
   unchecked on the Mac. On Linux, with the Do Not Disturb status, an important conversation's ring played and
   another's was silent.
6. The Mac's missed call has Call Back, which opens the conversation and the call's sheet.
7. Linux's ring has Answer, With Video and Decline; the Mac's panel and notification Answer, Answer with Video and
   Decline (Join, Join with Video and Dismiss on a group's).
8. The core's driver follows Client Push on both and leaves out a push endpoint on a loopback address; when the
   network comes back, both start new connections and ask the open conversation again at once (the Mac's network
   from `NWPathMonitor`, Linux's from GIO). On the Mac's test VM, with Client Push, a ring came 1.3 s after the call
   started (8 s without it) and a message's notification 0.5 s after it was sent; the network coming back was
   checked without Client Push only. On both, a group's ring names who started the call where the list's last
   message is something else (someone joined first): the core reads the chat for the call's start, 3 s at most.
   Checked on Linux; the Mac's needs a build. On both, a stop Talk gives for a session an earlier run left in a
   call does not end the next ring when the chat shows the account neither joined nor left the call (the core's
   `ringing::stopped_by_the_account`). Checked on Linux; the Mac's needs a build.
9. On Linux a click that started the app (or a desktop search's result) opens its conversation once the account has
   connected with its list (the core's `AccountDriver::ready_session`). The Mac opens a conversation from its row,
   which comes with the list; the bridge's requests made while connecting (a conversation's details, its Shared tab)
   wait the same way. Checked on Linux in the GNOME VM; the Mac's needs a build and a check on the test VM.
10. The session's active state follows the core's `attention::Attention` on both. Checked against the lab with the
   conversation open: while the window had the focus, and 20 s after it lost it, the server sent the account no
   notification of a new message; 70 s after, and 5 s after the window was minimised (Linux) or the app hidden
   (Mac), it did. macOS's "click the wallpaper to show the desktop" moves windows aside but leaves them visible to
   the app, so there the minute applies.

## Settings

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The window | Built (pages) | Built [1] | on purpose (tabs) |
| The account and Sign Out | Built | Built | |
| Trusted certificates, Remove | Built | Built | |
| Run in Background | Built | N/A | on purpose |
| Start or Open at Login | Built | Built [2] | |
| Send Pictures Smaller | Built | Built | |
| Look Up Link Previews Here | Built | Built | |
| Unarchive on New Messages | Built | Built | |
| Its default given at connect, said once | Built (a toast, Change…) | Built (a note in the sidebar, Change…) | on purpose (the Mac has no toasts) |
| Count Every Unread Conversation | Built | Built | |
| Show Notifications | Built | Built (System Settings') [8] | on purpose |
| Sounds for messages and calls | Built | Built (Ring) [3] | on purpose |
| Ring in a Panel | N/A | Partly [3] | not yet (step 12) |
| Ringtone, with Play | Built [11] | Built [11] | |
| A sound file of one's own for the ring | Built [11] | Built [11] | |
| Echo and noise switches | Built | Built (a choice) [4] | on purpose |
| Push to talk switch | Built | N/A [5] | on purpose |
| Devices | Built | Partly [9] | not yet (step 12) |
| People strip | Built | Partly [9] | not yet (step 12) |
| Video Effects…, Mic Mode… | N/A | Built (unchecked) [10] | on purpose |
| App icon | Built [6] | Built [6] | on purpose |
| Top bar or menu bar icon | Built (on) | Built (on) | |
| Its icon in colour | Built | Built | |
| Stay in the Dock without a Window | N/A | Built | on purpose |
| Read status, typing privacy | Built | Built | |
| A language setting | Not built | N/A [7] | on purpose |
| AI Agents: the switch, Allow Using the Window, Allow Acting for You, the command with Copy | Built | Built | |
| AI Agents: what each agent did | Built [12] | Built [12] | on purpose |

1. Seven tabs in the toolbar (General, Accounts, Notifications, Audio and Video, Appearance, Privacy, AI Agents), the window's
   height following the tab, the last tab remembered; the rows named by the core's catalog, as Linux's pages are.
2. The Mac offers Open at Login once, in an alert after the first sign-in, and General has its switch (SMAppService);
   it starts without a window.
3. The Mac has one sound setting, Ring, with Ring in a Panel; a message's sound is the system's
   (`docs/mac-design.md`, "Settings"). Ring acts, with the Focus; Ring in a Panel is stored for the panel (step 12).
4. The Mac's Noise Suppression is a choice (macOS, RNNoise, WebRTC's, Off), the system's by default, read as a call
   starts: macOS's voice processing for the first two (with RNNoise after it for the second), AEC3 with WebRTC's or
   no noise suppression for the others. Linux has Echo Cancellation and Noise Suppression as switches.
5. Push to talk on the Mac is ⌥Space held in the call window, always there; the catalog's switch is Linux's only.
6. Not offered in the Flatpak (ARCHITECTURE.md, "The app icon's choice"). Both choose one icon for the light
   appearance and one for the dark. Linux's are its four drawings (on a tile or without, by day or by night); the
   Mac's are its designs, Grey and Sky, each by day or by night, in the Dock while it runs (`docs/mac-design.md`,
   "Settings"): its tile-less clouds would sit on macOS's grey tile.
7. Linux has none (`LANGUAGE` chooses; ROADMAP.md, "Translations"); the Mac follows macOS's per-app language (System
   Settings, Language & Region, Applications).
8. The Mac says whether macOS allows its notifications, with Open Notification Settings…; the switch is the system's.
9. The pickers (System Default first, the microphone's level meter, the camera's preview, Play Test Sound) are built;
   a call uses the microphone and speakers chosen, the camera and People Strip with step 12's second half.
10. The system's menus, for the camera and microphone Settings' preview runs. The preview's camera runs on a format
   that takes the effects (the menu lists only what the active format supports), and the app is made active first.
   Not checked: on the test VM both buttons ask the system (the log says so) and nothing shows, as it has no camera
   and its virtual sound device offers no modes.
11. Linux's Notifications page and the Mac's Notifications tab list the same own tones under the same identifiers; the
   sound file (at most 30 seconds, refused with the reason otherwise) is copied into the app's data and kept through
   Sign Out. Linux lists the sound theme's first, the Mac the system's ringtones (`docs/mac-design.md`, "Settings").
12. The core keeps 20 agents and each one's last 100 calls; Linux's page lists them all with 30 calls each, the Mac's
   the 6 newest with 12 calls each, to keep a Settings pane short (`docs/mac-design.md`, "Settings").

## Accounts and sign-in

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Login Flow v2 in the browser | Built | Built | |
| Waiting for the browser: Open Again, Cancel, Copy Link | Built | Partly [4] | not yet (M3, "Parity follow-ups on the Mac") |
| Untrusted certificate, trust by fingerprint | Built | Built [1] | |
| Certificate changed, Client Push's own | Built | Built (unchecked) [5] | |
| Where the app password is kept | Built (keyring) | Built (Keychain) | on purpose |
| Sign Out revokes the app password | Built | Built | |
| Signed out by the server | Built | Built | |
| One account signed out by its server, or without its credential, the first too: the others go on | Built | Built | on purpose: a toast with Sign In, the account menu's Sign In to Work Again… and Preferences, Account's row ("Needs signing in again", Sign In…) on GNOME, where the next account takes the sidebar's foot; Settings, Accounts, Sign In… on the Mac, whose primary stays at the foot; the foot's line names it on both ("Online · Work needs signing in again") |
| Status | Built | Built [3] | |
| Status message | Built | Built [2] | |
| Presence heartbeat | Built | Built | |
| The account at the sidebar's foot | Built | Built [6] | not yet |
| More than one account: add and remove | Built | Built | on purpose: GNOME adds from the account menu and Preferences, the Mac from Settings, Accounts, + |
| Account labels (row, header, composer, notifications, Go To, call window) | Built (unchecked) | Built (unchecked) | on purpose: the Mac puts the label after a notification's sender, as macOS shows no subtitle there, and before its incoming call panel's "Vox Nubis · Call" |
| The account filter | Built | Built | |
| An account's settings (label, colour, lasting status, Remove) | Built | Built | on purpose: a dialog from Preferences on GNOME, the account's page in Settings, Accounts on the Mac |
| One status for all: the foot's line names the accounts that differ | Built | Built | |
| In a Call on Every Account (the setting, on by default) | Built | Built | on purpose: Preferences' Account page on GNOME, each account's details in Settings, Accounts on the Mac (docs/store.md, D36) |
| Talk's settings one for all: the app's value, "Differs on" an account, an added account taking them with Undo | Built | Built | on purpose: a toast with Undo on GNOME, a note at the sidebar's top on the Mac (no toasts there) |
| Trusted Certificates per account | Built (unchecked) | Built (unchecked) | on purpose: one list saying whose on GNOME, each account's details on the Mac |
| Go To with every account: places, message mode, the server's people | Built | Built | |
| Spotlight with every account's conversations | N/A | Built (unchecked) | on purpose: Spotlight is the Mac's; GNOME's search provider already folds every account |
| The MCP tools with every account (`account`, each answer naming it) | Built | Built | |
| New Conversation "As" an account | Built | Built | |
| Two of one's accounts in one conversation (federation): one row, unread and alerts once, read on both | Built | Built | |
| Such a conversation sensitive where either copy is, marked on both | Built | Built (unchecked) | |
| Read and Write As, the copy of such a conversation | Built | Built | on purpose: the header's conversation menu on GNOME, the menu bar's Conversation menu on the Mac |
| One's other account's messages as one's own, with its label | Built | Built | on purpose: the label before the time on GNOME, over the bubble on the Mac, whose bubbles show no time |
| Focus filter per account | N/A | Built | on purpose: GNOME has no Focus |

1. The Mac adds Show Certificate… (the system's panel). Its browser half is unchecked: the lab has no HTTPS.
2. Both: an emoji, the text, the server's suggested messages and Clear After (Don't Clear, 15 Minutes to This Week),
   or Clear Message, in one sheet or dialog, on the core's rules (`vox_core::user_status`: the choices, a
   suggestion's own, `message_change`). With no emoji chosen neither sends one (Linux sent 💬 until the seventh Linux
   sweep), and both have No Emoji once one is chosen.
3. Both show one's own status as a dot on the account's picture at the sidebar's foot, its words beneath the name;
   both from the core (Conversations, note 10). A server whose user_status app is off answers Talk's 404 with the OCS
   status 998; `talk-api` reads it as not offered, and the core says "No statuses on this server", dims the status
   items and sends no heartbeat there.
4. The Mac has Open the Page Again and Cancel, not Copy Link (for a browser on another device).
5. Needs an account signed in over HTTPS; the lab signs in over HTTP only. Trusting a certificate, its row in
   Settings and Remove (after which the app asks again) were checked on the test VM with a TLS stand-in in front of
   the lab.
6. Before the first connection (a start without the server) Linux's foot shows the kept account's name and its
   picture as last fetched (`AccountFiles::own_picture`); the Mac's is empty until it connects, as its
   `AccountModel.details` comes with the connection (ROADMAP.md, "Left open by the threads stage").

## Running in the background

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Closing the window keeps it running | Built (a setting) | Built [1] | on purpose |
| The first close's notification | Built | N/A | on purpose |
| Top bar icon or menu bar item | Built (on) | Built (on) | |
| Its badges and menu | Built | Built [2] | |
| Unread count on the Dock or launcher | Built [3] | Built [3] | |
| Starting at login, hidden | Built | Built | |
| Stay in the Dock without a Window | N/A | Built | on purpose |
| State restored at the next launch | Built [4] | Built [4] | |

1. Always, as Mac apps do, with no setting: Linux's Run in Background is a setting (on by default), and with it off
   Linux quits with its window. The main window comes back with its conversation from the Dock icon, ⌘0, the menu bar
   item or opening the app again. Automatic termination, which SwiftUI turns on, is off for the run, so macOS does not
   end the app while no window shows.
2. The same badges, the most pressing first (a call ringing, the call this client is in, unread messages that alert),
   and the same menu: a ringing call with Answer (Join) and Decline (Dismiss), the Mac adding Answer with Video; the
   call this client is in with Mute, Show Call and Leave Call, its line on the Mac with the call's length ("Call:
   Design review · 12:04"); then Open Vox Nubis, New Messages in N Conversations, Status, Set Status Message…,
   Settings… (Linux: Preferences…) and Quit. The ring and the call are the core's on both (the store's rings, its call
   controls), the words its announcement's and `background::call_line`'s. The Mac's Dock icon bounces while a call
   rings with another app in front, and carries no call badge: its one badge is the count.
3. The count of conversations whose unread messages alert, a breakout room's in its main conversation, the store's
   (`vox_core::store::summary`), which both apps' menus also say ("New Messages in 3 Conversations"). Linux's is Unity's
   launcher count, which Ubuntu's dock, Dash to Dock and KDE Plasma's task manager show; GNOME's own dash shows none.
4. Both open the main window at the conversation it showed when the app quit: Linux keeps the token in the settings
   file (`vox_core::settings::Settings::open_conversation`) and opens it once the server's list has it (with the
   window, after a start at login), with the window's size and maximised state; the Mac keeps it in its defaults
   and also restores its windows with the system's (after ⌥⌘Q, or with System Settings' "Close windows when quitting
   an application" off); a launch at login restores none of its windows.

## Accessibility

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Rows and messages named for a reader | Built [1] | Built [1] | |
| A message's actions as reader actions | N/A | Built | on purpose |
| New messages announced | Built | Built [6] | |
| Rotors (messages, mentions, links) | N/A | Built [6] | on purpose |
| Heard end to end with a screen reader | Not built [2] | Built [7] | not yet (M2) |
| Reduced motion | Built [3] | Built [5] | |
| High or increased contrast | Built [3] | Built [5] | |
| Text size | Built (the system's) | Built (View menu) | on purpose [4] |
| Touch: long press | Built (unchecked) | N/A | on purpose |

1. Read through the accessibility tree (AT-SPI, the Mac's accessibility API); Orca was heard for Go To and the
   keyboard areas only; VoiceOver end to end (note 7). A row's words are the core's on both (`row_label`), its last
   message cut on a word after about 80 characters.
2. M2's open accessibility item. Heard with Orca on Linux so far: Go To and the keyboard areas, a conversation
   opened from Go To (its name and the composer, not the sidebar, which only selects its row), steps in the sidebar
   (the row stepped to), and the poll window (note 7 of the timeline).
3. Linux follows GTK's animations switch (the call's reactions, Preferences' row light) and libadwaita's high
   contrast (the composer's ring).
4. GNOME scales text for every app; macOS has no system text size for Mac apps, so the Mac's View menu has Make Text
   Bigger, Smaller and Normal Size, as Messages.
5. The Mac follows Reduce Motion (Go To's card opens without growing, the call bar and the "You are muted" notice
   fade without sliding, a swipe to reply snaps back at once), Increase Contrast (bubbles outlined) and Reduce
   Transparency (the system's glass solid; the name pills over call tiles and in the mini window solid under
   either). Checked on the test VM with the three on: the outlines and solid fills seen; the motion not filmed.
6. Both say new messages in the core's words and gathering (`vox_core::arrivals`), never one's own; the Mac at low
   priority, for the conversation shown (the main window or the call's Chat inspector) while the app is active and
   that window key. The Mac's timeline has VoiceOver rotors (Messages, Unread, Mentions, Links, Files);
   rotors are VoiceOver's, so Linux has none.
7. Heard with VoiceOver on the test VM (docs/mac-design.md, "Accessibility"), its caption panel read: the sign-in
   page, the sidebar's rows, a conversation, the composer (a reply, a file, sending), a message's actions, Go To,
   Settings, the details inspector, the ringing panel, a call with its Chat inspector, and the mini window; with
   Full Keyboard Access, Tab's round in the main window.

## Keyboard

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Ctrl or ⌘ for the common keys | Built | Built | on purpose |
| Every command in the menu bar | N/A | Built [1] | on purpose |
| A list of the keys | Built (dialog) | Built (window) [2] | on purpose |
| Straight to an area | Built (Alt+1 to 4) | Built (⌃1 to ⌃4) [3] | keys on purpose |
| Round the areas | Built (F6) | Built [4] | on purpose |
| Message field from anywhere | Built (Ctrl+L) | Built (⌘L) | |
| Typing in the messages goes to the field | Built | Built | |
| Undo for what a toast undoes | Built (toast) | Built (⌘Z) | on purpose |

1. Every menu of the design; the commands of later steps (the call's video, sharing, hands and layouts) are there,
   dimmed, with their keys.
2. Linux's shortcuts dialog (Ctrl+?); the Mac's menus show each key, and Help > Keyboard Shortcuts lists them in a
   window read from the menus (no Apple Help Book yet).
3. ⌃4 opens the details and moves the focus into them (checked on the test VM).
4. With Full Keyboard Access on, Tab goes from the sidebar (the list, the account, Search) through the toolbar to
   the messages and the composer (checked on the test VM).

## Localisation

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The app's texts translated | Built [1] | Built [1] | |
| Launcher entry translated | Built | N/A | on purpose |
| Clock format followed | Built [2] | Built (the system's) | on purpose |
| Dates in the texts' language | Partly [3] | Built [3] | not yet (Linux: "Translations") |
| What the server says, in its language | Built | Built | |

1. From one catalog (`po/`): Danish in full on both, not yet read by a Danish speaker; eight more languages hold
   Verso's 22 glossary terms (ROADMAP.md, "Translations"). Of the Mac's 651 texts, 349 are Linux's too and take their
   translation; the Mac's own 302 are its own words, as macOS names a thing. The Mac also translates macOS's questions
   for the camera and the rest (`InfoPlist.strings`); those follow the whole Mac's language and were not seen in
   Danish.
2. GNOME's clock format, Plasma's clock or region; in the Flatpak on Plasma, the region's.
3. Linux's month and day names follow `LC_TIME`, not the texts' language (ROADMAP.md, "Translations"). The Mac's
   come from Foundation's formats in the app's language with the Mac's region: Danish under Danish ("torsdag den 24.
   december 2026 kl. 16.21" in the message menu), though not checked across a week's dates.

## Packaging and updates

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| Release tarball, x86_64 | Built [1] | N/A | on purpose |
| Flatpak bundle | Built | N/A | on purpose |
| Flathub | Not built | N/A | on purpose; Linux: First release |
| Homebrew cask | Built | Built [3] | |
| Signed, notarized disk image | N/A | Built [3] | on purpose |
| In-app updates | N/A | Built [2] | on purpose |
| Get Beta Versions, a setting | N/A | Built [2] | on purpose |
| Restarts as the new version after an update, after the call | Built [4] | Built [4] | |
| Release notes per platform | Built | Built | |
| Sandboxed | Built (Flatpak) | Built | |
| About with the non-affiliation notice | Built | Built | |
| Troubleshooting information, Report an Issue | Built (About) | Built (Help) | on purpose |

1. x86_64 alone since 2.0.0's builds: aarch64 went, as ARM desktops running Linux are few (ROADMAP.md, "On ARM").
2. Sparkle installs from inside the sandbox (checked), from the feed on Vox Nubis's page, checked against Vox Nubis's
   own key. Sparkle's window and About show the version with the build number beside it ("2.0.0 (build
   202612251530)"), checked on the test VM with Dev builds (whose version reads `2.0.0-dev`) and with each signed
   release's update through Sparkle there since 2.1.0 (the `mac-test-vm` skill, "An update through Sparkle"). One
   build serves beta and stable, so the channel is a setting, Settings, General, Get Beta Versions (ARCHITECTURE.md,
   "Releases"), on by default where the running build is newer than the feed's newest stable item. Linux chooses by
   what it installs: `vox-nubis@beta` or the stable cask, or a release's Flatpak.
3. Since 1.2.0-beta.1: the beta cask's `on_macos` part, and the disk image judged "Notarized Developer ID" on the
   test VM; the stable cask's comes with the first stable release with the Mac. Apple silicon alone.
4. The running app restarts as the new version once an update is installed, at once or as the call ends, with its
   window or in the background as it ran (SPEC.md, "A new version installed"): on Linux asked by the Homebrew cask's
   postflight over D-Bus, on the Mac when Sparkle has an update ready, or by Homebrew's upgrade quitting and opening
   it; in the Flatpak, when the Flatpak portal's update monitor says a newer version is installed. Checked: Linux in
   the GNOME VM through a local tap (with the window, in the background, during a call with a lab peer and after its
   hang-up, not running, and from 2.0.0-beta.2 with Run in Background on and off), and with a call on hold, waiting
   through Resume and the current call's end until the held one ended; the Flatpak in the GNOME VM, a bundle installed
   over the running one's (with the window and its conversation, in the background, and during a call with another on
   hold, waiting through the current call's end until the held one was hung up, its status back to Online); the Mac on the test VM with Sparkle and Dev builds, with the window and in the
   background, and with a call on hold, waiting the same way. Homebrew's quit and open on the Mac is unchecked
   (ROADMAP.md, "On the macOS test VM").

## The desktop's own integration

Each platform's own; a row only one platform can have is N/A on the other.

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| AppIndicator top bar icon | Built | N/A | on purpose |
| Plasma's system tray, critical ring | Built | N/A | on purpose |
| GNOME's background apps (Flatpak) | Built | N/A | on purpose |
| Portals: files, camera, screen, secret | Built | N/A | on purpose |
| App icon following the style | Built [1] | Partly [1] | not yet (step 17's open items) |
| GNOME Shell search provider | Built [2] | N/A | on purpose |
| KRunner | Built (unchecked) [2] | N/A | on purpose |
| Files dropped on the Dock icon: Send To | N/A | Built [3] | on purpose |
| Spotlight: conversations | N/A | Built [5] | on purpose |
| Share extension | N/A | Built [6] | on purpose |
| Handoff | N/A | Built [4] | on purpose |
| Quick Look | N/A | Built | on purpose |
| Login item helper | N/A | Built | on purpose |
| App Intents for Shortcuts and Siri, widgets | N/A | Not built | not yet (after the release); the Focus filter is built (above) |
| Talk links open in the app | Not built | Not built | (later, both) |

1. Linux's, outside the Flatpak, by day and by night. The Mac's icons are Icon Composer documents in light, dark,
   tinted and clear looks, and the chosen one is set as the Dock's icon while it runs; Settings' tiles are each look's
   own drawing. With Grey chosen for a mode, the Dock shows the bundle's own icon, which showed its light rendition
   in dark mode on the test VM (seen, not fixed).
2. Conversations and people from Go To's places and ranking, five at most, a click opening the conversation, and the
   app's icon opening Go To with the words (DESIGN.md, "The desktop's search"). KRunner has the same answers through
   its D-Bus runner, called on the GNOME VM but not seen in Plasma. Not checked: the Flatpak (its exported files),
   Ubuntu's and Arch's sessions.
3. A card in Go To's look picks the conversation, and the files wait on its composer's shelf (SPEC.md, "The Mac's own
   integration"). GNOME's dash opens a dropped file only with an app that registers the file's type, which a chat
   app has no business claiming for every file; on Linux files are dropped on the window or a conversation's row.
4. The key window's conversation, with its Talk link, not offered for a sensitive one (SPEC.md, "The Mac's own
   integration"). Checked on the test VM up to the system making it the item to advertise; continuing it on another
   device needs real hardware (ROADMAP.md). GNOME has no Handoff.
5. Core Spotlight's index of the conversations' names and pictures, which macOS keeps; a result opens the
   conversation. Linux's way is the search provider above, answering live. The Mac leaves sensitive conversations
   out of the index, where Linux shows their names without a preview (ARCHITECTURE.md, "The Mac's own integration").
6. Share > Vox Nubis: the sheet's conversation, its message and files, handed to the app through the App Group and sent
   without a window (SPEC.md, "The Mac's own integration"); with more than one account, every account's
   conversations, each with its account's label. GNOME has no share menu other apps offer apps in; Linux takes a file
   or text dropped on its window or a row.

## AI agents (MCP)

The running app serves AI agents on its own socket, through `--mcp` (SPEC.md, "Vox Nubis for AI agents"). The core
holds the protocol, the tools' table and their answers, so both offer the same tools under the same names.

| Feature | Linux | Mac | Why they differ |
|---|---|---|---|
| The server in the running app, the `--mcp` bridge starting it | Built [1] | Built | |
| The protocol: 2026-07-28, and 2025-11-25 to 2024-11-05 | Built | Built | |
| `get_state`, `list_conversations`, `open_conversation`, `open_settings`, `get_settings` | Built | Built | |
| `screenshot`, the window alone, sensitive rows covered | Built [2] | Built [2] | |
| `get_log`, secrets and sensitive tokens taken out | Built [3] | Built [3] | on purpose |
| Sensitive conversations kept from agents | Built | Built | |
| Titles, messages and names marked as untrusted content | Built | Built | |
| Read: every conversation, a conversation's messages, search, threads, participants, shared items, without moving a read marker | Built | Built | |
| Act: send, react, mark read and unread, set status, change some settings, each send and Do Not Disturb confirmed | Built [5] | Built [5] | on purpose |
| Act's confirmation names the account a message goes as, with more than one signed in ("as Work") | Built | Built | |
| Act's confirmation kinds: a message to others every time, Note to self never, Do Not Disturb once per agent (Allow Once, Always Allow, Don't Allow) | Built | Built | on purpose: a dialog on GNOME with the refusal as its default, a sheet on the Mac with Allow Once first, as macOS's prompts |
| AI Agents: Allowed Without Asking, each allowance with Take Back | Built | Built | |
| Add and Remove per client, the agents found with their state | Built [4] | Built [4] | |
| Meetings: a call's transcript, questions answered | Not built | Not built | not yet (ROADMAP.md, "Vox Nubis for AI agents") |

1. In the Flatpak the bridge starts no window (it would end with the bridge's sandbox) and asks for Vox Nubis to be
   opened first. Not checked: the Flatpak, and the bridge starting the app on Linux (checked on the Mac).
2. Linux's is GTK's drawing of the window, the Mac's ScreenCaptureKit's content of the app's own process; neither
   shows anything else on the screen.
3. The Mac's is Vox Nubis's unified log of this run; Linux's is the core's ring of this run's lines at info and above
   (the core's and the app's, through the `log` facade), with GLib's, GTK's and GStreamer's from its standard error
   since AI agents were switched on, as it has no log of its own to read back. The app's own lines differ: each app
   logs what its own code does.
4. In the Flatpak, which cannot reach the agents' files, a menu per agent instead: its own command or the settings to
   copy, and Add or Remove through a file chosen in the file chooser (not checked in the Flatpak). The Mac app,
   sandboxed, changes them through temporary exceptions for exactly those files (SECURITY.md, "The Mac's
   entitlements"); its changes show in the row's state, and why one failed under the list, where Linux has toasts.
5. Each message (and status message, and Do Not Disturb) is confirmed in the window: Linux's is a dialog, the Mac's a
   sheet on the main window, which the app brings forward first. Return answers Cancel on Linux (libadwaita's default
   response) and nothing on the Mac, where Escape cancels; the keyboard's focus starts on Cancel on both (on the Mac
   where Keyboard navigation is on), so a Space typed into the composer cancels, and a person typing elsewhere never
   sends by a key. A call that comes to its turn after the person turned its switch off is refused on both: Linux
   reads an agent's next line only once it answered the last, the Mac queues an agent's calls and checks the switches
   again as each one runs.
