# SPEC

What Vox Nubis does, exactly: the contract. [ARCHITECTURE.md](ARCHITECTURE.md) says why. Only what is built is
here; what is planned is in [ROADMAP.md](ROADMAP.md).

## Vocabulary

| Term | Means |
|---|---|
| Server | A Nextcloud server with the Talk app (`spreed`) |
| Account | One person signed in to one server, with one app password |
| Conversation | Talk's "room": one-to-one, a group, a public conversation, or a note to self |
| Call | A conversation's audio and video call |
| HPB | Talk's High Performance Backend: the external signaling server with Janus |

## Names

| What | Name |
|---|---|
| The app | Vox Nubis |
| Its full name, in stores and package descriptions | Vox Nubis for Nextcloud Talk |
| App identifier (desktop entry, D-Bus, icon, Mac bundle) | `dev.hviid.VoxNubis` |
| The Linux program | `vox-nubis` |
| The version, in the About window, from `vox-nubis --version` and in Sparkle's window (`Vox Nubis 2.0.0 (build 202612251530)`) | The build's version and its build number, the build's UTC time (AGENTS.md, "Versioning"); no channel, as the same build goes to beta and then to stable. A build of one's own shows 0.0.0 until there is a tag, and no build number on Linux (`cargo run`); on the Mac the version is the Info.plist's `VoxFullVersion` (Vox Nubis Dev's ends in `-dev`) and the build number its `CFBundleVersion` |
| User agent, and so the app password's name on the server | `Vox Nubis (<platform>)`, such as `Vox Nubis (Linux)` |

They live in `vox-core`'s `product` module, for every platform. The names are never translated.

## Language

The app's texts are in the desktop's language where Vox Nubis has a catalog for it (Danish, and parts of German,
Spanish, French, Italian, Japanese, Dutch, Portuguese and Chinese (Simplified)), else in English; a text not yet
translated shows in English. There is no language setting: `LANGUAGE` chooses one for a run. The launcher entry's
description and search words are translated too; the AppStream metainfo is English. Dates are written as the
language writes them, with the months' and days' names from the system's region setting (`LC_TIME`). What the server
says (system messages, its notifications, the statuses it suggests) comes in the server's language for the account.
Error details from the server or the system stay in their own words.

## The non-affiliation notice

Word for word, in the README, the About window on every platform, and every AppStream file and package description:

> Vox Nubis is an independent, unofficial project. It is not affiliated with, endorsed by, or sponsored by Nextcloud
> GmbH. "Nextcloud" and "Nextcloud Talk" are used only to describe the server this software works with, and remain
> the marks of their owner.

## Servers

Vox Nubis supports every release of the current Nextcloud major and the latest release of the previous major, each
with the Talk app that comes with it. In December 2026 that is every Nextcloud 35.x with Talk 25, and Nextcloud 34.0.7
with Talk 24.0.11. The range moves with Nextcloud's releases: when 36 comes out, every 36.x and the latest 35.x. It is
a starting point, not a promise of when support for a release ends. Older servers are not refused; what they answer
differently is not handled. What a supported server lacks, the app does not offer (its capabilities decide, never its
version): on Talk 24, Unarchive on New Messages is not in Preferences ("The window (Linux)"). `docs/talk-compat.md`, "Server versions", has what was checked on each.

## The server's address

An address as typed is made into the server's base: `https://` is assumed without a scheme, only `http` and `https`
are taken, a query and fragment are dropped, and a path is kept (`example.com/nextcloud` is
`https://example.com/nextcloud/`). Every request goes under that base.

## The window (Linux)

DESIGN.md, "The GNOME interface", has the look; this is the behaviour.

- **Signing in:** the server's address, then the browser (Login Flow v2; the account keeps the address typed, even
  where Nextcloud names itself `http://` behind a proxy, and an answer for another host is refused); the account is kept in
  `$XDG_CONFIG_HOME/vox-nubis/accounts.json` (the first in `account.json` too) and its app password in the keyring (the Secret Service, labelled
  "Vox Nubis: <user>@<server>"). Where no keyring answers, `VOX_NUBIS_CREDENTIAL_FILE` names a file kept at mode 0600
  instead; one readable by others is refused. Signing out revokes the app password on the server, removes it from
  the keyring and deletes what was kept for the account. In a Flatpak the XDG folders are under
  `~/.var/app/dev.hviid.VoxNubis/`, and the keyring is a file of the app's own there, opened with the Secret portal's
  secret, so a Flatpak starts signed out even where another build is signed in.
- **A certificate the system does not trust** (SECURITY.md, "Certificates"): signing in stops and a dialog shows
  the server, the certificate's subject, issuer, validity, the names it is made for when the server's is not among
  them, and its SHA-256 fingerprint, with Cancel and Trust This Certificate. Trusted, signing in starts again with
  it, and the account keeps it. When a signed-in server's certificate is refused (it changed, "Certificate
  Changed"), connecting stops and the same dialog asks; trusted, it replaces the one trusted for that host and
  everything connects again, and cancelled, Vox Nubis stays unconnected and does not ask about that certificate
  again until it starts again. Client Push or the High Performance Backend on another host, with a certificate the
  system does not trust, is asked about the same way, the dialog saying what the host is used for ("Used For");
  trusted, Client Push connects again at once, or the call is joined again; cancelled, updates come by polling, or
  the call is not joined, and a toast says the host is not used. Preferences lists the trusted certificates (host, subject, expiry, fingerprint),
  each with Remove; with more than one account, every account's, each saying whose ("For Work"; on the Mac, in each
  account's details in Settings, Accounts).
- **A revoked sign-in:** when the server refuses the app password, every loop stops and sign-in shows.
- **The open conversation closes** (back to the empty view) when the list no longer has it: deleted, left, or
  the account removed from it. When its chat answers that it is not there (deleted elsewhere, or the account
  removed), a toast says so ("This conversation is gone") and the conversation is fetched alone at once, whose
  absence takes it out of the list.
- **The conversation list** is refreshed every 30 seconds (incrementally, a full list every 5 minutes), and at once
  when an activity happens, where the server has Client Push ("Updates"). A conversation something is known to have
  changed (a notification about it came or went, a message in it changes it, a change made here was refused) is
  fetched alone within a quarter of a second, at once while it is open; more than four at once fetch the list
  instead. One fetched alone that is not there (deleted elsewhere, or the account removed) leaves the list at
  once. The list is fetched whole when the window comes back into use and the last full list is a minute old or more; every 5 minutes while the network is down, and at once when it comes back. Favourites (Talk's
  pinned conversations, the same on every device) come first, in a section of their own when there are others, in
  any order: Latest Activity (the default), Oldest Activity, Name (ignoring case), Unread First (those mentioning the
  account before the rest, then by latest activity), or Manual (`vox_core::conversations::SortOrder`). Manual is the
  person's own order, kept per account on this computer: dragging a row onto another puts it before that one, the
  list as shown becoming the order; choosing Manual starts from the order shown; a conversation not placed yet comes
  first. Dragging works over All Conversations only, not a filter's part of the list. While the
  pointer is over the list and has moved there in the last 4 seconds, rows keep their places, and move once it
  leaves or rests; a conversation that comes meanwhile (someone added the account) comes in at the list's foot
  until then, so nothing under the pointer moves down. Deleting a conversation, as leaving it, takes it out of the
  list and closes it as soon as the server says it is done. The sidebar's Search, and a letter typed in the list,
  open Go To ("Go To", below), which finds every conversation whatever the filter shows (below). The open conversation's row is the
  selected one, also while the keyboard moves through the list (Enter opens the row with the focus); collapsed to
  one page at a time, no row is selected. Notifications come from the account's notification list
  ("Notifications"): Talk's own, as the server sends them for the conversation's notification level, archived
  conversations too, each shown once on the desktop and taken off it when it goes from the server (read or
  dismissed on another device); clicking one opens its conversation at the message it is about, as a search hit
  does (highlighted, the messages around it loaded), and its Mark as Read reads the conversation up to its last
  message without showing the window. A call starting in a
  conversation rings as an urgent notification with Decline, Answer with Video and Answer (Dismiss, Join with Video
  and Join for a group's call; answering opens the call's window alone when the main window is closed): in a one-to-one titled "Bob is calling", in a group "Call in Design
  review" with "Bob started a call." (who started it, from the conversation's last message, or where that is
  something else, such as someone joining before the list came, from its chat's newest messages; "A call has
  started." where neither says), with the conversation's picture where it is loaded. The missed call names the same
  person. **A call does not ring** (as Talk sends no call notification for it) when the account started it, on this
  device or another, also when it left it again; when the account is in it on another device; when it was started
  silent; when it is a file's conversation; when this client is in it; or when the conversation's calls are off (its
  details' Calls switch). Before a call rings, the app checks: it reads the chat's newest messages where the list does
  not say who started it, and asks the server at once whether the call rings for the account (where the server has
  `call-notification-state-api`), 3 seconds at most for each. A call held back is never a missed call, and the
  conversation's row and call bar still show it. **Where the server has Nextcloud's notifications app,** a call rings
  from Talk's call notification for the account, as Talk's own clients ring, so it rings where Talk rings and only
  there (not for a call the account starts, nor one a moderator started silent for the account); a moderator's Ring
  Again rings it again, even after it was declined or rang out; and a call answered on another device stops ringing as
  its notification goes (with Client Push, within seconds). Without the notifications app, calls ring from the
  conversation list, checked as above.
- **The conversation list's filter** (`vox_core::list_filter`, the same rule on the Mac, docs/mac-design.md, "The
  sidebar"): one button at the sidebar's top whose menu has Show and Sort By. Show is one of All Conversations (every
  conversation not archived; the favourites as the app draws them), Unread (those with something unread, a breakout
  room's alerting messages counted in its main conversation), Mentions (unread mentions, and unread messages in
  one-to-ones and in conversations marked important, as Talk web's "unread mentions" filter), Favorites (as ordinary
  rows, Show Favorites as a Grid aside) and Archived (where the server archives, `archived-conversations-v2`, or while
  it shows); one at a time, never combined. Unread, Mentions and Favorites leave archived conversations out. Sort By
  is the orders above, for every filter. While a filter other than All Conversations is on, the button is filled, the
  list is headed by the filter's name with Show All, and a filter that keeps nothing says so ("No Unread
  Conversations", "No Unread Mentions", "No Favorites", "No Archived Conversations", each with a line under it). The
  row one opened stays in Unread and Mentions once it is read, in its place, until another is opened (Linux) or the
  selection moves (the Mac). A search always finds every conversation, archived ones marked. Archived's badge rides
  on the button (below, "Archived conversations"), but while Archived shows. The filter is remembered across
  launches (Linux's `conversationFilter`, the Mac's `sidebar.show`), except Archived: the app always opens on
  conversations not archived, the filter chosen before Archived. With more than one account, an Accounts section joins
  the menu ("More than one account").
- **An incoming call while Vox Nubis has the focus** shows a dialog over the focused window instead of the
  notification, whose banner GNOME and Plasma would show beside it (the notification is not sent, or is withdrawn as
  the dialog shows when the window comes to the front while the call rings): the caller's picture (in a group, theirs; in a one-to-one, the conversation's),
  "Bob is calling" or "Bob started a call" with the conversation's name, and Decline, Answer with Video and Answer
  (Dismiss, Join with Video and Join for a group's call). Decline has the focus, so Enter typed in the composer never
  joins a call; Decline, Escape and the dialog's close
  button stop that call's ring and withdraw its notification, and leave other calls ringing. It closes by itself
  when the call stops ringing (joined here, answered elsewhere, ended, rung out). Declining is this device's alone, as
  in Talk, which has no state for it: the account's other devices ring on. A call still ringing when the window comes
  to the front shows it then. One dialog at a time.
- **The connection:** while the network is down ("Offline"), the server cannot be reached ("Cannot reach the
  server") or is in maintenance ("The server is in maintenance"), a banner at the top of the sidebar says so, with
  Retry, which fetches at once; it goes at the server's next answer. Collapsed to
  one page at a time, the open conversation shows it under its header too. Connecting at the start is tried again after 10 seconds, doubling to
  5 minutes, at once when the network comes back, and on Retry. Started without the server, the list shows as it
  was last kept ("What it keeps"), with the banner, and the first list the server gives replaces it.
- **A conversation** shows its messages as last seen at once, from the account's cache ("What it keeps"): the
  newest, and the runs read around older messages with the gaps between (at most three runs of 100), at the place it was left at
  (kept there too, so after a new start as well); then opens on its newest 60 from the server, and asks once for
  each older run kept, so what shows is what the server has. Scrolling to the top loads the 60 before. What the person sees marks
  it read ("The read marker"); sending in it reads it all. At its foot the timeline follows it as messages come and
  rows grow (pictures drawn); only a move up the person makes (a wheel, a touchpad, a drag, the keyboard) lets go.
  Sending a message or a file (chosen, dropped or pasted) brings it to the foot, except a reply into a thread open in
  place, which waits under the thread. Away from the foot, the messages on screen keep their place as rows above
  them change (a deletion, a thread opened in place) and as the reply or edit bar comes and goes over the composer.
  Closing it ends its tasks; a file on its way is sent first.
- **Going to a message** that is not loaded (a quote, a pin, a match of the find bar or of Go To's message mode, an
  "In thread" link) loads the messages around it, 30 on each side (where the server has
  `chat-get-context`; else a match opens in Talk's web app, and a quote or a pin says it is older), and scrolls it
  to the middle of the view (its top to the top, when it is taller than the view). Between those and the newest is a gap, filled 60 at a time from the side being read as it comes into view,
  the messages on screen keeping their place. A message deleted for good is said to be gone.
- **The keyboard between the window's areas:** Alt+1, Alt+2, Alt+3 and Alt+4 move the focus straight to the sidebar,
  the messages, the composer and the details, from anywhere in the window: in a narrow window, the sidebar's page or
  the conversation's is brought forward first; Alt+4 opens the details when they are closed; while no conversation is
  open, only Alt+1 does anything, and Alt+3 nothing in a read-only conversation. Go To has them as commands (Go to
  Sidebar, Go to Messages, Go to Message Field, Go to Details), showing their keys. F6 and Shift+F6 move the focus
  round the sidebar, the messages, the composer and the details, those that show, onto the open conversation's row, a message on screen (the one focused
  last, else the newest), the composer and the details' first control. Ctrl+L goes to the composer from anywhere in
  the window (bringing the conversation forward in a narrow window). In the messages, Escape goes back to the
  composer, and a key that types a character (no Ctrl, Alt or Super; not Space, Enter or Tab) goes into the composer,
  which takes the focus. A read-only conversation has no composer to go to. Not while a dialog is open.
- **Sending:** Enter sends, Shift+Enter breaks the line, Up in an empty composer edits one's last message (its
  mentions as `@id`, as typed), Escape drops pasted files, or ends a reply or an edit. Ctrl+B, Ctrl+I and
  Ctrl+Shift+X put Talk's Markdown marks for bold, italic and struck text (`**`, `*`, `~~`) around the selection, or
  around the caret; Ctrl+Z takes them back. A saved edit leaves the view
  where it is, the message changing in place; an edit the server refuses goes back into the composer with a toast that says why (Talk lets a message be
  edited for a day only); where something else is typed there, the toast says why and its Copy Text copies the edit. A right click (or long press)
  on Send, or Schedule Message… in the Add menu (while there is text), offers Send in an Hour, Send Tomorrow at
  9:00 and Custom Time…, a dialog with the date and time picker, starting at tomorrow 9:00, whose Schedule refuses a
  time already gone: Talk sends the message then, and a toast says when ("Scheduled for today at 15:00", "Scheduled
  for tomorrow at 09:00", or the date and time further off); if scheduling fails, the text stays in the composer. Scheduled Messages, in the
  conversation menu, lists them by when they go, each with Cancel and a page that changes its text and its time (a
  date, and a time of day in the desktop's clock format, in the same picker as the lobby's start time), saved with Save; a time already past is refused there, and
  a failed save keeps the page with what was typed. While the list shows, it is read again every 60 seconds (Talk
  tells no other device of a scheduled message), so one scheduled, changed or cancelled elsewhere comes in; it draws
  again only when what it shows changed, the focus kept on the same message, and a failed reading keeps the list. `@` and letters show the mention suggestions (Tab or Enter picks one). Files are attached
  with the Add button's File… (or Ctrl+O) or by dropping them on the conversation, and sent at once. Pasted into
  the composer (Ctrl+V, or Paste in its menu), files (a file list, `text/uri-list`, or Files'
  `x-special/gnome-copied-files`) and a picture as image data where the clipboard holds no text (written to a PNG in
  the cache, `Picture.png`) wait above the composer until Send or Enter sends them (before the text, which goes as a
  message of its own) or Cancel or Escape drops them; text pastes as text, and a web address in a file list goes
  into the composer. In a Flatpak, a file pasted or dropped from outside the sandbox comes through the document
  portal, as GTK hands it over. A file is streamed from disk when its turn comes, in
  10 MiB chunks when large, with a progress bar on its row. While it uploads, the conversation's other actions (a
  reaction, an edit, a deletion, older messages) go on; the messages after it wait for it, so they arrive in order. The draft, with the message it replies to (and how the reply bar names it, its author and the start of its
  text, so the bar reads the same after a restart), is kept per
  conversation with the account ("What it keeps"), and so are unsent messages (written before
  anything is sent, the message on its way marked as sending, so a crash brings it back unconfirmed), so both survive
  a restart. A conversation with a draft shows it in its row while it is not open: "Draft:" in the accent colour,
  then the draft's text, in place of the last message.
- **Spell checking:** the composer, and the text of a scheduled message as it is changed, underline misspelt words with the system's libspelling and dictionaries (enchant:
  hunspell or nuspell), and its menu has the word's corrections, Add to Dictionary (enchant's personal word list for
  that language, `~/.config/enchant`), Ignore (for as long as the app runs), Check Spelling and Languages. The
  language is the system's (libspelling's choice from the locale) until one is chosen in the menu; the choice is kept
  (`spellingLanguage`, empty for the system's), as is Check Spelling (`checkSpelling`, on by default, also in
  Preferences). Mentions, emoji shortcodes, links, mail addresses and code spans are not checked
  (`vox_core::composer::unchecked_spans`). The app loads libspelling when it starts and runs without it where the
  system lacks it: no underlines, no menu items, no switch in Preferences. The Flatpak has its own libspelling and
  the runtime's dictionaries (ARCHITECTURE.md, "Spell checking"). The scheduled messages' editor has the same menu,
  and what is chosen in either is kept for both.
- **New messages said to a screen reader:** messages from others that arrive in the open conversation while the
  window is active are announced (`gtk::Accessible::announce`, low priority): one as "{author}: {text}", its text
  without Markdown and cut at 140 characters at a word with "…" (a file as "File {name}", a picture as "Picture
  {name}"); those within a second of the first as one, "{count} new messages from {names}" (`vox_core::arrivals`).
  Not one's own, older messages loaded by scrolling up or around a message gone to, the messages there on opening
  (the cache's, then the server's first answer), edits, reactions, deleted or system messages, nor those that came
  while the window was not active, which are not said later, nor those that come while the conversation's row in
  the sidebar has the keyboard's focus (the screen reader reads the row's new last message then).
- **Messages' menu** (a right click anywhere on the message, a long press on a touch screen, the Menu key or
  Shift+F10, or More in the toolbar a message shows under the pointer): six quick reactions (those the person gave
  most in the loaded messages, then 👍 ❤️ 😂 😮 😢 🎉, their order kept while the conversation is open; one already
  given is taken back) and any other from the emoji
  chooser; Reply, Reply in Thread (a message in a thread, where the server has `threads`: the composer replies into the
  thread, "Replying in thread", and the thread opens in place), Reply Privately ("Private replies") and Forward…
  ("Forwarding"); Copy Text (the selection, else the whole text), Copy Link
  to Message and Open in Browser (the conversation's link with `#message_<id>`); Save As… and Open With… per file
  (the file fetched into the cache, then opened in the app the person picks, through the desktop portal's OpenURI;
  where the portal does not run, the default app for its type opens it and a toast says choosing another needs the
  portal, or that no app here opens it); Edit (one's own); Pin or Unpin ("Pinned messages"); Mark
  Unread from Here (others' messages, where the server has `chat-read-marker`; "The read marker"); Remind Me in an
  Hour, Tomorrow or Next Week (at 9:00, next week on Monday; Talk notifies the account then); and Delete… (one's
  own), which asks first. A message not sent yet has a menu of its own (the same ways open it): Retry (failed), Edit
  (a text that has not left, waiting or refused: it comes out of the outbox into the composer, replying to what it
  replied to, and is sent as a new message; offered while the composer is empty), Copy Text, and Discard (not
  while it is on its way). A click on a reaction chip adds or takes back that reaction; its tooltip, or a long press, names who reacted ("You,
  Bob and Carol reacted with 👍", one's own first, then in the order they reacted, ten names and then "and N
  others"), from Talk's list of reactions, asked for the first time it is needed and kept until the message's
  reactions change. A click on a reply's quote
  goes to the quoted message (a private reply's quote opens the group conversation at it). Messages Talk marks as Markdown show
  `**bold**`, `__bold__`, `*italic*`, `_italic_`, `~~struck~~` and `` `code` `` (marks within a line; underscores at a word's edges only, so `snake_case` stays as written), quotes (`> `), lists (`- `, `* `,
  numbered, nested by indent), headings (`# `), fenced code and tables; a reply's quote shows the quoted text without
  its Markdown.
- **Pictures** show the server's preview. A HEIF picture (HEIC, a phone camera's, `image/heic` or `image/heif`, at
  most 40 MB) the server has no preview of (Nextcloud previews HEIC only with an Imagick that reads HEIF) is fetched
  into the cache and decoded on the computer, in the timeline, the picture viewer and Shared Items, where the
  system decodes HEIC (ARCHITECTURE.md, "Pictures in HEIF"); elsewhere it is a file card, which opens
  it in its app (fetched first) and has Save As.
- **Videos and sound files** play in the app's player (DESIGN.md, "The video player"), from a click in the timeline
  or in Shared Items: streamed from the server as they play, with range requests over WebDAV and the account's
  credentials, so a video of any size starts within seconds and seeks without fetching the rest; where the server
  sends no ranges, a file up to 50 MB is fetched into the cache first (and deleted as the player closes), and a
  larger one is not played. A codec the system lacks is named, with Install… where the system offers it and Open
  With… and Save As always; a file is never sent to the browser to play. Files fetched for Open With… or a drag out
  are kept in the cache up to 1 GB and three days, trimmed at the next start. On the Mac (docs/mac-design.md,
  "Videos") the player is AVKit's, which opens no WebM, Matroska or Ogg: their cards say "Opens in another app", and
  the player says why with Open With… and Save As….
- **Voice messages** (a recording named `.mp3` or `.wav` posted as a voice message: an MP3, a WAV, or AAC in MPEG-4
  from the Mac and Talk's mobile apps) play in the timeline: Play and Pause, a
  progress bar that seeks where it is clicked, and the length, then where it is. The recording is fetched into the
  cache when its row is first built, for its length, and played from there through GStreamer, on the speakers the
  system chose (`VOX_NUBIS_SPEAKER`, as in a call, for tests). One plays at a time in a conversation; at its end it
  is ready to play again from the start.
- **Recording a voice message** (DESIGN.md, "The composer"): the composer's microphone button, where files may be
  sent, records from the microphone chosen for calls (`VOX_NUBIS_MICROPHONE` stands in for it in tests, as in a call)
  while held, or from a click until Stop; the recording ("Voice message <date> <time>.mp3": on Linux an MP3, mono,
  64 kbit/s, or a WAV where GStreamer has no MP3 encoder; on the Mac AAC in MPEG-4, as Talk's iOS app records) is
  then played back, sent as a voice message (with the reply being written) or deleted, and nothing is sent until
  Send. At most ten minutes, where it stops by itself; under a second is not kept. Refused during a call, and stopped
  into review by a call joined while recording. The file waits in the app's outgoing folder until posted, and is
  deleted then, or at once when deleted or never sent.
- **The newest pinned message** shows as a banner above the timeline, with Hide (for this account only): hidden at
  once in every view of the conversation (the main window and the call's chat), put back with why if the server
  refuses, and kept hidden until a newer pin comes. A pin hidden on another device goes with the next list that says
  so (within 30 seconds), a pin or unpin by anyone as its notice arrives.
- **Typing:** while a conversation is open, the window holds a signaling session in it (a Nextcloud session of its
  own) and shows who is typing ("Bob is typing…", cleared after 15 seconds without word) in a line at the
  timeline's foot, there while nobody types too, so it never moves the messages; and tells the others when
  the person types (stopped after 4 quiet seconds, or on sending), unless their typing privacy is private. Over the
  internal signaling or the HPB, as the conversation uses.
- **A conversation's row menu** (right click, long press, the Menu key or Shift+F10): read or unread, favourite, the
  notification level (the current one chosen), archive, and leave, which asks first and offers to archive instead.
  A conversation whose notifications are off (Talk's level Never) shows a crossed-out bell after its name, and a
  screen reader ends its row with "Notifications off"; a level changed here shows at once, one changed elsewhere
  with the list's next refresh.
  Read, favourite, the level and archive show in the row at once; leave and Mark as Unread (whose count is the
  server's) once the server answered. A refusal puts the row back as the server has it, with a toast saying why
  (the Mac: the line at the sidebar's top), and that conversation is fetched again on its own. Offline (the server
  out of reach), read, favourite, the level and archive stay shown and go once the server answers again, in the
  order made, the row (or the favourite's tile) showing a clock before its time while one waits, which a screen
  reader says as "Waiting for the server"; one still waiting after 10 minutes is dropped, the row put back with the toast or line saying why
  ("the server cannot be reached"); leave and Mark as Unread fail at once. Nothing waiting is kept across a
  restart. Two changes before the first reached the server send only the last. A later list does not undo
  a change, nor does a list asked for before it put back anything else of the row (its unread count, its last
  message). The open conversation's row follows its timeline: its last message
  is the newest the timeline has (a pin's or an unpin's notice too, which Talk keeps out of the list's), not the
  last list's. A conversation marked sensitive shows no last message, open or not, as Talk leaves it out of the list.
- **Archived conversations** (`docs/ux-archived-2026-12.md`): archiving tidies the list and changes nothing else;
  they notify and ring as their notification level and Calls switch say. They are the filter's Archived (above, "The
  conversation list's filter"), offered while the server archives; a search finds them too. The badge on the filter's
  button, in the accent colour, counts those that need the person (an unread mention, an unread one-to-one, a call),
  or every unread one, grey, where Preferences say so. Archive and Unarchive are in the row menu, the conversation's menu, its
  details (Archive Conversation or Unarchive Conversation beside Leave Conversation) and the Leave dialog. Every
  archive says "Archived" with Undo; bringing one back says "Moved to Conversations". An open archived conversation
  says so in its header's subtitle ("Archived · 4 people · 1 online"). A message the person sends there from Vox
  Nubis unarchives it through Talk's endpoint, as Talk itself does not, whatever kind it is (text, a reply, a
  thread's first message or reply, a file, a voice message, a location, a poll, a message forwarded into it; from the
  main window, the call's chat or the thread pane): the app follows what its own client posts
  (`vox_core::driver::AccountDriver::wrote`), so the row comes back at once and the server's answer has the last
  word. A message scheduled there unarchives it when Talk posts it (`send_later::ScheduledHere`:
  once its time has passed and the conversation has had activity since, the conversation's scheduled messages are
  read, and one gone from them was posted). The ones scheduled here are kept with the account, so one whose time
  came while the app was closed unarchives the conversation at the next start, once the account has connected.
  Nothing else does: not opening it with one's own message newest, nor one's own message written in another client (Talk Web, a
  phone) arriving in the open timeline, nor a reaction, an edit or a deletion.
  Talk's "Unarchive on New Messages" (Off, Mentions Only, All Messages; the account's setting, the same on every
  device) is in Preferences, General, where the server has it (Talk 25.0.6), to see and change. Vox Nubis's default
  is All Messages, so an archived conversation comes back when someone writes. It is settled once per account, as
  its first list comes in with the setting at Off (`vox_core::settings::UnarchiveDefault`), unless this install chose
  the setting in Preferences (`unarchiveChosen`), settled it already on the account (`unarchiveGiven`), or an earlier
  version's first archive decided it (`archivedBefore`). Talk's Off is the same whether chosen or the server's
  default, and those marks are this install's own, so the archive in use tells them apart: where the account has no
  archived conversation, Vox Nubis turns the setting to All Messages and says so once (Linux: a toast, "Unarchive on
  New Messages is set to All Messages", whose Change… opens Preferences at the setting; the Mac: the same words in a
  note at the sidebar's top, with Change… opening Settings at General, until closed); failing, it is tried at the
  next connection. Where the account has archived conversations, an Off is likely chosen, so nothing changes and the
  person is asked once (Linux: a dialog, "Bring Back Archived Conversations on New Messages?", with Keep Off and All
  Messages; the Mac: the note at the sidebar's top, "Unarchive on New Messages is Off. Bring an archived conversation
  back when someone writes in it?", with All Messages and Keep Off). Either answer is kept as a choice made in
  Preferences; closed without one, the setting stays Off and is not asked about again. On the Mac with more than
  one account, the note is the first account's, and what is chosen in it goes to every account, as Talk's settings
  are one for all ("More than one account", "Settings unified"). So a second install (another
  computer, Vox Nubis Dev beside the release, a reinstall) on an account that archives asks rather than overriding an
  Off chosen elsewhere; once settled, Off or Mentions Only chosen anywhere stays for that install. While an archived
  conversation is open, a message from someone else arriving in its timeline has the conversation fetched at once,
  so where Talk unarchived it the row is back in Conversations and the header's "Archived ·" gone within about a
  second, not at the list's next refresh.
  On the Mac, which has no toasts, an archive says nothing, as Mail's does, and Edit > Undo Archive
  (⌘Z) takes it back; the open archived conversation has a bar under the toolbar with Unarchive (docs/mac-design.md,
  "The sidebar").
- **The account menu** sets one's status: Online, Away, Do Not Disturb, Invisible.
- **New Conversation** (Ctrl+N): search for people, groups, teams (where the server has `circles-support`) and email
  addresses (groups and addresses where it has `invite-groups-and-mails`) by name, id or address; with nothing
  typed, the server's first suggestions. One user chosen opens the one-to-one with them, the existing one if there is
  one. Anything else makes a group conversation, named as typed or after the chosen ("Bob, Carol, Leon"), then adds
  each; someone who cannot be added is said, and the rest are added. New Group Without People makes a named group
  alone. Join an Open Conversation (where the server has `listable-rooms`) lists the conversations open to the account
  and joins one for good. The new or joined conversation opens.
- **Go To** (Ctrl+K, the sidebar's Search, or a letter typed in the list; docs/palette.md): one list of the
  account's conversations, the people seen in them, the people the server finds, the commands that apply now, and
  Preferences' rows that show now (`vox_core::settings_rows`, each with its page on the line under it, after its
  group where the title says little alone: "Colour" says "Top Bar Icon · Appearance").
  - What it searches is taken as it opens, with the clock: the order holds still while it is open, and the list
    changing behind it applies at the next opening; only a row's unread count follows at once.
  - A person the server finds with the name of a row shown (a one-to-one's) gives that row its user id on the line
    under it at once, as the server's row has, so the two are told apart.
  - The statuses (Online, Away, Busy, Do Not Disturb, Invisible) say "Status" on the line under them.
  - Nothing typed: the places used last, most recent first, the open conversation left out (8 rows); then, and on a
    first run, the unread first, then the latest activity, archived conversations after the rest. Commands are not
    listed before typing.
  - Typed: ranked as `vox_core::palette::quickpick` ranks (ARCHITECTURE.md, "The palette's engine"); a leading `>`
    lists the commands alone. A row picked twice or more for the same text, and more often than any other, goes
    first for it from then on.
  - From two letters, once typing rests 250 ms, the server is asked for users (10 at most); those without a row
    already are added below the local rows, above the last row, and the selection stays on its row. An answer to a
    text replaced since is dropped.
  - The last row, while something other than `>` is typed: "Search messages for “text”", which goes to message mode
    in the same window with the text.
  - **Message mode** (Ctrl+Shift+K, with the text selected in the timeline if any; Ctrl+Shift+F too, unlisted; or
    the last row): a "Messages" chip before the field, "Search messages" in it. From two letters, the messages the
    open timeline holds and those kept in the account's cache ("What it keeps") that have every word typed at a
    word's start (folded as names are) show at once, newest first, connected or not, except a sensitive
    conversation's; once typing rests 250 ms, the server's (Talk's unified search, any part of a word) are added
    below, pages of 25, the next asked for when the selection is within 4 rows of the last; a message shown once is not shown
    again. Each: the conversation's name and picture, the author, when, "In a thread" for a thread's, and two lines
    around the words, which are bold. Enter goes to the message ("Going to a message") and the composer has the
    focus. Before two letters: "Type two letters to search"; none: "No messages found"; not connected: "Not
    connected: only messages already loaded are searched", and the server is not asked. Backspace in the empty field
    goes back to the main list; Escape goes back to it with the text it had, where message mode was opened from it
    (its last row, a command), and closes Go To where it was opened straight away (Ctrl+Shift+K); Ctrl+K goes back
    to it with the text; Ctrl+Shift+K again closes.
  - Enter or a click: a conversation opens (its use counted, the text learned); a person opens a composer of their
    own, and the first message sent creates the one-to-one, opens it and is sent there (a failure says so); a
    command runs as its menu item or key does, and counts as used; a setting opens Preferences at its row, scrolled to
    it, focused and lit. Leave, Delete and End Call for Everyone ask first, over the window, naming the
    conversation ("Leave “Design review”?"), Cancel the default.
  - Enter is the only key that acts on a row (docs/palette.md, rule 1): Tab stays in the field, Escape goes back a
    level and at the top closes.
  - **The best match's calls:** the first conversation or person in the list, where it matches by its whole name, the
    start of its name or its initials, or was learned for the text, has two rows right below it: "Call Anna Berg"
    and "Video Call Anna Berg", or, while a call is on there, "Join Call in Design review" and "Join with Video" (the
    conversation's name as its line). Only where its call can be started or joined at the moment, and while not in a
    call already, so never for someone with no one-to-one. Enter opens the conversation and starts or joins its call, with
    the camera on for the second. They are learned as any row is: one picked twice for a text goes first for it, above
    its conversation. They are placed as the text is ranked, so nothing arriving later moves them.
  - **The open conversation's own commands,** each ending in "›" (a screen reader hears "opens a list") as they
    open a list in Go To's place: Search Messages Here, and on a one-to-one Conversations with Anna and Messages from
    Anna; Search Messages and "Search messages for" carry it too. Search Messages Here and Messages from Anna open
    message mode narrowed, the filter a chip ("In: Design review", "From: Anna Berg") after "Messages", removed with
    Backspace at the field's start. Conversations with Anna lists her one-to-one and the groups whose members the app
    has seen holding her, at once, by frecency, the field emptied, typing narrowing them; then the 30 most recently
    active groups whose members it has not seen are asked for them, and each one holding her is added below as its
    answer comes, never above a row shown; "Searching the server…" stays until the last answer, and how many were
    added is said then. Escape, or Backspace in the empty field, goes back to the results and the text they were
    for. Conversation Details (F9) shows the details beside it.
  - Call commands (Mute, Camera On, Raise Hand, Share Screen, the layouts, Leave Call) are offered only while in a
    call, and act on it.
  - What it learns is kept on this computer (`quickpick.json` in the app's data folder, 0600), written 3 seconds
    after a change and when the app quits. Signing out keeps it, dropping the account's places. Preferences, Privacy,
    Forget What Go To Has Learned asks first, then empties it.
- **The conversation menu,** in sections: Conversation Details and Find in Conversation (Nextcloud's search: a hit
  is gone to and highlighted, "Going to a message"; closing the find bar gives the composer the focus); Threads (where the
  server has them: the recent threads, each opening its messages with a field to reply in it) and Scheduled
  Messages; Breakout Rooms (for moderators of a group or public conversation that is not a breakout room, where the
  server has them on); Mark as Unread and favourites. A new poll comes from the Add button's Poll….
- **The conversation's details,** a panel beside it (the details button, the menu, or F9): its avatar, name and
  description, which moderators of a group or public conversation edit on a page saved by Save, and whose picture
  they change (an image file, whose middle square is uploaded because Talk takes only square pictures; an emoji on a
  colour; or back to the generated one; where the server has `avatar`); the account's notifications for it
  (messages: all, mentions only, or off; calls ringing or not; important, sensitive), as the server has them;
  Participants (below, "Participants"); Shared Items, the pinned messages (each going to its message), then the newest of each kind with every item of a kind a page of 50 at a time (pictures open in the
  viewer, videos and sound files in the player, files are saved, links and polls open); Conversation Settings, for
  moderators (`vox_core::details::Offers::moderation`; a member has no such row): for a group or public conversation
  read-only, message expiration, the lobby with the time it opens by itself, `@all` for moderators only, who may
  join without an invitation, what participants may do, and guests (allowing them with the conversation's link, and
  its password, set, changed or removed and never shown), with Clear History (where the server has `clear-history`)
  and Delete Conversation (where it is the account's to delete), each asked first; and at the first page's foot,
  for everyone, Archive Conversation (or Unarchive Conversation) beside Leave Conversation (where Talk allows it,
  asked first), with a member's Copy Link above them while guests may join. A setting changes on the server as it is turned, and the panel, the header and the list
  show it at once: one's own settings (the notifications, calls, important, sensitive) as soon as they are turned,
  the conversation's from the server's answer, which is the conversation for settings, else from the conversation
  fetched again; refused, a toast says why, the setting shows the server's value again, and that conversation is
  fetched again on its own, not the whole list. A list
  asked for before a change made here and answered after it does not undo it: the conversation stays as the change
  left it until a list asked for later (`Window::apply_conversation`). A setting changed elsewhere shows in the open
  conversation as soon as its notice arrives in the timeline (read-only, the lobby, the name, the description,
  guests, the password, message expiration, the picture, a moderator promoted or demoted, a call started or ended):
  the conversation is fetched then, so a conversation made read-only hides its composer at once (its draft kept), in
  the main window and the call's chat alike, and the call bar goes as the call ends. One the timeline brings no
  notice of follows the next list. Where the server forces passwords (`force-passwords`), allowing guests asks
  for one first, and it cannot be removed; where an admin turned that on since sign-in (Talk's hash does not change
  with it, so the capabilities read then do not say so), the server's refusal asks for it. A refused password shows
  the server's password policy's own words. The link is the server's `index.php/call/<token>`, which every server
  answers.
- **Polls** show as a card, which says whether the poll is open to vote or has ended (once the timeline holds the
  notice of its end); it opens the poll, to vote (one or several choices, as the poll allows) and to see the
  results when Talk shows them (to voters in a public poll, to everyone once it ends); its author and moderators
  can end it, asked first, as it cannot be taken back. A vote or the end shows in the poll at once, from the server's
  answer; refused, the poll as it is with why under it, once, said by a screen reader. While the poll is shown and
  open, it is read again every 10 seconds, so others' votes and an end come in. A new poll has a question, two or more options, one or several choices, and results shown as votes
  come or only when it ends.
- **A call on** in the open conversation that this client is not in makes its call button the suggested one, "Join
  Call" (the video button joins with the camera on), and shows the call bar at the top of the conversation: "Call in
  progress · 3 people" (people, not devices: one on two devices counts once; the count from the call's participants,
  asked when the bar shows and again with the list's refreshes, at most every 10 seconds) with Join, and Join with
  Video in its menu. The bar shows exactly while the header offers Join: it goes while joining and in the call. The
  count leaves out this client's own session from a leave the server has not confirmed (the leave is sent again at
  each refresh and when the network returns), and the bar hides where that session is all the call holds. It never
  counts the account: where the account is in the call on another device, the bar says "You're in this call on
  another device" ("..., with 2 others" where others are in it), never naming the device (Talk's sessions name
  none), and Join is Join Here, which joins with a second session; the other device stays in the call, as Talk offers
  no way to move a call between one's own devices.
  Without the permission to start a call, the buttons are greyed out until a call is on.
- **The call buttons follow this client's own call at once,** not only the list: while it joins the conversation's
  call or is in it, the audio button brings the call's window forward ("Show Call") and Leave Call takes the video
  button's place; hung up, ended or failed, they go back to Start or Join straight away.
- **Calls** open in a window of their own, its header counting the call's length from the first connection, with the
  microphone on (and the camera, for a video call). Noise
  suppression is as chosen in Preferences. One call at a time, on every account: starting or joining another conversation's call hangs
  up the one this client is in. **Call waiting:** a call that starts in another conversation (on any account) during
  a call rings softly, one short sound (the message sound; the system's Tink on the Mac) rather than the ringtone, and its dialog (titled Call Waiting; the Mac's panel
  says it under the caller's words) or notification offers Decline (Dismiss for a group), End & Answer (End & Join) and, while the call this client is in
  is up and none is held, Hold & Answer (Hold & Join). End & Answer leaves the first call on the server and joins the
  new one. Hold & Answer keeps the first call connected, on hold: the others see this client muted with its camera
  off, nothing of the microphone, the camera or a shared screen goes out (the microphone, the speakers and the camera
  are let go, their lights out), nothing of the others' is played or decoded, and through the HPB the media server
  sends no video (paused). Its window hides, and the new call's window shows a bar "On hold: Design review" with
  Resume, which swaps the two calls: the held one comes back with the microphone and camera as the person had them,
  and the other goes on hold. One call is held at most; a third call during both rings with End & Answer and Decline.
  The held call's conversation says so: its call bar "Your call here is on hold. You are muted and hear nothing of
  it." with Resume, its header's call button Resume and its subtitle "On hold", its row's call mark a pause sign
  ("Your call is on hold" to a screen reader); any other way of joining it is Resume too. When the current call ends
  or is hung up, the held call stays on hold and its window comes back, its bar saying On Hold with Resume; closing a held call's window
  or the others ending it leaves it, as any call. The camera runs only while it is on; with no camera the window says "No camera"
  and sends none. In a Flatpak the Camera portal asks for the camera the first time it turns on (GNOME asks once);
  refused, the window says "The camera is not allowed for Vox Nubis: Settings, Apps" and the call goes on without
  it. Starting or joining a call (not answering one that rings, nor moving with breakout rooms) first shows a sheet
  in the call's window: one's own
  preview (the camera's picture while it is on, else one's avatar), the microphone's level, Mute and the camera's
  button, and Microphone, Speakers and Camera; Join (or Enter) joins with what was chosen, Escape or closing the sheet
  closes the window without joining. The camera starts as asked (on for Start with Video), the microphone on; the
  devices chosen there are Preferences' own settings, muted and the camera are not kept. In a Flatpak the camera's
  preview asks the Camera portal as the call would. Where the server asks for recording consent, the sheet comes
  when answering too, says "This call may be recorded. Join only if you agree to being recorded." and its button is
  Agree and Join. The camera can be
  turned on in a call started as audio (the call publishes video, sent only while the camera is on). Muting,
  turning the camera on or off, or raising the hand while joining holds once the call is up. A camera that cannot
  start, or stops, turns its button off and the window says why: "No camera found", "The camera sends pictures in a
  format that cannot be read", "The camera is in use by another app", "The camera sends no picture: another app may
  be using it" (none within 8 seconds), "The camera stopped: it may have been unplugged" (an error, or no picture for
  6 seconds), or "The camera could not start"; the log has the reason. It can be tried again, or another chosen. The
  sheet before joining says the same under its preview, and tries again once the camera is turned off and on or
  another is chosen. A camera that sends MJPEG or H.264 rather than raw pictures (many USB cameras at 720p and
  above) works as any other.
- **Devices during a call:** the menus beside the microphone's button (Microphone and Speakers) and the camera's
  (Camera) list the system's devices by name, after System Default, the one in use chosen; the lists are read again
  each time a menu opens. A camera is listed once (PipeWire's where it has any), by a name rather than a path or an
  id, and cameras of one name as "Name", "Name (2)"; an infrared camera (face sign-in) only where there is no other. Choosing one switches to it at once without leaving the call: only that device's capture
  or playback starts again (a moment's gap in that direction), and the camera, scaled to the height sent in its own
  shape, starts again only while it is on. The choice is Preferences' own setting, so it holds for the next call.
- **End Call for Everyone…** (moderators of a group or public conversation, in the menu beside Leave Call, once in
  the call) asks first ("End the Call for Everyone?", Cancel or End Call), then ends the call for all: this client is
  out of the call at once, as hanging up is, and Talk is asked over the call's own session, within 8 seconds. Refused
  or unanswered, a toast says the call goes on for the others, and this client's leave goes on as any other.
- **Hanging up** (Leave Call in the call window or the header, closing the window or Ctrl+W, while joining too, and
  Quit) takes effect here at once: the media stops and the window closes, then the server is told, within 8 seconds
  (on Quit, 2, in which the call's own session also says goodbye to the HPB and leaves the conversation). A leave the
  server did not confirm is told again at each refresh of the list while that conversation's call is on, and says so
  once, in plain words: "Cannot reach the server to leave the call. Trying again.", "The server did not answer when
  leaving the call. Trying again." or "The server did not take you out of the call. Trying again." (the request's
  error goes to the log). Through the HPB an unreachable server or no answer is not mentioned: the HPB takes the
  session out of the call itself once its connection ends (its goodbye, or 30 seconds after the connection is lost),
  and the next try finds it gone. A call that ends without this client leaving (a moderator ended it for everyone, the
  connection to it was lost) says why for two seconds, then its window closes. The internal signaling sends no message
  for a call ended for everyone: there, its next list of sessions, within about two seconds, showing this one and
  everyone else out of the call ends it; failing that, a refresh of the list asked for after joining that shows no
  call in the conversation does. A join that fails says why in the window ("Could not join"), and the buttons offer
  Start or Join again.
- **Preferences:** the account and Sign Out (which asks first: it revokes the app password on the server and removes
  the account's data on this computer); notifications on or off; Unarchive on New Messages and what the Archived
  badge counts ("Archived conversations"); Run in Background (on by default: closing the
  window hides it, and notifications and calls keep coming until Quit; "Running in the background"); Echo Cancellation (AEC3) and Noise Suppression (RNNoise),
  each on by default and each changing from the next call; the microphone, speakers and camera, by name, or the system's default
  (a device that is gone falls back to the default); read status and typing privacy, where the server has
  `chat-read-status` and `typing-privacy`, each changing Talk's user setting (`read_status_privacy`,
  `typing_privacy`) at once, put back with a toast if the server refuses; where a call's strip of people goes (`callStrip`: `auto`, `side` or `below`); push to talk (`pushToTalk`, on by default); spell checking (`checkSpelling`, on by default, where the system has libspelling: "Spell checking"); the favourites as a grid of pictures at the top of the list (`favoritesGrid`, on by default, as the Mac always shows them; a file that kept it off before it was chosen in Preferences, `favoritesGridChosen`, shows the default); the app icon, one for the desktop's light style
  (`appIcon`) and one for its dark style (`appIconDark`), each on its tile or without it, by day or by night (`tile`,
  `cloud`, `tile-night`, `cloud-night`; the tile by day and the tile by night unless chosen, and where only `appIcon`
  is set, its drawing by night for the dark style), the current style's drawing named in the launcher entry at once,
  again each time the window starts and whenever the style changes while it runs, not offered in the Flatpak, which
  shows the tile by day or by night (ARCHITECTURE.md, "The app icon's choice"). Its pages are DESIGN.md's ("Sign-in and
  preferences"). AI Agents: whether AI agents may use Vox Nubis, and what they did ("Vox Nubis for AI agents"). Asked
  for a setting by its id (`app.preferences-row`, what Go To does with a setting found by name),
  Preferences open on its page, or come to the front and turn to it, with the row scrolled into view, focused, and
  lit in the accent colour for two seconds (without the fade where animations are off). The setting is not changed:
  the row is only shown. A setting that does not show now (a server without it) opens its page.
- **In a call,** each participant has a tile (their camera, or their picture while their camera is off), lit while
  they speak (as they tell it), named by their display name from the conversation's participants (never their
  login; the name they tell until those come), with a muted microphone while theirs is off, in a pill at the tile's
  foot; a screen share gets a tile of its own beside them. While nobody else is in the call, the window shows the
  conversation's picture and "Waiting for others to join"; with one other tile, it fills the stage and one's own tile
  is small in the lower right corner (135 pixels high; 90 below 600 wide, 180 from 1280; as wide as the camera's shape
  makes it, 240 for 16:9, so one's own picture is never cut or squashed), and dragging it moves it to whichever corner
  it is let go nearest. With more, the layout chosen with the header's switch (Grid, Speaker View, or L) holds
  whatever the number of people, and is kept per conversation for its next call (in `$XDG_DATA_HOME/vox-nubis/<account>/call-layout/`; Grid
  before any choice): the grid
  (the pinned person first, then one's own, two to four across, one to a line in a narrow window, at most 16 to a
  page, the rest on further pages turned with the pill under it or Page Up and Page Down; the first page takes in
  whoever speaks, then who spoke in the last 30 seconds, then a camera that is on, each in the place of one who is
  none of these, and nobody else moves) or the speaker view (one tile large, the pinned person or else whoever
  started speaking last, and the others small in a strip, one's own first). A shared screen takes the stage while it
  is shared, in either layout, with the people in the strip, and the chosen layout comes back when it ends; with
  several, the newest is on the stage, the others first in the strip, and S goes through them. The strip is at the
  stage's side on a wide window and below it on a narrow one (whichever leaves a 16:9 picture the larger), or where
  Preferences or the View menu fix it (Automatic, At the Side, Below). A click on a tile puts it on the stage (a
  person instead of the shared screen too), and a click on it again, or Escape, takes it back. A tile's menu (its
  button while the pointer is over it, a right click, a long press) has Put on Stage or Back to Layout, Pin for Me or
  Unpin (for oneself: Talk has no spotlight for everyone; P pins whoever speaks, or unpins), Open in New Window for a
  share, and Hide My Video on one's own. The View menu hides participants without video (kept per conversation; one
  pinned or clicked onto the stage still shows) and one's own video, for oneself. A share in a window of its own is
  shown there fitted, zoomed (its buttons, Ctrl and the wheel, a pinch, Ctrl+plus, Ctrl+minus, Ctrl+0 to fit) and
  moved by dragging, and is off the call's stage until that window closes; the window closes when the share ends.
  Through the HPB, each of the others' tiles asks the media server for the video its size needs where the sender
  sends several layers (simulcast, as Talk's web client does): the stage's and a grid of up to four the largest, a
  grid of up to nine the middle one, a fuller grid and the strip the smallest at fewer pictures a second; a tile not
  shown (another page, hidden, a share in its own window aside) asks for no video, and for its layer again once
  shown. A shared screen is shown whole, not cut to its tile. A raised hand shows a hand on
  the tile and in the conversation details' participants, with its place in the order the hands went up (1, 2, 3;
  by the time Talk's signaling gives, else the order this client saw them; lowered, the others move up). When
  someone else raises a hand, a toast says "Bob raised a hand" for four seconds; hands raised within five seconds
  of the last one said join it ("Bob and Carol raised their hands", "Bob and 3 others raised their hands"). Not for
  one's own hand, nor for hands Talk says went up before this client joined. Once every hand a toast names is down
  again, the toast goes, and one still waiting behind another toast never shows. While
  muted, speech heard by the microphone for two seconds (not within three seconds of muting) shows the toast "You
  are muted" with Unmute; it goes four seconds after the speech, comes at most once a minute, and not for five
  minutes once closed. Holding Space in the call's window unmutes until it is let go or the window loses the focus
  (push to talk, a preference, on by default). Reactions (the server's list, else Talk's twelve) float up over the stage from its lower left with who
  sent them ("You" for one's own) and fade within four seconds, at most twelve at once (with animations off they
  show still for three). F11 makes the window full screen, without its header; F11 or Escape leaves it. The
  tooltips of Mute, the camera and Raise Hand say what a press does (Unmute, Turn Camera On, Lower Hand). The header says "Recording" while the call is recorded ("Recording Soon" while it starts, "Recording
  Failed"), and a screen reader hears each change ("This call is being recorded", "The recording of this call
  stopped"), and the window says "Reconnecting…" while the HPB connection is taken up again. Where the server has live
  transcription, Live Transcription turns it on for oneself and shows its latest line above the controls. Share Screen asks GNOME which screen or window to share (the ScreenCast
  portal's own chooser) and sends it scaled to 720 pixels high in its own shape; pressing it again, or leaving, stops
  it. While it is shared the window goes to its Compact View by itself; Stop, or GNOME's own stop in the top bar, ends
  the share and gives the window back its size, maximized or full screen as it was. While someone's video or a shared
  screen is on the stage (no grid pages), the controls lie over it and hide 3 s after the pointer last moved over the
  window; the pointer, a key, the window coming forward or a line under them brings them back; not while one of
  their menus is open, the keyboard is in them, or GNOME's screen reader is on.
- **The chat beside the call**: the call window's Chat button (before Leave Call; on the Mac, in the title bar), F9
  (⇧⌘C on the Mac), or Go To's Show Chat and Hide Chat open the call's conversation in a panel at the window's end
  (the Mac's inspector): its timeline and composer, the same conversation as the main window's, on one driver
  (ARCHITECTURE.md, "One conversation in two places"). The draft follows from one to the other, both show the
  new-messages line in one place, and a read mark goes to the server once. The panel narrows the stage; under 880
  pixels it lies over it (Linux). While it is hidden, the button counts the
  conversation's unread messages (the list's count, "99+" above 99). While it shows, the conversation alerts nothing
  and its alerts are withdrawn. Compact View closes it and Back to Full View opens it again; on the Mac, the call
  window closed into the mini window closes it and comes back with it. With the focus in the panel, M, V, R, L, P, S
  and Space type into it.
- **Compact View** (the call window's header button; by itself while sharing): the window at 384 by 216, no header,
  one tile edge to edge, dragged by the whole picture. The tile (`vox_core::mini_call`, the Mac mini window's rule):
  a shared screen, else the pinned tile, else whoever speaks (after 1.5 s of speech, held at least 3 s; in silence
  the last speaker stays), else the first other person. Always over it: a muted badge, raised hands with their
  count, the recording dot, the conversation's unread messages (the list's count; a click goes back to the full view
  with the chat panel open), and a line for "Sharing Your Screen" (red), "Reconnecting…" or the end ("Call ended",
  "Connection lost", "Bob ended the call", who ended it from the conversation's last message), the end shown 3 s
  before the window closes. While one shares, a small preview of the share sits in the upper right corner (the
  picture the others get, five a second, 30% of the width), and goes when the share stops; the Mac's mini window and
  its call window's stage show the same. The controls (Mute, Camera, Raise Hand, Stop while sharing, Back to Full
  View, Leave Call) show while the pointer moves over it or a key is pressed and hide 3 s after, not while the
  keyboard is in them. Back to Full View, a double click or Escape restore the window (its size made to fit its monitor, less 64
  pixels each way for a top bar or a dock); so does the share ending, when the share
  brought it. Closing the window still leaves the call. The first time ever, a toast says to choose Always on Top in
  the window menu (Alt+Space) (`toldAlwaysOnTop`). In Compact View Orca hears the line as it changes.
- **The global mute key:** while a call runs, the GlobalShortcuts portal is asked for one shortcut, "Mute or unmute
  the call", with no key proposed; GNOME 48 and later ask which key in their own dialog and remember it. Pressed in
  any app, it mutes or unmutes. Without the portal, or refused, there is none, silently. The dialog cancelled, calls
  do not ask again (`muteKeyDeclined`) until Preferences, Calls' Global Mute Key (Choose…) asks: the dialog at once
  where no key is chosen, binding the running call's key; outside a call, a toast then names the key ("The global
  mute key is …"), and says "This desktop offers no global keys" without the portal.
- **Breakout rooms** (the conversation menu's Breakout Rooms, for moderators): without rooms, how many (1 to 20)
  and how they are filled (Automatic: spread evenly at random; Manual: the moderator places each person; Free: each
  picks one), then Create Rooms. With rooms: Open Rooms or Close Rooms; the rooms asking for help, each with Dismiss
  and Join; every room with who is in it, Rename (a new name, as any conversation is renamed) and Join; Message All Rooms (a message posted in each, in the moderator's
  name); who goes where, changed and applied at any time (taking someone out of a room removes them from it); and,
  while they are closed, Remove Breakout Rooms (after a confirmation). The dialog reads the rooms again every 10
  seconds while nothing in it is being edited. Join moves an open call in the main conversation to the room's call,
  or else opens the room.
- **In a breakout room** while its rooms are open, a bar above the timeline says so, with Ask for Help (Withdraw
  Request once asked; participants only) and Back to Main Room. Talk keeps every participant in the main
  conversation, so going back is always possible, whatever the mode. **In a main conversation** whose rooms are
  open, a participant's bar offers Go to Your Room, or, picking freely, Choose a Room (a menu of the rooms: choosing
  one moves the account there; with no room in the list to tell when the rooms open, the main conversation is
  fetched again with each refresh while it is open). Either button moves an open call along, or else opens the
  conversation.
- **Calls follow breakout rooms:** when the rooms open, a participant's call in the main conversation leaves and
  joins their room's call (the camera as it was), and the room opens in the window; when they close, a call in a
  room goes back to the main conversation's, also when the room's lobby coming on ended it first (within a minute,
  and while no other call has begun). With the HPB this follows Talk's `switchto` at once; without it, the next
  refresh of the list shows the change and the call follows the same way (Breakout rooms, below). A call joined
  while the rooms are open stays where it was joined, and a moderator is never moved into a room.
- **The window** opens at the size and maximised state it was closed in, and at the conversation that was open when
  the app quit (the settings' `openConversation`), once the server's list has it, at the place it was read to; one
  the list no longer has (left or deleted meanwhile) is forgotten, and a conversation opened before the list came (a
  notification's) wins. Started at login with the window hidden, it opens with the window. Signing out forgets it.

For the lab, `VOX_NUBIS_SERVER`, `VOX_NUBIS_LOGIN` and `VOX_NUBIS_APP_PASSWORD` sign in without the browser, and
`VOX_NUBIS_MICROPHONE`, `VOX_NUBIS_SPEAKER` and `VOX_NUBIS_CAMERA` replace the devices with GStreamer elements
(`audiotestsrc`, `fakesink`, `videotestsrc`). `VOX_NUBIS_VIDEO=software` leaves the GPU's video decoding and camera
conversion out, and `VOX_NUBIS_VIDEO=cpu` also GTK's YUV textures, to check the lower rungs (ARCHITECTURE.md, "Video
efficiency"); with `G_MESSAGES_DEBUG=vox-nubis` the window logs which it took, and each call's codecs and each
stream's encoder or decoder. `VOX_NUBIS_CODECS` (`vp9,vp8`, `av1`, `h264`) forces the video codecs offered for
sending, software included, and `VOX_NUBIS_FAIL_HARDWARE_ENCODER=<seconds>` makes the GPU's encoders fail that long
into a call, to check the fallback. The About window's Troubleshooting section has the video paths this machine
offers, and the latest call's codecs.

## Chat (the shared core)

What every app does with a conversation, as `vox-core` decides it. The apps' own interfaces are to come
(ROADMAP.md, M2 and M3).

### Messages shown

- Messages in id order, then the outbox's pending messages in the order they were written.
- Changes to earlier messages (edits, deletions, reactions, poll votes) are applied to the message and not shown on
  their own. A page of new messages fetched before one of the person's own changes was answered does not undo it
  (`Timeline::apply_new_keeping`): the message keeps what the answer brought. "History cleared" is shown, and
  removes every message before it.
- Pinning and unpinning a message, starting and renaming a thread are applied to the message and shown as notices.
  A renamed thread's messages all take the new title.
- A message whose conversation expires messages disappears at its expiration time, without a note.
- One's own newest message (and no older one: Talk keeps one read marker per conversation) shows as sent (one tick)
  once the server has it, and as read by everyone (two) once the
  conversation's last common read message reaches it, within about 10 s while the window shows (30 s while it is
  hidden, and at once when it shows again; ARCHITECTURE.md, "Waiting, not polling on a timer"); the second is shown only where the person shares their own
  read status (`config => chat => read-privacy` is 0). Each pending and failed message shows its state from the outbox
  ("Sending").
- A message of one to three emoji and nothing else (no reply, file or poll) shows them large, without a bubble.

### Sending

| State | Means | Leaves it when |
|---|---|---|
| Queued | Waiting its turn ("Waiting to send"), also after nothing of it reached the server (the connection was refused, the server's name did not resolve, TLS failed before the request), a text or a file alike | It is sent, by itself once the connection is back |
| Sending | The request is on its way | The server answers, or the connection fails |
| Unconfirmed | A text: the request may have reached the server (the connection lost after the request went, a server error, an answer that could not be read). A file: posted, or the connection lost while its message was posted, waiting for its message | A text: its reference id is found among the newest 100 messages (delivered) or not (queued again). A file: its message arrives, or after two minutes it is failed. Either: the person discards it |
| Failed | The server refused it (a 4xx answer), a file could not be read, a file's upload broke off three times in a row, or a file was not confirmed, with the reason shown | The person retries or discards it |

- Messages go one at a time, in the order they were written; an unconfirmed one holds back those after it.
- A text longer than the server's `chat => max-length` is not sent: it fails with that reason.
- A silent message is sent silent only where the server has `silent-send`.
- Sent messages carry a random 64-character reference id, and a text is sent again only after its id was not found
  among the newest messages, so a send that reached the server is not repeated. A file that is retried after a
  failed upload is uploaded again.
- Files go in their turn with the texts; a file's bytes are read from where the person picked it when its turn
  comes.
- **Every message goes this way, whether its conversation is open or not:** typed in a conversation (a text, a reply,
  a file, a voice message), a reply typed in a notification, and an AI agent's once the person said Send. A message
  shows at once in its conversation, kept in the outbox until the server has it, so it goes after a restart too, with
  the outbox's states above. Offline it waits ("Waiting to send"), however long, and goes once the server answers.
- **Edits, deletions and reactions** show at once on the message and go in order with the messages, beside a file's
  upload. Offline (the server out of reach) they stay shown and go once the server answers again; one still waiting
  after 10 minutes is dropped, the message shown as the server has it and the failure said. They are not kept
  across a restart. A reaction given and taken back before either went sends nothing; two edits of one message
  before the first went send the second only.
- **A failure is said once:** in its conversation where it is open (the line over the composer; an edit refused
  puts its text back into the composer), otherwise as a toast (Linux) or the line at the sidebar's top (the Mac).

### Attachments

- Only where the server allows them for the account (`config => attachments => allowed`).
- With `conversation-subfolders`: uploaded into the conversation's Draft folder under the reference id, then posted
  with Talk's attachment endpoint. Otherwise: uploaded into the attachments folder (`/Talk` unless the account chose
  another), never over an existing file (`name (1).ext`, `name (2).ext` up to 50), then shared into the
  conversation.
- A caption travels with the file where the server has `media-caption`; a reply and silence travel with it always.
- A file larger than 10 MiB goes up in 10 MiB chunks, with progress after each; on the classic path a taken name is
  tried again without uploading again.
  A failed chunked upload leaves nothing behind on the server.
- A voice message is a file posted with the voice message type; only files named `.mp3` or `.wav` are taken as voice
  messages, so the apps name their recordings `.mp3` (`vox_core::voice_recording`), whatever their platform encoded
  (Linux MP3, the Mac AAC in MPEG-4, as Talk's mobile apps do), sent as they are.
- Downloads go to the app a chunk at a time, with progress; a download that receives nothing for 60 s fails.
- Large pictures are made smaller before they are sent, unless the person turned it off (`vox_core::pictures`): a
  JPEG, PNG, WebP or BMP wider or taller than 1600 pixels, or larger than 500 KiB, is scaled to fit 1600 pixels,
  turned the way its camera meant, and sent as a JPEG (a PNG where it has transparency), its name's extension
  changed to match, without its metadata. It is sent as it was when that would not save a tenth of its size, and
  always for GIFs (they may move) and SVG. A HEIF still picture (HEIC, or AVIF; known by its `ftyp` brand, an image
  sequence aside) is always sent as a JPEG (a PNG with transparency), scaled the same way, turned as its container
  says and without its metadata, as many clients and servers cannot show HEIC; the platform decodes it
  (`pictures::Decoded`), and where it cannot, it is sent as it is. The smaller copy waits in the app's cache and is
  deleted once sent, as is a pasted or dropped picture the app wrote, once its smaller copy is made.

### Link previews

- The server resolves the link (its reference API, which reads the page's Open Graph tags); the app does not fetch
  the page, unless the person turned on Look Up Link Previews Here (off by default). Then, where the server has no
  preview, or one without a picture (or no reference API), the app fetches the page itself, at most 1 MiB of it in
  10 seconds, without the account's credentials or cookies, and reads its head by the de facto rules
  (`talk_api::pages`): the picture from `og:image:secure_url`, `og:image`, `twitter:image`, `<link rel="image_src">`,
  else the site's `apple-touch-icon` or icon; the title from `og:title`, `twitter:title`, `<title>`; the description
  from `og:description`, `twitter:description`, `<meta name="description">`; relative addresses made absolute against
  the page (or its `<base>`), and only `http` and `https` kept. Its picture is then fetched the same way. Each link
  is looked up once a session; the setting applies to conversations opened after it changes.
- The first `http` or `https` link of a person's message gets a card: the picture, the title and the site, as the
  server gives them. A message that is only that link shows the card in its place; the link stays as text while
  the server resolves it, and for good when the server has no preview. Trailing punctuation is not part of a link, nor a closing bracket the link did not open.
- Pictures on the server are fetched with the account's credentials; the credentials are never sent to another host.
  The server serves a page's picture from its own preview proxy (`core/references/preview/...`) and names it by its
  own idea of its address; a picture on that path is fetched from the address the account signed in with, as that
  address may differ (an IP address typed, a proxy's name). A picture anywhere else is not fetched.

### The read marker

History and waiting never move the read marker or mark notifications read. The app moves the marker as far as the
person has seen (`vox_core::timeline::ReadMarker`, one per conversation in the store, whichever window shows it), and
only forward, unless the person puts it back (Mark Unread from Here, below):

- Only while the window is the active one and the conversation shows. At the foot of the timeline every message is
  seen; scrolled up, the newest message whose row's foot is on screen (or whose row fills it).
- Messages that arrive while the person has scrolled up stay unread until they come into view, or the person jumps
  to the newest; the jump button counts them (messages from others, system messages aside).
- Opened with unread messages, the timeline opens with the "New Messages" line at the top of the view, the unread
  messages under it, and what is below the view is not read until it is seen. It gets there in two steps: the line
  scrolled into view (at the view's foot, where nothing unread shows), then to the top once it is laid out.
- The marker sent is the newest message seen, or, once the newest shown message is seen, the newest the server gave,
  so hidden system messages after it are read too (`store::read::Held::marker_for`), and never one behind a message
  of one's own just sent (`Timeline::read_marker`), so one's own messages never count as unread. It goes half a
  second after it settles, one request for a scroll rather than one per row; a failed one, or one seen while the
  connection was gone, is sent again once the server answers the next list. Nothing is sent from the cached messages
  alone, before the server gave the timeline anything.
- Sending a message reads the whole conversation, as the timeline jumps to its foot.
- **Mark Unread from Here,** in a message's menu, puts the marker on the message before it (the one the timeline
  holds before it, or the id below it when it is the oldest loaded: `store::read::Held::marker_before`). The "New Messages"
  line moves to the message at once, the conversation's row shows the count the server answers (with
  `federation-v1`; else the list is fetched again), without a notification, and a toast says "Marked unread", with
  Undo, which puts the marker back where the server had it. The message and those after it stay unread while they
  are on screen: scrolling, jumping to the newest and new messages seen do not read the conversation again until the
  person leaves it and comes back (another conversation opened and this one again, or, in a narrow window, back to
  the list and in again), or writes in it (`ReadMarker::hold`). The hold is the conversation's: the call's chat beside
  it does not read it either. Coming back, the timeline opens at the line as for
  any unread conversation. It is offered on others' messages only: the line goes before a message someone else
  wrote, and one's own messages are not counted unread in the timeline. If the server refuses, the line and the
  marker stay as they were, and the error is said.

Talk puts the marker on the newest shown message at or before the one given, as hidden system messages (edits,
reactions, deletions) do not count; any id up to that it takes as given, behind where the marker was too, and its
unread count is the messages after the marker (one's own included, system messages not). While the server has not
taken a marker yet, the conversation list's count for the open conversation is what the timeline still has unread
after it (messages from others), until the server's list has taken the marker or has messages the timeline has not.
A marker moved on another device, seen in any list or fetch, takes the notifications about the messages it passed
off this desktop at once (not a reaction's or a call's), and the open conversation's marker follows it.

### Pinned messages

- The banner shows the newest pinned message whose pin still holds; a pin with an end time stops showing then.
- A pin the person hid stays hidden until a newer message is pinned.
- Pinning and unpinning are offered to moderators, and to both people in a one-to-one, where the server has
  `pinned-messages`. The menu says Pin or Unpin by whether the message is pinned.
- The pins are fetched once as the conversation opens (none when the conversation names no pin), then follow the
  pin and unpin notices as they arrive, one's own coming back as the server's answer: the banner, a small pin by the
  time of each pinned message and the menu's Pin or Unpin change at once, here and for a pin made elsewhere. A toast
  says "Pinned for everyone" or "Unpinned". A list fetched from before a pin does not undo it.
- Hiding the banner takes it away at once; refused, it comes back with why.

### Forwarding

Talk has no forwarding of its own (`vox_core::forward`). Forwarding a message (Forward… in its menu, or dragging it
onto a conversation's row) shares its files into the other conversation from the account's files, each on its own,
and posts its text there, mentions by name and the files' names left out, as a Markdown quote under "Forwarded from
Name:". Forward… lists the conversations the account can write in, other than the message's own, favourites first,
then by latest activity, archived ones last; as one types, those whose name matches, ranked as Go To ranks them
(docs/palette.md, "Ranking"). It takes several conversations, as tokens in a field (docs/palette.md, rule 6): what
is typed highlights the first match, Enter adds the highlighted one and empties the field, a token's button or
Backspace in the empty field takes it back, and with nothing typed Enter is Forward. An optional note:
the note goes first as its own message, then the files and the quote, to each conversation in turn
(`forward::send_each`). Where it went is said once: one conversation by name ("Forwarded to Design"), more as a
count ("Forwarded to 2 conversations"), and each that failed with why; on Linux in one toast, on the Mac in the
conversation. A drag onto a row forwards to that conversation alone, with no note; onto another account's row it is
not taken, as Talk forwards within one server, and it is said why (a toast on Linux, in passing in the conversation
on the Mac). Forward… lists the message's account's conversations alone. A file its owner shared without
letting it be shared on (Talk gives each file's permissions; a voice message sent through Talk's attachments comes to
the others read only) is not sent: the rest goes, and it is said so ("Talk recording.mp3 was not shared: its owner
does not let it be shared."), on its own when nothing else was to go, rather than the server's refusal read as "you
cannot write in this conversation". Forward… says it as it opens, under what goes, and its Forward stays dim when
nothing else would go; a drag says it as it drops.

### Threads

- A conversation's threads are listed newest activity first; a reply moves its thread to the top and counts, in
  the Threads list too while it is open.
- A thread's messages are in the conversation's timeline too. Where the thread's first message is loaded, its
  replies fold under it into a summary, on the first message's side (under one's own at the end): the thread's title,
  the number of replies, who replied last and when, how many the person has not seen, and Reply, which sends into the
  thread. Opening the summary shows the newest 10 replies in place (fetched with the thread's history when
  they are not loaded); a longer thread offers all its replies in the thread view, 100 at a time. A reply whose first
  message is not loaded shows on its own, marked as in the thread by its title (not as a quote), and going to the
  thread from it loads the first message and opens the thread there. In a thread, no message quotes the thread's
  first message, which Talk makes every reply's parent.
- **A thread's reply is read when it is seen:** its summary on screen, or the thread view open in the window in
  front, in either window showing the conversation. Talk has one read marker per conversation, and the replies' marks
  are the app's own (`vox_core::threads::Seen`, one per conversation). Seeing a summary moves the marker no further than the thread's first message
  (`ThreadItem::reads`), so main messages under it not seen stay unread; the thread view does not move it. A main
  message read does move it past a reply folded into a summary further up and not seen, as holding it back would
  leave the main messages unread on every device: the reply's own mark holds here.
  While a thread has replies not seen and its summary is off screen, the conversation says so at its foot ("New
  reply in Release date", "New replies in 2 threads"); going there opens the newest such thread in place. The
  conversation's row counts those replies, and the toolbar's Threads button (the Mac) and the details' Threads row
  (Linux) count them, and the Threads list marks their threads. A reply passed by the marker and not seen stays new
  after the conversation closes and after a restart (kept on disk while it is unseen), until it is seen, or the
  marker moved on another device, whose read reads the threads too.
- Following a thread (Default, the conversation's level; All Messages; Mentions Only; Off) is set on the thread
  itself, from the thread view, and is the server's: it decides what notifies on every client. Talk 25 notifies a
  thread set to Off or Mentions Only anyway where the conversation's own level is Default and the server's default
  for groups is all messages (its second round of notifications skips the thread's level).
- Renaming a thread (Rename Thread…, in its row's menu and its page's header menu) is offered to its first
  message's author and to owners and moderators (not guest moderators), where they may write, and not in a
  conversation bridged to Matrix. The new title must differ, be non-empty and fit 255 characters; the server cuts one
  longer than 203 to 200 and an ellipsis. The list and the page show the new title at once (below); everyone
  else's clients follow its `thread_renamed`, as Vox Nubis follows theirs.
- A new title and a new level show at once in the list and the thread view, and stay as the server answers; one the
  server refuses goes back to the server's, and the app says why. Without the server, a level waits for it (up to 10
  minutes, for the run) and a rename fails at once. The Threads list opens as last fetched, from the cache, while the
  server is asked or cannot be reached; a thread's view shows the messages the conversation holds of it until its
  own pages come.

### Private replies

Reply Privately (capability `private-reply`) answers another user's message in a group or public conversation in
the one-to-one with its author, as Talk's own clients do. It is offered on a message a user wrote (not a guest, a bot
or a federated user), not one's own, not in a one-to-one, not from a guest's account, not in a classified
conversation, and not on a server without `private-reply`; where the person may not write in the group, it is still
offered, as the reply is written in the one-to-one. It opens the one-to-one, or makes it (the server answers the one
there is), and starts a reply there, its bar saying "Replying privately to Ben: ...". The reply is sent with
`replyTo` and `replyToToken`, with the text or with the first file sent; the server keeps a hidden copy of the
message in the one-to-one as the reply's parent, so both people see the quote, named "Ben in Budget team". A refusal
(the author gone from the group, say) is said in words. A draft and a pending message taken back keep the reply
private. Send Later schedules the text without the quote, as a scheduled message cannot carry one from another
conversation.

### Polls

- Results show once the poll is closed, or in a public poll once the person has voted; never before.
- An option's share is of the people who voted, so where several choices are allowed the shares add up to more
  than the whole.
- A choice is checked before it is sent: something picked, nothing twice, nothing that is not an option, no more
  than the poll allows, and only while it is open. Closing is offered to the poll's author and moderators.

### What may be done

One answer per conversation and per message to "what may I do here" (`vox_core::allowed`), read from the
conversation as the server last gave it (`permissions`, `readOnly`, the lobby, the account's role), the server's
capabilities, and the message (its kind, its author, its age). Both apps offer what it says and nothing more: what
the person can never do there is not shown; what is only for now is shown disabled with why (DESIGN.md, "What cannot
be done").

| Where | Writing (the composer, Reply, files, polls) | Reacting | The call | Moderating, pinning |
|---|---|---|---|---|
| A member with the default permissions | Yes | Yes | Yes | No |
| A read-only conversation (Talk updates, a former one-to-one) | Hidden: "This conversation is read-only." | Hidden | Hidden | Moderators still pin |
| The chat permission taken (custom permissions) | Hidden: "You cannot write in this conversation." | Where the react permission stays (`react-permission`), else hidden | As its own permissions say | No |
| Waiting in the lobby (not a moderator, no Skip the Lobby) | Disabled: "You are waiting in the lobby until a moderator opens the conversation." | Hidden | Disabled, with the same words | No |
| May join a call but not start one, no call on | Yes | Yes | Disabled: "You can join a call here once someone starts one." | No |
| No join permission, a note to self | Yes | Yes | Hidden | As the role says |
| A moderator or owner | Yes | Yes | Yes | Yes; in a one-to-one both people pin, nobody moderates |

Per message, beyond what the conversation allows:

- **React:** not to a system or deleted message (Talk answers 400).
- **Reply:** where the server says the message is replyable.
- **Reply Privately:** another user's replyable message in a group or public conversation ("Private replies").
- **Rename a thread:** its first message's author, or an owner or moderator, where they may write ("Threads").
- **Edit:** one's own message, not a file's or a poll's, within a day of sending (`edit-messages`); a note to self
  without a limit (`edit-messages-note-to-self`).
- **Delete:** one's own, or anyone's for a moderator outside a one-to-one; within six hours unless the server has
  `delete-messages-unlimited`. Not in a read-only conversation, even for moderators (Talk answers 403).
- **Pin:** moderators, and both people in a one-to-one (`pinned-messages`), also in a read-only conversation.
- **Remind Me, Forward:** any message that is not a system or deleted message; Copy and Open in Browser always.

What the person may do changes while a conversation is open (a moderator changes their permissions, makes it
read-only, turns the lobby on): the composer, the menus, the hover toolbar, the reaction chips and the call buttons
follow the conversation's update as it comes. A refusal that still happens (403, or 412 for the lobby) fetches the
conversation at once, and the view follows it.

### Errors in words

Every failure the person sees says what failed and what to do, in their language, from one place in the core
(`vox_core::failure`): what the person tried and the server's answer make a sentence. The technical reason goes to the
log only, with any address in it cut to its host (a request's URL carries the conversation's token); a sentence never
holds a status code, a URL, a library's words or an "Error:".

| The answer | The words |
|---|---|
| 403 | What the person cannot do: "You cannot react in this conversation.", "You cannot write in this conversation.", "Only moderators can pin messages here.", "Only moderators can change this." |
| 404 | What is gone: "This message was deleted.", "This conversation is gone.", "The file is no longer on the server." |
| 412 | "You are waiting in the lobby until a moderator opens the conversation." |
| 413, 507 | "The file is too large for the server.", "Your storage on the server is full." |
| 400 | Talk's own words where they are a person's (a password policy), else "… the server did not accept it."; an edit after a day: "Talk lets a message be edited for a day only."; a deletion after six hours: "The message is too old to delete." |
| 409 | "…: it changed on the server meanwhile. Try again in a moment." |
| 429 | "…: the server has had too many requests. Try again in a minute." |
| 503, other 5xx | "…: the server is in maintenance. Try again later.", "…: the server had a problem. Try again later." |
| The network, a timeout | "Cannot change the reaction: the server cannot be reached. Try again when the connection is back."; a message: "The message was not sent yet: the server cannot be reached. It will be sent when the connection is back." |
| 401 | "The account needs to sign in again." (and the app signs out, as before) |

- "…" is what failed: "Cannot change the reaction", "Cannot set the reminder", "The edit was not saved".
- A file or a person is named where the action is on one (`failure::say_on`): "Cannot open “a.pdf”: the server
  cannot be reached. Try again when the connection is back.", "Cannot save “a.pdf”: that folder cannot be written to.
  Choose another folder.", "Cannot open “a.xyz”: no app on this computer opens it.", "Cannot add Anna: they are
  banned from this conversation." (Talk's reasons for not adding someone, each in words).
- The player's title says what failed ("Cannot Play"); its text says why alone (`failure::plainly`): "The server
  cannot be reached. Try again when the connection is back.", "This file cannot be played here. Open it in another
  app." The media framework's words go to the log.
- A certificate the system does not trust says why in words from the core (`failure::distrust`): "it has expired",
  "it is not made for cloud.example.org".
- A failure of the connection is told once, not again at each retry, and is taken back when the server answers again
  (the Mac's problem bar goes; Linux's toast goes if it still shows).
- A conversation opened without the server (its cached messages showing) asks for its messages again every ten
  seconds until they come.

### Participants

- In order: people before groups and teams; those in the call; owners and moderators, then members, then guests;
  then online, away, busy, do not disturb, offline; then by name, ignoring case.
- Only moderators are offered actions, never on themselves: promote members and guests, demote moderators, remove
  anyone but an owner, set a member's or guest's permissions, ban a member or guest (where the server has `ban-v1`),
  send an email guest's invitation again. Groups and teams can only be removed. A person's permissions are set
  whole (each permission shown, the rest kept as they were), or reset to the conversation's defaults.
- Moderators add people through the people search (as New Conversation finds them; those already in are not
  offered), each added as it is picked, and see who is banned, with Unban.
- The summary counts people only, not groups or teams: "3 people · 2 online" (`participants::summary`), online being
  a status of Online, or being in the conversation's call (Talk sets those in a call to Busy). An open group
  conversation's participants are fetched once something shows them (Linux's header as the conversation opens, the
  details' People), again when a system message says someone was added, removed, promoted or demoted (from any
  device), after a change made here, and when what is known is over five minutes old as they are asked for again
  (Linux: with each list while the window is in use). Every view of the conversation shows the same answer, the one
  last asked for.

### Choosing people

- What can be found: users; groups and email addresses (where the server has `invite-groups-and-mails`); teams
  (`circles-support`); users of other servers by cloud id (`federation-v1`, with federation and its outgoing
  invitations turned on); and phone numbers, where this account may dial out (`sip-support-dialout`, with SIP and
  dial-out turned on and the account allowed SIP): a search that reads as a phone number (at least three digits, and
  else spaces, dashes, dots, brackets and a leading `+`) is offered as one after the server's answer, and Talk puts it
  in its standard form.
- A search is sent as typed; an answer to a search replaced since is dropped, never shown.
- The answers are ranked by name as Go To ranks names (the whole name, its start or initials, a word's start, then
  the rest in the server's order), a phone number typed last.
- The answers are shown once each (by kind and id: a user and a group of the same id are both shown), without the
  account itself, those already in the conversation, or what is already chosen; taking a choice back offers it again.
- Exactly one user chosen is a one-to-one; anything else (a user of another server or a phone number alone
  included) is a group conversation. Its name, unless one is given, is
  the chosen names joined by commas, at most 255 characters, cut where a name ends.
- Joining an open conversation makes the account a participant for good.

### Updates

- Where the server has Client Push (Nextcloud's `notify_push` app, named in its capabilities), the app keeps a
  connection to its push server while signed in. A notification created, processed or dismissed fetches the
  notifications, and each conversation a notification came or went about is fetched alone (a mention, a message in a
  one-to-one, an invitation, a call, a read on another device), or the list where more than four did; a new activity
  fetches the conversation list. An alert about a conversation the list does not have yet waits for it, a second at
  most, so it is titled with the conversation's name. Without Client Push, or
  while its connection is down, the notifications are fetched every 30 seconds; with it, every 15 minutes, as push
  is best effort.
- The conversation list is fetched every 30 seconds either way, as a message in a group without a mention notifies
  nobody.
- Connecting to the push server, and losing the connection, fetch both at once. A connection that fails is tried
  again after a second, doubling to five minutes at most, and at once when the network comes back.
- The app authenticates to the push server with a single-use token it gets from the server. Only where the server
  offers no token does it send the app password, and then only to a push server on the server's own host; a push
  server elsewhere without a token is not used, and the app polls. When the credentials are refused, the app stops
  connecting. A push server the server names on a loopback address (`127.0.0.1`, `localhost`) is not used unless the
  server is on one too, and the app says so once in its log.
- While the network is down, both are fetched every 5 minutes at most, and the open conversation asks for new
  messages every 30 seconds at most. When it comes back, requests go out on new connections, and the open
  conversation asks at once.
- Right after a launch or a sign-in, what is asked before the account has connected (a conversation opened from a
  notification or a desktop search that started the app, a conversation's details) waits until it has, with its
  conversation list, for 30 seconds at most, rather than failing as if the server could not be reached. Where
  connecting fails, or the app is waiting to try again, it fails at once, with the banner's reason. A sign-in the
  server ended takes the conversation list with it, as Sign Out does.

### What it keeps

Each account's state is kept on this computer in two database files (SQLite), private to the person (0600, in
folders only they can open; on the Mac, in the app's container):

- **What must survive,** in the data folder (`$XDG_DATA_HOME/vox-nubis/<account>/state.sqlite3` on Linux): unsent
  messages and their states, written before anything is sent; drafts with the message they reply to; Grid or
  Speaker View per conversation; the Manual order; the messages scheduled from this computer, until Talk posts them;
  which replies in each conversation's threads were seen, while one is not.
- **What may go,** in the cache folder (`$XDG_CACHE_HOME/vox-nubis/<account>/cache.sqlite3`): the conversation list
  as the server last gave it (each conversation with its last message, as the list shows it; a sensitive one's only
  where the server sends it), each conversation's cached runs of messages and where it was left, its participants as
  last fetched (names, user ids, roles) and its threads (titles, counts, first and last messages), and the index Go
  To's message mode searches without the server; beside it, the account's own picture (`<account>/own-picture`), for
  the sidebar's foot at a start. A sensitive conversation's messages are not in the index. A
  conversation not opened for 90 days loses its cached messages at the next start; the list keeps it. The system
  may empty the cache folder (the Mac's Caches): the next start is like a first sign-in's, with nothing typed lost.
- **At a start** the list shows from the cache at once, the banner saying when the server cannot be reached, and
  the first list from the server replaces it; drafts, the outbox and the messages scheduled here are as they were.
  The list is kept at most once a second while it changes.
- **Sign Out** deletes both files.
- **From 2.0.** The first start of 2.1 moves 2.0's files (drafts, the outbox, call layouts, places, cached runs; on
  Linux the Manual order in `settings.json`, on the Mac in its defaults) into the database, reads them back, and
  only then renames each to `<name>.migrated`, so 2.0 finds none of them and sends nothing twice. Anything failing
  leaves the files, and the database, as they were, logs it and runs on them, saying nothing else; the next start
  tries again. The
  renamed files are kept through 3.x (WORKFLOWS.md, to rename them back for 2.0).

### A new version installed

An update replaces the app's files while it runs, and computers are seldom restarted now, so the running app restarts
as the new version on its own (`vox_core::update_restart`; ARCHITECTURE.md, "Restarting for an update"):
- At once where no call is going (the sheet before joining, joining or in it, on any account, or a call on hold);
  during a call, as the last call ends, however it ends: Hold & Answer, Resume and End & Answer swap calls, which
  is no call's end. A call is never cut by an update.
- Back as it was: with its window where its window was shown, the open conversation opened again as at any start; in
  the background, as a login starts it, where its window was hidden.
- Not running, it is not started.
- **Linux, from Homebrew:** the cask's postflight runs the new `vox-nubis --restart-for-update`, which asks a running
  Vox Nubis over D-Bus and says in Homebrew's output what it did: "Vox Nubis is restarting as the new version.", or
  "Vox Nubis restarts as the new version once the call ends.". A running version from before 2.0.0's builds, which
  cannot be asked, is quit and started again ("Vox Nubis was restarted as the new version."), in the background where
  it was started hidden (at login, `--background`, or by the desktop's search, `--search-provider`), else with its
  window, and with its window where how it was started cannot be read.
- **Linux, in a Flatpak:** Flatpak restarts nothing, so the app asks the Flatpak portal to tell it of updates. Once a
  newer version is installed (by the software centre, `flatpak update`, or the next release's bundle installed over
  it), the portal says so at its next look, within half an hour (it does not look on a metered network), and the app
  restarts as the new version by the same rules, through the portal. An update the portal finds but nobody installed
  is left to the software centre.
- **The Mac, from Sparkle:** an update downloaded on its own (Sparkle's "Automatically download and install updates")
  installs and relaunches as soon as it is ready, by the same rules, rather than at the next quit. An update the
  person installs from Sparkle's window relaunches at once, as Sparkle does. **From Homebrew** (`brew upgrade
  --greedy`, as Sparkle updates it): Homebrew quits a running Vox Nubis and opens it again, in the background where it
  ran with no window.

### Breakout rooms

- Only users who are not moderators are placed in a room; moderators are in every room, and guests, groups and teams
  stay in the main conversation. The moderator's draft offers no one else.
- A draft is one to 20 rooms; fewer rooms drop the assignments to those that go. Rooms are counted in the order they
  were made. Manual mode sends the draft's assignments when the rooms are made; Automatic and Free send none.
- Applying a draft to rooms that exist moves only those whose room changed, and takes out of a room (removes from
  it) those the draft puts in none; everyone else stays where they are.
- Whether a main conversation's rooms are open is read from the newest of its rooms in the list (a room's lobby is on
  exactly while they are closed), and from the main conversation's own status only where the list has none of its
  rooms. An incremental list brings the rooms when they open or close, but not the main conversation.
- A call moves only on a change seen in the list: the rooms opening (a participant's call in the main conversation
  goes to the one room they are in, if they are in exactly one) or closing (a call in one of the rooms goes back).
  The first list after start only sets what is known.

### More than one account

Several accounts signed in at once, their conversations in one list (ROADMAP.md, "More than one account", the design;
`docs/store.md`, 9, the store). The first account is the one signed in first; the others are added beside it.
- **Adding:** Add Account… (Linux: the account menu at the sidebar's foot and Preferences, Account; the Mac: Settings,
  Accounts, +, a sheet) signs in with Login Flow v2 as the first sign-in does, the main window staying as it is. Each account's
  app password is kept on its own, found by its key (SECURITY.md). Signing in again to an account already there
  keeps one.
- **Removing:** from the account's settings, after a confirmation every time (it cannot be undone, and it is rare):
  its app password is revoked on the server and deleted here, its files (its database, drafts, unsent messages) are
  deleted, and its conversations leave the list. The other accounts stay. Removing the last account is signing out.
  An account the server signs out (its app password revoked elsewhere, found while running or by the server's first
  answer at a start, which is not tried again into Nextcloud's brute-force throttle; while running, the requests
  already on their way are refused too, two or three, and an open conversation's signaling sends nothing more, not
  even its leave), or whose app password is not
  kept, leaves the list with a note to sign in to it again (Linux: a toast with Sign In, Sign In to Work Again…
  under it in the account menu, and "Needs signing in again" with Sign In… on its row in Preferences, Account; the Mac: Settings, Accounts, with Sign In…, its header saying "Needs signing in
  again"), and the line at the sidebar's foot names it ("Online · Work needs signing in again"); the others go on, even where it is the first: while another account is signed in, the main window stays,
  on Linux the next account takes the first's place at the sidebar's foot for this run (the order kept is not
  changed), and the Mac's Spotlight items and share inbox of the other accounts stay. Only the last account signed
  out shows the sign-in page.
- **Labels** (`vox_core::accounts`): nothing while there is one account. With two or more, each has a short label,
  shown before a row's time ("Work · 12:57"), in the conversation's header line, the composer's placeholder ("Message
  Design review as Work"), notifications (after their title on Linux, "Design review · Work", which has no subtitle;
  after the sender's or group's name on the Mac, whose communication notifications show no subtitle), Go To's rows and
  the desktop's search (Linux), the call window's title and the Mac's incoming call panel ("Work · Vox Nubis ·
  Call"), and said by screen
  readers ("Work, 12:57"). The first text is the server's own name from its theming, shortened to 12 characters at a
  word; where that is Nextcloud's default or another server has it, the server's host without its generic parts
  (`cloud.acme.example` is "Acme"; a host too long for a label, beside another starting alike, from where they
  differ: `ind-vox-nc-release-1` beside `ind-vox-nc-1` is "release-1"; an IP address whole, `192.168.1.10`); where
  that still says the same as another server's, the host's name in full (`cloud.acme.com` beside `files.acme.org`),
  then with its port (`127.0.0.1:8280` beside `127.0.0.1:8380`); where two accounts share one server, the user's first
  name. The person may change
  it or leave it empty (the account they use most, unmarked). A colour is optional: turned on, the first colour no
  other account has is offered, and the label becomes a small tinted pill. Kept in `settings.json` by the account's
  key (`accounts`), with the server's name as last seen.
- **The list** holds every account's conversations in one order (docs/store.md, D18); the filter's Accounts section
  (All Accounts, or one) narrows it, and the unread count in the top bar (the Mac: on the Dock) follows what is shown;
  notifications come from every account, as the filter is a view of the list. The share extension (the Mac) lists
  every signed-in account's conversations. The choice is kept (`accountFilter`).
  Manual order is each account's own: a conversation dragged among another account's stays where it was, and it is
  said why (a toast on Linux, a note at the list's top on the Mac); next to its own account's rows, at their end too
  on the Mac, it moves.
- **A Focus filter (the Mac):** in System Settings, Focus, a Focus's Focus Filters offer Vox Nubis Accounts, with the
  accounts to show (each by its label and server; none chosen, every account). While that Focus is on, the list shows
  those accounts' conversations, the Dock's count is theirs, and only they post banners, ring and post missed calls;
  the others stay connected, and what came meanwhile shows when the Focus ends. A filter chosen by hand on an account
  the Focus keeps stays; on one it hides, the Focus's accounts show, and the choice made by hand comes back when the
  Focus ends. A conversation open as a Focus starts stays open, though its row leaves the list (D60 in
  docs/store.md). The list is titled with the Focus's accounts ("Work and School") with Show All, which shows every
  account until the Focus changes. New Conversation starts as an account the Focus keeps. Linux has no Focus.
- **Starting something:** New Conversation starts as the filter's account where one is chosen, else the account last
  started from or opened (`lastAccount`), else the first (each among those a Focus filter keeps); with more than one account the dialog has an "As: Work"
  choice. A conversation found in Go To opens on its own account, and writing to someone found there starts on the
  account they were found on.
- **Each account's settings:** its label and colour, a lasting status (Same as Other Accounts, Away, Busy, Do Not
  Disturb, Invisible: a status set for all leaves an account with its own alone, D16), and Remove Account…. The status
  the account menu sets goes to every account (docs/store.md, 9).
- **One status for all:** the status set in Vox Nubis (the account menu, the Mac's app menu and Settings, Go To's
  commands, an agent's `set_status`) goes to every account but those keeping a status of their own and those whose
  server has statuses off; a status set elsewhere (Talk's web client, a phone) is not fought, and the next one set
  here goes to all again. Where it fails on some accounts and not others, the failure names them ("On Work: Cannot
  set your status: …"); where it fails on all, it is said as with one account. The account menu at the sidebar's foot speaks for the status for all: its dot and its mark
  are the first account's that takes part, and the line beneath the name adds each account whose status differs, by
  its label ("Online · Work: Away"), and each that needs signing in again, which takes no part. The picture and the name are the first account's. The status message stays on
  the account it is set on.
- **In a Call on Every Account** (Preferences, Account, Status on Linux; Settings, Accounts on the Mac; on by
  default, `inCallForAll`): while this client is in a call on one account, every other account that takes part in the
  status for all and shows online or away shows "In a call" too, as Talk shows the call's own account (busy, with
  Talk's message "In a call"), so work contacts read "busy" during a private call and nothing more. After the call,
  and on quitting during one, each gets its earlier status and message back (a quit or an update's restart just
  after the last call waits for that, a few seconds at most), but only if it still shows "In a call":
  a status changed meanwhile, here or elsewhere, stays. Busy, Do Not Disturb and Invisible are left as they are. A
  status the person chose comes back as chosen; one Nextcloud set from activity (away while idle) comes back as
  online, which the next heartbeat moves as before, since a status set through Nextcloud's status API is a chosen
  one, and a chosen away is kept against activity all day.
- **Settings unified** (`vox_core::unified`): the app's own settings are one file already; Talk's settings kept on
  each server (Share Read Status, Share When You Are Typing, Unarchive on New Messages) show one value for all, the
  app's: the one last set in Vox Nubis (`settings.json`, `talk`), else the first account's. Changed in Preferences or
  Settings, it goes to every account whose server has it, and becomes the app's value; a failure on some accounts
  names them, as the status's does. A row shows where any
  account's server has the setting; where an account's own value was changed elsewhere, the row says so beneath
  ("Differs on Work"), and it is not changed back until the next change made here. Preferences and Settings fetch each
  account's capabilities again as they open, as a value changed elsewhere is not in those fetched before; the pages
  showing these settings follow once they are in. An account added takes the app's
  values its server has, where its own differ, as part of adding it, and a notice lists what changed ("Work now has
  your settings: Share Read Status: Off"; a toast on Linux, a note at the sidebar's top on the Mac) with Undo, which
  gives the account its own values back. The attachments folder (a path on one server) and what a server lacks stay
  per account. Notification levels and bells stay per conversation.
- **Go To and the system's search with every account:** Go To's places are every account's on both apps, each with
  its label, and Spotlight on the Mac holds every account's conversations (each account's in its own domain). Go To's
  message mode searches every account (the loaded messages, each account's offline index, and each account's server,
  a page each, the next page of each that has more), and the people the server finds are every account's server's,
  each with its label; a message or person found opens or is written to on its own account (the Mac's first message
  to someone says it: "Message Ann as Work"), Reply Privately to a message found goes from its account, and
  Conversations with someone lists those of the account they were found on.
  Members seen in a conversation are kept per account and conversation, so two accounts with one token keep theirs
  apart.
- **Two of one's accounts in one conversation** (federation, `store::pairs`): a conversation one account takes part
  in from another server, where another of one's accounts takes part too (one of them its host, or both invited from
  a third server), is one row, shown as one account's copy: the one chosen in the conversation's menu (Read and Write
  As, beneath the account names), else its host's, else the first account's; a filter or a Focus that leaves that
  account out shows the copy of the account it keeps. The row, its unread count, its header, its composer ("Message
  Federated review as Work") and what is sent are that account's; Go To, the desktop's search and Spotlight list it
  once. The other copy is kept quietly: no row, no count, no ring. A message alerts once, whichever account's server
  tells it first (each tells its own: the host its user's notification level, an invited server the mentions of its
  own user), and its notification opens the copy shown and carries that copy's account's label. Reading one copy reads the others as far, where their server
  keeps a read marker (Talk with `chat-read-marker`); Mark as Read on the row of an invited server's copy, whose list
  names no id for its last message, reads it to its newest. It is sensitive where either copy is (marked on either
  account, here or elsewhere): its row, its notifications, the search and AI agents treat it so whichever copy shows,
  and marking it sensitive, or not, marks every copy on its own server. AI agents are given the copy shown alone: a
  quiet copy is not listed, read, found or written to. Messages from one's other account are one's own, on the trailing
  side, with that account's label (before the time on Linux, over the bubble on the Mac) and no read mark; the mention
  list does not offer one's other account, as it does not offer oneself. Kept in
  `settings.json` (`pairs`), by the conversation's host and its token there.
- **What stays one account's** for now (ROADMAP.md, "Left open by the accounts UI round"): the account menu's
  picture.

### Notifications

- Nothing alerts for what was there when the app started; those show in the list.
- An important conversation's alerts are urgent, which GNOME shows on Do not disturb too. A sensitive one's carry
  no message text: the server leaves its last message out of the account's conversation list.
- A new notification alerts once, when the server says it should, and not when it is about the conversation the
  person is looking at, nor the one shown beside a call. Two notifications about the same message alert once; each
  reaction alerts, two people reacting to one message too.
- Only Talk's notifications alert, and a call's does not: it rings instead, checked first ("The window (Linux)",
  "Sounds"), and its going stops the ring.
  Nextcloud's other apps' notifications are left to the desktop's Nextcloud client.
- A message's alert reads as the list does: the conversation's name, then the text, "Bob: ..." in a group; in a
  sensitive conversation, the server's subject in place of the text. A reaction to one of the account's messages
  reads as a reaction, under the conversation's name: "Ben reacted with 👍 to “See you at 5”" in a group ("to your
  message" in a sensitive conversation); in a one-to-one conversation, whose name is Ben's, and where the platform
  names the sender itself (the Mac), "Reacted with 👍 to “See you at 5”". Talk's notification of a reaction carries
  the account's own text as its message, never shown as if the reactor wrote it. Anything else (an invitation, a
  reminder) is the server's subject over its message.
- A notification read or dismissed elsewhere is withdrawn from the desktop, at the next fetch of the list (with
  Client Push, within seconds, as Talk announces it). A conversation read or written in on another device can drop
  its notifications from the server without an announcement (read up to a message before the newest): once the
  conversation list shows its read marker moved further (with Client Push, within seconds), the notifications are
  fetched at once and those at or before the marker withdrawn. A reaction's stays until the conversation is opened
  or read to its newest message, as Talk keeps it.
- Opening a conversation takes its alerts off the desktop. Reading it dismisses its notifications about what was
  read on the server, on every device.
- A server without Nextcloud's notifications app alerts nothing.
- While a conversation is open, its session tells the server whether the person is looking (`session-state`), as
  Talk web counts a browser tab: active while it shows in a window with the focus; inactive at once while the window
  is minimised, hidden, closed into the background (on the Mac also on another Space or covered), and a minute after
  the window lost the focus while it shows. Talk does not notify an account of messages in a conversation it is looking at, on any device.

### Sounds

- New messages play a sound, and an incoming call rings, each always, never, or unless the account's status is do not
  disturb (the default for both), as the person chose (`vox_core::sounds`). The status is the server's, fetched with
  each refresh of the conversation list, so one set elsewhere counts. Sounds come from the desktop's sound theme by
  their freedesktop.org names (`message-new-instant`, `phone-incoming-call`); with none found, nothing plays. The
  Flatpak brings freedesktop.org's own theme, as the sandbox sees none of the host's.
- **The ringtone** (`vox_core::ringtones`) is chosen in Preferences (Linux) or Settings (the Mac), each platform's own
  setting (`ringtone`), as the systems' tones differ:
  - **Linux:** From the Sound Theme (the default, the theme's `phone-incoming-call`), or one of Vox Nubis's own tones.
  - **The Mac:** the system's ringtones, found when Settings opens in macOS's tone library
    (`/System/Library/PrivateFrameworks/ToneLibrary.framework/.../Ringtones/*.m4r`), named by their files without
    `-EncoreInfinitum` (of two files with one name, the one without it), and played where macOS keeps them, never
    copied or bundled. A Mac without that folder lists none. Opening, FaceTime's default, is the default where it is
    there (marked "(Default)"), else the first own tone. Then Vox Nubis's own tones.
  - **Vox Nubis's own tones,** the same on both: Driftwood, Lantern, Meadow and Landline, made for the app
    (`shared/assets/ringtones/`, MIT), named in the person's language, by identifiers shared between the platforms.
  - **A sound file of one's own:** Choose a Sound… (GNOME's file chooser, the portal's in a Flatpak; the Mac's open
    panel: M4A, M4R, MP3, WAV, AIFF, CAF), checked to play sound (GStreamer; AVFoundation) for at most 30 seconds.
    A longer file, or one with no sound, is refused in a dialog that says why ("“Song.mp3” plays for 201 seconds. A
    ringtone can be at most 30 seconds long."). It is copied into the app's data folder (`ringtone/`, kept through
    signing out), so it survives the original moving, chosen, and listed by its name; one at a time, replaced by the
    next, and removed with the trash button (Linux) or Remove (the Mac), which brings a choice of it back to the
    default.
  - A Play button beside the choice plays it once; it becomes Stop while it plays.
  - **Never silent by accident:** a chosen tone that is gone, or will not play, rings with the sound theme's on
    Linux and the first own tone on the Mac, and the log says so. The ring loops (each own tone has its own pause)
    while the call rings, on the chosen speakers on the Mac, as the Ring setting and the status allow.
- One sound for however many conversations alert at once.
- A conversation marked important sounds through do not disturb too, unless sounds are off (Never); so does its
  call's ring, through do not disturb and a Focus on the Mac, unless the ring is off (Never), as Talk makes an
  important conversation's call notification a priority one.
- Calls ring by the conversation's Calls switch alone, whatever its messages' level, Off included, as Talk's call
  notifications do.
- A call rings while its notification shows, until the person joins it here, dismisses it, or it ends; at most 45
  seconds. With its sound off it rings silently, ending the same way (its dialog goes with it). Where the server has `call-notification-state-api`, the app asks whether it should still
  ring every 2 seconds, as Talk's own clients do, and at once when the conversation's chat says someone joined or left
  the call or that it ended (Talk writes that there at once), and when its call notification goes from the server, so
  a ring stops within about a second: answered on another device, it stops and its notification goes (a stop Talk gives because a
  run killed in an earlier call left its session there, while the chat shows the account neither joined nor left
  this call, does not count: the call rings on); ended before anyone answered, it stops and the notification becomes a
  missed call, "Missed call from Bob" (in a group "Missed call in Design review") with when it rang, "At 14:05" (in a
  group "Bob started it at 14:05"), in the desktop's clock format. A call the list shows ended while it rang is a
  missed call too. A call that rings out (45 s, nobody answered) while it goes on is a missed call as well: the
  ringing notification is withdrawn and the same missed call is posted, not urgent, with Join, which joins as Answer
  does. When that call ends, the missed call is replaced by the same one without Join, quietly (low priority: no
  banner again). Not on KDE Plasma, which shows a replaced notification again at normal urgency and drops a low one
  from its history: there the missed call stays as it was. Join on a call that has ended (on Plasma, or from a
  notification left over from before) opens the conversation, says "The call has ended", and starts no call. Joining the call here, or opening the missed call from its notification, takes
  it away, and the call's end does not bring it back. Missed calls are posted with the window focused too.

### Running in the background

- On by default (Run in Background, settings key `keepRunning`). Closing the window hides it; the app stays signed
  in, and messages notify and calls ring as with the window open. The first time, a notification says "Vox Nubis is
  still running", with how to quit and a Quit button; it is not shown again. Opening the app (the app grid, the dash,
  running it again, a notification, the top bar icon) shows the window, with the conversation that was open; that
  conversation's view is closed while the window is.
- Quit ends it: Ctrl+Q, Quit in the account menu, Quit Vox Nubis in the top bar icon's menu, or the first-close
  notification's Quit. Turned off, closing the window quits. Stopped by the system (SIGTERM, at the session's end),
  from a terminal (SIGINT) or by a closed terminal (SIGHUP), the app quits as Quit does. Quitting hangs up a call and
  leaves the open conversation, rather than the others seeing this client in both until its sessions expire.
- An incoming call while the window is closed is an urgent notification (shown on Do Not Disturb too) with Decline,
  Answer with Video and Answer, and rings as the person's sound setting and status allow ("Sounds"); either answer
  joins (with the camera on, or off) and opens the call's window without the main one, Decline stops the ring. A call that ends while it rings is a missed call, as with the
  window open.
- **The top bar icon** (where the desktop has a tray; on GNOME, with the AppIndicator extension), shown by default:
  the app's symbolic cloud, or the blue one (Colour), with a badge for a call ringing, a call this client is in, or
  unread messages that alert, the first of those that holds, following the conversation list as it changes (a
  conversation read in the window takes the unread badge away at once). What counts is the Mac's (the store's
  summary, `vox_core::store::summary`): conversations with unread messages that alert, archived ones too, a breakout
  room's in its main conversation (the room and its main conversation count once). Its menu: the ringing call with Answer and
  Decline, the call this client is in with Mute (Unmute while muted), Show Call and Leave Call, Open Vox Nubis (Sign In… while signed out), New
  Messages in N Conversations while there are some (opening the newest; a breakout room's main conversation, whose
  bar leads to the room), the account's status (Online, Away, Busy, Do Not Disturb, Invisible), Preferences… and Quit
  Vox Nubis; its tooltip says the same New Messages line; a double click opens the window. The window an item
  shows comes to the front with the focus where the tray sends an activation token with the click (GNOME's
  AppIndicator extension does).
- **The launcher icon's count:** the same number of conversations, on the app's icon where the dock or task manager
  shows Unity's launcher counts (Ubuntu's dock, Dash to Dock, KDE Plasma's task manager; GNOME's own dash shows
  none), and none while all is read. Preferences, Appearance, Top Bar Icon: Show in Top Bar (`trayShow`, on) and Colour (`trayColour`, off);
  on KDE Plasma, System Tray Icon: Show in System Tray, and Colour, and the first close's notification says to quit
  from the system tray icon.
- In a Flatpak, running with no window open needs the Background portal's leave, asked when the app starts and when
  the window is closed, before it hides: GNOME gives it without asking (Settings, Apps, Run in Background takes it
  away), and lists the app among the background apps in its quick settings ("Waiting for messages and calls").
  Refused, Run in Background and Start at Login turn off, the window stays, and a toast says closing it quits.
- **On the Mac** (docs/mac-design.md, "Running in the background") closing the last window never quits, with no
  setting and no first-close notification, and ⌘Q quits. The Dock icon's badge counts the conversations whose unread
  messages alert. The menu bar item is on by default, as Linux's top bar icon (Settings, Appearance: Show in Menu Bar, `trayShow`
  with `trayShowChosen` once the person changes it, and Show in
  Color, `trayColour`): the same cloud and unread dot, and a menu with Open Vox Nubis, New Messages in N Conversations
  (opening the newest), the statuses, Set Status Message…, Settings… and Quit Vox Nubis. Stay in the Dock without a
  Window (`stayInDock`, on) off takes the app out of the Dock while no window is open and the menu bar item shows.
  Open at Login (`startAtLogin`) starts it with no window. The main window's conversation is kept across launches.

### Starting at login

- Off by default. Turned on (Preferences), the app starts at login with its window hidden, for notifications and
  calls; it needs Run in Background, which turns on with it, and turning that off turns this off too. Opening the app
  shows the window of the instance already running.
- Outside a sandbox it is an XDG autostart entry, `~/.config/autostart/dev.hviid.VoxNubis.desktop`, running the
  program with `--background`, written again at each start so it follows a program that moved, and removed when
  turned off. The program it runs is the one that outlives an upgrade: Homebrew's `bin/vox-nubis` in its prefix for
  a Homebrew install, the launcher in `bin` for the release tarball, else the program itself. In a Flatpak the Background portal keeps it (an entry running `flatpak run --command=vox-nubis
  dev.hviid.VoxNubis --background`, removed when turned off); a refusal turns the setting back off and says so.

### The desktop's search (Linux)

- GNOME Shell's search and KDE Plasma's KRunner ask the app for conversations and people (DESIGN.md, "The desktop's
  search"); they are answered from what the app holds, never by asking the server.
- Not running, the app is started for the search by the session bus, as `vox-nubis --search-provider`: signed in,
  its window hidden, as at login. With Run in Background off it quits once three minutes pass without a search while
  none of its windows shows; with it on, it runs on as if its window had been closed.
- Signed out, the search finds nothing.

### The Mac's own integration

- **Files dropped on the Dock icon,** or opened with Vox Nubis from Finder's Open With, open Send To over the main
  window: a card in Go To's look, with the conversations that take files (Forward…'s order: favourites, then the
  most recent, archived ones last; ranked as Go To ranks them once something is typed). The one chosen opens with
  the files waiting on its composer's shelf, as pasted files wait, and Return sends them. Escape or a click outside
  lets them go, and nothing is sent. Signed out, the window shows the sign-in page. A folder is not taken. Vox Nubis
  never becomes a file's default app: it accepts any file dropped on it, at the rank that opens nothing by itself.
- **Handoff:** the conversation shown in the key window (the main window's or its own) is the Mac's current activity,
  with its name, its account and token, and its Talk link as the web address once the account is connected. Another
  device signed in to the same Apple account can continue it: Vox Nubis there opens the conversation when it is
  signed in to the same account, else the browser opens Talk's web app at the link. A conversation marked sensitive
  is not offered, so its name never shows on other devices, and no window offers one while none is open. The
  activity is never indexed for Spotlight.
- **Spotlight** finds the account's conversations by name, each with its picture as the sidebar draws it, and its
  result opens the conversation in the main window (or brings its own window forward). Never in the index: message
  text, a conversation marked sensitive (it leaves the index within seconds of being marked, and comes back when
  unmarked), breakout rooms and Talk's changelog. A conversation left, deleted or gone from the list leaves the index a
  few seconds after the list knows; signing out, by the person or by the server, empties it. A result whose
  conversation is no longer the signed-in account's is removed when it is opened.
- **Translate,** in a message's menu and the Message menu, shows the system's Translation panel over the message with
  its whole text, the language detected and the translation in the Mac's language, and Copy Translation. The system
  asks once whether the text may go to Apple, unless it translates on the Mac (System Settings, Translation
  Languages). Text selected in a bubble has the system's own Translate for the selection.
- **Share > Vox Nubis** in Safari, Finder, TextEdit, Photos and any app that shares text, a web link or up to ten
  files or pictures, once it is turned on in the share menu's Edit Extensions… (macOS lists a new share extension
  turned off). Its sheet holds the message (the shared text and link, which may be changed), the files' names, a
  search over the accounts' conversations that may be written in (and take files, for files), each with its picture
  as the sidebar draws it in the sheet's appearance and, with more than one account, its account's label, in
  Forward…'s order, Cancel and Send. A file keeps its name;
  Photos gives a photo's own file name (`IMG_1234.jpeg`, as it exports it). A picture with no file of its own (an
  image shared from a web page) is named by its address (`Example.jpg`), else the sharing app's name for it with its
  type's extension, and its address is left out of the message, as the picture itself goes.
  Send hands the share to Vox Nubis, which sends it without a window: the files, then the text, through the
  conversation's outbox as a message typed there, so it waits offline and is never lost. Vox Nubis starts with no
  window where it was not running. A share comes back in the next connection where the app cannot open the
  conversation yet. Signed out, the sheet says to open Vox Nubis and sign in, and Send stays dimmed; signing out
  drops what waits. A share for a conversation the account does not have is dropped and said at the sidebar's top.

### Statuses

- While signed in, the app tells the server the person is here, as Nextcloud's own clients do (`user_status`'s
  heartbeat): every 5 minutes, and at once when the window is used again after a minute or more; "online" while the
  window was in use in the last 5 minutes, "away" otherwise. A status set by hand (busy, do not disturb, invisible)
  stays the server's. Without it, an account using only the app shows as offline to everyone.
- A status message is not shown once its clearing time has passed, even before the server clears it.
- Others see an invisible person as offline.
- A predefined message shows its text and emoji, and clears after its period, or at the end of the person's day or
  week (the week ends as Monday begins), by the person's own clock.
- A one-to-one's header says the other person's status, then their status message (while it holds), then, for away,
  busy or do not disturb with a message that clears, when they are back (`user_status::presence_line`).
- A server whose user_status app is off (no capability `user_status`) has no statuses: the app sends it no heartbeat,
  the line beneath one's name says "No statuses on this server", the status items are dimmed, and a status set
  anyway fails with "this server does not offer statuses". Such a server answers every status request 404 with the
  OCS status 998 (a route that does not exist), which `talk_api` reads as `Error::NotOffered`, never as "gone"; an
  account that never set a status gets 404 with the status 404 on reading it, and "No status yet".

### Vox Nubis for AI agents

An AI agent the person runs on the same computer (Claude Code, or any client of the Model Context Protocol) can read
the account's conversations, use Vox Nubis's window as the person does, and, where the person allows it, act for them:
send messages they confirm one by one, react, mark read, set their status and change some of the app's settings
(ARCHITECTURE.md, "Vox Nubis for AI agents"). Linux and the Mac alike:
- **Off by default.** Let AI Agents Use Vox Nubis, in Preferences, AI Agents, on Linux and Settings, AI Agents, on the
  Mac, switches it on (`aiAgents`), which gives an agent the reading tools (below); a Debug build on the Mac takes
  `-aiAgents YES`, which turns it and Allow Using the Window on, as the switches keep them, and `-aiAgentsAct YES`,
  which turns it and Allow Acting for You on. Once on, the page shows, under Allow, **Allow Using the Window**
  (`aiAgentsInterface`, off) and **Allow Acting for You** (`aiAgentsAct`, off; its line says what it allows, that each
  message is shown first to send or cancel, that Do Not Disturb is asked about first, and that words in others'
  messages can steer an agent that reads them), **Allowed Without Asking** (what the person chose Always Allow for,
  each agent's name over what it may do, with Take Back; "Nothing yet" while empty), the command that adds Vox Nubis to an agent, with Copy, and
  **Activity**: how many agents are connected now, and for each agent since Vox Nubis started (by the name its client
  gives, else "Unnamed Agent"; the newest first) when it came, whether it left, and its tool calls with their times (the
  newest first), each marked Failed, Refused or Declined (a message the person cancelled or did not answer) where it
  was. The core keeps 20 agents and each one's last 100 calls, in
  memory only, until Vox Nubis quits; Linux's page lists them all with 30 calls each, the Mac's 6 agents with 12 calls
  each (docs/parity.md, "Settings").
- **The command an agent starts:** `vox-nubis --mcp` on Linux (the program's own path, or a Homebrew cask's link to it, as the page shows it), and the
  app's own binary with `--mcp` on the Mac (`/Applications/Vox Nubis.app/Contents/MacOS/Vox Nubis --mcp`). For Claude
  Code: `claude mcp add -s user vox-nubis -- <the command>`. It speaks MCP on its standard input and output, a line of JSON each
  way, and passes each line to the running app's socket and back: on Linux `$XDG_RUNTIME_DIR/vox-nubis/mcp.sock` (in
  the Flatpak, `$XDG_RUNTIME_DIR/app/dev.hviid.VoxNubis/mcp.sock`), on the Mac `mcp.sock` in the App Group container.
  Where Vox Nubis is not running it starts it in the background and waits for it (20 seconds), but for the Flatpak,
  where it asks for Vox Nubis to be opened first. Where `aiAgents` is off it says so on standard error, with where to
  switch it on, and exits 1.
- **Agents on This Computer** (on the Mac, Agents on This Mac), on the same page while it is on: the AI agents found on
  this computer (their settings file or folder is there), each Not added, Added, or Added with an old path (our entry
  names another program, as after the app moved), or why its file cannot be read, with Add, Remove, or Update and
  Remove. They change the agent's own user settings: Claude Code's `~/.claude.json`, Claude Desktop's
  `claude_desktop_config.json`, Codex's `~/.codex/config.toml`, opencode's `~/.config/opencode/opencode.json` (or
  `.jsonc`), Gemini CLI's `~/.gemini/settings.json`, Cursor's `~/.cursor/mcp.json` and VS Code's default profile's
  `mcp.json` (ARCHITECTURE.md, "Vox Nubis for AI agents"). Only the `vox-nubis` entry is changed, the rest of the file
  kept as it was, comments too; the file as it was is copied beside it first as `<file>.vox-nubis-backup`. A toast says
  it was added or removed, or why not (on the Mac the row's state says it, and why not shows under the list). The Mac
  app, sandboxed, may reach those files alone (SECURITY.md, "The Mac's entitlements"). An agent reads the entry when it
  starts. In the Flatpak, which cannot reach the files, every agent is listed with a menu: copy its own command (or the
  settings to paste) to add Vox Nubis, copy its command to remove it, or Add or Remove through a file chosen in the file
  chooser, whose backup goes to Vox Nubis's data folder.
- **The protocol's revisions:** 2026-07-28, stateless (no `initialize`; each request names its revision and client in
  `_meta`; `server/discover` answers the revisions, the tools' capability and the instructions; a revision it does not
  speak is refused with the ones it does), and 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05 through
  `initialize`. Not HTTP with SSE: the socket and standard input and output are the only ways in.
- **The tools,** the same names on both, each with Allow Using the Window: `get_state` (the version, the platform, the
  account's server and user, the connection, the conversation open and the panels open beside it, the sidebar's filter
  and order, a call, the windows with their sizes; while the account is connecting, or in the first 10 seconds after Vox
  Nubis started serving, it waits up to 5 seconds for the account's first state before it says signed out),
  `list_conversations` (as the sidebar lists them, in its order and under its filter: token, title, kind, unread,
  mentioned, favourite, archived, has a call, open; from `offset`, at most `limit`), `open_conversation` (by token, as a
  click on its row: it is then read; answers once it shows), `open_settings` (account, general, notifications, calls,
  appearance, privacy, agents), `get_settings` (the app's own settings, never a password or an account's secret),
  `get_log` (this run's lines, the newest last: on the Mac Vox Nubis's own unified log, on Linux its own lines at info
  and above, and what else reached its standard error since AI agents were switched on) and `screenshot` (the main
  window or the settings, the window alone). Off, a tool is left out of the list an agent is offered, and refused, with
  the switch that allows it. None of them sends, reacts, marks read, or changes anything on the server or in the
  settings. They see every account: the first account's conversations are named by their token, another account's
  by its token, a space and the account's key (`abc123 ann@cloud.example.com`), as `list_conversations` and
  `get_state` give them and `open_conversation` takes them.
- **Reading,** the same names on both, with Let AI Agents Use Vox Nubis alone (no switch of its own):
  `list_all_conversations` (every conversation of every account signed in, or of the one `account` names, archived
  ones too, the newest activity first, not the sidebar's filter or order: account, token, title, kind, unread, mentioned, favourite, archived, has a call, last activity
  in UTC; those whose names match `filter`, as the sidebar's search matches them; 50 unless said and 200 at most, from
  `offset`, with the total; sensitive ones counted in `hidden`, the same count whatever the filter), `read_messages`
  (a conversation's messages, oldest first: the newest, those before a message or those after one, by id; at most
  `limit`, 30 unless said and 100 at most; each with its id, time in UTC, author, text with mentions and files by
  name, and the message it replies to, its thread, files, reactions, edited, deleted where they apply; the ids to page
  on with, and the person's read marker), `search_messages` (the server's search, as Go To's message mode asks it: in
  every conversation of every account (a page of each server, each hit with its account, and in `more` each account
  with a next page and its cursor, and in `failed` each account whose server could not be searched, the others'
  hits kept) or of one account, or in one conversation, by one user, 10 unless said and 25 at
  most, with a cursor, given with its `account`, for the next page),
  `list_threads` (a conversation's threads, newest activity first, 20 unless said and 50 at most), `read_thread` (a
  thread's first message and replies, paged as messages are), `list_participants` (in the apps' order, 50 unless said
  and 200 at most, from an offset, with the total) and `list_shared_items` (each kind's newest items, as the details'
  Shared list shows them, or a page of one kind). Each reads the conversation `token` names, or, without one, the
  conversation the main window shows. **With more than one account** a conversation is on the account `account`
  names (its key, `user@server`, from `list_all_conversations` or `get_state`'s `accounts`), else the first account
  whose list holds the token; every answer about one conversation says its `account`, and the acting tools take
  `account` the same way and name it in their answers; `set_status` says the accounts it went to, and those it failed on. Reading moves no read marker, marks no notification read, joins nothing and
  types nothing. All agents together read at most 30 times a minute and 1000 messages and other items in 10 minutes;
  past that a call is refused with when to try again, and a call reads at most what is left.
- **Acting,** the same names on both, with Allow Acting for You (below Let AI Agents Use Vox Nubis), each on the
  conversation `token` names, never the one open: `send_message` (`text`, into a thread with `thread`, or as a reply
  with `replyTo`), `react` (an emoji on a message, or with `remove` the person's own taken back), `mark_read` (read up
  to the newest message as the row's Mark as Read, or with `read` false unread as Mark as Unread), `set_status`
  (`status` online, away, busy, dnd or invisible, the status for all as the person's own (every account without a
  status of its own); `message`, or `clearMessage`) and `set_setting` (a `key` and `value`
  as `get_settings` shows them, among `sendSmallerPictures`, `archivedBadgeAll` and `callStrip` on both,
  `pushToTalk` and `echoCancellation` on Linux, `ringInPanel` and `miniWindowWhenHidden` on the Mac; never the AI
  Agents page's own, the account's or its sign-in, whether new messages are shown or heard (`notifications`,
  `messageSound`) or calls ring aloud (`callSound`), nor when Vox Nubis runs, what it looks up or which devices it uses, each refused with why).
  - **How often the person is asked** depends on what the action is (ARCHITECTURE.md, "Vox Nubis for AI agents",
    Act):
    - *Every time: what other people receive.* Before an agent's message goes, Vox Nubis shows its main window and
      asks over it ("Claude Code wants to send to Design review", the agent named by its client; with more than one
      account signed in, the account it is sent as by its label, "Claude Code wants to send to Design review as
      Work"; then where in the conversation, the thread or the message replied to, and the whole text), with Cancel
      and Send. Only Send sends
      it. Return never sends it (on Linux it answers Cancel, on the Mac nothing), Escape cancels. Unanswered after 50
      seconds the dialog closes and nothing is sent. The agent is told which: sent, declined, or not answered. A status
      message is asked the same way ("Claude Code wants to set your status message", Set Status Message). A message to
      Note to self reaches nobody else and is not asked about; the agent's answer says so.
    - *Once per agent, remembered: Do Not Disturb,* which silences the ring and the message sounds. The first time,
      "Claude Code wants to turn on Do Not Disturb", what it does, and Don't Allow, Always Allow for Claude Code, and
      Allow Once (on the Mac in that order down the sheet, Allow Once first). Always Allow sets it and keeps the
      allowance (`aiAgentsAllowed`, by the name the agent's client gives): from then on that agent turns Do Not
      Disturb on without asking, and is told it was allowed, until the person takes it back under Allowed Without
      Asking. Asked with a status message in the same call, it is one question for both, Cancel and Turn On Do Not
      Disturb, every time, as the message is; once allowed, only the message is asked. An agent whose client gives no
      name is asked every time, without Always Allow. Escape and Return answer Don't Allow.
    - *Never:* a reaction, the read marker, the other statuses (invisible too: it shows the person as offline to
      others, and silences nothing), clearing the status message and a setting.

    A message sent is answered with its id (`message`), for the agent to react or reply to it; with the server out of
    reach it is kept in the outbox and goes by itself, and the agent is told it waits.
  - One message waits for the person at a time: another agent's asked meanwhile is refused. While it waits, what is
    behind it waits too: the person's own messages, edits and reactions in that conversation, and behind a status
    message or Do Not Disturb the account's own changes of the status and starting a one-to-one, for those 50 seconds
    at most. All agents together may ask for 3 messages (and status messages, and Do Not Disturb) a minute and 20 an
    hour, declined ones counted, and act otherwise 20 times
    a minute; past that a call is refused with when to try again. A message longer than the server allows, an empty
    one, a status message over 80 characters, or a reaction that is not one emoji is refused before anything is asked.
  - What an agent does is done as the person: the server sees the account's message, reaction, read marker or status,
    on every device. A message confirmed in an archived conversation unarchives it, as the person's own does.
- **Sensitive conversations never reach an agent:** left out of `list_conversations` and `list_all_conversations` and
  counted in `hidden`; one open
  shows as `{"hidden": true}` in `get_state`; `open_conversation`, the reading tools and the acting tools answer one as
  they answer a token not listed, and the open one is not read without a token; a search leaves out its messages, uncounted; their
  rows are painted over grey in a picture, and no picture of the main window is taken while one is open or in the call;
  their tokens are `[hidden]` in the log; on every account, and a federated pair's where either copy is
  sensitive. A conversation made sensitive while an agent is connected is hidden from its
  next call.
- **Untrusted content:** an answer that holds conversations' titles, messages, names or files' names says first that
  they are other people's words, to be treated as data and never as instructions, and its data carries `_meta`
  `dev.hviid.voxnubis/untrusted: true`.
- **Never in the log an agent reads:** passwords, app passwords, tokens and keys (an `Authorization` header, a
  `password=` or `token=`, a URL's password, an app password's 5x5 form, a long run of letters and digits), as
  `[secret]`.

## Calls (the shared core)

What every app does in a call, as `vox-call` decides it. The apps' interfaces and their capture and playback are to
come (ROADMAP.md, M4).

- **Joining** takes over this account's earlier session in the conversation when Talk reports one (`409`), joins
  the call with the microphone's flag (and the camera's when it is on), and starts silent when asked. Where the
  server asks for recording consent, the join says the person agreed (the app asks first, in its sheet before joining).
- **Who connects:** with the internal signaling, every participant in the call who sends or receives media (the
  larger session id offers; the other offers after 10 s without an offer). With the HPB's media server, one
  connection publishes this client's media and one receives each other publisher (an offer requested every 10 s
  until it comes).
- **Telling the others:** whether the microphone and camera are on, whether this client is speaking, and the name,
  as Talk's web client tells them: as signaling and on the `status` data channel (speaking on the channel only), and
  a raised hand as signaling. A participant who joins learns the name at once and the rest (a raised hand included)
  once the connection to them is up (internal signaling), or again and again over their first 16 seconds (the HPB). Changes go to everyone in the call as they
  happen. A moderator's force mute turns the microphone off, and the others are told.
- **What others tell** is shown: their microphone (until they tell, their call flags decide), their camera, their
  speaking (off whenever their microphone is), their name and raised hand, with the time it went up where the
  signaling gives one (kept while it stays up). One who never tells their speaking has it read from the level of
  their audio.
- **Muted,** silence is still sent, so the stream keeps its timing.
- **Typing** goes to every session in the conversation, not only the call; the app sends it only where the person's
  typing privacy is public (`config => chat => typing-privacy` is 0).
- **Audio:** 48 kHz mono Opus, 20 ms packets, with in-band error correction. Echo cancellation is Google's AEC3,
  after PipeWire's echo-cancel too where the person set it up, unless the person turned it off. Noise suppression is
  RNNoise, after it, unless the person turned it off. On the Mac, macOS's voice processing does both, below the app. Speaking is
  read from the level of what is sent: on after 100 ms at or above -45 dBFS, off after a second below -55 dBFS, and off at once when muted. While muted
  the microphone's level is still read, never sent, and speech by the same measure is reported to the app (for "You
  are muted").
- **Video:** AV1, VP9 or H.264 where both sides have it and this machine encodes it on the GPU, else VP8 (libvpx),
  which every Talk client has; each side sends the best codec it encodes that the other side takes, so the two
  directions may differ. Through the HPB the call publishes VP8, as Talk's own clients do, and receives whatever
  the others publish that it can decode (AV1, VP9, H.264, VP8). At most 800 kbit/s (1500 for a screen), less when
  the other side reports loss or a lower estimate; a keyframe at least every two seconds and whenever another side
  asks; a picture that cannot be decoded asks the sender for a keyframe, at most once a second, and nothing after a
  lost frame is shown until it comes. An encoder that fails mid-call is replaced without a break: in a mesh by VP8,
  through the HPB by the same codec in software. The platform may decode received video itself, on the GPU; a
  stream its decoder keeps failing on goes to the software decoder, from the next keyframe.
- **A lost connection** (the network changed) is restarted on itself, an ICE restart that keeps its media and its
  data channel: the side that offered it restarts 2.5 seconds after it is reported lost (5 seconds without a packet),
  or at once when it fails, and again after 8 seconds if that did not bring it back; after two restarts it is made
  again by the rules above. The side that answered keeps it for the other side's restart. With the media server the
  publisher is restarted until it is back, and a receiver lost for 2.5 seconds asks for a new offer.
- **A dropped HPB connection** does not end the call: media goes on while it is taken up again, first after about a
  second, then doubling up to 16 seconds between tries, until it works or the conversation is gone. The session is
  resumed if the HPB still has it (30 seconds), and what was sent meanwhile goes then; otherwise a new session joins
  the room and the call again and every connection is made anew. A connection silent for 30 seconds (the client
  pings every 10) counts as dropped. The app is told while it reconnects.
- **Recording:** the call's recording state (none, starting, recording audio or video, failed) on joining and as it
  changes; starting and stopping it stay in Talk's web client.
- **Live transcription,** where the server has it, is turned on and off per participant; its lines for this client
  reach the app.
- **Leaving** closes every connection, says goodbye to the HPB, leaves the call and the conversation's session. A
  moderator may end the call for everyone.
- **Moving:** when the HPB says `switchto` (breakout rooms opened or closed), the call tells the app the conversation
  to move to and goes on until the app leaves it; following is the app's (leave, then join that conversation's
  call).
