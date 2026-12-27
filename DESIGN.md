# DESIGN.md

How Vox Nubis looks: one identity, drawn natively on each platform. The platforms' own guidelines (GNOME's, Apple's)
govern everything this file does not.

## Principles

1. **Native first.** Each edition looks like its platform's own apps: libadwaita on GNOME, AppKit and SwiftUI on the
   Mac. The identity comes from the icon, never from restyling the platform's controls, colours or fonts.
2. **The voice in the cloud is the brand.** A speech bubble is already cloud-shaped: the icon is a cloud that is a
   speech bubble, with a voice in it: a blue cloud with a white sound wave ("The icon", below).
3. **Nextcloud's colours, never its shapes** (AGENTS.md, "Hard rules"). Nextcloud's blue may be an accent; its
   three circles, Talk's logo and anything drawn after them are never used, so nothing looks like an official
   Nextcloud app.
4. **Say we are unofficial** wherever the project presents itself (SPEC.md, "The non-affiliation notice").
5. **Measured, not guessed:** every surface works in light and dark, and contrast is checked against WCAG AA
   wherever we choose the colours.

## The icon

A blue cloud that is a speech bubble, its tail at the lower left, with a voice's sound wave in white bars. The cloud
has one gradient, light blue at the top to deep blue at the bottom, and a lighter rim, as the two drafts the
maintainer chose have (`linux/packaging/icons/drafts/`). `linux/packaging/icons/draw.py` draws the icons from them.
Every version has the same cloud and the same waveform, seven bold bars, so they read as one mark: the drafts' ten
thin bars blurred into a grey band at 32 pixels and could not be cut out of a 16 pixel icon.

- `dev.hviid.VoxNubis.svg`, the app icon: the cloud on a light rounded-square tile. The same tile on GNOME and the
  Mac, as Verso's icons are.
- `dev.hviid.VoxNubis-cloud.svg`: the same cloud without the tile, filling the square, for people who prefer
  GNOME's tile-less icons.
- `dev.hviid.VoxNubis-night.svg` and `dev.hviid.VoxNubis-cloud-night.svg`: each by night, for the desktop's dark
  style. On the tile, the tile goes charcoal and the cloud stays blue, as an iOS dark icon keeps its colour; without
  the tile, the cloud itself goes deep navy inside its blue rim, its waveform light blue.
- `dev.hviid.VoxNubis-symbolic.svg`: the cloud in one colour with the waveform cut out of it, for the top bar,
  notifications, menus and the empty conversation view.
- `dev.hviid.VoxNubis-unread-symbolic.svg`, `-call-symbolic.svg` and `-ringing-symbolic.svg`: the top bar icon's
  states, the symbolic cloud with a badge cut clear of it (a dot at the upper right; a handset at the lower right; the
  handset cut out of a disc); and `dev.hviid.VoxNubis-tray.svg` with `-tray-unread`, `-tray-call` and
  `-tray-ringing`, the same on the tile-less cloud in colour (a red dot, a green handset, a green disc with a white
  handset), for a top bar icon in colour ("Running in the background"). The symbolic ones carry KDE's
  `current-color-scheme` stylesheet, so Plasma's tray draws them in its text colour and turns them with its colours
  (a switch to Breeze Dark included); GTK and GNOME Shell colour them as any symbolic icon.

Preferences, Appearance, App Icon chooses one of the four app icons for the desktop's light style (the tile by day,
unless chosen) and one for its dark style (the tile by night), as Verso's does, on Linux, outside the Flatpak
("Sign-in and preferences"): for the dash, the window switcher, the app grid, About and the sign-in page, turning as
the style does; on KDE Plasma, for the application launcher, the task manager and the windows, at once. The Flatpak shows the tile, by night in the dark style.

The window finds them in the icon theme, else in `share/vox-nubis/icons` beside the program, or, run from a checkout,
in `linux/packaging/icons`.

On the Mac (`mac/make-icons.py`), the same cloud stands without the Linux tile on Apple's rounded square, as an Icon
Composer document (`mac/VoxNubis/AppIcon.icon`): the square's fill light grey (white to a warm grey) in the light
appearance and charcoal in the dark, the cloud blue in both; the waveform, the cloud's body and its rim are layers,
the waveform and the body in glass, so macOS 26 and later light them and make the tinted and clear looks from them.
Vox Nubis Dev's (`AppIconDev.icon`) adds an orange DEV tag at the lower right. The same cloud on a pale sky fill
(`--background sky`) is Settings' alternative, Sky, shown in the Dock while the app runs (`docs/mac-design.md`,
"Settings").

## Symbolic icons

The interface's icons are Adwaita's. The few the app uses that Adwaita lacks, or keeps only in its `legacy` folder
that is due to go (`system-users-symbolic`, `web-browser-symbolic`, and Preferences'
`preferences-system-notifications-symbolic`, `preferences-desktop-appearance-symbolic` and
`preferences-system-privacy-symbolic`), come with the app in
its icon folder (`linux/packaging/icons`, installed in `share/vox-nubis/icons`), from GNOME's Icon Development Kit
(CC0), their strokes outlined so that every GTK 4 colours them. GTK takes them only where the theme has none. The
program also carries them and writes them to its cache folder at start (`vox_linux::app_icon::EMBEDDED_ICONS`), so
they show whatever the install's layout. The app's own drawings have names no theme has: `vox-send-symbolic`, the
send button's paper plane flying right, filled, as Talk's own clients draw sending (an outlined plane pointing up and
right reads as a location arrow at 16 pixels); `vox-read-symbolic`, two ticks, for a message read by everyone (Adwaita's single
tick, `object-select-symbolic`, is a message the server has). In a call, `vox-raise-hand-symbolic` is the kit's open
hand, under a name of the app's own, as a theme's `hand` may be a pointer; `vox-speaker-view-symbolic`, the app's
own, is one large tile over a strip of three small ones, filled and on the same margins as Adwaita's
`view-grid-symbolic` beside it, so the two weigh alike; `vox-chat-symbolic`, the app's own, a filled speech bubble
with its tail at the lower left, is the call window's Chat button. The program carries the app's symbolic
cloud too, `dev.hviid.VoxNubis-symbolic`, which "No Conversation Open" shows: a program run without an install has
no icon theme entry for it.

Some of Adwaita's icons have no match in Breeze, Plasma's icon theme, which GTK takes there, so they showed as
missing on Plasma. The app carries the kit's drawings of them under names of its own, so it draws them alike on every
desktop: `vox-sidebar-right-symbolic` (Conversation Details), `vox-camera-off-symbolic` and
`vox-microphone-off-symbolic` (the camera and microphone turned off), `vox-display-symbolic` (Share Screen),
`vox-chat-new-symbolic` (New Group Without People), `vox-list-symbolic` (a poll among the shared items),
`vox-pin-symbolic` (a pinned message), `vox-calendar-symbolic` (the date and time buttons) and
`vox-filter-symbolic` (the conversation list's filter, which neither theme has). Where Adwaita's is
filled (the microphone, the pin, the calendar), the kit's outline is filled too, so on GNOME they look as Adwaita's
did; the camera is the kit's photo camera, as Adwaita's `camera-disabled-symbolic` is.

## Words

- The app is **Vox Nubis**, two words, both capitalised, never "VoxNubis" or "Vox" alone in the interface.
- Talk's own words for what it has (conversation, call, participant, note to self), so people coming from Talk's web
  app find the same things under the same names.
- Plain, short sentences; no em-dashes (AGENTS.md).

## Presence and unread

The same on both apps, the roles, colours and words the core's (`vox_core::statuses`, `vox_core::sidebar::Capsule`),
the apps thin over them.

- **A dot on a picture means presence, and only presence;** its colour is the information. A small dot at the
  picture's lower right, ringed in the colour behind it (Linux paints the ring in the background's colour; the Mac
  cuts the picture away around the dot, so the sidebar's material or a chosen row's fill shows through):
  - Online, green; Away, yellow; Busy, red (Talk sets Busy while one is in a call); Do Not Disturb, red with a
    white bar; Offline and Invisible (which others see as offline), no dot. One's own Invisible is a grey dot at the
    account, as only one sees it.
  - Busy and Do Not Disturb share the red and are told apart by the bar, as Teams and Slack tell them apart, so the
    reds never need telling apart.
  - The palette (`Colour::fill`), light and dark: online `#1f9254` and `#33d17a`, away `#a86f00` and `#f6d32d`, red
    `#e01b24` and `#f66151`, one's own invisible `#77767b` and `#9a9996`. GNOME's own red and greys; the green and
    yellow darker in the light style and the red lighter in the dark one, where GNOME's did not read. Every dot reads
    at 3:1 or more against both apps' window, sidebar and dialog backgrounds (WCAG's non-text contrast), and its mark
    at 3:1 or more on it (white, or near black on the dark style's green and yellow): the core's tests hold it.
  - From 14 points a dot carries a mark for those who do not tell the colours apart: a check (online), a clock
    (away; a moon would read as a Mac's Focus), a handset (busy), the bar. The Mac's favourites have them; the
    smaller dots of rows and lists have only the bar.
  - Where: a one-to-one's row (a group's has none), the Mac's favourites, the people lists (Participants, Add People
    and New Conversation's picker, Go To's people and one-to-ones), the conversation's header (a one-to-one's
    picture left of the name; a group's picture has none) and the account at the sidebar's foot.
  - A screen reader says the status in words: after the name in a row ("Carol, Away, 08:56: ..."), Go To's row and
    a picker's person; Participants and the header in the line under the name.
- **Unread on Linux is a count, in a capsule:** the row's name and last message in bold, and
  at the right under the time a capsule with the count, "99+" above 99, or "@" while one was mentioned; nothing once read. The
  capsule is in the accent colour while the conversation's unread messages alert the person (its notification level:
  All Messages, or Mentions Only with a mention among them; a one-to-one's default is all, a group's mentions), grey
  otherwise (a group's plain messages on Mentions Only, notifications off). Never red, which reads as Do Not Disturb.
  A screen reader hears the count in words ("12 unread messages, mentioned"), so "@" loses no count for it.
- **Unread on the Mac is Messages' dot** (the maintainer's decision, 2026-12-24): a dot in the row's leading gutter,
  and at a favourite's picture's upper left, cut into it as the presence dot is: filled in the accent colour (blue by
  default) while it alerts, a hollow grey ring otherwise, so the two differ by shape and not by colour alone; "@" in
  its place for a mention. No count in rows, as Messages shows none: the row's tooltip says it, VoiceOver hears it in
  the row's words, and the Dock's badge counts the conversations that need the person. Go To keeps the capsule, as a
  search list has the room, and the sidebar's filter Archived's count, as Mail counts its folders (Linux's filter
  button carries the same count). It does not compete with
  presence: presence is a dot on a picture's lower right; this one is in the gutter or the picture's upper left, and
  its place tells them apart whatever accent colour the person has chosen.
- **Bold, each platform's meaning:** on Linux bold means unread, as in GNOME's mail and chat apps: a read row's name
  and last message are regular. On the Mac every row's name is bold, as in Messages and Mail, and the gutter dot says
  unread. The difference is on purpose: each platform's people read their own mark at once.

## The GNOME interface

Vox Nubis on GNOME looks like GNOME's own communication apps (Fractal, Chatty, Polari) and Talk's own words: a list of
conversations beside the open one, a call in a window of its own. Built with GTK 4 and libadwaita, its pages in
Rust over the toolkit-free crates, as Verso's window is (Verso keeps its frame in Blueprint; Vox Nubis's frame is
small enough to stay in Rust until it grows).

Every time shown follows the desktop's clock format: GNOME's (`org.gnome.desktop.interface clock-format`, read
through the Settings portal in the Flatpak), and on KDE Plasma the 12 or 24-hour choice in its clock's settings, else
the time format of the region Plasma sets (in the Flatpak, the region's alone): "14:05" or "2:05 PM", redrawn when it
changes.

### The main window

An `AdwNavigationSplitView`: the sidebar holds the conversations, the content the open one. With none open, the content
shows the app's symbolic cloud, "No Conversation Open" and a New Conversation button. Narrow (a phone, a
half-screen window), the split view collapses to one page at a time, with the back button libadwaita gives.

- **The sidebar:** a header bar with Search at its start, the app's name, and the filter and New Conversation at its
  end, where GNOME's apps keep search and a view's options. Search opens Go To ("Search", below), and so does typing
  a letter while the list has the focus (GNOME's type to search), the letter already in it; Go To searches every
  conversation, whatever the filter shows. **The filter** is one `GtkMenuButton` with a `GMenu` in two sections of
  radio items on stateful actions (`app.list-filter`, `app.sort-order`): Show (All Conversations, Unread, Mentions,
  Favorites, and Archived where the server archives) and Sort By (the orders). Its icon is `vox-filter-symbolic`, the
  Icon Development Kit's `filter` (three lines narrowing, the Mac's `line.3.horizontal.decrease` too), as Adwaita has
  none. While it shows less than every conversation the button is filled as a toggle that is on (libadwaita's
  checked tint) with its icon in the accent colour, its tooltip says which ("Filter: Unread"), and the list is headed
  by the filter's name with Show All, as a list's heading; where it keeps nothing, an `AdwStatusPage` in the list's
  place says so in its own words (the core's `list_filter`: "No Unread Mentions" and the like). Archived's badge
  rides on the button's upper end, a small capsule, in the accent for the archived conversations that need the person
  (a mention, a one-to-one's message, a call), grey for the count of every unread one where Preferences say so, and
  not while Archived shows; a screen reader hears it with the button's name ("Filter, Archived: 1 needs attention").
  The choice is the core's rule on both apps (`vox_core::list_filter`; SPEC.md, "The conversation list's filter").
  The list itself, over All Conversations, favourites first under a "Favorites" heading (and the rest under "Conversations"), each with a
  small star, then in the chosen order (`vox_core::conversations`). With Show Favorites as a Grid (Preferences,
  Appearance, on by default, as the Mac always shows them; off, they are rows, as a list is GNOME's usual sidebar) the
  favourites are tiles at the top instead, as the Mac's sidebar has them: a 56 px round picture with its presence dot and unread capsule (the same as a row's), a
  call icon while a call is on, and the name under it in caption size, bold while unread; three across, fewer when
  the sidebar is narrow (a `GtkFlowBox` in libadwaita's `navigation-sidebar` style, so hover, focus and the selected
  tile look as a row does). Tab reaches the grid, the arrows move between tiles and on into the list, Enter opens,
  a tile's menu and drag are a row's, and a screen reader reads a tile as it reads the row. The grid and the headings
  are All Conversations' alone: under a filter (Favorites too) every conversation is a row. Each row: a 40 px picture, the
  rows 54 px apart (as GNOME's chat and mail sidebars), the name at body size and the last message a step smaller
  (libadwaita's subtitle size, dimmed: libadwaita's own dim, about 3.1:1 on the sidebar in the light style, as in
  GNOME's own sidebars, kept as the platform's, since its High Contrast raises it); the
  conversation's avatar (with the other person's presence dot in a one-to-one, "Presence and unread" above; none on
  a group's), its name (bold while it has unread
  messages) with a small crossed-out bell after it, dim, while its notifications are off (Adwaita's
  `notifications-disabled-symbolic`, as the Mac's row marks it; its tooltip and the screen reader say "Notifications
  off"), the last message in one line
  (`vox_core::conversations::last_message_preview`: "You: ..." for one's own, "Name: ..." in a group, people
  named without the `@` in system messages, a small call icon before a call's events, as an emoji needs an emoji
  font; `RowPreview`: while the conversation is not open and has a draft, "Draft:" in the accent colour and the
  draft's text instead, as GNOME's mail and chat apps mark one; in bold while unread), the time (after a small dim
  clock, `document-open-recent-symbolic`, while a change made here waits for the server, as a pending message's clock
  does; a favourite's tile has it before the name; its tooltip and the screen reader say "Waiting for the server"),
  and under it the unread
  capsule ("Presence and unread": the count, "99+" or "@", in the accent while it alerts, grey otherwise). One's own messages are never unread (except
  after Mark Unread from Here, below, as Talk counts every message after the marker), and the open conversation's
  count follows what its timeline has shown. A screen reader reads a row as one line
  (name, the other person's status in a one-to-one, time, last message, "4 unread messages, mentioned", "A call is on",
  "Notifications off", "Waiting for the server"); the last message is cut on a word after about 80 characters, with "…", so the count comes
  soon after the name, and its closing full stop is dropped (`vox_core::conversations::spoken_preview`). The list changes in place when the
  server reports news: rows move and change without being rebuilt, so the selection, the keyboard's focus, the scroll
  position and an open row menu stay; and rows do not move under a pointer in use (they wait while it is over the
  list and has moved in the last 4 seconds, a new conversation coming in at the foot meanwhile), so a click aimed at
  one row never opens another. The open
  conversation's row is the selected one, in the accent's highlight; browsing the list with the keyboard moves the
  focus ring and leaves the highlight on the open conversation, and Enter opens the row with the focus. Collapsed to
  one page at a time, no row shows as selected (the HIG's sidebars). A search that matches no name shows a quiet
  "No Conversations Found" over "Search messages for ...", and an archived conversation it finds has a small folder
  after its name. Every archive's toast is "Archived" with Undo. A row's menu ("Menus", below): Mark as Read or Unread and Favorite
  (a check item); Notifications, a submenu of All Messages, Mentions Only and Off as radio items (the details panel's
  words), the current level chosen; Archive or Unarchive; Leave Conversation…, which asks first.
- **The sidebar's foot** is the account, as Verso's: its picture with the presence dot at its lower end, as a row's
  avatar has it (Invisible grey, Offline none), and beneath the name the status's words and message ("Away · In a
  meeting"). Until the status is known it never says Online: "Connecting…" before the first connection, "No status
  yet" once connected without one (`vox_core::statuses::Own`); an account the server signed out is named after the
  status ("Online · Work needs signing in again"). An arrow pointing up says it opens a menu upward:
  who is signed in (their name alone: with one account, the server and the login tell the person nothing; with more,
  each account, and Sign In to Work Again… under one the server signed out), Status with Set Status Message (text of one's own, with an emoji
  where one is chosen: the emoji button shows a face until then, and No Emoji beside it takes a chosen one away, so
  none is sent, as on the Mac; or one of the server's suggestions; and when it clears), Preferences, Keyboard Shortcuts, About, then Sign Out… (which
  asks first, below) and Quit, as closing the window leaves the app running ("Running in the background"). It has no
  panel at rest and lights up under the pointer, as a row does.
- **The conversation:** a header bar with the conversation's picture (32 pixels, with the other person's presence dot
  in a one-to-one; a group's has none) left of the name and a subtitle, the three centred together: in a one-to-one, the other person's status
  ("Online", "Away", "Do Not Disturb"), their status message with its emoji and, when they are away or busy with a
  message that clears, when they are back ("Back at 14:00", "Back tomorrow at 9:00"); in a group, "4 people · 1
  online" (online is the Online status: away, busy and do not disturb are not counted), from the participants the
  app already has (fetched when the conversation opens and again when someone
  joins or leaves, or after five minutes while the window is active; no polling of its own); while this client is in
  the conversation's call, "In a call" (in a group, "In a call · 4 people · 1 online"); while it is archived, a quiet
  "Archived" leads the subtitle ("Archived · 4 people · 1 online"), as GNOME's apps say a state in the subtitle, with
  Unarchive in the menu and the details. The description is in the details panel. Then the call buttons (Start Audio Call and Start Video Call; with a call on that this client
  is not in, the audio one is the suggested Join Call; while joining or in the call, the audio one shows the call's
  window and a solid red Leave Call takes the video one's place), the
  details button (the sidebar icon, "Conversation Details", F9) and a menu in sections: Conversation Details and
  Find in Conversation; Threads and Scheduled Messages (a dialog of them by when they go, each with Cancel and a page
  to change its text and its date and time, saved with Save; the calendar button's popover is the lobby's Start Time
  picker); Breakout Rooms, for moderators (it shows and goes as the role changes, from another client too); Mark as
  Unread and Favorite,
  a check item (GNOME's menus show an on or off state as a check, rather than a label that changes, and its state
  follows the conversation wherever it is changed). Below it the call bar while a call is on that this client is not
  in (a call icon in the accent, "Call in progress · 3 people", and a suggested Join split button whose menu has Join
  with Video; a faint accent tint, so it reads as live, slim as the pin bar; "You're in this call on another device"
  and Join Here where the account is in the call elsewhere; the words wrap to a second line in a narrow window), the breakout room bar, a slim bar for a pinned message (a pin, the author in bold
  and the text in one line; a click goes to the message, a small cross hides it; it changes as pins come, one's own at once), the timeline, and the composer;
  beside it, the details panel (below). Narrower than 450 points (a phone at 360), Start Video Call (or Join Call
  with Video) moves from the header into the top of the menu, so the name, the call button, the details button and
  the menu all fit.
- **The connection:** while the network is down or the server does not answer, an `AdwBanner` under the sidebar's
  header says so ("Offline", "Cannot reach the server", "The server is in maintenance") with Retry, and goes
  when the server answers; collapsed, the open conversation has it under its header too.
  No toast repeats it.
- **The timeline:** a `GtkListView` whose rows are built as they come into view, newest at the foot, older pages
  asked for a view's height before the top as it scrolls up (`ChatSession::load_older`), and again by a wheel turned
  up at the very top, and the rows on screen held where they are as each lands (a fling under way stops there). Messages are bubbles, as Talk's own phone apps, GNOME's Chatty and the
  Mac's Messages show them (Talk's web client lists everyone on the left instead): one's own on the right in a soft
  tint of the accent colour (18 % of it over the window's background, from libadwaita's accent and window colours,
  so it follows the desktop's accent and the light or dark style) with the window's own text colour, as Fractal and
  GNOME's apps tint, everyone else's on the left in a neutral bubble under their avatar. The text, the time and
  mentions read at WCAG AA (4.5:1) on both bubbles, in both styles, for each of GNOME's accent colours.
  Messages from one person within a few minutes are grouped under one avatar, and in a group conversation one name
  over the first bubble (a one-to-one needs none); days get a separator. Bubbles of one run are 2 pixels apart, runs
  12 (another person, or the same one after a pause), so the runs read as blocks, as in the Mac's Messages (4 and 9
  points there); 12 is GNOME's step and needs no third gap for a pause. A bubble has an 18-pixel radius and 8 by 12
  pixels of padding at body size, so a bubble of one short line is a pill, 34 pixels high. The column has one inset, 12 pixels on both
  sides: the lines between messages (days, system messages, "New Messages") and the jump button keep to it, others'
  bubbles start after the avatar's column, and every bubble, one's own and others', ends as far from the column's
  end, so the jump button has a lane of its own there and never covers a bubble's time, in a narrow window too. A bubble is at most about 60 characters wide. A
  message of one to three emoji and nothing else shows them large, without a bubble, its time and state under them.
  A bubble holds the message's segments: text (Markdown where the message says so), mentions in bold in the accent
  colour (the accent made darker in the light style and lighter in the dark one, as far as it takes to read at AA;
  links take the same colour), a mention of the person on a faint tint of it, files as cards with their preview (a file
  without one is its type's icon, name and size straight on the bubble, with no panel of its own: a click opens it in
  its app, downloaded first, through the desktop portal, or plays it where the player can, and a Save As button sits
  at its end; images and
  videos large; a picture alone fills its bubble, and pictures one person sends one after another, each alone and
  within two minutes, share one bubble as tiles, each its own message: a right click or a long press on a tile opens
  that picture's menu (Open With…, Save As…, Delete, a reaction: each for that picture), and so does the Menu key or
  Shift+F10 on a tile, which Tab reaches within the focused message (named by its file, with the accent ring inside
  it; Enter or Space opens it in the viewer); elsewhere on the bubble, and the toolbar beside it, are the last
  picture's; a HEIC the server has no preview of is decoded here where the
  system can, else it is a file card), the quoted message it replies to, and at its foot "edited", a small
  pin while it is pinned, the time and, for one's own newest, the read mark (below). Every bubble keeps its time;
  after a text that ends the bubble the foot sits level with the last line, at the bubble's end edge, when that line
  leaves it room (8 pixels clear of the text; a one-line bubble widens by that much where it stays within its
  width), and goes under the text (2 pixels below) only when the line is too long (`trailing.rs`, measured on the label's own
  layout, so it follows the font and the text size). Right-to-left text, or a right-to-left desktop, keeps the foot
  under, as does a bubble that ends in a file, a picture, a link card or a poll. Markdown is drawn as text marks: headings larger and bold, lists with
  bullets (nested ones indented), quotes behind a bar, code (inline and fenced) in monospace on a faint panel, tables
  in monospace columns with the header bold. The quote at the top of a reply is the quoted author on a line of their
  own, then the quoted text as plain text (no Markdown marks), at most two lines and ellipsized, with an accent bar
  along both and a small gap before the reply's own text; a click on it goes to the quoted message ("Going to an
  older message", below). Reactions sit under the bubble as chips on its side, wrapping onto more
  lines where they do not fit (one's own with an accent outline; click toggles), each named for a screen reader
  ("Thumbs up, 2, including you"). A chip's tooltip says who reacted ("You, Bob and Carol reacted with 👍"; ten
  names, then "and 3 others"), and a long press shows the same in a popover, for touch, where there is no hover and a
  click toggles. A voice message is a player rather than a file card: a round Play button in the accent colour
  (Pause while it plays), a progress bar (a click on it goes there), and its length, then where it is while it plays
  ("0:03 / 0:07"), on a faint panel. One plays at a time in a conversation. System messages are one quiet centred line; three or more in a row (a call's
  joins and leaves, people added) fold into one, the most telling of them (how a call ended, else the newest) with
  "N more", which shows the rest in place. Opened with unread messages, the timeline has a "New Messages" line in the
  accent colour before the first one someone else wrote, and opens with it at the top of the view, the unread
  messages under it; after Mark Unread from Here it moves to
  that message at once.
  Left at an older place (scrolled up from the newest) and opened again, while the app runs or after a new start, a
  conversation opens where it was: the message that was at the view's top, at the same height, with the messages
  around it loaded as for a message gone to (a gap to the newest when it is far up, the jump button showing) and
  nothing highlighted; after a new start the run around it shows from the cache at once, offline too. Where it opens, first
  rule first (`vox_core::reading_place`): a message gone to (a search hit, a quote, a pin); else the "New Messages"
  line, when there are unread messages, as what came since is what it is opened for (the place is forgotten; unread
  messages the conversation list has not seen yet count once the server's first messages show them); else
  the place it was left at; else the newest. Left at the newest, it opens at the newest. The places are kept with
  the cache, so they outlive the app, and signing out forgets them with it; a place whose message has gone (deleted,
  or in a thread) opens at the newest without a word. Scrolled up, a round button with a down
  arrow at the lower end of the column, inside its inset, jumps back to the newest: it fades in once the newest
  message is further below than the button is tall (so it never covers it), with the number of messages from others
  below that the person has not seen on it, in a small accent badge. One's own message's state: a clock
  beside the bubble while it is pending, on each pending message; on one's own newest message alone, in its foot,
  one tick once the server has it, two once everyone has read it (where read status is shared). Talk keeps one read
  marker for the conversation, so a tick on each older message would say nothing the newest does not
  (`vox_core::rows::state_shown_on`). A failed one has an error icon and Retry and Discard beside it, and "Not sent" in red in its foot, the reason in
  its tooltip. A deleted message keeps its bubble, with a quiet italic line, "Message deleted", and its time at the foot as
  other messages have.
- **Going to an older message** (a quote, a pin, a match of the find bar or of the search, an "In thread" link):
  the timeline loads the messages around it (Talk's context, 30 on each side), scrolls to it and highlights it,
  without leaving the conversation. The newest messages stay below, with a gap between the two runs: a row with a
  spinner and "Loading Messages", which fills a page at a time as it comes within half a view, from the side being
  read (scrolling down fills it from above, scrolling up from below), and the messages on screen keep their place
  while it fills, so reading on from an old message is the same as reading on anywhere. The runs and their gaps are
  kept in the cache (the newest, the one where the conversation was left, and one more, up to 100 messages each), so the conversation opened again, after a
  new start too, shows them as they were at once, and the server's answers replace them as they come. Where the server lacks Talk's
  context API (`chat-get-context`) a match opens in the browser and a quote or a pin says it is older; a message
  deleted for good says so in a toast.
- **The timeline and the keyboard:** an update changes only the rows that changed, so the keyboard's focus, a screen
  reader's place and an open menu stay where they are, and so does the scroll position. Tab reaches the timeline
  ("Messages") at the message in view (the newest, or the "New Messages" line on opening), and the timeline's own
  scrolling moves that place only while the keyboard is elsewhere; the arrow keys move from message to message, Tab goes
  through the focused message's buttons, links and run of pictures and then out, and Enter, the Menu key or Shift+F10 opens its menu.
  Each row is named for a screen reader: "Carol, 08:56. Can you check the notes. Reactions: Thumbs up, 2", with "Sent"
  or "Read by everyone" for one's own newest; days, system messages and the "New Messages" line say what they show.
- **New messages and a screen reader:** a message from someone else that arrives in the open conversation while the
  window is active is said to the screen reader (`gtk::Accessible::announce`, low priority, so it waits for what is
  being read), as "Anna Holm: Are you coming?", its text cut at about 140 characters with "…". Messages that come
  within a second of each other are said once, "3 new messages from Anna Holm and Bo Berg" (three names, then "and 2
  others"). Not said: one's own, older messages loaded by scrolling up or on opening, edits, reactions and system
  messages, nor messages that came while the window was not active (they are not said later either: the
  notification and the unread count tell of them), nor while the conversation's row in the sidebar has the focus,
  where Orca reads the row's new last message itself and would say it twice. The wording and the gathering are `vox_core::arrivals`, for the
  Mac as well. No setting: Orca has its own for how much it says.
- **Link previews:** as other messengers show links: the page's image across the top of a card, its title and its
  site under it, the whole card opening the link. The card is the picture's width, 300 pixels where there is room
  and narrower in a phone-sized window, the picture across all of it at its own proportions (from 100 to 200 pixels
  high at 300 wide, cropped beyond them, keeping that shape as the card narrows); the title wraps within that width,
  in at most two lines, so a long title never widens the card, and a card without a picture keeps the same width.
  Pictures, picture tiles and polls shrink the same way, so nothing in a bubble is cut off at 360 pixels. The server resolves them (`ChatSession::preview_for`, Nextcloud's
  reference API), so the app never visits a link to preview it. A message that is only a link becomes its card,
  filling the bubble; the link shows as text until the card is ready, and for good when the server has none.
- **The composer:** a rounded pill (24-pixel radius, 48 pixels high with one line, 6 pixels of padding) with the Add,
  emoji and send buttons inside it at 36 pixels, as the Mac's and GNOME's chat apps round it; its send button flat and dim until there is something to send, then in the accent (an
  insensitive accent button draws as a muddy half-strength disc); one line to begin with, "Message <conversation>" dim in it while empty, growing with the text up
  to 160 pixels and then scrolling (its scrollbar shows only then, as its height would make the empty composer
  taller); a text view (Enter sends, Shift+Enter breaks the line), the Add button (a plus that opens a small menu:
  File…, the file chooser portal, the composer focused again as it closes; Paste from Clipboard, only while the
  clipboard holds an image (a picture, or a copied file list with an image in it), which puts it in the bar above
  the composer as Ctrl+V does; Poll…, the new poll dialog; Thread…, the details panel at its New Thread page; and Schedule Message…, while there is text, the same
  choices as a right click on Send: Send in an Hour, Send Tomorrow at 9:00 (in the desktop's clock format, "9:00 AM"
  on a 12-hour clock) and, after a separator, Custom Time…, the
  Mac's three) and drag and drop of files onto the
  conversation, an emoji button, and a reply bar above it while
  replying. Who is typing shows dim at the timeline's foot, in a last row that is there while nobody types too, so
  the line coming and going never moves the messages. Chosen or dropped files are sent at once, as choosing them is the act of sending; a file or picture
  pasted (Ctrl+V, or Paste in the composer's menu: files copied in Files, a screenshot, an image copied in a browser)
  waits in a bar above the composer, as a picture pasted by mistake would otherwise go at once: a thumbnail (the
  file type's icon where it is no picture), the name or "3 files", Cancel and Send. Enter sends it too, then the
  text as a message of its own; Escape cancels. Text pastes as text. `@` opens the mention suggestions in a popover at the caret, with avatars, the first one selected so Enter's choice
  shows. Up edits one's last message: the bar above the composer says "Editing message" beside a pencil, and Send
  becomes a check ("Save Edit") until the edit is sent or Escape cancels it. The draft is kept per
  conversation (`vox_core::drafts`). Ctrl+B, Ctrl+I and Ctrl+Shift+X put Talk's Markdown marks for bold, italic and
  struck text (`**`, `*`, `~~`) around the selection, which stays selected inside them, or around the caret to type
  between them, as the Mac's Format menu does (`vox_core::composer::Emphasis`); a second press wraps again, and one
  Ctrl+Z takes a wrap back. The marks show as typed: the composer is plain text.
- **Recording a voice message** (`recorder.rs`; the rules are `vox_core::voice_recording`'s): a flat microphone
  button between the emoji button and Send, where files may be sent (as File… is offered). Held, it records until it
  is let go; clicked (or pressed with Space or Enter), it records until it is clicked again, as Talk's web client and
  Messages record. While it records, the composer's row gives way to the recorder in a pill of its own: Delete (a
  trash can), a red dot, the microphone's level (a `GtkLevelBar`, "Microphone level"), the time ("0:12", then "0:25
  left" in the last half minute of the ten allowed), and the button itself, which has turned into a red Stop, so a
  held press is never cut short by the row changing under it. Stopped, the recording waits for review: Delete, Play
  and Pause with a progress bar and "0:03 / 0:12", and the button as a suggested Send. Send posts it at once as Talk's
  voice message, taking the reply being written as a chosen file does; Delete or Escape throws it away and nothing is
  sent. A press too short to record (under a second) says how to record in a toast, and so do a failure (no
  microphone, one that stopped) and the end of the ten minutes. During a call the button says, in a toast, that the
  call is using the microphone, and a call joined while recording stops it into review. Orca hears the buttons by
  their names, "Recording a voice message. Escape deletes it." as it starts, and the length once recorded.
- **Spell checking in the composer** (`spelling.rs`, ARCHITECTURE.md, "Spell checking"): misspelt words have GNOME's
  red wavy underline as one types, as GNOME Text Editor's, with the system's dictionaries (libspelling). A right
  click on a word puts the caret there, and the composer's menu has its corrections, Add to Dictionary and Ignore
  below GTK's own items, then Check Spelling (a check box) and Languages (the dictionaries installed, by language
  and then by country), all libspelling's own words in its own translation. The language follows the system's until
  one is chosen there; the choice and Check Spelling are kept (`checkSpelling`, `spellingLanguage`), and Check
  Spelling is also in Preferences. Mentions (`@bob`, `@"Anna Holm"`), emoji shortcodes (`:thumbsup:`), links and mail
  addresses, and code between backticks are not checked (`vox_core::composer::unchecked_spans`); nor is the word
  being typed at the caret, which libspelling leaves until the caret moves on. Where the system has no libspelling
  the composer is a plain text view without it and Preferences has no switch. Scheduled Messages' editor (the page
  that changes a scheduled message's text) is checked the same way, with the same menu, and Check Spelling or a
  language chosen in either is the other's too.
- **Custom Time…** (`send_later_dialog.rs`): a small dialog titled Send Later, Cancel and Schedule (suggested) in its
  header bar where its close button would be, as GNOME's dialogs that ask for one thing do, and in it the date and time
  picker of Scheduled Messages and the lobby (`time_picker`: the calendar, then the hour and the minute in the
  desktop's clock format), set to tomorrow at 9:00 as the Mac's sheet is, with the time chosen in words under it. A
  time already gone dims Schedule, and the line under the picker says "Choose a time still to come" in the error
  colour (`vox_core::send_later`); GTK's calendar cannot grey out days, so the past is refused rather than hidden.
  Schedule checks the clock again, as the dialog may stay open past the time chosen.
- **Message actions:** a small toolbar at the bubble's upper inner corner, shown under the pointer, and while the
  message has the keyboard's focus and the pointer is not over the messages, so one message shows it, never two, as
  GNOME's chat apps have it: Add Reaction (the quick reactions), Reply and More
  (the message's menu). It keeps its room while hidden, so nothing moves when it shows; in a timeline narrower than
  520 pixels it is not there, its room going to the bubbles, and the menu is a long press or a right click away. The menu ("Menus", below)
  opens on a right click anywhere on the message (claimed before the text, so a selectable label's own menu never
  takes it), a long press on a touch screen, and the Menu key or Shift+F10: at the top a row of quick reactions,
  the six the person used most in the loaded conversation and then Talk's usual ones (`vox_core::timeline::quick_reactions`),
  in the order first shown while the conversation is open, so a button stays where it was between two reactions,
  those already given shown pressed (choosing one again takes it back), and a final + for GTK's emoji chooser; then
  Reply, Reply in Thread (a message in a thread: the composer replies into it, the thread opening in place), Reply
  Privately (another user's message in a group: the one-to-one with them opens, or is made, with the reply started,
  "Replying privately to Ben: ...") and Forward… (the Forward Message dialog, below); Copy Text (the selection if there is one, else the whole message), Copy
  Link to Message and Open in Browser; Save As… and Open With… for each file (GTK's app chooser, through the desktop portal; where the portal does not run,
  the file opens in the default app for its type and a toast says why there was no choice; a Flatpak always has the
  portal, so there it is the chooser); Edit (one's own) and Pin or Unpin (moderators, and both people in a one-to-one); Mark Unread from Here (others'
  messages) and Remind Me (In an Hour, Tomorrow at 9:00 in the desktop's clock format, Next Week), the two that are for the person alone; and
  Delete… (one's own) last, which asks first, as it deletes for everyone. Mark Unread from Here moves the "New
  Messages" line to the message, the conversation's row takes Talk's count from there, and a toast says "Marked
  unread" with Undo, as GNOME's apps offer Undo in a toast for what can be taken back at once. A message not sent
  yet has a short menu of its own: Retry (failed), Edit (back into the composer, while it has not left), Copy Text,
  and Discard last. Forwarding is also by drag and drop (below). While a menu is open on a message, the menu stays:
  a change to the message (a reaction, an edit) shows once it closes, and the timeline holds still rather than follow
  its foot, so nothing moves under the pointer between two clicks; it goes to the foot when the menu closes. Closing
  a menu leaves the text's selection as it was.

**Forward Message** (Forward… on a message): Cancel and Forward in the header bar, then the message's text (or its
files' names) in two dim lines, under it in the warning colour a file that will not go ("Talk recording.mp3 was not
shared: its owner does not let it be shared.", the dialog's description for a screen reader), then a token field, as
the people picker is (docs/palette.md, rule 6): a search field, the conversations chosen as chips under it (the
conversation's picture, its name, a button to take it back), and the conversations as a boxed list with their
pictures, ranked as Go To ranks them (`vox_core::forward::targets`), those chosen left out; at the foot a Note
(Optional) field. What is typed highlights the first match (the list's selection, the focus staying in the search,
the row's name said to a screen reader); Up and Down move the highlight, Enter adds the highlighted one as a chip and
empties the search, Backspace in the empty search takes the last chip back, and Escape closes. With nothing typed no
row is highlighted until Down, and Enter is Forward. Forward is dim until one is chosen, and stays dim when nothing
but such a file would go; it reads "Forward to 3" for several; it and Enter in the note forward to each in turn, the
note first, and close the dialog. One toast
says where it went ("Forwarded to Design", "Forwarded to 3 conversations") and, after it, each failure in words
("Cannot forward to Design: the server cannot be reached.").

### Threads

Where the server has threads, a thread shows in the timeline under its first message, rather than in a place of
its own: Talk keeps a thread's replies in the conversation's history (`isThread`, the first message as `threadId`),
so the timeline holds them already, and the thread's first message carries the count (`threadReplies`). The replies
fold away under it, as Talk's web client hides them from the main chat, and a summary row stands in for them,
under the first message and on its side (under one's own, at the end, as the bubble is): a disclosure arrow with the
thread's title as a heading and "12 replies" in the accent colour, "Last reply from Carol, 14:45" dim beside it, and
Reply, which sets the composer to reply in the thread ("Replying in thread “Release planning”"). Replies the person
has not seen add an accent dot and "2 new replies" in bold to the summary. The arrow opens the thread in place: its newest ten replies under the
summary, indented and along a thin accent rule, a reply being sent showing among them, and the view staying where it
is when one sends. A thread with more has All 12 Replies, which opens the thread view (the same as the Threads list
in the conversation's menu), as a long thread reads better as a page of its own than as a long fold in the
timeline. A reply whose first message is not loaded shows as itself, with "In thread “Release planning”" above its
text, a link that goes to the first message ("Going to an older message") and opens the thread there. On a server
without threads, every message is a message of the timeline.

**A reply is read when the person sees it:** its summary on screen, or the thread's page open in the window in front
(SPEC.md, "Threads"). Talk keeps one read marker per conversation, which a newer message read moves past a reply
folded into a summary off screen, so the app keeps the reply's mark itself while the conversation is open (opened
again, after a restart or on another device, Talk's marker decides); seeing a summary reads up to its first message
only, never past main messages not seen. While a thread has replies not seen and its
summary is off screen, a pill at the timeline's foot says so, "New reply in Release planning" ("New replies in 2
threads" for more), in the jump button's family (an OSD pill with an accent dot, centred on the messages' column,
the messages given room above it so it covers none). A click goes to the newest such summary and opens the thread
there. The conversation's row keeps counting those replies while it is open, and the details' Threads row shows them
too.

The threads live in the details panel, as Fractal and GNOME Settings stack pages in a sidebar: its first page has a
Threads row (with the count of new replies beside the arrow), which pushes the Threads page, and a thread pushes its
page over that; in a narrow window the panel overlays the timeline as it always does. The conversation menu's
Threads, All Replies and Go To open it there. The Threads page lists the threads newest activity first, each with
its title and "3 replies", bold with a dot and "2 new replies" where it has some, and a plus for New Thread…; a
thread's page draws its messages as the timeline does (bubbles, runs under one header, pictures, files, reactions,
links, mentions, the message menu), the newest at the foot, older replies loading at the top past the first 100
(Show Older Replies), and a field to reply in at its foot. Its header bar has a bell, Thread Notifications, a
menu of radio items: Default (the conversation's level), All Messages, Mentions Only and Off; the icon crosses out
for Off. The server's level is shown as the page opens; a refusal puts the radio back and says so in a toast. The Threads page follows the conversation while it is open: a thread started or renamed (Talk says so with a
message in the thread, which the timeline folds away) shows at once, and so does a thread's page: a message of
its thread (another person's reply, an edit, a deletion) reads the thread again, and a rename changes the page's
title. Where a thread may be started
(`Here.start_thread`), the header has a plus, "New Thread…", which pushes a New Thread page: a Title row (Enter
moves on), a First Message field, a dim line with what is still missing (the core's `threads::start_refusal`) and
Start Thread, dim until both are there. Started, the page gives way to the new thread's page with its reply field
focused, and the timeline goes to its foot, where the first message is. Add's Thread… and Go To's New Thread… open
the panel at that page. Where the person may rename a thread (`Here.rename_thread`: its author, or an owner or a
moderator), its row has a flat menu button, Thread Actions (a screen reader hears "Actions for “Budget”"), and its
page's header bar a menu button, Thread Menu, each with Rename Thread…: a small dialog, Rename Thread, with the title
selected in a field, Cancel and Rename (suggested), Rename dim until the title is new and Talk takes it, and the
core's words under the field where it does not ("Give the thread a title."). Renamed, the row and the page take the
new title at once; a refusal is a toast over the panel. Talk Desktop calls it Edit Thread Details; Vox Nubis names
the one thing it changes.

A private reply's quote in the one-to-one names the group the message was written in ("Ben in Budget team"), and
choosing it opens the group at the message.

### Polls

The new poll dialog (Add's Poll…, Go To's New Poll…): Question, Options (a new empty row appears as the last is
filled), then Allow Several Choices with Most Choices under it ("Any Number", "Up to 2", up to the options filled)
and Hide Results Until It Ends. Create Poll stays dim until the core's `polls::new_poll` takes the poll, with a dim
line saying what is missing ("Give at least two options."); a refusal from the server shows in red under it and
the dialog stays open with what was typed. Made, the dialog closes and the timeline goes to its foot, where the
poll is. The poll dialog (a poll's tile) shows the question, who made it and "Pick one" or "Pick up to 2" (an open
anonymous poll adds a dim line under them, "Anonymous: the results show when the poll ends, without who voted.", as
Talk's own clients say so before one votes), then
check boxes or radio buttons until the person has voted, then the results; once a public poll has ended, each
option's result has who voted for it under it (Talk sends the names only then), read by a screen reader as "Voted
for it: …". While it shows and the poll is open, the dialog reads the poll again every 10 seconds (one timer, stopped
while the dialog is hidden, the window closed into the background included), so others' votes and an end come in:
when only the counts changed, the bars and lines change where they are; otherwise the dialog draws again, keeping a
choice being made. The dialog shows once the poll is read (a second at most), with the focus on its first option,
so a screen reader says the question, the byline and the anonymous note once, then the option. The focus stays where
it was as it draws again: on Vote after voting, on the same option; after End Poll, whose button goes, and in an
ended poll, on the question, as nothing else there takes the focus. End Poll… is there for its author and moderators, and
asks first, as it cannot be taken back: an alert, "End Poll?", "Nobody can vote after it ends, and everyone sees the
results.", with Cancel (the default) and End Poll in red. A refused vote or end is one red line under the poll, said
by a screen reader each time, kept until a vote or the end goes through.

### Menus

Every menu, a context menu or a button's, is a menu model (`GMenu`) in a `GtkPopoverMenu`, as GNOME's apps have
them (`menus.rs`), never a popover of hand-made buttons:

- Items are left-aligned, in sections by kind of consequence, separated by lines; what changes data for others, or
  cannot be undone (Delete, Leave), comes last in a section of its own, ends in an ellipsis and asks in an
  `AdwAlertDialog` before it acts. Menus colour no item red: the ellipsis and the alert carry the weight.
- A choice with a state is a stateful action: an on or off as a check item, one of several as radio items (a
  submenu when they are many), its state taken from the data each time the menu opens.
- A context menu opens on a right click at the pointer with no arrow, on a long press (touch screens only; a slow
  press with a mouse is a drag or a selection), and on the Menu key or Shift+F10, then pointing at what it acts on:
  at the part of it that shows, below it or above it, and where neither has room (a bubble as tall as the window),
  down at its top edge from just under it, so the arrow always points at it.
  A button's menu points at its button.
- A custom widget, such as the quick reactions, is a `custom` item in the model, added with `add_child`.
- Items that open a dialog end in an ellipsis; accelerators are shown where the action has one.
- A popover that is a form (the lobby's start time, the emoji chooser) is not a menu and stays a popover.

### What cannot be done

What the person may do follows the core's answer (`vox_core::allowed`; SPEC.md, "What may be done"), with one rule
for both apps:

- **Hidden** where the person can never do it there and cannot change that: reactions, Reply, Edit and Delete in a
  read-only conversation such as Talk updates; the composer where the chat permission is taken; the call buttons
  where the person may never join; Pin and moderation for those who are not moderators. A menu that offers what the
  server refuses teaches people to distrust the menu; an item greyed out for good is noise.
- **Disabled, with why**, where it is only for now: the call buttons while the lobby holds the person back, or before
  anyone has started a call they may join but not start. The tooltip says why.
- **The composer's place** is a dim line that says why there is no composer ("This conversation is read-only.", "You
  cannot write in this conversation.", the lobby's words), never an empty space.
- **Reaction chips** stay where the person may not react: they say who reacted; a click changes nothing, and they do
  not look pressable.
- Add's File…, Poll… and Thread… are hidden (`hidden-when`, `action-disabled`) where the person may not send files,
  make polls or start a thread (`Here.start_thread`: threads on the server and writing allowed).
- **Go To** offers the same: its commands read `allowed::Here` (`palette::commands::ConversationContext`). In a
  read-only conversation there is no Start Call, Join Call, Attach File…, New Poll…, New Thread…, Scheduled Messages or
  Go to Message Field; in the lobby these, the read marks and Threads show dim with the lobby's words as their line, and
  choosing one says them (a toast on Linux; on the Mac the row is not selected). A row's Call and Video Call actions
  show only where a call can be joined now.
- What the person may do is asked when a menu opens, and the rows, the composer and the call buttons are drawn again
  when the conversation's update changes it, so nothing stale is offered.

### Errors

Every failure says what failed and what to do, in the person's language, in words the core gives
(`vox_core::failure`; SPEC.md, "Errors in words"):

- **One or two short sentences:** "{what failed}: {why}." and, where something helps, what to do: "Cannot set the
  reminder: the server cannot be reached. Try again when the connection is back." Where the reason says it all, it
  stands alone: "You cannot react in this conversation.", "This message was deleted."
- **What failed** begins "Cannot …" for something the person asked for ("Cannot change the reaction"), or says
  what did not happen ("The edit was not saved", "The message was not sent").
- **Never** a status code, a URL, an exception's or a library's words, "Error:", or "failed"; the technical reason
  goes to the log. Talk's own words show only where they are a sentence for a person (a password policy).
- **Where it shows:** a toast on Linux for what the person did; a status page where a panel could not load (its
  title says what, the core's `briefly` says why); the call window's status line in a call. On the Mac, the problem
  bar above the composer, which goes by itself once a failure of the connection is over.

### The conversation details

A panel at the end of the open conversation, as Fractal's room details and Talk's web client's sidebar: an
`AdwOverlaySplitView` with the conversation as its content and the panel as its sidebar, shown and hidden by the
details button, Conversation Details in the menu, or F9. Narrower than 720 points, the conversation keeps the whole
width and the panel opens over it (Escape on its first page closes it; it closes when the window narrows); closed
with the keyboard's focus in it, it gives the focus to the details button. Open in a wide window, it stays open for
the next conversation. The panel is an `AdwNavigationView`, so each section pushes
a page with a back button. It is one width, 340 points, on every page, so the conversation beside it does not move
as pages are pushed.

- **The first page:** the conversation's avatar, large, its name and description, with Edit… under them
  for moderators of a group or public conversation (a dialog, Edit Conversation, as a button with an ellipsis opens
  one where the rows with an arrow slide in pages: the name, the description, Cancel and Save; nothing editable takes
  the focus when the panel opens; the dialog opens with the name focused and selected, as GNOME's rename dialogs
  have it; nothing changes until Save, and a refusal is said in the dialog, which stays open with what was typed). For them the avatar has a round edit button at its foot, as Fractal's room avatar has, with Choose
  Image… (GNOME's file chooser; the picture's middle square is uploaded), Choose Emoji… (a page: a large preview that
  opens GTK's emoji chooser, the background's colours under it, GNOME's accent colours and the default, and Set),
  Paste from Clipboard (only while the clipboard holds an image, a picture or a copied image file; it sets the picture
  as a dropped one does) and Remove Picture (while it has one); each changes the picture at once. A short description (one line) is centred
  under the name; a longer one is start-aligned, shown in four lines with Show More, which shows all of it (Show
  Less folds it again). Then rows that push Participants (with "5 people · 2 online"), Shared Items and, for
  moderators, Conversation Settings (a member gets no such row: a page for one row is a dead end), and Notifications
  (Messages: All Messages, Mentions Only or Off; Calls, a switch; Important, notifying even on Do not disturb;
  Sensitive, hiding message previews). A member's Copy Link follows while guests are allowed, and at the foot, in
  one group, Archive Conversation (Unarchive Conversation while archived; a plain button row, where the switch it
  replaces read as a setting rather than an act) above Leave Conversation in red, which asks first. The panel fits a
  phone's 360 points.
- **Participants:** Add People at the top for moderators (a page with the people picker, below: each pick is added
  at once and said in a toast; those already in are not offered), then everyone in `vox_core::participants`'s order: avatar with a status dot, name, role, status or status message, "In
  the call" with a call icon. A moderator's menu on each row offers what Talk accepts: Make Moderator or Remove as
  Moderator, Permissions… (a page of switches, applied as turned, with Reset to Default), Send Invitation Again,
  Remove from Conversation… (an alert, "Remove {name}?": "They can come back only if someone adds them again, or it
  is open to join.", with Cancel and a red Remove, as the Mac asks) and Ban… (an alert with a note for moderators).
  Banned people follow, with Unban.
- **Shared Items:** the pinned messages first, under Pinned (the text, its author and time; a click goes to the
  message, "Going to an older message"), then Talk's overview by kind (Photos and Videos, Files, Voice Messages, Audio, Recordings, Links,
  Polls, Locations, Deck Cards, Other; `vox_core::shared_items`), Show All on a kind with more pushing all of it a
  page at a time. Pictures and videos are a grid of thumbnails: a picture opens in the picture viewer among the
  others, a video in the player. Files are rows with Save As, a video or sound file playing in the player on a click
  and any other opening in the browser; links open; a poll
  opens the poll.
- **Conversation Settings:** for moderators, of a group or public conversation Read-Only, Message Expiration, Lobby (with Start
  Time under it while it is on: the time it opens by itself, a calendar button whose popover has the date, the hour
  and the minute in the desktop's clock format (on a 12-hour clock, the hour from 1 to 12 and AM or PM) and Set,
  opening on the time set or the next full hour, and a button that clears it; the picker is one widget,
  `time_picker`, shared with the scheduled message's Send At, and opens to the left of its button, where its height
  fits on a short screen), Only Moderators Mention Everyone, Open Conversation (No One, Users
  of this server, or Everyone, guest accounts too), and Permissions (what participants may do, the same page as a
  person's). Then Guests: Allow Guests, Password while it is allowed ("Set" or "Not set", never the password; Set…
  or Change… asks for it in a dialog, a bin removes it) and Copy Link (the link under it), which members see on the
  first page while guests are allowed. Clear History and Delete Conversation in red at the foot, each asking first;
  Leave Conversation is on the first page, beside Archive.

### New Conversation

- **The dialog** (`AdwDialog` with a navigation view; New Conversation in the sidebar's header, or Ctrl+N) opens on the
  people picker. Choosing exactly one person makes the header's button "Talk", which opens the one-to-one (made if
  there is none); choosing more, or a group, a team or an email address, makes it "Next", to a page with the name
  (the chosen names, joined by commas, to keep or change), who will be added, and Create Group.
- **Other ways to start**, a boxed list above the suggestions while nothing is typed or chosen: Join an Open
  Conversation (where the server lists them: its own page with a search and the conversations, each joined with a
  click; Talk's word for listed conversations is "open") and New Group Without People (the name page alone).
- **Done**, the dialog closes and the conversation opens in the window. A failure is a toast in the dialog, which
  stays; someone who could not be added is a toast in the window, once the conversation is open.

### The people picker

A search entry that asks the server as one types (after a quarter of a second's pause), its results as a boxed list
of rows: the avatar (a user's picture with their presence dot, or an icon for a group, a team, an address, a user of
another server or a phone number), the name, and a line under it (a user's id, or Group, Team, Email, the cloud id, Phone number). The
search's placeholder names what it finds ("Search people, groups or email addresses"), in short words where that
would be cut ("Search people, groups, teams, emails or phones"). A refusal to add someone is said in plain words
("their server did not take the invitation"). What is chosen shows as chips above the results (a small avatar, the name, a
button to take it back). It is keyboard first, the focus staying in the search (docs/palette.md, rule 7): what is
typed highlights the first result (the list's selection, its name said to a screen reader), Up and Down move the
highlight, Enter picks the highlighted one, Backspace in the empty search takes the last chip back, and with nothing
typed no row is highlighted until Down, Enter being the page's main action. Escape in the search closes the dialog, or on a page pushed onto a
navigation view goes back, as Escape does elsewhere on such a page. The same widget (`people_picker.rs`) adds
participants on the details panel's Add People page, where a pick is added at once and said in a toast, no
suggestions show before something is typed, and Escape goes back to Participants.

### Search

- **Find in the conversation** (Ctrl+F, or Find in Conversation in its menu): a search bar under the conversation's
  header, as GNOME's apps have (`GtkSearchBar`), with the term, "3 of 12", the previous and next match, and its
  close button at the end ("Close (Escape)"). Enter goes to the next (older) match, Shift+Enter to the previous,
  Escape or the button closes it, and the composer has the focus again. The server finds the messages; a match is scrolled to
  and highlighted, loaded first when it is older ("Going to an older message").
- **Search all conversations** is Go To's message mode (Ctrl+Shift+K, Ctrl+Shift+F unlisted, or Go To's last row:
  "Search messages for ..."), below.
- **Go To** (Ctrl+K, the sidebar's Search, or a letter typed in the list; `palette.rs`; docs/palette.md): one
  window that goes anywhere, as a code editor's palette does. An `AdwDialog` 560 by 480 (a bottom sheet when narrow),
  built once and kept: a search field in a flat header ("Go to a conversation, person or command"), the results
  below in a `GtkListView`. Ctrl+K again or Escape closes it, and the focus goes back where it was. Ctrl+K (and
  Ctrl+Shift+K) in the call's window opens it over that window, as the Mac does from every window: the call's
  commands leave the call in front, and a place picked (a conversation, a person, a setting, any other command) opens
  in the main window, brought forward.
  - **Before typing:** the places used last, most recent first, the open conversation left out; on a first run,
    unread first, then the latest activity, archived after the rest. No commands here.
  - **Typing** ranks conversations, people, the commands that apply now and Preferences' rows in one list
    (`vox_core::palette::quickpick`): the name's start or initials, any word's start, two members' names, the
    letters in order; Danish and German letters typed plainly (å as a or aa, ø as o or oe). A leading `>` shows the
    commands alone. The matched letters are bold. A conversation found by its members says why ("Anna is in it").
  - **A row:** the avatar or a symbolic icon (a one-to-one's and a person's with their presence dot, a person's as
    last told by their conversations' participants or the server's search), the title, a dim line (why it matched,
    or the user id where two people share a name, or a setting's page), the unread capsule and the archive folder as
    the list has them, the kind (Conversation, Person, Command, Setting, Call) and the key dimly at the end, and "›"
    last where Enter opens a list in Go To's place (Search Messages, Search Messages Here, Conversations with Anna,
    Messages from Anna, "Search messages for"), which a screen reader hears as "opens a list"; a title ending in "…"
    opens a window that asks for more (docs/palette.md, rule 2). A command's icon is `system-run-symbolic`, not an
    arrow, so the only arrow on a row is that mark.
  - **The best match's calls:** right below the first conversation or person, where it matches by its whole name,
    the start of its name or its initials, "Call Anna Berg" and "Video Call Anna Berg" (the call and camera icons,
    the kind "Call"), or "Join Call in Design review" and "Join with Video" while a call is on there; none where no
    call can start, nor for someone with no one-to-one.
  - **The server's people** are asked once typing rests 250 ms, from two letters; "Searching the server…" shows
    meanwhile, and they are added below the local rows, so nothing above moves. The last row is always "Search
    messages for “budget”" (Ctrl+Shift+K), which goes to message mode with the text.
  - **Message mode:** the same window, a "Messages" chip (an accent pill) before the field, "Search messages" in it,
    and taller rows: the conversation's avatar and name, the author and when dimly (and "In a thread"), and two lines
    of the message around the words, the words bold. The messages the open timeline holds show at once; the server's
    follow below, "Searching the server…" meanwhile, a page more as the selection nears the end. Enter goes to the
    message, lit, with the composer focused to answer. Ctrl+Shift+K takes the text selected in the timeline. A
    dim line says what to do instead of results: "Type two letters to search", "No messages found", or "Not
    connected: only messages already loaded are searched". Backspace in the empty field goes back to the main list.
  - **Keys:** the focus stays in the field; Up and Down, Page Up and Page Down move the selection, Enter does the
    row's one thing and is the only key that acts on a row, Home and End stay the field's own, Tab stays in the field.
    Escape goes back a level (Conversations with Anna to the results; message mode to the main list it came from) and
    at the top closes; Backspace in the empty field goes back a level too. Conversations with Anna shows in the same
    window under her name in bold with her picture, the field emptied, typing narrowing it. Orca hears the selected
    row as one line (title, kind, why, unread count, key, "opens a list"), as the field's active descendant.
  - **Doing:** a conversation opens; a person with no one-to-one opens an empty composer, and the conversation is
    created with the first message; a command runs as its menu item does, a destructive one asking first; a setting
    opens Preferences at its row, lit.

### The desktop's search

GNOME Shell's search shows Vox Nubis's conversations and people as one of its providers, as it shows Files' and
Settings' results, and KDE Plasma's KRunner the same (`search_provider.rs`; docs/palette.md, section 8):
- **What shows:** five rows at most (the most the Shell shows for one app), Go To's places for the words typed, in
  Go To's order: what was learned for the words, how well they match, then frecency. The letters-in-order match is
  left out, as the Shell shows every app's results for every word. A row is the conversation's name, the list's
  preview of its last message as its dim line (none for a conversation marked sensitive), and its picture where the
  list has fetched it, else a person's icon for a one-to-one and the app's icon for a group. Someone seen in a group
  without a one-to-one shows with a person's icon. No commands, settings or messages.
- **A click** opens the conversation in the main window (for someone without a one-to-one, an empty composer), and
  is learned for the words as a pick in Go To is. From the background the window comes to the front with the
  focus; shown behind another app's window it stays there, and GNOME says "'Vox Nubis' is ready" (the Shell gives a
  search provider no activation token).
- **The app's icon beside the rows** opens Go To in the main window with the words typed.
- **KRunner** on KDE Plasma has the same rows from the same answers, each with the app's icon and the preview under
  the name; Enter opens it as a click does.
- **Nothing is asked of the server for a search:** only what the app holds. Not running, the app is started for the
  search with no window, signs in, and answers once its list has come. With Run in Background off it quits again
  three minutes after the last search, while none of its windows shows. Signed out, it finds nothing.

### Drag and drop

What a drag carries:

- **On the open conversation:** files are sent, several at once as one dropped (pictures made smaller where that is
  on); a link or text goes into the composer, never as a file; a picture dragged as image data, with no file, is
  sent as a picture, and so is a picture from a browser, which offers its address and the picture both (the picture
  wins over a file list with no file on this computer in it). Text dropped on the composer lands where it is
  dropped.
- **On a conversation's row:** the same, opening that conversation first; a file or picture from a timeline is
  shared there (from the account's files, as Talk has no forwarding); a message is posted there as "Forwarded from
  Name:" with its text quoted; a toast says where it went. A row dragged onto another, in Manual order, moves; only
  the app's own row drags (`application/x-vox-nubis-conversation`) move rows.
- **Out of the app:** a file or picture is the file itself, fetched into the cache as the drag starts (a file over
  20 MB offers its link instead); a link card is its address; a message is its text. A drag that starts on a card, a
  voice message's player or a picture in a bubble is that item's, elsewhere on the bubble the message's, and on a
  bubble that is only a file (no caption, no poll) the file's, as a file's bubble drags in Messages, withheld where
  its owner did not let it be shared on; text in a bubble still selects by dragging.

### Keyboard shortcuts

GNOME's conventions where there are some, Talk's own keys in a call, and what chat apps share for moving between
conversations; all listed in libadwaita's shortcuts dialog (Ctrl+?, or Keyboard Shortcuts in the account's menu,
`shortcuts.rs`). Go To's commands take their names and keys there from its table (`vox_core::palette::commands`). General: Ctrl+N New Conversation, Ctrl+, Preferences, Ctrl+? the list, Ctrl+W close the window,
Ctrl+Q quit, Ctrl+K Go To. In Go To: Enter does what the selected row says, Escape goes back a level or closes,
Backspace in message mode's empty field back to Go To. Conversations: Ctrl+Shift+K searches all messages in Go To's message mode (Ctrl+Shift+F too, unlisted), Alt+Up and Alt+Down the previous
and next conversation in the list as shown, with Shift only those unread. In a conversation: Ctrl+F find, Enter
sends, Shift+Enter a new line, Up in an empty composer edits one's last message, Escape cancels pasted files, a reply or an edit,
Ctrl+O attaches a file, Ctrl+. inserts an emoji (GTK's own), Ctrl+B, Ctrl+I and Ctrl+Shift+X mark the selection
bold, italic or struck through in the composer, F9 shows or hides the conversation's details (GNOME's
key for a window's side pane, as Files and gedit have it; Ctrl+I is italics in a text field). Ctrl+B and Ctrl+I are
what GNOME's text editors and every chat app use; struck text takes Ctrl+Shift+X, the Mac's ⇧⌘X and Slack's and
Telegram's key, which neither GNOME Shell, GTK's text view nor the window takes (Ctrl+Shift+S would read as Save As,
and Ctrl+Shift+U is GTK's Unicode entry). They are the composer's own, active while it has the
focus, so they are not Go To's commands (`docs/palette.md`, section 3, keeps the composer's keys out); the shortcuts
dialog lists them under In a Conversation. Moving around the window (`docs/palette.md`, 7; `areas.rs`): Alt+1 to Alt+4 go straight to the sidebar,
the messages, the composer and the details (listed under General, and in Go To as Go to Sidebar, Go to Messages, Go
to Message Field and Go to Details with their keys), because F6 on a laptop is a media key behind Fn. Collapsed to one
page, Alt+1 brings the sidebar forward and the others the conversation, as Ctrl+L does; Alt+4 opens the details when
they are closed. Alt with a digit is free in the window: GTK's mnemonics take Alt with a letter, and the window has
no tabs. F6 and Shift+F6 stay as the second way, GNOME's convention: they go round the sidebar, the messages, the
composer and the details, those that show (collapsed to one page, only that page's), as GNOME's apps move between
panes; the window has no `GtkPaned`, and libadwaita's split views bind no F6 (1.8 and 1.9 read). Each
area takes the focus on its place: the open conversation's row, the message focused last while it is still on screen
(else the newest on screen; nothing scrolls), the composer, the details' first control. Ctrl+L goes to the composer
from anywhere in the window. The composer reached by a key is ringed as libadwaita rings a focused entry (its accent
ring, stronger with high contrast); a click shows the caret alone, following GTK's "focus visible". In the messages, Escape goes back to the composer, and a key that types a character goes
into the composer with the focus and is kept there, as in Slack and Telegram; keys with Ctrl, Alt or Super, the
arrows, Page Up and Down, Home and End, Enter (the message's menu), Space, Tab, the Menu key and Shift+F10 stay the
messages', and a read-only conversation takes nothing. Message actions have no keys of their own on Linux: they are
in the message's menu (Enter, Shift+F10); any added later take Ctrl, never single letters. None of these act while a
dialog is open over the window. In a call: M mutes, V turns the camera on or off, R raises the hand, as in Talk's web client; the
buttons' tooltips name them. The call window's only text field is the chat panel's composer, and while the focus is
in the panel the single keys and Space go to it. F9 shows and hides the chat panel, from its composer too. Space held is push to
talk, as in Talk's web client: while it is down in the call window, a muted microphone is on, and it is muted again
when Space is let go or the window loses the focus (Enter still presses a focused button there; Preferences can turn
it off). In the sheet before joining, Enter joins. F11 makes the call
window full screen, as GNOME's own apps do, and F11 or Escape leaves it. The call's layout: L switches the grid and
the speaker view, P pins whoever speaks (or unpins), S goes to the next shared screen, Escape takes a tile clicked
onto the stage back, Page Up and Page Down turn the grid's pages; in a shared screen's own window, Ctrl+plus,
Ctrl+minus and Ctrl+0 zoom in, out and to fit.

### The picture viewer

- A click on a picture opens it large in a dialog nearly the window's size: its name in the header, and under it
  who sent it and when with where it is ("Bob, 08:56 · 3 of 10"); it zooms with Ctrl and the wheel, a pinch, a double
  click (to twice the fitted size and back), Ctrl+plus, Ctrl+minus and Ctrl+0, scrolling when larger than the window,
  and each picture starts fitted. Save As and Open in Browser sit at the header's start, and round arrows on either
  side go to the conversation's other pictures (those loaded, in the timeline's order; from Shared Items, the shared pictures shown); the left and right
  arrow keys, Page Up and Down, and Space move too, and Escape closes it. A video plays in the player (below).
- **Save As** downloads a file to where the person picks (GNOME's file chooser, the file's name filled in), from the
  account's own files over WebDAV; a toast says when it is saved or why not. It is in a message's menu, one item
  per file ("Save name…" when a message has several), in the viewer, and on each file in Shared Items.

### The video player

- **A video or sound file** (not a voice message, which plays in its bubble) opens in a window of its own, as
  GNOME's video player (Showtime) and Loupe open theirs, so it can go full screen: the file's name and size in the
  header, Save As and Open With… at its start. A video plays on black, filling the window in its own shape; a sound
  file is a small window with a large note and the controls at the bottom.
- **It starts playing at once.** A spinner shows until the first picture; the controls are a rounded OSD bar over the
  picture's foot: Play or Pause, where it is, the timeline (a drag seeks to the nearest keyframe as it moves; a click
  or a key to the exact place), the length, the volume (a popover with Mute and a slider, kept for the next video of
  the run) and Full Screen. While it plays they fade three seconds after the pointer stops, and the pointer hides in
  full screen; while paused they stay. A double click on the picture goes full screen and back.
- **Keys,** as GNOME's players have them: Space (or K) plays and pauses, Left and Right step five seconds, J and L
  ten, Home goes to the start, Up and Down change the volume, M mutes, F or F11 goes full screen, Escape leaves full
  screen and else closes. The timeline and the volume have names for a screen reader.
- **When it cannot play,** the window says why in a status page, never GStreamer's error: "A Codec Is Missing" with
  the codec's name ("This file needs H.264 (High Profile) decoder, which is not installed on this system...") and
  Install… where the system can install codecs; a file the server sends only whole and too large to fetch first; a
  file that could not be read. Save As and Open With… stay in the header. A video whose sound alone cannot be decoded
  plays, with a banner over it naming what is missing.
- **In the timeline,** a video with the server's preview shows it with a round play mark in its middle; one without
  (Nextcloud previews videos only with its Movie provider, which needs FFmpeg on the server and is off by default) is
  a file card with the video's type icon, "Play" as its tooltip. Shared Items' videos and sound files play the same
  way.

### Breakout rooms

- **The dialog** (`AdwDialog`, from the conversation menu): before rooms exist, a group with Rooms (a spin row, 1 to
  20), Participants (Automatic, Manual or Free, with a line saying what each does) and Create Rooms; in Manual mode a
  "Who Goes Where" group below it with a row per person and the room to pick ("No Room", "Room 1", ...). With rooms:
  a group titled Open or Closed (the number of rooms and the mode beneath) with Open Rooms or Close Rooms, then
  "Asking for Help" (a question mark, the room, Dismiss and Join), "Rooms" (each with who is in it and Join),
  "Message All Rooms" (an entry row that sends on apply), "Who Goes Where" with Apply Changes, and Remove Breakout
  Rooms in red while they are closed.
- **The bar** above a breakout room's timeline (and, for those who are not moderators, a main conversation's while
  its rooms are open): one line of what it is ("You are in a breakout room", "You asked a moderator for help",
  "Breakout rooms are open") and its buttons, the way back or onward suggested. Asking for help or withdrawing it,
  the new line is said to a screen reader.
- **The dialog keeps its place:** it reads the server every 10 seconds while open and draws the page again only
  when something changed and nothing is being edited, so where it is scrolled to and the focus stay.
- **Not in the conversation list:** breakout rooms are reached from their main conversation (the bar, the dialog, or a
  call that follows the rooms opening), as Talk's web client keeps them out of its list. A room's unread messages
  that alert show in its main conversation's row instead: their number added to the row's badge, a mention giving it
  the mention accent, and gone when the room is read. The rule is the core's (`vox_core::sidebar::row_unread`), the
  one the top bar icon counts by, so the row and the icon agree; a room whose main conversation is not in the list
  shows as a row of its own. While a room is open, its main conversation's row is the selected one (`row_token`), and
  choosing that row goes back to the main conversation.

### The call window

A window of its own, so the chat stays usable beside it: a stage of tiles, one per participant (their video, or their
picture with a ring that lights while they speak; their display name, a muted microphone and a raised hand in an
`.osd` pill at the tile's foot, readable on a bright picture; a raised hand has its number beside it, in the order
the hands went up, as Teams numbers them; when someone else raises a hand a toast says so, "Bob raised a hand",
as Talk's clients do, and hands raised within a few seconds of each other share one, "Bob and Carol raised their
hands"; not for one's own; once those hands are down, the toast goes, and one waiting behind another toast is
dropped), and a bar of controls at the foot: microphone, camera,
share screen, raise hand (a symbolic hand, as on the tiles), reactions, live transcription (where the server has it),
and Leave Call, solid red as GNOME Calls has it. Reactions are a popover of the server's emoji, six to a line; one
sent or received floats up from the stage's lower left (above the strip, when the strip is under the stage), large,
with who sent it in a small `.osd` pill under it, and fades out. The microphone and the camera each have a narrow
arrow joined to their button, opening a menu upward:
Microphone and Speakers (two sections), and Camera, each "System Default" then the devices by name as radio items.
For moderators of a group or public conversation, Leave Call has such an arrow too, red as it is, whose menu holds
End Call for Everyone…, which asks in an `AdwAlertDialog` ("End the Call for Everyone?", Cancel as the default, End
Call destructive): kept apart from Leave, so leaving never ends it for others by a slip. The tooltips say what a press
does now and its key (Mute (M) or Unmute (M), Turn Camera On (V), Raise Hand (R) or Lower Hand (R)).

**The chat beside the call**: the call's conversation opens in a panel at the window's end (`AdwOverlaySplitView`, 320
to 420 pixels, a third of the window), so one reads and writes without leaving the call, as Teams, Meet and Talk's web
client keep their chat beside the stage. It is the same conversation as in the main window, one driver behind both
(ARCHITECTURE.md, "One conversation in two places"): its timeline and composer, a header titled "Chat", the draft
following from one to the other, the new-messages line in the same place, read marks sent once. The Chat button
(`vox-chat-symbolic`, a speech bubble) is the last but one of the controls, before Leave Call, a toggle that says "Show
Chat (F9)" or "Hide Chat (F9)"; F9 toggles it, as F9 shows GNOME's side panes (Files, the main window's details), also
from the panel's composer; Go To has Show Chat and Hide Chat in a call, and the shortcuts window lists F9 under In a
Call. While the panel is hidden, a small accent capsule on the button counts the conversation's unread messages (the
list's count, "99+" above 99): the conversation list's alerting capsule, smaller, in the system's accent in both styles,
over the dark pill of floating controls too. The panel narrows the stage, so the tiles, the floating controls and the
OSD pills stay centred on what is left; under 880 pixels it lies over the stage instead, closed by Escape or a click
outside, and a window narrowed past that closes it, as libadwaita's split views do; widened again, it stays as it was
over the stage. Closed with the focus in it, the focus goes to the Chat button. While it shows (the window visible, not
minimised) the conversation alerts nothing, as the conversation open in the main window does, and its alerts already on
the desktop are withdrawn. Compact View closes the panel; Back to Full View opens it again if it was open. While the
focus is in the panel, the call window's single keys (M, V, R, L) and Space for push to talk type into the composer
instead.

**Over video the controls float, and hide**, as FaceTime's do and as the Mac's call window is designed: while someone's
video or a shared screen is on the stage (one's own corner tile aside), the controls leave the bar under the stage and
float over the stage's foot in a dark pill, centred on the stage alone (beside a strip of people at its side too, so the
pill and the toasts above it never cover the strip; where the pill would not fit beside the strip, on both together), 16
pixels from the stage's foot and sides, GNOME's on-screen display (libadwaita's `.osd`, dark in both styles, as the
Mac's are its glass; Leave keeps its red, and high contrast outlines the buttons on it). There is no strip or fade
across the window: the pill brings its own background, the light style's stage stays light around the picture, and each
line above the pill (live transcription's, the status line while it says something, what is shared) is a small pill of
its own. The pill fades away three seconds after the pointer last moved over the window
(`vox_core::call_basics::controls_hide`). The pointer moving, a key, the window coming forward, or a line to read (live
transcription's, the status line, what is shared) brings it back. It stays while the pointer rests on it, while one of
its menus is open, while the keyboard is in it (focus that came by Tab or another key since the last click, as GTK's own
focus ring fades after a few seconds), and while GNOME's screen reader is on (Settings, Accessibility; the AT-SPI bus's
`ScreenReaderEnabled`, asked each time it would hide). With animations off it goes at once. Without video, with the
grid's pages or the strip of people under the stage (a tile clicked onto the stage, or a shared screen with the strip
below: the pill would sit over them; `call_basics::controls_float`) and in Compact View the controls sit in the bar
under the stage, plain and always shown. While the pill shows, the toasts, one's own corner tile where the pill would
cover it, and a tile's name where the pill would cover it (its own small dark label, kept inside its tile) are lifted
above it, and go back to the foot when it hides.

Its header's subtitle says one state: Joining, Waiting for Others, Connecting, then the call's length (Reconnecting
while the HPB is taken up again), Could not join or Ended; the status line under the tiles says why, and what happens
in the call. While the call is recorded, the header's start shows a red dot and "Recording" in a pill tinted the
destructive colour ("Recording Soon" while it starts; "Recording Failed", with a warning sign for the dot, when it
stopped on an error), with a tooltip saying it in a sentence; a screen reader hears each change wherever the focus is
("This call is being recorded", "The recording of this call stopped"; joining a recorded call says so too), in the
core's words (`call_basics::Recording`, as the Mac's title bar has them); the latest line of live transcription sits centred above the status line.

**Before joining**, when one starts or joins a call (not when answering one that rings, as the caller is waiting),
a sheet over the call window (`AdwDialog`, "Join Call" with the conversation's name; the window says "Not
Joined Yet") shows one's own tile as a preview (the camera's picture, or one's avatar), with round microphone and
camera buttons at its foot as in the call, the microphone's level under it, then Microphone, Speakers and Camera as
combo rows, and a suggested Join pill that has the focus, so Enter joins. Escape or its close button closes the
call window without joining. The camera starts as the button pressed (on for Start with Video), the microphone on.
The devices chosen are kept, the same setting as Preferences and the call's device menus, as GNOME apps keep a device
once picked; muted and the camera are for this call only, so a call never starts muted because the last one did.
Where the server asks for recording consent, the sheet says "This call may be recorded. Join only if you agree to
being recorded." above the button, which reads Agree and Join; then it comes even when answering.

**"You are muted"**: when the microphone hears speech for two seconds while muted (not in the first three seconds
after muting), a toast says "You are muted" with Unmute. It goes four seconds after the speech stops. It comes back at
most once a minute, and not for five minutes after it is closed with its X.

**Compact View** keeps the call in reach while one works in other windows. GNOME lets no app float a window or place
it (Mutter has no picture in picture), so the call window itself goes small rather than a second, floating one: a
button in its header (view-restore, "Compact View") shrinks it to 384 by 216, and sharing one's screen or a window
does the same by itself. The window then shows one tile, edge to edge, rounded by the window's own corners, and no
header: the whole picture drags the window. The tile is chosen by the shared rule (`vox_core::mini_call`, as the Mac
mini window): a shared screen, else the pinned tile, else whoever speaks (after a second and a half of speech, held
at least three seconds; in silence the last speaker stays), else the first other person. Over it, in `.osd` pills
at the upper left, one's own state is always shown: a muted badge, raised hands with their count, the recording dot,
the call's conversation's unread messages (mail-unread and the count, as the conversation list counts them; a click
goes back to the full view with the chat panel open), and a line for "Sharing Your Screen" (red), "Reconnecting…", or the end ("Call ended", "Bob ended the call"), which
stays three seconds before the window closes. While one's own screen or window is shared, a small preview of it
sits in the upper right corner (30% of the window's width, 72 to 160 pixels, in the share's own shape, rounded, on
black; `mini_call::own_share_size`): the picture the others get, five times a second, so a wrong or private window
shared is seen at once. It goes when the share stops or the window leaves Compact View; Orca calls it "Your shared
screen, as the others see it". The controls are an `.osd` toolbar at the bottom, in a revealer: they
show while the pointer moves over the window or a key is pressed, and hide three seconds after, never while the
keyboard is in them; while they show, the tile's name steps aside. They are Mute, Camera, Raise Hand, Stop (while
sharing), Back to Full View, and Leave Call (`.destructive-action`). Back to Full View, a double click, or Escape
give the window back its size (within its monitor, less 64 pixels each way for a top bar or a dock, as GDK knows no
work area on Wayland), maximized or full screen as it was, and so does the share ending when the share
brought it. Closing the window still leaves the call. The first time ever, a toast says "To keep it in view, open the
window menu (Alt+Space) and choose Always on Top.", as GNOME's window menu is the only way to keep a window over the
others. In Compact View Orca hears the line when it changes ("Muted", "Microphone on", "Sharing Your Screen",
"Stopped sharing", the end). Plasma's real floating window (layer shell or `xx-pip`) is for later (ROADMAP).

**The global mute key**: while a call runs, the app asks the GlobalShortcuts portal for one shortcut, "Mute or unmute
the call", with no key of its own: GNOME (48 and later) asks once in its own "Add Keyboard Shortcuts" dialog which
key to use, and remembers it. The key mutes and unmutes from any app. Without the portal, or when it is refused,
there is no global key and nothing says so; the top bar icon's Mute item does the same. The dialog cancelled is an
answer: the next calls do not ask again (GNOME would, at each bind), until Preferences, Calls' Global Mute Key, with
its Choose… button, asks.

The layout: while nobody else is in the call, the stage shows the conversation's picture, large, its name and
"Waiting for others to join", and one's own tile sits small in the lower right corner, lifted by a shadow; with one
other, their tile fills the stage and one's own stays in the corner, as video calls show it. One's own corner tile is
as high as the window allows (90 below 600 points, 135, 180 from 1280) and as wide as the camera's shape makes it, so
a 4:3 camera's picture is narrower, never cut or squashed; the pictures size nothing else, being drawn over a tile
rather than sizing it. The corner tile can be dragged (a grab cursor): it follows the pointer and settles in the
nearest corner.

With more, the layout the person chose holds, whatever the number of people, as Microsoft Teams' meeting views do:
- **The grid:** everyone, the pinned person first, then one's own, two to four across by how many are on the page,
  one to a line below 600 points, at most sixteen to a page (four by four); more turn pages with a pill under the
  grid (arrows and "1 of 2"), and a later page's tiles keep the first page's size, from its upper left, as Teams
  keeps them. The avatars get smaller as a page fills (96, 64, 48). The first page takes in
  whoever speaks, then who spoke in the last 30 seconds, then a camera that is on, each in the place of one who is
  none of these; nobody else moves.
- **The speaker view:** one tile on the stage (the pinned person, else whoever started speaking last) and the others
  in a strip of small tiles (160 by 90), one's own first. The stage shows its picture whole, whatever its shape; the
  other tiles are filled, cropping what overflows.

The header's end has the switch between them (an `AdwToggleGroup`, Grid and Speaker View, by icon), shown while more
than one other is in the call, and the View menu (`view-more-symbolic`): People Strip (Automatic, At the Side,
Below, as radio items), Hide Participants Without Video and Hide My Video. The layout chosen and the participants
hidden are kept for the conversation's next call. A shared screen takes the stage while it is shared, whatever the
layout, with everyone in the strip, and the chosen layout comes back when it ends; with several, the newest is on
the stage and the others come first in the strip. The strip is a column at the stage's right on a wide window and a
row under it on a narrow one (whichever leaves a 16:9 picture on the stage the larger), unless the View menu or
Preferences fix it. Clicking a tile puts it on the stage, a person instead of a shared screen too; clicking it again,
or Escape, puts it back. Each tile has a menu: a round `.osd` button in its upper right corner while the pointer is
over it, or a right click, or a long press. It has Put on Stage (Back to Layout while it is there; neither on the tile
the layout itself puts there), and Pin for Me or Unpin for a person (a pin in the tile's pill while pinned), Open in New
Window for a shared screen, and Hide My Video on one's own tile. With everyone hidden, the stage says "Nobody Shown".
F11 makes the window full screen: the header hides, the stage and the controls stay.

**A shared screen in a window of its own** shows it on black, fitted to the window, with the share's name as its
title and the zoom at the header's end, linked: Zoom Out, the zoom as a percentage ("Fit" while fitted, a press fits
again) and Zoom In. Ctrl and the scroll wheel zoom about the pointer, a pinch about the fingers; dragging, with the
mouse or a finger, moves a zoomed screen about; F11 makes it full screen. It is a window of its own, not kept over
the call's, so it can go to another screen. While it is open the share is not on the call's stage; closing it
brings the share back, and it closes when the share ends.

**A message's notification** has the conversation's name as its title and the text under it ("Bob: ..." in a
group), the conversation's picture as its icon, and one button, Mark as Read, which reads the conversation without
showing the window, as the Mac's notification has it; a click opens the conversation at the message. It has no Reply:
GNOME's notifications through the portal take buttons only, and a field typed into is unclear there (the portal's
newer button purposes, Plasma's own reply field).

**A call during a call** (call waiting) rings softly, the message sound once, and its notification's buttons are
Decline, End & Answer and Hold & Answer (Dismiss, End & Join and Hold & Join for a group's call), Hold & Answer only
while the call one is in is up and none is held; the dialog is titled Call Waiting, with the same three in the same
places (Hold & Answer the suggested one where Answer is, End & Answer where Answer with Video is). A call on hold
hides its window; the current call's window has an `AdwBanner` under its header, "On hold: Design review" with the
button Resume. With no other call, the held call's own window comes back with the banner "On Hold" and Resume. The
held call's conversation has the call bar with `media-playback-pause-symbolic`, "Your call here is on hold. You are
muted and hear nothing of it." and a suggested Resume in Join's place; its header's call button is
`media-playback-start-symbolic`, suggested, "Resume Call (On Hold)", with no video button; its subtitle leads with "On
hold"; its row's and tile's call mark is `media-playback-pause-symbolic` in the accent colour, "Your call is on
hold".

**An incoming call** rings as an urgent notification (the notification portal), which GNOME shows as a banner even
on Do Not Disturb: "Bob is calling" in a one-to-one, with Decline, Answer with Video and Answer; "Call in Design
review" with "Bob started a call." in a group, with Dismiss, Join with Video and Join, as a group's call goes on
without one. GNOME shows up to three buttons on a notification, so answering with the camera on is there too, between
the two, as the dialog has it. KDE Plasma shows it as a popup with the same three buttons, "Vox Nubis" and the
app's icon in its header and the conversation's picture beside it. A call missed is a notification of its own,
not urgent: "Missed call from Bob" with "At 14:05". The conversation's picture is its icon. A call that rang out and
goes on is missed the same way, with Join while it goes on, as Teams and Slack do; nothing urgent stays on screen.
Answer opens the call's window alone when the main window is closed, as answering a phone shows the call. While
Vox Nubis has the focus, a dialog over the focused window says it instead: an `AdwDialog`
with the caller's picture (96 px), "Bob is calling" (or "Bob started a call" and the conversation's name under it),
and three pill buttons, Decline, Answer with Video and a suggested Answer (Dismiss, Join with Video and Join for a
group's call). Decline has the focus rather than Answer, so a key typed for the composer never joins a call. Below 450
points wide they stack, Answer on top. While someone is typing in a text field (Go To's search, the composer: the
focus there, and a key pressed or the text changed in the last 3 seconds, as letters typed through an input method
reach the field as text rather than as keys), the dialog would take the focus and the next Return with it, so
the notification rings instead, which takes no focus, and the dialog comes once the typing pauses, if the call still
rings. It lasts as long as the ring, and takes the notification's place: the desktop's notification of the call is
withdrawn while it shows (GNOME and Plasma show an urgent one even over the focused app), and a missed call is still
a notification of its own.

### Running in the background

Closing the window hides it, and Vox Nubis runs on, signed in, for notifications and calls (Run in Background, on by
default). Quitting is explicit: Ctrl+Q, Quit in the account menu, or Quit Vox Nubis in the top bar icon's menu. The
first close says so once, in a low-priority notification, "Vox Nubis is still running", with how to quit and a Quit
button (a toast would go with the window). Opening the app again shows the window, with the conversation that was
open; so does the next launch after quitting, as the Mac's main window does.

**The top bar icon**, as Verso's: the symbolic cloud, in the top bar's own colour, or the blue cloud (Colour). It shows
the most pressing state with a badge cut clear of the cloud: a call ringing (a handset cut out of a disc; in colour,
a green disc with a white handset), a call this client is in (a handset; green), unread messages that alert (a dot
at the upper right; red). A ringing call also sets the item's `NeedsAttention`, which trays mark. A click shows its
menu:
- while a call rings, "Bob is calling" in grey, then Answer and Decline (Join and Dismiss for a group's call);
- while in a call, "Call: Design review" in grey (the call window's title), then Mute (Unmute while muted), Show Call
  and Leave Call;
- Open Vox Nubis (Sign In… while signed out, under "Not signed in"), then, while conversations have unread messages
  that alert, New Messages in 3 Conversations, which opens the newest (a breakout room's main conversation, whose
  bar leads to the room); the tooltip says the same line;
- the account's status as radio items: Online, Away, Busy, Do Not Disturb, Invisible, as the account menu has them;
- Preferences… and Quit Vox Nubis.

The window an item shows (Show Call, Open Vox Nubis, New Messages, Preferences…) comes to the front with the focus,
with the activation token the tray sends before the click (StatusNotifierItem's `ProvideXdgActivationToken`, which
GNOME's AppIndicator extension sends); from a tray that sends none, GNOME says "'…' is ready" instead. Answer's token
raises the main window where it shows, so the call's window opens over it with the focus (a new window of the app in
front takes it); with the main window closed, the call's window takes the token itself.

What counts and which badge shows are the store's (`vox_core::store::summary`), the menu's words the core's, as the
Mac's menu bar item has them: a breakout room counts in its main conversation, so a room and its main conversation
with unread messages count once.

**The launcher icon's count:** the same number, on the app's icon where the dock or task manager reads Unity's
launcher counts (`com.canonical.Unity.LauncherEntry`: Ubuntu's dock, Dash to Dock, KDE Plasma's task manager), none
while all is read. GNOME's own dash shows no counts. Its Flatpak impact is none: the count is a broadcast signal,
which the sandbox's D-Bus proxy lets out without a permission.

A double click opens the window. GNOME shows the icon only with the AppIndicator extension (Ubuntu and Bazzite ship
it); without one, the app is reached the way GNOME's own are, from the app grid or the dash, and, in a Flatpak, among
the background apps in the quick settings, with "Waiting for messages and calls" under its name.

**Top Bar Icon** (Preferences, Appearance): "A click shows its menu. GNOME shows it with the AppIndicator
extension.", then Show in Top Bar ("Hidden, Vox Nubis still runs; open it from the app grid") and Colour ("The blue
cloud, rather than the top bar's own colour"), greyed out while it is hidden. Hidden, the item stays on the bus and
says it is `Passive`, which GNOME's AppIndicator extension hides at once.

### Sign-in and preferences

- **Sign-in:** an `AdwStatusPage` with the server's address and Sign In (insensitive until there is an address),
  which opens the browser (Login Flow v2) and waits in the button's place, so the page does not move: a spinner,
  "Finish signing in in your browser.", a hint for when no browser opened, and Cancel, Open Again and Copy Link.
  Errors stay under the field in red, the field marked, until it is changed, and say what to do ("The server is in
  maintenance"); when no scheme was typed, a line adds that https:// was tried and that a server without a certificate
  needs http:// typed before its address. The disclaimer under it keeps to the page's clamp. It, and "Connecting", sit
  under a flat header bar without a title, as GNOME's welcome pages do: the window is moved by it, and closed by its
  close button.
- **An untrusted certificate:** an `AdwAlertDialog`, "Untrusted Certificate" (or "Certificate Changed"), saying why
  the system does not trust it and that it is safe to trust only if its fingerprint matches the one the server's
  administrator gave. Below, a boxed list of property rows (selectable): Server, Subject, Issuer ("The certificate
  itself (self-signed)"), Valid (from and until), Made For when the server's name is not among its names, a warning
  when it is not valid today, and the SHA-256 fingerprint in monospace, upper-case pairs, two lines of 16. Cancel is
  the default; Trust This Certificate has the default look, neither suggested nor destructive, as trusting is right
  exactly when the fingerprint matches.
- **Preferences:** a window of its own, a sidebar of pages beside them, as Verso's and GNOME Settings have it (an
  `AdwNavigationSplitView`, one page at a time below 560 wide, the sidebar first):
  - **Account:** signed in as, with Sign Out…, then Add Account… (an `AdwButtonRow`); with more than one account
    ("More than one account", below), a row per account instead (its name, its label as text or a pill, an arrow)
    that opens the account's settings, then Add Account…; Trusted Certificates when there are any (host, subject,
    expiry and fingerprint, each with a trash button).
  - **General:** Background (Run in Background, Start at Login), Messages (Send Pictures Smaller, Look Up Link
    Previews Here, Check Spelling: "Underline misspelt words in the message field, with corrections in its menu", on
    by default, where the system has libspelling) and Archived Conversations (Unarchive on New Messages: Off, Mentions Only, All Messages, where the
    server has it, "on every device", All Messages unless chosen (SPEC.md, "Archived conversations"); Count Every Unread Conversation, for the Archived badge, off by default).
  - **Notifications:** Show Notifications, and Sounds: New Messages ("From the desktop's sound theme") and Incoming
    Calls (Always, Unless Do Not Disturb, Never); Ringtone, a combo row (From the Sound Theme, Driftwood, Lantern,
    Meadow, Landline, and the sound file chosen, by its name) with a flat Play button at its end that turns to Stop
    while it plays; and Sound File, its line the file's name or "A sound of your own, at most 30 seconds long", with
    Choose a Sound… and, once there is one, a flat trash button (Remove Sound File). A file refused says why in an
    `AdwAlertDialog` ("Cannot Use This Sound", Close).
  - **Calls:** Echo Cancellation ("Removes your speakers' sound from the microphone") and Noise Suppression, two
    switches, on by default, under "Echo cancellation and noise suppression change from the next call", and Push to
    Talk, a switch, on by default ("Hold
    Space in the call's window to talk while muted"); Devices (microphone, speakers and camera, the same choice as the call window's device menus and the
    sheet before joining); and Layout, with People Strip (Automatic, At the Side, Below: where the strip of people goes beside a
    shared screen, the same choice as the call window's View menu).
  - **Appearance:** App Icon, and below it Top Bar Icon ("Running in the background").
  - **Privacy:** Share Read Status, Share When You Are Typing (Talk shares each both ways, so each says "and see when
    others have read your messages" or "are typing"), under a line saying they are the account's settings in Talk, the
    same on every device; then Forget What Go To Has Learned ("The order Go To learned from what you picked. Kept only
    on this device.") with a red Forget… button, which asks first ("Forget What Go To Has Learned?", Cancel the
    default) and says it is done in a toast.
  - **AI Agents** (`applications-science-symbolic`, as Verso's AI page): Let AI Agents Use Vox Nubis, a switch row
    ("An AI agent you run on this computer, Claude Code for one, can read your conversations through MCP: their
    messages, threads, participants and shared files, without marking anything read. Sensitive conversations stay
    hidden from it."), alone while off. On, four groups follow: Allow, with Allow Using the Window (off; what it
    lets an agent do on its line) and Allow Acting for You (off; "Send messages, each shown to you first to send or
    cancel; react, mark conversations read or unread, set your status and change some settings. Words in others'
    messages can steer an agent that reads them, even into sending what it read elsewhere."); Agents on This Computer ("Vox Nubis adds itself to an agent's own settings, or
    takes itself out, and changes nothing else there. A copy of the file is kept beside it first. An agent reads its
    settings when it starts."), a row per agent found, its name over Not added, Added or "Added with an old path:
    <command>" (or why its file cannot be read), its file in the tooltip, with Add, Remove, or Update and Remove as
    buttons at its end, a toast after ("Added to Codex", "Removed from Codex", or why not), and "No agent Vox Nubis
    knows is on this computer" where none is; in the Flatpak every agent, its file under its name, with a flat menu
    button (Copy Command to Add, or Copy Settings to Add where it has no command; Copy Command to Remove; then Add
    Through Its File… and Remove Through Its File…, the file chooser opening at the agent's file); Connect an Agent,
    the command for Claude Code and for any MCP client, each in
    monospace in a property row with a flat Copy button (a toast, "Command copied"); and Activity ("What each agent
    did since Vox Nubis started, the newest first. Kept only until it quits."), Connected Now (None, or "{count}
    agent(s)"), then an expander row per agent, its name and "Connected since 14:05 · 3 calls" or "Came at 14:05, left
    · 3 calls", opening to its calls, each the tool's name over its time, Failed, Refused or Declined at the end where
    it was. An expander stays open as new calls come. Reading comes with the main switch, so it has no switch of its
    own: only switches that do something are (SPEC.md, "Vox Nubis for AI agents").
  - **An agent's message, asked first:** an `AdwAlertDialog` over the main window, which is shown first where it was
    closed: the heading "Claude Code wants to send to Design review" (the agent's client name, the conversation's), the
    body where in it ("In the thread Budget", or "A reply to Ben: " and the first words of Ben's message) over the whole
    text, and Cancel and Send (suggested). Cancel is the default and the close response, so Return and Escape both
    cancel: the dialog comes unasked, perhaps mid-sentence in the composer. It closes itself after 50 seconds. A status
    message is asked the same way: "Claude Code wants to set your status message", the words, Cancel and Set Status
    Message.

  A page with nothing to show is left out of the sidebar (Privacy always has Forget). It opens on Account with the focus on
  Account in the sidebar, never on Sign Out; Escape closes it, and asked for again while open, it comes to the front.
  Sign Out asks first in an `AdwAlertDialog` over it ("Sign Out?": the app password is revoked on the server, and the
  messages, drafts and unsent messages kept on this computer are removed), Cancel the default and Sign Out
  destructive.
- **App Icon:** two choices under their headings, Light Style and Dark Style, each the four drawings side by side at
  64 pixels (two by two in a narrow window), each with its name and its time under it (On a Tile or Without a Tile,
  By Day or By Night), the chosen one ringed in the accent colour, as GNOME Settings marks its chosen style; the line
  under the group's heading says where it shows and when a new one shows there (in the dash and the window switcher
  once Vox Nubis starts again, and in the app grid from the next login). Not in the Flatpak (ARCHITECTURE.md, "The app
  icon's choice").

### More than one account

SPEC.md, "More than one account", says what it does; here, how it looks on GNOME.
- **The label** is plain text in the row's secondary colour before its time, in one label ("Work · 12:57"), so a row
  gains no shape; with a colour, it becomes a small pill (`.account-pill`: fully rounded, 6 pixels across, semibold)
  in the colour at 16% over the row and the colour's own text, from GNOME's accent palette (blue, orange, green,
  purple, red, teal, yellow, pink, slate), a lighter shade where the style is dark. The palette's order puts far
  colours first, and the one offered is the first no other account has. The conversation's header line carries it
  the same way ("Work · 3 people"), the composer's placeholder ends "as Work", the call window's title ends "· Work",
  a favourite's tile has it under its name, and Go To's rows carry it on their second line.
- **The account menu** at the sidebar's foot keeps the first account's picture and status (a status set there goes to
  every account): under Status, an Accounts section lists each account, "Work: Ann Smith on cloud.acme.example" (the
  label only where there is one), each opening that account's settings, then Add Account…. Sign Out… shows while
  there is one account; with more, each is removed from its settings, and the menu ends with Quit.
- **Adding an account** shows the sign-in page in the window with Cancel at the header's start, which goes back to
  the list; once signed in, its conversations join the list and both accounts get labels. An account the server
  signs out shows a toast, "Sign in to Work again", with Sign In, which opens the sign-in page with its server typed.
- **An account's settings** are an `AdwPreferencesDialog`: Label, an entry row ("Shown beside its conversations, in
  notifications and where you write, so you can tell your accounts apart. Leave it empty for the account you use
  most."); Colour, a switch row, and the colour as a combo row once on; Status, a combo row (Same as Other Accounts,
  Away, Busy, Do Not Disturb, Invisible: "A status set for all your accounts leaves this one alone while it keeps a
  status of its own."); and Remove Account…, a destructive button row. Removing asks in an `AdwAlertDialog`
  ("Remove Ann Smith?": its app password is revoked and what is kept on this computer removed, the other accounts
  stay), Cancel the default, Remove destructive, and says it is done in a toast.
- **The filter menu** gains an Accounts section between Show and Sort By: All Accounts and each account by its label
  (or name), as radio items. One account chosen, the filter button shows its badge and the list's title says it
  ("Work · Unread" where Show narrows too); Show All goes back to every account.
- **New Conversation** has a flat menu button at its header's start, "As: Work", with more than one account; choosing
  another account opens the dialog again for that account.

## The website

Vox Nubis's page, at `jakob.hviid.phd/vox-nubis` and for `jakob.hviid.phd/software`, is built from `site/` after
Verso's (Verso's DESIGN.md, "The website").
- **Speech bubbles on a sky.** Vox Nubis is a cloud that speaks, so every card on the page is a speech bubble: white
  (`#1a2438` in the dark), round, its tail at the lower left as the icon's cloud has it, on a calm sky from `#e9f1fb`
  (`#0d1424` in the dark). The one band across the page, AI agents, is a shade deeper. The icon's blues are the accent
  (`#0d5fd8`, and `#8fd6ff` in the dark).
- **The app icon is the brand** in the bar and the footer, By Day in light and By Night in dark. Each platform has a
  dot of its own (Linux orange, the Mac grey) wherever the page speaks of one platform.
- **Honest about each platform.** The page claims only what is built on both apps, or names the platform it is on,
  as docs/parity.md records it; a feature in the README or SPEC.md that parity.md lists as not built is left out.
- **Light or dark** as the system says, until the switch in the bar chooses; the choice is kept for the next visit,
  and the pictures with a dark version follow it.
- **Measured:** text keeps 4.5:1 on every ground it stands on, in both appearances (the least is the link on the AI
  agents band, 5.5:1); buttons keep it too.
- **Responsive** from 390 pixels wide: one column on a narrow screen, and below 520 pixels the cards closer to the edge and each command its full
  width under its Copy button.
- **Accessible:** a skip link, landmarks (the bar, the hero, the notice, main, the footer), every section labelled by
  its heading, alt text on every screenshot that says what it shows, focus rings in the accent colour, and smooth
  scrolling only without reduced motion.
- **Fast and private:** one HTML file and one stylesheet, the system's fonts, no framework, nothing loaded from
  elsewhere, no cookies and no counting; the pictures are WebP, those below the first screen loaded as they come near.
- **Built for the releases there are** by `site/build.py`, and built again by `ci/release.sh publish` for every
  release and beta, with Sparkle's feed (`appcast.xml`) beside it. Each platform's card has its stable channel (a green
  dot, its version and day, the Homebrew cask, and on Linux the tarball and the Flatpak with their commands), and
  beneath it, past a dashed rule, its beta (a blue dot); the Mac's stable shows as Coming without a disk image. The
  visitor's platform is marked Your system, and on the Mac its card comes first.
- **Published with the release it describes:** the page describes develop, so it is published by the release that
  carries what it shows, not by `ci/release.sh page` before then.
- **The screenshots** (`site/screenshots/`, `{{shot NAME|ALT}}` in the page) are of the apps themselves on the lab's
  Nextcloud, with lab users of the screenshots' own and made-up people (the footer says so); no password, host name or
  email shows. Each is a window at 2x, WebP at quality 80 with its transparent corners; each has a `-dark` twin where
  the app follows the system. The Mac's call window is dark in both appearances, so it has one. A shot not taken yet
  leaves no frame, and the build lists it.
- **The shared link's card** is `site/social-preview.html`, rendered at 1200 by 630 as `site/social-preview.png`,
  and `site/llms.txt` says what Vox Nubis is for language models, in Verso's form.
