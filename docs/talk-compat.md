# Vox Nubis against the official Talk clients and older servers

The sections up to "Not covered" compare Vox Nubis with Talk's own clients on Nextcloud 35 (first round,
2026-12-22). "Second round" (2026-12-24) does the same for threads, polls, forwarding, scheduled messages, statuses,
the reading place, notifications, permissions, media and breakout rooms. "Server versions", at the end, has Vox Nubis
on each supported server (SPEC.md, "Servers").

Checked on 2026-12-22, in the GNOME lab VM, with Vox Nubis and Talk Desktop side by side. The gaps it found were
closed on branch `feat/compat-gaps` and checked again the same night ("gaps" below).

## Clients and versions

| What | Version |
| --- | --- |
| Server | Nextcloud 35.0.4 (`ind-vox-nc-1`), internal signaling, no HPB |
| Talk app | Talk 25.0.10 |
| Talk Desktop | 2.3.7 (Flatpak from the GitHub release, Electron 44, Chrome 152), signed in as bob |
| Talk web client | 25.0.10, from the server, in the lab's browser peer (`lab/nextcloud-server/browser-peer.sh`, Chromium 156, fake camera), as carol |
| Vox Nubis | branch `feat/talk-compat` (from develop 8129a36), release build, signed in as alice |
| Desktop | GNOME 50 in `ind-vox-gnome-5` |

Talk Desktop needs https, so it reached the server through an nginx TLS front in the VM. It had no camera in the
VM: the camera from the official side came from the web client. Audio was checked by recording each side's speaker
and reading the tone's frequency (Vox 660 Hz, Talk Desktop 440 Hz, web client 520 Hz).

The cases ran in a group (alice, bob, carol, later a guest) and in the alice and bob one-to-one. Screenshots are in
`lab/gnome-vm/evidence/talk-compat/` (not in git); the numbers below are their names' prefixes. Those marked
"gaps" are in `lab/gnome-vm/evidence/compat-gaps/`.

Status words: **works**, **partly**, **broken**, **fixed** (a Vox Nubis bug found and fixed in this round), **gap**
(Vox Nubis lacks it), **not tested**. "Design" marks a difference that is on purpose.

## Chat

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Plain message, group | works (11) | works (12) | |
| Plain message, one-to-one | works (73) | works (73) | |
| Long message | works (16) | works (21) | |
| Emoji only | works (14) | works (14, 21) | Design: Vox shows it large, without a bubble. |
| Link with preview | works (16) | works (21) | Design: Vox's card has no description line. |
| Mention of a user | works (16) | works (20) | Vox shows a coloured name, Talk a chip. |
| @all | works (16) | works (21) | Both show it as the conversation's name. |
| Mention of a guest | works (67, 68) | works (69, 70) | Guest joined through the API; the group was made public for it. |

## Writing

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Markdown | works (22) | fixed (23, 48) | Vox bug, fixed: `_italic_` and `__bold__` showed as typed. Design: Vox draws a table in monospace. |
| Edit | works (25) | works (27) | |
| Delete | works (29) | works (31) | |
| Reply with quote | works (33, 35) | works (35) | Talk Desktop showed Vox's reply about 40 s late, then 7 s; its own delay ("Delays"). |
| Jump to the parent | | works (36) | |
| Reply keeps its quote after a reaction or edit | | fixed (40, 49) | Vox bug, fixed: the quote went when someone reacted to the reply. |
| Reaction add | works (38) | works (39) | Others' reactions reach every client up to about 30 s late: the server's ("Delays"). |
| Reaction remove | works (41) | works (42) | |
| Several people, count | works (53) | works (53) | |
| Who reacted | | works (gaps 20 to 22) | Vox names them in the chip's tooltip and on a long press. Talk has a dialog. |
| Thread, start | gap | works (61, 62) | Gap: Vox cannot start a thread. Vox does not show the thread's title (62). |
| Thread, reply | works (64) | works (66) | |
| Read markers | works (46) | fixed (46, 50, 51) | Vox bug, fixed: Vox stayed at one tick when the others read. It follows within 10 s while its window shows ("Delays"). |
| Typing | works (44) | works (43) | Both clear (45). |

## Files

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Image | works (79) | works (89) | Talk Desktop sends a PNG as JPG at its standard quality. |
| PDF | works (81, 83) | works (89) | No PDF thumbnails on either side. |
| Larger file (25 MB) | works (80, 81) | not tested | Talk shows 23.8 MB (MiB), Vox 25.0 MB. |
| Several at once | works (78, 79) | works (89) | Vox groups pictures ("2 pictures"). |
| Caption | gap | works (88, 89) | Design (SPEC): Vox sends text as its own message. Vox shows a caption on the file. |
| Preview, thumbnail | works (82) | works (89) | |
| Open on the other side | works (83, 84) | works (90) | Design: Vox opens a file's web link in the browser, which asks for a login. |
| Download | | works (92, 93) | Save As in Vox gave the same bytes (sha256). |
| Voice message | gap | works (96; gaps 30 to 34) | Vox plays it in the timeline. Vox records one since 2.1, named `.mp3`: Linux MP3 at 64 kbit/s (WAV where GStreamer has no MP3 encoder), the Mac AAC in MPEG-4, as Talk's iOS and Android apps record. Talk marks each as a voice message (`audio/mpeg`, `audio/wav`) and its web client plays all three (2026-12-26); not checked against Talk Desktop or the mobile apps. Talk Desktop named it with the wrong month. |

## Video calls

One-to-one with Talk Desktop, and a group of three with Talk Desktop and the web client.

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Start the call, the other joins | works (100 to 102) | works (134 to 137) | |
| Ringing | works (162) | fixed (151, 152, 158) | Vox bug, fixed: a one-to-one ring hit a GLib critical. GNOME shows the ring only when the app has a desktop file. |
| Audio | works | works | By frequency, both ways, one-to-one and group. |
| Camera | works (103, group: carol got 640x360 VP8) | works (142) | Talk Desktop had no camera; the web client's reached Vox. |
| Mute indicator | works (104) | works (105) | |
| Camera off indicator | works (109) | | |
| Raise hand | works (110) | works (112; gaps 40 to 43) | Both show a toast and a hand on the tile; Vox joins hands raised together in one toast. |
| In-call reactions | works (114, 115) | works (117) | |
| Leave and rejoin | works (127, 128) | works (129 to 131) | |
| End the call for everyone | works, group (146 to 148) | works, one-to-one (132, 133) | Design (SPEC): Vox offers it in groups only. |
| Group of three | works (143) | works (143) | |

## Screen sharing

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Share | fixed (120 to 122, 178 to 180) | works (123 to 125) | Two Vox bugs, fixed: GNOME's pixel shape stopped the capture, and Talk's web client ignored Vox's screen offer (no `broadcaster`). Checked after the fix with Talk Desktop only; not again with the web client. |
| Stop | fixed (181, 182) | works (126) | |
| Vox's own view while sharing | | | Vox shows no preview of its own share, only the pressed button and GNOME's indicator. |

What GNOME's portal asks:
- For Vox: "Vox Nubis wants to share your screen. Choose what you'd like to share", with Window and Display (gaps
  50, 51; started from a terminal and through the tarball's launcher). The portal knows the name because Vox
  registers its app ID with the portal's host registry (ARCHITECTURE.md); before that it said "An app" (120, 177),
  desktop file or not.
- For Talk Desktop: "Nextcloud Talk wants to share your screen", after Talk's own "Choose what to share" picker (123,
  124).

## Delays

Measured in the group, with Vox's window showing beside the others: the time the other side acted (its API call
returning) against the first screenshot that showed it, about 1.3 s apart. Talk's web client is the reference
without the HPB.

| What | Before | After | Whose |
| --- | --- | --- | --- |
| A message from Vox, on the server | at once | at once | A client waiting got it 1.1 s after it was sent. |
| A plain message from Vox, in Talk Desktop | 1.6 s | | Talk Desktop's. |
| A reply from Vox, in Talk Desktop | about 40 s, then 6.6 to 7.9 s | | Talk Desktop's: it showed the notification at once and its timeline later, while it said "Lost connection to signaling server"; its polls ended at odd times. |
| Others read Vox's message, Vox shows two ticks | 27.6 s | 3.6, 6.0, 7.4 and 7.9 s | Vox's, fixed: Talk ends a wait for new messages at once for a new message, not for a read, and Vox waited 30 s. It waits 10 s while the window shows. |
| The same while Vox is minimised | 30 s | at once when shown again | Vox waits 30 s while hidden, and asks at once when the window shows again. |
| Vox read, the web client shows two ticks | | 1.5 s | The web client fetches the whole conversation list every 30 s, which has the common read. |
| Someone reacts, Vox shows it | 24.6 s | 23.4 s | The server's: the web client showed it in the same frame as Vox. |

Why reactions are late everywhere: a reaction added does not end anyone's wait, and Talk remembers for about 30 s
that a conversation has nothing newer than a message; a reaction does not clear that, so a wait that ends in that
time answers without it. A new message, an edit, a deletion or a reaction taken back clear it and arrive at once.
The internal signaling carries nothing for reactions or reads. With the HPB this may differ (not covered).

## Not covered

- The HPB: every case ran on the internal signaling.
- A larger file from Talk to Vox.
- Vox's screen to the web client after the fixes.
- Talk's Android and iOS apps.

## Second round

Checked on 2026-12-24 in the GNOME lab VM, with Vox Nubis, Talk Desktop and Talk's web client side by side on one
screen. The bugs it found were fixed on the same branch and checked again in the VM ("fixed" below).

| What | Version |
| --- | --- |
| Server | Nextcloud 35.0.4 (`ind-vox-nc-1`), internal signaling, no HPB |
| Talk app | Talk 25.0.10 |
| Talk Desktop | 2.3.7 (Flatpak), through an nginx TLS front in the VM, as Tom |
| Talk web client | 25.0.10, in Firefox in the VM, as Wendy; as Vera in a private window where a case needs Vox's user on a second device |
| Vox Nubis | branch `fix/talk-compat-2` (from develop df982de), release build, as Vera |
| Desktop | GNOME 50 in `ind-vox-gnome-1` |

The cases ran in a group (Vera, Tom, Wendy, Max), a second group Wendy owns, and the Tom and Vera one-to-one.
Screenshots are in `lab/gnome-vm/evidence/talk-compat-2/` (not in git); the numbers below are their names' prefixes.
Where the web client did not answer the VM's synthetic pointer (its scheduled messages' actions, its breakout rooms'
Create), the web side's step went through the API as that user, and the row says so. Status words as in the first
round.

### Threads and polls

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Start a thread | works (33 to 39) | works (44, 45, 40, 41) | Vox does not show the thread's title in the timeline, Talk Desktop does (gap, as in the first round). |
| Reply in a thread | works (36, 38, 39) | fixed (87, 89, 90, 93, 94) | Vox bug, fixed: a thread's open page did not show others' replies until reopened. It reads the thread again on any message of it. |
| Rename a thread | works, Linux, with the web client | fixed (49 to 53, 91, 92) | Vox's list of threads followed Talk Desktop's rename within 12 s; the open page's title did after the fix. Vox renames a thread from its row's menu or its page's header bar (Linux; the Mac has not got it yet); the web client showed the new title after the server's echo, and Vox followed the web client's rename within 2 s (ROADMAP, "Thread rename and Reply Privately (GNOME)"). Not checked with Talk Desktop. |
| List of threads | works (47, 48) | | |
| Poll, several choices | works (54 to 60) | | |
| Vote and change the vote | works (65 to 69) | works (61 to 64) | Talk Desktop's open vote dialog kept the old count until reopened; its own. |
| End a poll, results | works (70 to 72) | works (84 to 86) | Vox within 10 s. Talk rounds 2 of 3 to 66 %, Vox to 67 %. |
| Anonymous poll | | fixed (73 to 82, 95, 96) | Vox bug, fixed: Vox's poll window did not say a poll was anonymous. It says so under the question, as Talk's clients and the Mac do. The web client's own poll cards stayed stale until reloaded. |

### Forwarding and scheduled messages

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Forward to several with a note | works (97 to 104) | works (105 to 113) | Vox sent the note, then "Forwarded from Tom Desktop:" and the quote, to Note to self and a group. Talk Desktop forwards to one conversation, without a note; Vox listed it within 12 s with the New Messages line. Design: Vox heads the copy with who wrote it, Talk Desktop sends a plain copy. |
| Send later, custom time | works (114 to 120, 123) | works (124 to 133) | Vox refuses a time in the past ("Choose a time still to come", 118). Design: the web client offers later today, tomorrow, the weekend, next week and a custom time; Vox in an hour, tomorrow at 09:00 and Custom Time. |
| The list of scheduled messages | works (123) | partly (134 to 136) | An open list in Vox does not follow another device's new one (Talk sends no signal for it); reopened, it shows both, by time. |
| Edit text and time | works (137 to 142) | not tested | The web client's actions did not open under the synthetic pointer (143 to 145). |
| Cancel | works (146 to 148) | not tested | The web client's open list kept it until reloaded (147, 148); its own. |
| Sent at its time | works (130, 174, 175) | | The server sent it on time. It counts one's own scheduled message as unread for its author; Vox shows the server's count, which went when the web client read it. |

### Statuses

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Online, Away, Busy, Do Not Disturb, Invisible | works (149 to 152) | works (158 to 162) | Talk Desktop's dot changed within seconds, Vox's within 10 s. Design: Vox's Busy dot is orange (DESIGN.md), Talk's red. |
| Status message, with a clear time | works (153 to 157) | works (163 to 167) | Shown in Talk Desktop's header within 40 s; Vox shows "Away · Writing the compat report" in the header. The web client's dialog said "Don't clear" for a message set to clear after an hour; its own. |
| Own status from another device | | works (168 to 172) | Set on the web client as Vera, in Vox's own line within 40 s. Vox's own line shows Away while its window is not in use (heartbeat), by design. |
| In a call | works | works | The server's automatic "Busy · In a call" showed on both. |

### Reading place

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Read on another device | | works (173 to 182) | Vox's badge went within 45 s, often 13 s. Opened, no New Messages line. |
| Read markers | works (183) | works | Two ticks once the others read. |
| Mark as Unread | works (185 to 188) | works (189 to 193) | Vox's mark reached the web client's list; the web client's reached Vox within 10 s, and Vox's New Messages line stood where the web client's did. |

### Notifications

| Case | Status | Notes |
| --- | --- | --- |
| A message, one-to-one | works (194 to 198) | Within 26 s once, 65 s once: Vox asks every 30 s without Client Push. Stacked per conversation. |
| A mention | works (201) | Within 5 s, with the mention badge. |
| Withdrawn when read elsewhere | works (198 to 200) | Within 40 s of the web client reading. |
| A call, ringing | works (202 to 206) | About 30 s after Talk Desktop called; Decline, Answer with Video, Answer. |
| A missed call | works (207, 208) | "Missed call from Tom Desktop". |
| A second call while in a call | works (209 to 215) | Rang within 5 s. Decline stops Vox's ring; the caller keeps waiting, as Talk has no decline for a group call. |

### Permissions

| Case | Status | Notes |
| --- | --- | --- |
| Member | works (184, 216) | No Delete, Pin or Breakout Rooms, as the server allows. Reply Privately on others' messages (Linux; the Mac has not got it yet), checked with the web client: the quote showed in its one-to-one with the group's name. |
| Read-only, set by the owner | works (217, 218) | "This conversation is read-only." within 4 s; call and reaction buttons go. |
| Promoted, demoted | fixed (219 to 224) | Pin and Delete came within 6 s. Vox bug, fixed: Breakout Rooms in the conversation's menu did not follow a role changed from another client. |
| Guest | not tested | Vox signs in to an account. |

### Media

| Case | Vox → official | Official → Vox | Notes |
| --- | --- | --- | --- |
| Video (MP4 H.264, WebM VP9) | works (225 to 228, 231, 232) | works (234 to 239, 241) | Within 14 s. Vox played the WebM (229); the VM has no H.264 decoder, so Vox offered Open With for the MP4 (227, 241). No video previews on the server for either client. |
| Sound (Ogg Opus, MP3) | works (230, 232) | works (240) | Vox plays both in its small player. Design: Talk Desktop shows sound inline and video as a file tile; Vox shows both as tiles that play. |

### Breakout rooms

| Case | Status | Notes |
| --- | --- | --- |
| Vox creates, opens, messages, closes, removes | works (242 to 253) | Two rooms, automatic. Talk Desktop's Breakout tab listed Room 1 with its people (248). "Five minutes left in every room" reached each room's chat (250). The server agreed after each step. |
| The web side creates, Vox joins | works (254 to 261) | Created through the API as Wendy (the web client's Create did not answer, 255), free choice. Vox showed "Breakout rooms are open" with Choose a Room within 30 s, and went into Room 2. |
| Ask for Help, Withdraw | works (262 to 264) | The server had the request (status 2), then none. |
| Back to Main Room, rooms stopped | works (265 to 267) | Vox showed Go to Your Room in the main room; when Wendy stopped the rooms, the bar went within 40 s. |

### Orca

From Orca's debug log in the VM. The conversation's menu: "Conversation Menu, menu, Conversation Details", then
"Find in Conversation, Ctrl+F", "Threads", "Scheduled Messages", "Breakout Rooms" (268 to 270). The poll window
opening: "Poll, dialog, By Wendy Web · Pick one Anonymous: the results show when the poll ends, without who voted.",
said twice, without the question (271).

### Not covered in the second round

- The HPB: breakout rooms moving people in a call, and every call case, ran on the internal signaling.
- Editing and cancelling a scheduled message from the web client.
- A guest's permissions.
- H.264 playback in Vox (the VM has no decoder).

## Server versions

The supported range is every release of the current Nextcloud major and the latest release of the previous one
(SPEC.md, "Servers"). Each server was checked with the contract tests, then with Vox Nubis's GNOME window in
`ind-vox-gnome-6` against the browser peer (Talk's web client) and the API as the other side. Screenshots are in
`lab/gnome-vm/evidence/old-servers/` (not in git); the numbers below are their names' prefixes.

### Nextcloud 35.0.4, Talk 25.0.10

The lab's `ind-vox-nc-1`: what the code is written for, and what every section above ran on. 109 features in
`spreed.features`.

### Nextcloud 34.0.7, Talk 24.0.11

Checked on 2026-12-23 on `ind-vox-nc-old-1` (`NEXTCLOUD_VERSION=34 NC_INSTANCE=ind-vox-nc-old-1 NC_PORT=8480
lab/nextcloud-server/up.sh`), internal signaling, Client Push 1.5, with Vox Nubis from branch `feat/old-servers`.

**Capabilities.** 105 features: Talk 25's less `announcement-preset`, `classified-conversations`,
`preserve-conversation` and `promote-demote-owner`, none of which Vox Nubis uses. `config` lacks
`conversations => unarchive`, `conversations => tags-show-unread`, `conversations => retention-classified`, and
`attachments => default-allow-edit` and `default-original-quality`. `attachments => conversation-subfolders` is
there (true), so files take Talk's attachment endpoints as on 35.

**Contract tests.** `talk-api`'s `contract` (36), `join_contract`, `push_contract`; `vox-core`'s
`session_contract` (11), `updates_contract`, `people_contract`, `driver_contract`, `certificates_contract`: all pass
after the fix below. `hpb_contract` did not run (the instance has no HPB).

| Case | Status | Notes |
| --- | --- | --- |
| Sign-in (Login Flow v2) | works (02 to 10) | In Firefox in the VM, as alice. |
| The conversation list | works (10, 13) | A conversation made by someone else came in within 40 s, with its notification. |
| Open a conversation, link preview | works (11, 12, 14) | |
| Send | works (15) | |
| Read marks | works (16) | Two ticks within 12 s of bob and carol reading. Vox moved its own marker. |
| Edit | works (18 to 20) | Both ways. |
| Reply | works (23, 24) | Both ways, with the quote. |
| Reactions | works (22, 24 to 27) | Add and take back, both ways; still there after 40 s. |
| Files | works (28 to 32) | Vox's picture went through the conversation subfolder; bob's file shared the classic way showed. |
| Polls | works (33 to 39) | Create, vote, end. |
| Threads | works (40 to 42) | A thread bob started showed with its reply count; Vox replied in it. |
| Archive | works (43 to 50) | Archive, still archived after 40 s, Unarchive. As Talk 24 has no `unarchive` setting, the toast is the plain "Archived" with Undo (44), and Preferences, General has no Unarchive on New Messages (47). |
| Call with Talk's web client | works (51 to 56) | peer60 in the browser peer: each heard the other (Vox's 660 Hz at 662, the peer's 440 Hz at 435), Vox showed the peer's camera, over host candidates. |
| Allow Guests with a password | fixed (59 to 64) | See below. |

**Fixed:** opening a conversation to guests with a password (where the server forces passwords) left Vox Nubis
showing it without one. Talk 24 answers `POST /room/{token}/public` with the conversation before it notes the
password (`hasPassword` false, though the password is set and the last message is "You set a password"); Talk 25
answers after. `Client::set_public` now reads the conversation again when the answer lacks the password it set
(`talk-api`, `settings::tests::a_public_answer_without_its_new_password_is_read_again`, from the captured answer).
`management::a_conversations_settings_round_trip` caught it.

**Not checked on 34:** the HPB, screen sharing, breakout rooms in the window, Talk Desktop, a Flatpak.

### An early Nextcloud 35

Not built. Talk's changelog from 25.0.0 to 25.0.10 has one change to the API that Vox Nubis reads, the `unarchive`
setting (25.0.6), and the run on Talk 24 took the same path as a Talk 25 before 25.0.6 (no setting). The others are
behaviour (a one-to-one marked unread on a reaction, 25.0.7; the read marker checked before it is set, 25.0.8) and
two upload defaults Vox Nubis does not use (25.0.9). The lab's build takes the newest Talk for its Nextcloud, so an
early 35 would need Talk pinned too.
