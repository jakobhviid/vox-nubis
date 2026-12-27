# Vox Nubis on the Mac: the design

The design of the Mac app, second draft (December 2026), revised after the UX review (`docs/mac-ux-review.md` and
`docs/mac-ux-principles.md`, on `feat/mac-ux`) and the maintainer's decisions where the two differed. It is the same
product as the GNOME app (SPEC.md, "The window (Linux)"), on the same core (`shared/`), drawn and behaving as a Mac app. Each choice
says why, so it can be argued with. ROADMAP.md, M3, has the steps to build it.

**The mockups** in `docs/mac-design/` are mockups, drawn for this document in HTML and CSS
(`docs/mac-design/src/`, `render.sh` draws them again): Inter stands in for SF Pro, simple drawings of our own for SF
Symbols, Noto's emoji for Apple's, and the Linux tiles for the Mac's app icons (drawn since: DESIGN.md). They show
layout, hierarchy and words, not pixels. The macOS test VM was off while this was written, so nothing here was checked
against macOS 27 itself: claims about macOS that are not from Apple's documentation or Verso's own Mac app are marked
**unverified**, to be checked on the VM before the design rests on them (PRINCIPLES.md, 8).

| Mockup | Shows |
|---|---|
| `main-window-light.png` | The main window: sidebar, a conversation with a call on, the call bar, a pin, a thread, the "New Messages" line, a draft in its row |
| `main-window-dark.png` | The same in dark mode with two accounts (their marks, the composer naming the account), scrolled up (the jump button), the details inspector open |
| `message-menu.png` | A file message's context menu, Remind Me open |
| `settings-general.png`, `settings-appearance.png` | Settings: General, and Appearance with App Icon and the menu bar item |
| `settings-accounts.png`, `settings-audio-video.png` | Settings: Accounts with + and −, and Audio and Video with the level meter and the camera's preview |
| `menu-bar-extra.png` | The menu bar item's menu during a call, and the app's own menu bar |
| `call-grid.png`, `call-speaker.png` | The call window in Grid ("You are muted", a raised hand) and in Speaker View with a shared screen |
| `incoming-call.png` | A ringing call's panel, and a message notification answered in place |

## What decides

1. **The Mac's conventions win over sameness with GNOME** (PRINCIPLES.md, 7). Where GNOME and the Mac differ (a
   header bar's menu or a menu bar, a toast's Undo or ⌘Z, a pushed page or a disclosure), the Mac app does what Mail,
   Messages, FaceTime and Finder do. What it does stays the same: the core decides it (PRINCIPLES.md, 12).
2. **The menu bar holds every command,** each with its key where it has one, dimmed where it does not apply. A right
   click, a toolbar button and a hover bar are shortcuts to it, never the only way (Verso's DESIGN.md, "How each
   platform is used").
3. **The system's own pieces before our own:** Quick Look, the Character Viewer, the share menu, ScreenCaptureKit's
   picker, the camera's video effects, Notification Center, the Keychain, Login Items, Translate, Writing Tools. Each is
   already learned, accessible and maintained by Apple; drawing our own would be worse and more work.
4. **The look of macOS 26 and later** (Liquid Glass) through the standard SwiftUI and AppKit controls, with no
   restyling: the identity is the icon (DESIGN.md, "Principles"). Where this document's mockups and macOS 27 differ on
   look, macOS 27 wins ("macOS 27's look", below).
5. **Kind to the battery** (PRINCIPLES.md, 14): no timers of the app's own where the core has them, nothing drawn for a
   window nobody sees, video on VideoToolbox.

## The app and its build

- **SwiftUI, with AppKit where SwiftUI falls short,** as Verso's Mac app is: the window, the sidebar, the inspector,
  Settings, the menu bar item and the commands in SwiftUI; the timeline and the composer in AppKit (below, each with
  its reason); the incoming call's panel and the call's mini window as `NSPanel`s.
- **The core through `vox-bridge`** (uniffi), built by `mac/build-rust.sh`, as Verso's `verso-bridge` is
  (ARCHITECTURE.md, "The Mac"). What the Mac needs of the core that Linux does not is listed below ("What the Mac
  needs from the core").
- **`dev.hviid.VoxNubis`,** and **Vox Nubis Dev** (`dev.hviid.VoxNubis.Dev`) for builds of one's own, with its own
  Keychain items and container so it runs beside a release.
- **Sandboxed from the start,** with the hardened runtime: network client and server (a call's UDP sockets), camera,
  microphone, user-selected files (read and write), downloads, and the App Group the share extension needs. Signed
  with Developer ID and notarized, in a disk image and the casks, updated by Sparkle, as Verso's Mac app is.
  Sandboxing costs little at the start and keeps the App Store possible; adding it later means finding every file path
  the app assumed.
- **Entitlements that need Apple's provisioning:** the Keychain's access group (the app password, built in step 3),
  Communication Notifications (a sender's picture on a notification, and Focus) and Time Sensitive Notifications
  (important conversations, calls when the panel is off).
- **The time format** is the Mac's own (`Date.FormatStyle`, which follows System Settings' 24-hour choice), where Linux
  reads GNOME's `clock-format`.
- **Words** are Talk's and Linux's, in Apple's title case for menus and buttons, as the GNOME app already writes them.
- **The texts this document quotes are the English.** The app shows them in macOS's per-app language, from the same
  catalogs as Linux (ARCHITECTURE.md, "Translations"): a text with Linux's English takes Linux's translation, and in
  Danish a thing macOS names takes macOS's own word (Indstillinger, menulinjen, Kvikvis, Overførsler), as its menus
  (Arkiv, Rediger, Vindue, Hjælp) do. The menu bar's own menus are nouns as Apple's are (Samtale, Besked, Opkald).

## macOS 27's look

Checked in December 2026 against macOS 27.2.1 on the test VM (Notes, Mail, Messages and Finder beside the app), the
macOS 27.3 SDK in Xcode 27.3, and Apple's Human Interface Guidelines (HIG). The mockups above give the layout; where
they and Apple differ on look, the app follows Apple, as listed here.

- **The window's two surfaces,** as Notes, Mail and Messages draw them: the sidebar is the system's (`List` in the
  sidebar style, flush with the window), the conversation is the text background (`NSColor.textBackgroundColor`:
  white in light mode, near black in dark mode), not the window's grey. The bubbles' tints are worked out over that
  colour (`BubbleColors`), and `Tests/BubbleColorChecks.swift` still passes.
- **The timeline runs under the toolbar,** so the toolbar's scroll edge effect blurs what scrolls under it, as in Mail
  and Notes (HIG, Materials: "Scroll edge effects further enhance legibility"). The table takes the toolbar's height as
  a content inset, so the first row can still be scrolled clear, and the inset's change keeps the view at the foot.
- **The toolbar over a conversation is three groups at its trailing end:** Threads; Start Audio Call with Start
  Video Call; Details (HIG, Toolbars: "Minimize the number of groups ... aim for a maximum of three"; `ToolbarSpacer`,
  macOS 26), with New Conversation alone at its leading end. The two
  call buttons are separate toolbar items sharing one glass capsule; as a `ControlGroup` they drew an empty capsule
  on macOS 27.2 (on develop too). They carry `visibilityPriority(.high)` (macOS 26.1), so they fold into the overflow
  menu last.
- **No window title while no conversation is open** (`toolbar(removing: .title)`), where it was the app's name (HIG,
  Toolbars: "Don't title windows with your app name"), and no Threads or Details either, which would act on nothing:
  hidden (`hidden(_:)`), as the call's buttons are, so the toolbar keeps its items. New Conversation stays.
- **The connection banner and the sidebar's notices are list rows** in the list's first section: a symbol, one line
  and a small button, with no fill of their own, as Mail shows its tips as rows. The yellow card was a custom
  background in the content (HIG, Toolbars: "Reduce the use of toolbar backgrounds and tinted controls"; Materials:
  no glass in the content layer). Settings and the sign-in window show them as their form's first section.
- **The pin bar and the bars over the timeline** stay Liquid Glass, as controls over content, in one
  `GlassEffectContainer` (HIG, Materials: "Use Liquid Glass effects sparingly"; SwiftUI, "Applying Liquid Glass to
  custom views").
- **The composer is Messages' compose field** (step 6): the + button and the Character Viewer's button in glass
  circles at either side of a glass capsule, the reply and edit line and the shelf inside the capsule's glass, one
  shape, not a second strip above it. The mention list is glass too, as a control over the content.
- **Open at Login is asked in an alert,** not a sheet of our own (HIG, Sheets: "Use a sheet only when your modal task
  requires a custom title or custom content presentation"). Open at Login is the default button, Not Now cancels.
- **No default button where the choice deletes or trusts:** Sign Out, Leave Conversation and the untrusted
  certificate have none, so Return does nothing and Escape cancels (HIG, Alerts: "you don't want to make a Cancel
  button the default button. If you want to encourage people to read an alert and not just automatically press Return
  to dismiss it, avoid making any button the default button").
- **Set Status Message's sheet** has a centred bold title over a grouped form, and its buttons in a bar under a
  separator, as Mail's Add Account sheet on macOS 27.
- **Go To** (⌘K) is a card in the system's glass over the window, as Spotlight's on macOS 27 (looked at on the test
  VM: Spotlight, and Finder's Go to Folder, which uses the same panel): a large field at its top, the rows in the same
  glass under it, the chosen row on a neutral rounded fill (not the accent), its key at the trailing edge, and no
  separators between rows.
- **Menus:** our items carry no images. From macOS 27, AppKit decides whether a menu item's image shows and usually
  hides it (`NSMenuItem.h`, `preferredImageVisibility`, new in 27). On the VM the system still shows the images of
  its own items (Look Up, Translate, Share, Font, Services). The composer's + menu is the one exception: Messages'
  + menu shows its items' symbols on 27, so ours asks for them (`labelStyle(.titleAndIcon)`).
- **Already the system's, so unchanged:** the sidebar's selection in the accent's fill, title-case section headers,
  the search field at the top of the sidebar (HIG, Search fields), the sidebar hiding itself when the window is narrow
  (seen at 560 points), the system's alerts, context menus and Quick Look.

## The window structure

### The main window

One main window (a SwiftUI `Window`, not a `WindowGroup`), as Messages has one: a `NavigationSplitView` with the
conversations in its sidebar and the open conversation in its detail, and the conversation's details as an
`inspector` at its trailing edge (`main-window-light.png`, `main-window-dark.png`).

- **Why one:** the main window is the place the person comes back to; two of them would be two lists, two selections
  and two read markers to keep apart, for little. A second look at a conversation is a conversation window (below).
- **Its size and place** are remembered (`NSWindow` autosave), and the open conversation with them. `⌘0` (Window,
  Vox Nubis) brings it back after it was closed.
- **No tabs:** the main window does not take part in window tabs (`tabbingMode = .disallowed`), as there is only one.

### The toolbar and the title

The toolbar is unified with the title bar, as Mail's and Messages' are, its buttons in glass capsules over the content.

- **Over the sidebar:** the filter alone at its trailing end, in a glass circle of its own, as Messages has it: it
  acts on the list under it. No sidebar button, as Messages shows none: View's Show Sidebar (⌃⌘S) and dragging the
  divider bring a hidden sidebar back. The search field sits under it at the top of the sidebar
  (`searchable(placement: .sidebar)`), as in Messages.
- **Over the conversation:** New Conversation (`square.and.pencil`, ⌘N) at its leading edge, by the divider, in a
  glass circle of its own, as Messages puts it: what it makes fills this side, so it sits there, the same with no
  conversation open and while writing to a person. A conversation's own window has none. In the centre, the
  conversation's picture (40 points) and, just under it, touching it, a glass pill with the name (semibold, 13 points,
  a tertiary chevron after it) and under the name the header's line, smaller (11 points) and secondary: a one-to-one's
  status message or status, "A call is on". One line is a capsule; two, a rounded rectangle (12 points, continuous
  corners); both lines are cut at 280 points. This is how Messages heads a conversation, its second line the contact's
  place (the maintainer's reference shots, `ref-02` and `ref-03`). The unified toolbar is 52 points, shorter than
  picture and pill: the picture sits in it and the pill hangs below it over the conversation's top, where room is kept
  for it (`TitleHang`), so the call bar and the first rows sit under it and a click on it still reaches it. A
  one-to-one's picture carries the other person's presence dot, in the core's roles, a group's none. A click on it
  opens or closes the details, as Messages' opens the contact's card; its tooltip is Details (⌥⌘I), and VoiceOver
  hears the line as its value. The window's title stays the conversation's name (`navigationTitle`), so the Window
  menu, Mission Control and VoiceOver's window name keep it. At the trailing end, in this order: Threads (a popover of
  the recent threads); the call group
  (Start Audio Call and Start Video Call, which join a call that is on, the call bar below holding the one green
  Join; in the call, a green capsule with the call's length, which shows the call window, and a red Leave Call); then
  Details (`sidebar.trailing`, ⌥⌘I). No More menu: its items are the Conversation menu's and the row's, and a menu of
  leftovers in the toolbar is a GNOME habit.
- **The call group follows what may be done** (`ConversationRow.here.call`, the core's `allowed`): hidden where the
  person can never be in a call there (a read-only conversation such as Talk updates, a note to self, the join
  permission taken), shown disabled while it is only for now (waiting in the lobby, a call one may join but not
  start), its tooltip and VoiceOver's hint saying why ("You are waiting in the lobby until a moderator opens the
  conversation."). The items are hidden (`hidden(_:)`), never left out, so every toolbar of one identifier keeps the
  same items, as AppKit asserts. Until calls come (step 12) the buttons stay disabled where they show.
- **Customizable,** as Mac toolbars are (`toolbar(id:)`): Find, Mark as Read and Archive can be added.
- **Narrow,** the toolbar's items fold into its overflow chevron by themselves, the call group last, so calling stays
  one click away longest.

### Conversation windows

**Open in New Window** (the row menu, the Conversation menu, or a double click on a row, as Mail opens a message in
its own window) opens a conversation in a window of its own: its timeline, composer and inspector, no sidebar.

- **Why:** to keep a conversation beside another app, on another display or another Space, as Teams' and Slack's
  pop-out chats are used. Messages has no such window; Mail has.
- **They tab:** conversation windows share a tabbing identifier, so with "Prefer tabs" in System Settings, or Window >
  Merge All Windows, they become tabs of one window. Off by default, as the system decides.
- A conversation open in its own window is not also opened in the main window by a click in the sidebar: the click
  brings its window forward. One view per conversation keeps one read marker and one draft.
- They are restored at the next launch with the system's windows (SwiftUI's scene restoration: after ⌥⌘Q, or with
  System Settings' "Close windows when quitting an application" off), as Mail restores its windows. The main window's
  conversation is kept at every launch, as Messages keeps its own; a launch at login restores no window.
- **⌘K works in them** (Go To, below), as they have no sidebar to search; the conversation chosen opens in the main
  window, so a conversation window keeps its conversation. ⌥⌘F opens Go To's message mode there. They offer no New Tab
  (`newWindowForTab:` is not implemented), so ⌘T stays Add Reaction.

### Full screen, tiling and Stage Manager

- **Full screen** (View > Enter Full Screen, Globe-F, the green button) is the system's: the main window with its
  sidebar; the call window in a Space of its own, its controls hiding with the pointer (below, "Calls"). The call's
  scene is a principal window to the window manager: SwiftUI makes a second `Window` scene an associated one, whose
  green button only zooms.
- **Tiling** (Window > Move & Resize, dragging to the screen's edges, macOS 15 and later) and Split View need nothing
  but sensible minimum sizes: the main window 480 by 480 points, a conversation window 360 by 400, the call window 360
  by 300.
- **Stage Manager** keeps windows small: the main window stays usable at its minimum, a call window keeps calling
  while it is a thumbnail at the side (the mini window does not show then, as the stage shows the call already;
  unverified how occlusion is reported there).

### Narrow sizes

- **Below about 760 points** the sidebar hides by itself (the split view's column visibility goes to detail only)
  and View's Show Sidebar (⌃⌘S) brings it back. Linux's phone layout, one page at a time, has no Mac equivalent
  and is not copied.
- **The inspector** is 300 points wide, beside the conversation. Where the conversation would be left narrower than
  420 points, opening the inspector hides the sidebar first, as Notes and Mail make room (unverified that
  `inspector` does this by itself; else the app does).
- **The timeline** narrower than 520 points drops the hover bar's room, as Linux does, the context menu and the menu
  bar keeping every action.

## The sidebar

A source list (`List` with `.sidebar` style), as Mail's and Messages' sidebars are (`main-window-light.png`).

- **Favorites as a grid** at the top, with no header, as Messages on macOS 27 shows its pinned conversations (`ref-02`):
  three across, each a round picture with the name under it in 11 points. The pictures fill the sidebar's width as
  Messages' pinned ones do: a third of it less the tile's inset, 56 points in the narrowest sidebar to 80 in the
  widest, in steps of 8 (so a picture is drawn again at a few sizes only), the marks on them growing with them. A
  sidebar too narrow for three tiles of 56 with their inset has two, then one, at 56, so tiles never overlap: at its
  narrowest (220 points, the split view's minimum, which the sidebar keeps as its own) it has two, and three from
  about 250. The
  open one sits on a rounded rectangle (10 points, continuous corners) behind picture and name, as Messages marks a
  chosen pin and as Linux's tile is drawn: the accent, its name white and semibold and its unread mark white, in the
  window in front wherever the keyboard focus is (the composer too), as Messages keeps the open conversation; the
  system's unemphasized selection, the name in the primary colour, in a window behind. The list's picked row keeps
  the accent the same way (`KeepsSelectionAccent` holds its table row emphasized while the window is key). A one-to-one's presence dot sits at the picture's lower
  right, about a third of the picture (18 points at 56) with its mark (a check, a clock, a handset, the bar;
  DESIGN.md, "Presence and unread"); an unread one has Messages' unread dot at its upper left, a quarter of the
  picture (14 points at 56) cut into the picture as the presence dot is (filled in the accent while it alerts, a
  hollow grey ring otherwise, "@" for a mention; `UnreadMark`, `UnreadOnPicture`); a call on, a small green handset at its upper
  right. A click opens, a double click opens in a window of its
  own, the context menu is the row's; with Manual sorting, dragging one onto another moves it, as rows are dragged.
  VoiceOver reads each as the row reads (below), with Remove from Favorites and Open in New Window as its actions. Talk's favourites are the same on every device, as Messages' pins are not; the grid is how they show here.
- **Sections:** the other conversations follow the grid with no header, as Messages' list does. Archived conversations
  are not among them.
- **The filter,** as Messages for Mac filters its list (macOS 27: a round glass button with
  `line.3.horizontal.decrease` over the sidebar, a menu of its lists, each with its symbol, the one shown ticked; and
  the same lists in the View menu): a toolbar button over the sidebar, beside New Conversation, a pull-down menu in
  two sections. **Show:** All Conversations, Unread (`envelope.badge`), Mentions (`at`: unread mentions, and unread
  messages in one-to-ones and important conversations, as Talk web's filter), Favorites (`star`) and Archived
  (`archivebox`, where the server archives), one at a time, also in the View menu as radio items under Show (View's
  items are the keyboard's way to them, with the menu bar's own keys; no shortcuts of their own, as Messages and
  Mail give their filters none). **Sort By:** the orders, View's Sort Conversations By. The sort sits in the
  button's menu because a filter and an order are both how the list shows, and one menu holding both is how Notes'
  and Finder's view menus and Messages' single button over its list put them; View keeps both too, as Mac apps keep a
  view's options in View. Chosen, a filter lists its rows alone, without the favourites' grid (a favourite is a row
  there, Favorites too), under a title that says which ("Mentions", as a section's header) with Show All, a link
  button, the way back. Unread and Mentions keep the selected conversation in its place once it is read, until the
  selection moves, as Messages does, so the arrow keys step on from it; the button's symbol is filled while the list
  shows less than all; empty, the list says so in each filter's words ("No Unread Mentions", with a line under it).
  The rule (which rows, the selected one kept, what is remembered) is the core's, as on Linux
  (`vox_core::list_filter`). The choice is kept in the app's settings, except Archived: the app always opens on
  conversations not archived. A search finds every conversation, archived ones marked, whatever the filter.
  Archived's badge rides on the filter's button, Badge's capsule at its upper trailing corner: in the accent colour
  for those that need the person (an unread mention, an unread one-to-one, a call), grey for the count of every
  unread one where Settings say so; VoiceOver says it in the button's name, worded from the setting as Linux words
  it ("Filter, Archived: 2 need attention", or "2 unread" while Count Every Unread is on).
  Linux has the same button and choices, a GNOME menu button at the sidebar header's end.
- **A row,** as Messages' on macOS 27 (`ref-02`), with Talk's presence (DESIGN.md, "Presence and unread"): the
  unread mark in a leading gutter of 14 points (a dot of 9 points filled in the accent while the messages alert, a
  hollow grey ring otherwise, "@" for a mention, white on a highlighted selection and its own colour on an inactive
  one; no count, as Messages shows none, but the row's tooltip says it), the conversation's picture (40 points; a one-to-one's with the other person's presence dot, a group's
  with none), its name always in bold at 14 points, the time at 12 points and the last message in up to two lines at
  13 points in the secondary colour ("You: ..." for one's own, "Name: ..." in a group,
  `vox_core::conversations::last_message_preview`). The name is bold on every row, as in Messages and Mail, so the
  gutter dot says unread; on Linux bold means unread, as in GNOME's apps, with a count capsule (on purpose: each
  platform's own mark).
  The row and the grid draw unread through one view (`UnreadMark`), so its look is decided in one place. Then
  a hairline between rows under the text, hidden on the selected one. The gutter dot and presence do not compete: presence is a dot on the picture's lower right; unread is in the gutter
  (or a favourite's upper left), told apart by its place whatever the accent colour. A busy group's count is in the
  row's tooltip and VoiceOver's words, and the Dock's badge counts the conversations that need the person; the
  mention, what needs the person most, shows as "@". Go To's rows keep the count capsule (a search list has the room),
  and the filter's button Archived's count, as Mail counts its folders. A small green handset by the time while a call is on. A conversation with a draft
  shows it in place of the last message, "Draft:" in the accent colour, as Slack and Messages show one. VoiceOver reads
  a row as one line, Linux's words ("Carol Weber, Away, 12:48: can you check the notes. 3 unread messages, mentioned"),
  the status and the count in words, a long last message cut on a word with "…" (the core's row label).
- **The time** is worded as Messages words it: the time of day today, Yesterday, the weekday within the week, the
  date before, in the Mac's own formats.
- **Notifications off** shows as a crossed-out bell after the name, as Messages marks a conversation whose alerts are
  hidden; VoiceOver adds "Notifications off".
- **A change waiting for the server** (a favourite, the level, an archive or Mark Read made offline, shown at once)
  puts a small `clock` before the time, secondary, as a pending message's clock in the timeline; a favourite's tile
  has it before its name. Its help tag and VoiceOver say "Waiting for the server". Messages has no such state; the
  clock is the app's own sign for "not yet on the server", one look for rows and messages.
- **With more than one account** (below, "More than one account"), a row carries its account's label before its time,
  plain or as a tinted capsule; with one account nothing shows.
- **Selection:** the open conversation's row is selected, in the accent's fill. The arrow keys move the selection at
  once, as Mac source lists choose, and the conversation opens once the selection has rested for about 300 ms, as Mail
  shows a message in a long mailbox. A click opens at once. A conversation opened from elsewhere (Go To, a
  message found) unfolds its section and scrolls its row into view, as Mail shows the mailbox of a message it goes to. Opening a conversation joins its room in Talk and marks the session active, so
  passing twenty rows must not make twenty joins; the read marker moves only on what is seen. Measured on the lab, a
  join touches nothing on the account's other devices (ARCHITECTURE.md, "Opening a conversation in passing"), so the
  rest is about the requests; the rule is `vox_core::conversations::Passing`.
- **Rows hold still under the pointer** as on Linux (`vox_core::conversations`' rule: rows wait while the pointer has
  moved over the list in the last 4 seconds), so a click aimed at one row never opens another.
- **Search** (the field at the top, ⌥⌘F): Go To's engine in the sidebar (docs/palette.md, decision 7). While text is
  typed the sections give way to Go To's rows for it, in the engine's order and the sidebar's own sections:
  **Conversations** (archived ones ranked lower, with a small archive box after the name; their menus and swipes as
  ever), **People** (people with no one-to-one, the server's added once typing rests) and **Commands**; then, once
  typing pauses, a **Messages** section with the server's matches (the conversation, the author, when, the text
  around the match), as Messages and Mail show message hits in their sidebar, the server's next page as the last hit
  shows, ending in "Search messages for", which goes on in Go To's message mode. Mail's tokens narrow the messages, "From: Leon" and "In: Design review", where the
  server's search filters by person and conversation (Talk 25 does; older versions unverified); message mode takes
  the first of them. Choosing a match opens the conversation at that message ("Going to a message", SPEC.md), the
  focus staying in the list so the arrows go on through the matches (each opens once they rest, as rows do); a
  click on a person or a command does what Go To does with it, the arrows only move onto it and Return chooses it.
  Escape clears the field. This replaces Linux's separate search dialog.
- **Go To** (⌘K, from every window, docs/palette.md): a card in the system's glass over the top of the window, about
  600 points wide, with a field and the rows under it, in place of a sheet. The field has the keyboard's focus the
  moment the card shows, made first responder by AppKit as well as SwiftUI; ⌘K in a window without the card (the call
  window) brings the main window forward with it. The core gathers, matches and ranks
  (`vox_core::palette` through the bridge's `Palette`): places, people, commands from the core's table, the unread and
  recent first with nothing typed, `>` for the commands alone, "Search messages for" last. Return opens or runs the
  chosen row and is the only key that acts on one (docs/palette.md, rule 1): no ⌘Return, no → or Tab for actions, no
  ⌘⌫ to forget a row (Settings, Privacy, forgets all). Escape goes back a level (Conversations with Anna to the
  results, message mode to the main list it came from) and at the top closes; Delete in the empty field goes back a
  level too. The best match (the first conversation or person, matching by its whole name, its start or its
  initials) has its calls as two rows right below it, "Call Anna Berg" and "Video Call Anna Berg" (or "Join Call in
  …" and "Join with Video"), where a call can start. Rows that open a list in the card's place end in "›" (VoiceOver
  hears "opens a list"): Search Messages, Search Messages Here, and on a one-to-one Conversations with Anna and
  Messages from Anna, also in the Conversation menu under Search Messages, where the card opens at that list, its
  top, so Escape closes it; Open in New Window stays a command and a menu item. A person with no one-to-one
  opens an empty composer for them in the main window ("Your first message starts a conversation with …"); the
  conversation is made with the first message, as on Linux. **⇧⌘K** opens it in message mode (the timeline's selected
  text as the term): the messages the app holds first, then the server's, a page at a time as the selection nears the
  end, with an "In:" or "From:" chip from Search Messages Here or Messages from Anna. Not the sidebar's field: the sidebar is hidden in a
  conversation window, in full screen and in a narrow window, where a quick switch is wanted most, and typing into
  its field would refilter the list being read.
- **The window's areas:** ⌃1 the sidebar, ⌃2 the messages, ⌃3 the message field (⌘L too, as Linux's Ctrl+L), from
  View and from Go To; ⌃4 (the details) comes with the details (step 8). In the messages, a typed character goes to
  the message field with the focus, and Escape goes back to it, as on Linux. Each column is a focus section, so Tab
  with Full Keyboard Access moves between them.
- **Sorting** is the filter's Sort By (above) and View > Sort Conversations By (Latest Activity, Oldest Activity,
  Name, Unread First, Manual, as radio items), also in the context menu of a filter's title. Manual is by dragging
  rows over All Conversations, as Linux does (`SortOrder::Manual`); choosing it starts from the order shown, and the
  order is kept per account on this Mac. View > Show is the filter (above).
- **The row menu** (right click, or Control-click, or the Conversation menu for the open one): Open in New Window;
  Mark as Read or Mark as Unread (⇧⌘U); Favorite (a check); Notifications (a submenu: All Messages, Mentions Only, Off
  as radio items); Copy Link and Open in Browser; Archive or Unarchive (⌃⌘A, Mail's key for Archive); Leave
  Conversation…, last, which asks first and offers to archive instead (an archived one is only asked about). Each
  shows its result in the row at once, as on Linux. One that fails says so in a notice at the sidebar's top, in one
  sentence ("Archiving failed. The server cannot be reached."), closed with its button, and the row goes back to what
  the server has. Archiving says nothing, as Mail's Archive says nothing: Edit > Undo Archive (⌘Z) takes it back,
  with Redo; the HIG has no toasts, and nothing crowds under the search field.
- **Swipes,** as in Mail: a two-finger swipe right on a row marks it read or unread, a swipe left archives it
  (`swipeActions`), in Mail's tints (blue, indigo). A trackpad's quickest way to tidy the list. VoiceOver has them as
  the row's actions (Read or Unread, Archive), with Add to Favorites and Open in New Window.
- **Drops on a row:** files, links, pictures and a message dragged onto a conversation go there, as on Linux
  (DESIGN.md, "Drag and drop", on a conversation's row), the row (or a favourite's tile) lighting up in the accent as a
  drop target. A message or a file dragged from a timeline is forwarded at once, and a note in the conversation it
  came from says where it went; the rest open the conversation and go as a drop on its composer does (files sent, a
  link or text into the message field). In Manual order a dragged row still moves, with the list's own line.
- **The account at the sidebar's foot,** as Linux and Verso have it: picture, name, status, and a menu: Status (as
  radio items: Online, Away, Busy, Do Not Disturb, Invisible), Set Status Message…, Settings…. The same items are in
  the app menu and the menu bar item, so this is a shortcut. Sign Out is in Settings, Accounts, only. The menu opens
  upward from the foot. Set Status Message… is a sheet with the message, Clear Message, Cancel and Set. The status
  is a dot on the picture and the core's words beneath the name, "Connecting…" or "No status yet" until the server
  tells it, and "No statuses on this server" where its user_status app is off, the status items dimmed there; with
  more than one account, an account the server signed out is named after the status ("Online · Home needs signing in
  again", the primary too, whose name and picture stay at the foot), and Settings, Accounts' header under its name
  says "Needs signing in again". Every presence dot (the foot, rows, the
  favourites, the toolbar's picture, Participants, Add People, New Conversation, Go To) is drawn in the core's palette,
  the same as Linux's (`status_look`: green online, yellow away, red busy, red with a white bar do not disturb, grey
  for one's own invisible), the picture cut away around it as its ring.
- **The connection** (offline, the server unreachable or in maintenance) is a row at the top of the sidebar, under
  the search field, with Try Again, as Verso's Mac app shows it (`ServerUnreachableBanner`), drawn as a list row
  ("macOS 27's look").

## The conversation

### The timeline

- **Built on AppKit's `NSTableView`** (view-based rows hosting SwiftUI cells), not SwiftUI's `List` or `LazyVStack`.
  The timeline's hard parts are scroll anchoring: staying at the foot as messages come and pictures load, keeping the
  messages on screen still while older ones are put above them or a gap fills, holding still under an open menu, and
  one row's change not moving the focus or the scroll (DESIGN.md, "The timeline and the keyboard"). Linux needed
  `GtkListView`'s control for exactly these; `NSTableView` gives the same (rows reused, heights cached, the anchor
  ours), and VoiceOver and Full Keyboard Access know its rows. SwiftUI's lazy stacks are not relied on for it: Verso's card
  pages have to scroll again once laid out, as the lazy grid's first guess of the places can be off (Verso's
  ARCHITECTURE.md, "Verso on the Mac"), a guess a chat's anchoring cannot afford.
  - **The spike** (December 2026, macOS 27.2 on the test VM): a `ScrollView` with a `LazyVStack`, `scrollPosition`
    and `defaultScrollAnchor(.bottom)` over 300 rows. It stayed at the foot as rows were added, and 60 rows put above
    kept the row on screen in place. Rows above growing (120 points each, as pictures load) moved the row on screen by
    128 points; rows below growing moved it too; after an edit the visible range it reported was inconsistent and its
    frames stale. So the timeline is `NSTableView`, as above.
- **Bubbles,** as Messages draws them on macOS 27 (`ref-02`): one's own on the right in the accent, solid, with white
  text; others' on the left in grey with the label colour. Text is 15 points (the system's 13 and 2, scaled by View >
  Make Text Bigger), as Messages' transcript text is larger than the system's body text. Corners are round (18
  points), and the last bubble of a run has a tail at its lower outer corner; bubbles of a run sit 2 points apart, runs
  8. In a group the sender's name (11 points, secondary) is over the first bubble of a run, and their picture beside
  the run's last bubble, as Messages places it, where the eye ends. A bubble is at most 560 points wide (about 60
  characters), and as narrow as its widest part. A run is one person's messages with no pause of 15 minutes.
  - **One's own bubble is the accent, darkened in steps until white text reads on it at 4.5:1** (WCAG AA; HIG, "Color"
    and "Accessibility": text at 4.5:1). Every accent lands between 4.5:1 and 4.7:1, so each stays close to its own
    hue; blue is darkened a little, yellow and orange the most. Links in it are white, mentions white on a faint white
    tint, the reply quote's text white at 75%; link and
    file cards inside it keep their own light or dark fill with the label colour, so no second palette is needed on
    the accent. The composer's mention chips keep the light tint. `mac/Tests/TimelineChecks.swift` checks white on
    every accent in both appearances. Increase Contrast adds an outline.
  - **Why solid and not a tint, as decided before:** the maintainer asked for Messages' look (December 2026, the first
    beta's review), and the tint read as a different app beside Messages. The tint's reasons (a second palette for
    links and cards, text turning dark on a yellow accent) are answered by darkening the accent for white and by
    cards keeping their own fill. Linux keeps the tint (DESIGN.md, "The timeline"), as GNOME's chat apps tint.
- **Times outside the bubbles,** as Messages shows them: a centred line ("Today 15.09", "Yesterday 9.12", "Monday
  21.40", "Sun 6 Dec at 10.02", 11 points, secondary) over a message more than 15 minutes after the one before it, and
  over a day's first row in place of a separate day line. The exact time is in the hover bar, in the bubble's tooltip
  (the full date and time) and as the first, dimmed item of the message menu. Under one's own newest message that
  everyone has read, "Read", and under one's own newest that nobody has read yet, "Delivered", as Messages marks them,
  from Talk's common read (`lastCommonRead`; where read status is not shared, only Delivered shows). With no time in
  the bubble, nothing can be cut off at its foot.
- **Each bubble's foot** holds only "Edited" and a small pin while pinned. A pending, waiting or failed message shows its
  state under the bubble (below, "The outbox's states"), with Retry and Discard beside a failed one, as Linux shows it.
- **Text** is Talk's Markdown drawn as text marks (bold, italic, struck, code, quotes, lists, headings, fenced code,
  tables), mentions in bold in the accent, a mention of the person on a faint tint of it, as Linux. Text in a bubble
  is selectable, so the system's Look Up, Translate, Speak and Services work on it. A double click selects a word, as
  in all Mac text, and never reacts or opens anything; only a picture or a file card opens on a click.
- **A two-finger swipe to the right on a message replies** to it, as in Messages and Telegram, the bubble following
  the fingers a little with a reply arrow coming in behind it.
- **Big emoji:** one to three emoji alone show large (48 points, scaled with the text) without a bubble, as Messages
  shows them.
- **System messages** are a quiet centred line; three or more in a row fold into one with "N more", as Linux.
- **Typing** is a dim line at the timeline's foot ("Leon is typing…"), always there so it never moves the messages.

**Where step 5 chose, this design being silent** (ARCHITECTURE.md, "The timeline on the Mac", has how):
- **Cells are SwiftUI views in the table's rows,** measured by a sizing hosting view and kept per row and width, so
  the rows are written once in SwiftUI and the scrolling is AppKit's. A bubble's text is measured and drawn on the
  same engine (TextKit 1: TextKit 2 lays out lists and quotes taller than TextKit 1 measures them), and each part of
  a bubble is placed at the size it was measured at, so a bubble is never shorter than what it holds.
- **At the foot means within 4 points of it.** The view holds the first row on screen otherwise. Only the person lets
  go of the foot (the wheel, a trackpad, the scroller, a key with the timeline focused, VoiceOver), as on Linux: the
  thread pane or the inspector opening or closing beside it leaves the view at the foot.
- **Content runs under the toolbar's glass,** as Messages' does (`ref-03`), and the timeline keeps the toolbar's
  height as room at its top, so its first row scrolls clear of the title. The height is SwiftUI's safe area, read
  outside `ignoresSafeArea` (read inside, it is zero), with the window's titlebar over its content layout rectangle
  as the fallback.
- **The pin bar lies over the timeline's top,** and the timeline keeps room under it, so its first row can be scrolled
  clear and "New Messages" opens under it.
- **Until the hover bar and the reaction popover (ROADMAP.md),** Add Reaction in the menu is a submenu of the quick
  reactions, and a reaction chip's click adds or takes back that reaction.
- **Dragging a file out gives the downloaded file** (`NSItemProvider` with a file representation), not yet a file
  promise; Quick Look's list holds the clicked message's files, not yet the conversation's.

### Pictures and files

- **Pictures** show the server's preview in the bubble, a run of pictures from one person as tiles in one bubble, a
  HEIC the server cannot preview fetched whole into the cache and decoded on the Mac (ImageIO decodes HEIC everywhere,
  so the Mac falls back to a file card only above 40 MB).
- **A click, or Space with the message focused, opens Quick Look** (`QLPreviewPanel`), with the conversation's other
  pictures and files as its list, so the arrow keys go through them, and Quick Look's own Share, Markup and Open With
  are there. This takes the place of Linux's picture viewer: Quick Look is the Mac's viewer for files, known from
  Finder and Mail, and shows PDFs and documents too, which Linux sends to the browser. Videos play in the app's
  own player (below), not Quick Look, which would need the whole file downloaded first.
- **Files** are cards with the file type's own icon (`NSWorkspace`), the name and size; a double click opens the file
  in its default app (downloaded to the cache first, with progress on the card). **Save to Downloads** saves without
  asking, as Messages and Safari save, and is the first file action; Save As… asks where.
- **Dragging out** a picture or file gives the file itself as a file promise (`NSFilePromiseProvider`, downloaded only
  when the receiver asks), as Verso drags originals; a link card gives its address; elsewhere on a bubble, its text.
- **Link previews** are cards as on Linux (the server's preview; the picture, the title and the site).

### Videos

Linux plays videos in a player window streamed from the server (ARCHITECTURE.md, "Playing videos"); the Mac does
the same, natively (`PlayerWindow.swift`, `FileLoader.swift`, the bridge's `playing`).
- **AVKit's `AVPlayerView`** in a window of its own (its floating controls, full screen, Picture in Picture, AirPlay
  and the media keys come with it), opened by a click on a video's or sound file's card or picture, or Space with its
  message focused, and Play in the message's menu. A second click brings the open player forward. The window is
  titled with the file's name, takes the picture's shape once AVFoundation knows it (within most of the screen), and
  has Save to Downloads, Save As… and Open With in its toolbar, as the message menu has them. A sound file is a
  small window with AVKit's inline controls. ⌘W closes it, and closing stops every read.
- **A voice message plays in its bubble,** as Messages' do (`VoiceMessage.swift`): a play button (pause while it
  plays), the recording's waveform in 36 bars of its loudness, filled in the bubble's text colour as far as it has
  played and fainter after (a click or a drag's end moves it there, also while paused), and its length, then the
  time left ("-0:03"). The recording is fetched into the files cache as its row first shows (Talk takes only files
  named `.mp3` and `.wav` as voice messages: an MP3, a WAV, or AAC in MPEG-4 from the Mac and Talk's mobile apps, the last
  read through a link named `.m4a`, as AVFoundation goes by the extension), read once for its length and waveform off the main thread, and played with
  `AVAudioPlayer`; one plays at a time in the app, the position read ten times a second only while one plays, and it
  stops when its conversation closes. A click on the button, Play in the message menu and Space play or pause it;
  VoiceOver hears "Voice message, 0:05" with Play or Pause as its action. Which files are voice messages is the
  core's (`vox_core::playing::voice_message`, Linux's too); a voice message in a kind the Mac does not play stays a
  file card that says so.
- **Streamed through the core, never an address with the password:** an `AVURLAsset` on a custom scheme
  (`vox-file://<file id>`), whose `AVAssetResourceLoaderDelegate` answers each `AVAssetResourceLoadingDataRequest`
  (its offset and length) from the bridge's ranged reads (`FileSource.read`, `talk_api::Client::read_file_from`) and
  fills the content information (the type and length from the first answer, byte ranges supported). The credentials
  and the certificates trusted by their fingerprint stay in the core, as on Linux. Not chosen: `AVURLAsset`'s HTTP
  header option (`AVURLAssetHTTPHeaderFieldsKey`), which is not public API, and an `https://user:password@` address,
  which puts the password where logs and caches see it. The core decides as on Linux (`Conversation.openPlaying`): a
  server that sends no ranges gets a file up to `playing::FETCH_LIMIT` fetched first into the cache's `playing`
  folder (emptied as the player closes), none larger (`playing::way`), and the player says why it does not play in
  the core's words (`playing::CannotPlay`), with Open With and Save As….
- **Read as AVFoundation plays, not ahead of it:** AVFoundation asks for the rest of the file in each request and
  cancels it once its buffer is full, opens several at once ahead of where it plays (and one at each place a drag of
  the timeline passes), and reads a file's sound in small pages long after the pictures around them. So each request
  is answered with at most 2 MiB and finished (AVFoundation asks again from there when it wants more), and the bridge
  keeps a few readers open, the last 32 MiB it read, and asks for a small page alone (ARCHITECTURE.md, "Playing
  videos", "On the Mac"). A 1.45 GB MP4 with its index at the end starts in under half a second after 4 MB, a drag
  to its 18th minute plays within two seconds, and playing reads about what plays and AVFoundation's 40 seconds
  ahead.
- **WebM and Matroska do not play in AVFoundation** (nor Ogg). Options: (1) say so and offer Open With…, as
  `CannotPlay::UnsupportedContainer` does, with IINA or VLC playing them; (2) VLCKit (LGPL-2.1, with GPL modules) or
  libmpv (GPL unless built without its GPL parts) in the app: a second media stack of tens of megabytes beside
  AVFoundation, FFmpeg's codec patents, and the LGPL's relinking terms to honour in a signed, notarised app; (3) a
  transcode on the server, which Nextcloud does not do. **Built: (1), the maintainer's decision still open:** the
  card says "Opens in another app" under the size before the click (`playing::plays_elsewhere`, from
  `Container::plays_on_apple`), and the player says "Cannot Play" with the core's sentence, Open With and Save As….
  Open With leaves QuickTime Player out for these, as it claims WebM and opens it no more than AVFoundation does.
  Which kinds play is one function in the bridge (`playing::plays_here`), so (2) would change that and the player
  alone; reconsider it if people ask.
- **HEVC and H.264 play everywhere** (VideoToolbox decodes both on every supported Mac), so the Mac has no missing
  codec message for MP4 and QuickTime.
- **Not verified yet:** a video with the server's preview (the play mark on its picture; the lab's server makes no
  video previews), a server that sends no ranges (the lab's answers them), Picture in Picture, full screen, the media
  keys and AirPlay, VoiceOver in the player, and Open With on a WebM with IINA or VLC installed.

### Reactions

- **Badges on the bubble's upper outer corner,** as Messages' Tapbacks sit (`ref-02`): a capsule in others' grey, ringed in the window's background, holding each
  emoji, its count beside it only when more than one reacted, one's own on an accent fill; the row keeps room above the
  bubble for them, so they never cover the message before. A click on one adds or takes back that reaction. Where the person may not react (a read-only conversation, the react permission
  taken, the lobby; the core's `actions`), the chips still say who reacted, but are not buttons: a click changes
  nothing, their fill is fainter so they do not look pressable, and the message row (one element for VoiceOver) has
  no Add Reaction action and the core's words for why as its hint (as a refusal says it). Who reacted is the chip's tooltip and its VoiceOver label ("Thumbs up: Carol,
  Leon and you"), from Talk's reactions endpoint, asked when the pointer or VoiceOver reaches the chip. Talk's reactions are any emoji with counts,
  where Messages' Tapbacks are a fixed few: so the badge holds as many emoji as there are, and the counts where they
  are more than one.
- **Adding one:** the hover bar's first button, or Add Reaction… (⌘T, as Messages' Tapback key, unverified) in the
  context menu and the Message menu, opens a small popover over the bubble: the six quick reactions (the person's
  most used, then 👍 ❤️ 😂 😮 😢 🎉, `vox_core::timeline::quick_reactions`), and a search field into the full emoji
  set. On a message with no focus, ⌘T reacts to the newest message from someone else, as Messages does. Nothing else
  takes ⌘T: the Format menu has no Show Fonts, and conversation windows no New Tab.
- **Why not a row of emoji in the context menu,** as Linux's menu has: a Mac context menu is a list of words in groups
  (Verso's DESIGN.md), and an emoji row in it is an iOS and GNOME pattern. The hover bar and ⌘T keep reacting one
  click or one key away. The review agreed.

### The hover bar

A small glass capsule beside the bubble, at its lower inner corner, while the pointer is over the message, the message
has the keyboard's focus and the pointer is over no other row, or its reaction popover is open, so one bar shows
by the pointer or the focus, never two. The row under the pointer is the table's to say, not each row's: one tracking
area over the visible rows, worked out again after each move, scroll, new or changed row, resize, and as a menu or
the reaction popover closes, as a row that moves under a still pointer gets no exit of its own; nothing under the
toolbar, the pin bar, a menu or another window, nor while another app is in front. It holds first the message's time, as Messages shows the time when
the transcript is pulled aside (the bubbles carry none), then Add Reaction, Reply, Forward, Reply in Thread (on a
message in a thread; it opens the thread pane), More (the context menu, at the pointer). Each button's tooltip names it and its key ("Add Reaction (⌘T)").
It offers what the message menu offers (the core's answer, below): in a read-only conversation only More shows. The
row keeps its room while it is hidden, so nothing moves when it shows, as on Linux; below 520 points of timeline it
does not show, and the menus and keys do the same. VoiceOver does not see it: the message's own actions (Add
Reaction, Reply, Forward, Reply in Thread, Open Poll, Copy, Copy Link to Message, Edit, Delete…) and its menu
(VO-Shift-M) reach the same.

- **The reaction popover:** the quick reactions in a row, a Search Emoji field with the focus (Return takes the first
  match), and the emoji in a grid under it, found by the words of their Unicode names ("rock" finds 🪨 and 🚀). It
  points at the hover bar's button that was clicked, else at the bubble's side of the row.

### Threads

As on Linux (DESIGN.md, "Threads"): a thread's replies fold under its first message into a summary (the thread's
title, "4 replies", "Last reply from Leon, 10:05", Reply); the disclosure opens the newest ten in place. A reply whose
first message is not loaded says "In thread “Release date”" over its text, a link to the thread. **All Replies opens
the thread in the inspector's place,** at the window's trailing side, with its own composer, as Slack and Teams show a
thread beside the channel; Linux pushes it in its details panel. The toolbar's Threads button (View > Threads, Go
To's Threads) lists the recent threads in a popover as tall as its rows, each with its title and "3 replies · 10:05 ·
Leon", each opening there too. A side pane keeps the conversation readable beside the thread, which a sheet would
cover.

- **Replies not seen** (SPEC.md, "Threads": read when the summary is on screen or the pane is open in the key
  window): the summary adds an accent dot and "2 new replies"; while the summary is off screen, a glass capsule at
  the timeline's foot, in the jump button's family, says "New reply in Release date" ("New replies in 2 threads"),
  the table keeping room above it so it covers no message; a click goes to the newest such summary and opens it in
  place. The toolbar's Threads button counts them in an accent capsule inside the button, as the call window's Chat
  button counts (the toolbar's glass cuts off a `.badge` over its edge), and VoiceOver hears "Threads, 2 new
  replies"; the popover's rows with new replies are bold with a dot and "1 new reply". The sidebar row counts them
  while the conversation is open.
- **The pane:** the thread's title and its replies at the top with a bell and a close button, the messages oldest
  first, drawn as the timeline draws them (`MessageRow`: bubbles, runs, pictures, files, reactions, links, mentions,
  the hover bar and the menus), without the quote of the thread's first message that Talk makes every reply's parent,
  older replies loading as the person scrolls to the top past the first 100, and a glass "Reply in Thread" field at
  its foot (plain text; mentions, files and Send Later stay in the main composer). It fetches the thread again when the
  summary's count changes. Where the person may not write, the composer's dim line takes the field's place. Closing it
  brings the details back if they were showing.
- **The bell** (Thread Notifications) is a pull-down menu with Default, All Messages, Mentions Only and Off as an
  inline picker, the chosen one checked; `bell.slash` for Off. The server's level shows as the
  pane opens; a refusal puts it back and shows the core's words.
- **Reply in Thread** (⇧⌘R, the hover bar, the menus, on a message in a thread) opens the pane with its field
  focused. Linux puts the reply in its main composer instead; the pane is where the thread already is here.
- **New Thread…** (the + menu, Message > New Thread…, the popover's foot, Go To, where Talk lets the person start
  one, `Here.startThread`): a sheet with the title and the first message, Start Thread dimmed until both are there;
  the core says what is missing (`threads::start_refusal`). The new thread opens in the pane. Linux starts one on
  a page in its details panel, from the same core call (DESIGN.md, "Threads").
- **Renaming a thread,** where the core lets the person (its first message's author, or an owner or moderator, where
  they may write: `Here::rename_thread`, the bridge's `ThreadItem.renamable`): Rename… in the pane header's Thread
  Menu (an ellipsis beside the close button) and in a row's context menu in the popover, and a double click on the
  pane's title. The title becomes a field in place, all of it selected, as Finder and Notes rename: Return renames,
  Escape leaves it as it was, a click elsewhere renames where the title is a new one. Under the field, the core's words
  where the title cannot be taken (`thread_rename_refusal`, "Give the thread a title."), and nothing is sent for the
  same title (`thread_new_title`); the server's refusal shows there in red, the field kept. The pane and the row take
  the server's answer at once; the open pane follows a rename from anyone (the server's `thread_renamed` retitles the
  summary) as it follows replies. Where the person may not rename, there is no menu. Linux renames in a dialog, from
  the details panel's Threads rows and page menus (DESIGN.md, "Threads"); a sheet here would cover the conversation for one
  word.

### Pins

The newest pinned message is a slim glass bar under the toolbar: a pin, the author in bold, the text in one line; a
click goes to the message, the cross hides it for this account (`main-window-light.png`).

### "New Messages" and the jump button

- **"New Messages":** a line in the accent colour with the words in it, before the first unread message from someone
  else, the timeline opening with it at the top of the view, as on Linux (SPEC.md, "The read marker").
- **Opened again where it was left,** in the session and after a new start: a conversation left part-way up opens with
  the same message at the same height (the rows on screen, from the view's top under the toolbar, go to the core's
  `reading_place` through the bridge as it is left). Unread messages win and it opens at "New Messages"; left at the
  newest, it opens at the newest; a message gone to (a search hit, a reply's quote) wins over both. The places are
  kept with the cache, as on Linux. Quit tells each open conversation's place first, while its window shows as it was
  left (SwiftUI does not take the views down at Quit), then closes the conversations and waits for their caches, two
  seconds at most, so the run around the place is there at the next launch.
- **The jump button:** scrolled up, a round glass button with a down arrow at the timeline's lower trailing corner,
  with the count of unseen messages from others in an accent badge (`main-window-dark.png`). View > Jump to Newest
  (⌘J) and Jump to New Messages (⇧⌘J) do the same from the keyboard. Scrolling with the keyboard: Page Up and Down,
  Home and End when the timeline has focus.

### The message menu

A right click (or Control-click) anywhere on a message, the hover bar's More, or the context menu key of Full Keyboard
Access, opens a context menu in groups, by meaning (`message-menu.png`):

1. Reply (⌘R), Reply Privately (another person's message in a group), Reply in Thread (⇧⌘R, on a thread's
   message), Forward… (⇧⌘F)
2. Add Reaction… (⌘T)
3. For each file: Save to Downloads, Save "name" As… (⇧⌘S), Quick Look "name" (⌘Y), Open With (a submenu of apps, as
   Finder's, the default first), then Share… (the system's share picker at the message, with the files or the text)
4. Copy (⌘C: the selection, else the whole text), Translate (the whole text, in the system's Translation panel over
   the message, as `translationPresentation` draws it; the Message menu has it too), Copy Link to Message (⌥⌘C),
   Open in Browser
5. Edit (one's own), Pin for Everyone or Unpin (⌥⌘P; moderators, and both people in a one-to-one), Mark Unread from
   Here (others' messages), Remind Me (In an Hour, Tomorrow at 9:00, Next Monday at 9:00, the time in the Mac's
   own format)
6. Delete… (one's own, ⌘⌫), last, which asks first, as it deletes for everyone

A message not sent yet has its own: Retry (failed), Edit (back into the composer), Copy, Discard. With text selected
in a bubble, the system's items for text that cannot be edited follow our groups, as in Mail's menu for a message:
Look Up, Translate “…” (the selection alone, beside our Translate of the whole message), Search With, Speech,
Services (no Cut, Paste, Font, Spelling or a second Share). A right click on text selects the word under it, so these
show for most right clicks on a bubble.

- **Order:** Mac menus group by meaning, the way the item is seen, what is done with it, then what takes it away
  (Verso's rule). Reply is first because it is the most common act on a message in a chat, and it is "what is done
  with it".
- **Reply Privately,** as Messages and Slack name it, where the core offers it (`Conversation.privateReply`: another
  user's message in a group or public conversation, on a server with Talk's `private-reply`, not for a guest account,
  not in a classified conversation): the one-to-one with the author opens, made if there is none (`Account.oneToOne`),
  in the main window or in its own window where it has one, with "Replying privately to Ben: ..." above the field
  (`Conversation.startPrivateReply`). The message sent carries the group's message, and its quote names the group
  ("Ben in Budget team"); a click on that quote opens the group at the message (`Conversation.quotedPlace`), where a
  quote of the same conversation goes to its message. Not on the hover bar, which keeps the common acts, nor in Go
  To: a message found there opens, and its menu has Reply Privately. A private reply still waiting to send, taken back to change, comes back as a private
  reply, its bar "Replying privately to a message".
- **Icons only where the system draws them;** our own items are words. macOS 26 put an icon beside most items; in
  macOS 27 AppKit decides and usually hides them (`NSMenuItem.h`, `preferredImageVisibility`), and on the VM only the
  system's own items show one (Look Up, Translate, Share, Font, Services).
- **What the menu acts on:** the message under the pointer, which gets a focus ring while the menu is open; the
  timeline holds still while the menu is open, as on Linux.
- **The Message menu in the menu bar** holds the same items for the focused message (a click on a bubble focuses it;
  the arrow keys move between messages), dimmed where they do not apply, the file items on its first file, then Send
  Later (the composer's text), New Poll… and New Thread…, Retry and Discard (a message not sent yet), and Delete… (⌘⌫)
  last.
  With no message focused, Reply (⌘R) and Add Reaction… (⌘T) act on the newest message from someone else. ⌘⌫ deletes
  only while a message has the focus; in the composer it is the text's own key.
- **What the person may do** decides the items, from the core's answer asked as the menu opens
  (`Conversation.actions(id:)`, `vox_core::allowed`; SPEC.md, "What may be done"): Reply, Add Reaction, Edit, Pin and
  Delete are left out where the person cannot do them there (a read-only conversation such as Talk updates, the chat
  permission taken, not a moderator), never shown dimmed for good. As Linux has it (DESIGN.md, "What cannot be done"),
  only what is for now (the lobby, a call not started) is shown disabled, with why.

### The composer

The composer is AppKit's `NSTextView` (TextKit 2) at the window's foot, laid out as Messages' compose field is on
macOS 27 (`ref-02`): the + button in a glass circle of 30 points at the leading side, the field in a glass capsule
36 points high with 15-point text (the bubbles' size), the Character Viewer's button in a glass circle of 30 points
at the trailing side, the three aligned on the field's first line. Not SwiftUI's `TextField` or `TextEditor`. Built in step 6
(ARCHITECTURE.md, "The composer on the Mac").

- **Why `NSTextView`:** it brings what Mac users expect in any text field: spelling and grammar, substitutions,
  Writing Tools, dictation, Services, the Character Viewer, Undo, the input methods; and it gives the key handling
  the composer needs (Return sends, the mention list takes the arrows). SwiftUI's editors hide the key events.
- **Keys:** Return sends; Shift-Return and Option-Return break the line (Option-Return is the Mac's own in Messages);
  Up in an empty composer edits one's last message (a text, not a file); Escape closes the mention list, then drops the shelf, then ends a
  reply or an edit (the core's order, `composer::escape`, as on Linux). ⌘B, ⌘I and ⇧⌘X wrap the selection in Talk's
  Markdown (`**`, `*`, `~~`), as text marks the person sees; the Format menu comes with the menu bar (step 7).
- **The send arrow** (`arrow.up.circle.fill` in the accent) shows inside the field once there is something to send,
  and nothing shows while it is empty. Messages shows none; a mouse needs one, and the field's look stays Messages'
  while empty.
- **Recording a voice message:** Messages' `waveform` button shows inside the field where the send arrow would, while
  there is nothing to send and files may be sent (`Here.attach`). Held, it records until let go; clicked (or pressed
  with Space, Return or VoiceOver), it records until clicked again (the core's rules, `vox_core::voice_recording`, as
  on Linux). While it records the field gives way to the recorder inside the same glass: Delete (a trash can, also
  Escape), a red dot, the waveform of what the microphone hears scrolling in from the right, and the time ("0:12",
  "0:25 left" in the last half minute of ten); the button stays in place as a red `stop.circle.fill`, so a held press
  is never cut short. Stopped, the recording's own waveform shows, filling as Play plays it, with "0:03 / 0:12", and the
  button becomes the send arrow. Send posts it as Talk's voice message, with the reply being written; Delete sends
  nothing. A press too short, a failure and the ten minutes' end are said in the notice under the toolbar and to
  VoiceOver; during a call the notice says the call is using the microphone. The first press asks macOS for the
  microphone ("Vox Nubis uses the microphone for calls and voice messages."); once allowed it records as a click
  would, and a refusal says where to allow it. It records from the system's input (System Settings, Sound), as
  `AVAudioRecorder` has no choice of device; calls use the microphone chosen in Settings.
- **The field grows to six lines,** then scrolls; with a reply line or the shelf its capsule becomes a rounded
  rectangle, one glass shape.
- **The placeholder** is "Message Design review"; with more than one account it names the one that will speak,
  "Message Design review as Jakob, Acme" (with step 9's accounts).
- **Replies and edits** show a line inside the field's glass ("Replying to Leon: Sure, I'll mock...", or "Editing
  message") with an arrow or a pencil and a cross. The words come from the core (`composer::Context::bar`), so Linux
  and the Mac say the same. An edit puts the message's text in the field with its mentions as tokens; ending it puts
  the draft back.
- **Mentions:** `@` and letters open a list above the field from the caret's place, with the matches' pictures and
  names, the chosen row drawn as a selected row; the arrows move, Return or Tab picks, a click too. A picked mention
  is a token (an attachment drawn as a pill in a light tint of the accent, light or dark as the field is drawn) that
  deletes as one, so the `@id` underneath is never half edited. Sent as `@id`, as Linux sends it; copied, it gives
  the tokens back inside the app and "@Name" outside it.
- **Emoji:** the button opens the system's Character Viewer (`orderFrontCharacterPalette`), as Messages' does
  (`ref-04`), anchored at the button: the palette opens where the text view's `firstRect(forCharacterRange:)` says the
  caret is, so the field answers with the button's rectangle until the next key or click. Its search is the system's
  ("Describe an Emoji" where Apple Intelligence is on, "Search" otherwise). ⌃⌘Space and the Globe key open it at the
  caret. Linux uses GTK's chooser; the Mac's own is better and known. Genmoji and other image
  glyphs are turned off in the field (`supportsAdaptiveImageGlyph = false`), as Talk sends text.
- **The + menu** has Photos…, Files… (`NSOpenPanel` as a sheet, its button "Send"; also File > Attach Files…, ⇧⌘A,
  Mail's key), Paste from Clipboard (while the pasteboard holds an image: it waits on the shelf, as ⌘V puts it), Poll…,
  New Thread… and Send Later, each with its symbol, as Messages' + menu shows them. Whether the pasteboard holds an
  image is read when the app becomes active and then from the pasteboard's change count every half second while it is
  active (one integer read; nothing while in the background), as a SwiftUI menu says nothing as it opens and a glass
  button's hover is not reported, so the item is there exactly while an image is.
  Chosen photos and files are sent at once, as on Linux, as choosing is the act of sending; a reply goes with the
  first. Photos… and Files… are there only where the server takes files from the person (`Here.attach`), Poll… only
  where polls may be made (`Here.polls`, not in a one-to-one), New Thread… only where a thread may be started
  (`Here.startThread`), as Linux's Add menu hides File…, Poll… and Thread…; File >
  Attach Files… is dimmed instead, as a menu bar item is never hidden, and a drop or paste of files is not taken.
- **Where the person may not write** (a read-only conversation, the chat permission taken, waiting in the lobby;
  `Here.silence`), the composer gives way to a dim line in its place that says why ("This conversation is
  read-only.", "You cannot write in this conversation.", the lobby's words), as Linux has it, never an empty space.
  It follows the list: a moderator who makes the conversation read-only or turns the lobby on is followed within
  seconds, as the system message fetches the conversation at once. Nothing typed is lost: the draft keeps it, and the
  field brings it back when writing is allowed again. View > Go to Message Field is dimmed meanwhile, and the problem
  bar does not repeat the lobby's words the line already says.
- **Drag and drop:** files and pictures dragged over the conversation light it up in the accent with "Send to Design
  review", and dropped on the timeline or the field they are sent. The highlight shows only while the drag is over
  it (HIG, "Drag and drop"). A link or text goes into the composer; text dropped in the field lands where it is
  dropped (the text view's own). A file card dragged from the timeline is not taken back. Dropped on the Dock icon,
  files open Send To, a card of conversations in Go To's look ("What the Mac adds").
- **Paste:** text copied in any app pastes as text, without its styles, at the selection (⌘V, Edit > Paste; the field
  inserts it itself, as AppKit's plain-text paste inserts nothing in this text view); files copied in Finder and a picture on the clipboard (a
  screenshot with ⌃⇧⌘4, an image copied in Safari) wait as thumbnails in a shelf inside the field until Return sends
  them (the files first, then the text) or Escape drops them, as on Linux, as a picture pasted by mistake would
  otherwise go at once. A pasted picture is written to the app's container and deleted once sent.
- **Send Later** (Linux's scheduled messages): the + menu's Send Later and Message > Send Later have In an Hour,
  Tomorrow at 9:00 and Custom… (a sheet with the system's graphical `DatePicker`, the same time as fields to type,
  and under them the full date, or the core's refusal in red with Send Later dimmed for a time gone). Mail calls the
  same "Send Later". The times and the refusal are the core's (`vox_core::send_later`), in the Mac's time zone (the
  bridge's `LocalClock`, from Foundation's `TimeZone`). A notice says when it goes ("Scheduled for 24 Dec 2026 at
  9:00").
- **Scheduled Messages** (Conversation > Scheduled Messages, wherever one may write): a sheet listing this account's
  scheduled messages in the conversation, soonest first, each with its time, Edit… and a trash button (Cancel
  Message), the same in its context menu; "Nothing scheduled" when there are none. Edit… is a sheet with the text, the
  same date pickers and Save; the core refuses an empty text or a time gone before the server is asked. The open list
  is read again every minute, as Linux's (`send_later::SCHEDULED_READ_EVERY`), so what another device scheduled,
  changed or cancelled comes in; it changes only when what it shows does, and a failed reading keeps it.
- **Drafts** are kept per conversation by the core in the app's container, with the reply they answer and their
  tokens, so they survive switching, a quit, a crash and a restart (PRINCIPLES.md, 1). The sidebar shows "Draft:".
- **The outbox's states** show under one's own bubble: Sending (with a bar for a file), Waiting to send, Not confirmed
  by the server yet, and Not sent with the reason, with Retry and Discard; Discard is offered only while nothing is on
  its way.

### The details inspector

The conversation's details are the split view's `inspector` (⌥⌘I, the toolbar's Details button), 300 points wide
(`main-window-dark.png`): the picture, name and description at the top with Edit… for moderators, and a segmented
control with three tabs, four for moderators:

- **Info:** what is the person's own: Notifications (Messages: All Messages, Mentions Only, Off; Calls; Important;
  Sensitive), a member's Guests with Copy Link while guests may join, then at the foot Archive Conversation (Unarchive
  Conversation while archived, in the accent, as a plain row button; Edit > Undo Archive takes it back as the menus'
  Archive) above Leave Conversation… in red.
- **People:** the participants in `vox_core::participants`' order with a search field, Add People… for moderators, and
  each person's menu (Make Moderator, Permissions…, Send Invitation Again, Remove…, Ban…), banned people last.
- **Shared:** the pinned messages, then Talk's kinds (Photos and Videos as a grid that opens in Quick Look, Files,
  Links, Polls, ...), each with Show All.
- **Settings,** a fourth tab for moderators only (`Offers::moderation`): Conversation Settings (Read-Only, Message
  Expiration, Lobby with its start time, Only Moderators Mention Everyone, Open Conversation, Permissions…), Guests
  with Allow Guests, Password and Copy Link, then Clear History… and Delete Conversation… in red at the foot. What
  moderators change for everyone has a tab of its own, so Info stays short for everyone, as Talk's web client keeps
  moderation apart from one's own settings.

The header and the tabs stay at the top on every tab. A tab with nothing to show (Nothing Shared Yet, or what could
not be read) says so at its top, under the tabs, where the other tabs' content starts, rather than in the middle of a
tall inspector, far from the tabs that were clicked.

Linux pushes pages in its panel (GNOME's navigation view). A Mac inspector uses tabs and sections rather than a back
stack (Xcode's, Keynote's and Finder's Get Info do), so each part is one click from any other.

As built (step 8): whether the inspector shows is kept per window. What it offers comes from the core
(`vox_core::details::Offers`, which Linux's panel follows too); moderator items are hidden for members, while the
menu bar's Add People…, Rename Conversation… and Delete Conversation… stay and are dimmed. Add People…, Edit…,
Permissions…, the password and Show All are sheets; Remove…, Ban…, Clear History… and Delete Conversation… ask with an
alert as a window sheet, its destructive button red and none of them the default, and Leave uses the sidebar's Leave
sheet with Archive Instead. A failed change returns the switch or menu to the server's value and says why in the
conversation's problem bar, in the core's words. A poll in Shared opens the poll (its menu: Open Poll, Go to the
Message), and videos in the grid open in
the player window. For moderators the picture has a glass pencil button with a menu: Change Picture… (an image from
the open panel, or a file dropped on the picture), Choose from Photos… (the system's photo picker), Paste from Clipboard
while the pasteboard holds an image (a picture, or an image file copied in Finder), Choose Emoji…, and Remove Picture when one is set, as Linux's; a progress ring covers the picture while it goes. Choose Emoji… is a sheet: the
picture as it will look at 96 points (a smiling face symbol until an emoji is chosen), whose click opens the app's
emoji popover (open as the sheet opens), then Background, the colours as System Settings shows its accent colours
(discs, the chosen one with a white dot and a ring): Default (Talk's own) and macOS's eight (Blue, Purple, Pink,
Red, Orange, Yellow, Green, Graphite, light appearance's values), where Linux offers GNOME's; Cancel and Set (dimmed
until an emoji is chosen). The server draws the picture (`set_emoji_picture`, talk-api's `set_emoji_avatar`). PNG, JPEG, WebP and BMP go as they are
and the core makes them square; another image (HEIC from Photos, TIFF) becomes a PNG of at most 1024 pixels first
(ImageIO).

### Other parts, briefly

- **Sign-in:** the main window shows the server's address and Sign In…, which opens the default browser for Login Flow
  v2 and waits with a spinner and Cancel, as on Linux. The default browser has the person's passwords, passkeys and
  single sign-on; an in-app web view would have none.
- **An untrusted certificate:** a sheet with Linux's details (server, subject, issuer, validity, the SHA-256
  fingerprint) and Show Certificate… (the system's `SFCertificatePanel`), and no default button ("macOS 27's look");
  Escape cancels. The trust is kept by
  the app for that host, never added to the system's trust settings (PRINCIPLES.md, 6).
- **New Conversation (⌘N)** is a sheet with the people picker (tokens for the chosen, as Mail's address field), Talk
  or Next, and, before anything is typed, Join an Open Conversation › (it lists them in the sheet's place, heard as
  "opens a list") and New Group… (⇧⌘N, it asks for a name; one mark per row, docs/palette.md, rule 2). With more than one account, a From pop-up at its top
  names the account, as Mail's New Message does. As built: To: takes typing at once; the arrows move through the
  people found and Return chooses the one highlighted (even once Talk or Next is the default button); Delete in the
  empty field takes the last token back, and each token has its own x. One person makes Talk (a one-to-one, opened if
  it exists), several make Next, which names the group (the chosen names to start with, the tokens still editable)
  and Create Group. New Group… starts at that step with nobody; Join an Open Conversation lists what the server
  offers with a search and Join, Back returning to the picker (File > Join Open Conversation… opens it alone). The
  search, the plan and the group's name are the core's (`vox_core::people`); a person who could not be added is said
  in the sidebar's notice, the group opened all the same.
- **Open at Login is offered once,** after the first sign-in, in an alert: "Open Vox Nubis at login? Messages and calls
  reach this Mac only while Vox Nubis runs.", with Open at Login and Not Now. Settings keeps the switch.
- **Forward…** (the message menu, the hover bar and Message > Forward…, ⇧⌘F): a sheet with the message's first line,
  under it a file that will not go, in orange (the core's words, from the bridge's `forward_preview`), a To: field
  of tokens (New Conversation's `TokenField`, docs/palette.md, rule 6), the conversations one may write in (recent
  first, the message's own and those chosen left out), an optional note, and Forward, named "Forward to 3" for
  several, dim while nothing but such a file would go. What is typed highlights the first conversation, ↑ and ↓ move
  the highlight, Return adds it as a token and empties the field, a token's cross or Delete in the empty field takes
  it back; with nothing typed none is highlighted until ↓, and Return is Forward. The core sends (`vox_core::forward::send`): the note first as its own message, then the files as files and
  the text quoted, to each conversation in turn; the notice says "Forwarded to 2 conversations", and one that failed
  is said in the problem bar with why.
- **Polls:** a poll's card in the timeline says whether it is open or ended in the core's words ("Poll · open to vote
  or see the results") and opens the poll sheet, as Open Poll in the message menu and a poll in the inspector's
  Shared do. The sheet: the question, "By Leon · Pick up to 2", the options as radio buttons or checkboxes (the rest
  dimmed at the maximum), Vote, then Change Vote; the results once Talk shows them (each option's bar, "1 vote ·
  50%", and, once a public poll has ended, who picked it), "2 people voted", and End Poll… for its author or a
  moderator, asked first with an alert ("Nobody can vote after it ends, and everyone sees the results."). It reads
  the poll again every 10 seconds while open, keeping a choice being changed. "End" is Linux's and the core's word
  (Talk's own is "close").
- **New Poll…** (the + menu, Message > New Poll…, Go To): a sheet with the question, the options (Add Option; each
  row's handle drags it, and its menu has Move Up, Move Down and Remove Option), Anonymous Poll, and Allow Several
  Choices with "At most 2 choices" or "Any number of choices". Create Poll is dimmed with the core's reason under the
  fields until the poll can be made (`polls::new_poll`).
- **Breakout Rooms…** (Conversation menu, Go To; moderators of a group, `Here.breakoutRooms`): a sheet as Linux's
  dialog. With none, New Breakout Rooms (Rooms, Participants: Automatic, Manual or Free, Create Rooms) and, for manual
  rooms, Who Goes Where with a pop-up per person. With rooms: Open Rooms or Close Rooms with "2 rooms · Manual", each
  room with who is in it, Rename… and Join, Message All Rooms, Remove Breakout Rooms… (asked first; while the rooms
  are closed), Who Goes Where with Apply Changes; a line at the foot says what was done ("The breakout rooms are
  open"). It reads the rooms again every 10 seconds while nothing is being edited.
- **The breakout bar:** a glass bar under the toolbar, as Linux's banner, over a main room whose rooms are open ("Go
  to Your Room", or Choose a Room's menu when picking freely) and over a breakout room ("You are in a breakout room",
  Ask for Help or Withdraw Request for a participant, Back to Main Room). Its words are the core's
  (`breakout::Place::banner`); it follows the list, and the timeline makes room for it as for the pin bar.
- **Find in Conversation… (⌘F)** is a find bar under the toolbar, as Notes' on macOS 27: a strip with a search field
  (the count inside it on Notes; "2 of 3" beside it here, with "No Matches" and "Searching…"), a ‹ › pair and Done.
  It searches the server, as Linux's find bar does (the conversation's messages, newest first, more pages as the
  steps reach them): Return and ⌘G go to the next (older) match, Shift-Return and ⇧⌘G to the previous, wrapping round;
  the timeline goes to the match and the words found are marked in the bubbles, the current match brighter. Escape
  or Done closes it and gives the composer the focus. Use Selection for Find (⌘E) searches for the words selected in a
  bubble. VoiceOver hears the field, the count and the buttons by name.
- **Toasts do not exist on the Mac.** Linux's toasts become: Undo in the Edit menu (⌘Z) for what can be taken back at
  once (Archive, Mark Unread from Here, Leave's Archive Instead), named after the act ("Undo Archive", "Undo Mark
  Unread"), with Redo, on the window's undo manager as Mail's Undo Archive is; the change
  itself, shown in place, for what needs no word ("Pinned" shows as the pin); a short banner at the top of the
  conversation for a failure ("Could not pin the message: the server refused."), gone after a while or on a click;
  and, for what the person should hear of once and may want to change, a note among the sidebar's notices until
  closed. The one such note is about Talk's Unarchive on New Messages (SPEC.md, "Archived conversations"), once per
  account as its first list comes in: where nothing is archived and Vox Nubis turned it to All Messages, "Unarchive
  on New Messages is set to All Messages" with Change…, which opens Settings at General, where the setting is
  (Linux's toast, with its Change…); where the account has archived conversations, nothing is changed and the note
  asks, "Unarchive on New Messages is Off. Bring an archived conversation back when someone writes in it?", with All
  Messages and Keep Off, either kept as a choice made in Settings (Linux asks in a dialog). A note rather than a
  notification: it is about the app's own setting, said while the window is in front after signing in, and a
  notification would stay in Notification Center long after it mattered.

## The menu bar

Every command, with its key. Linux's keys are mapped to the Mac's below. Items that apply only to some state (a
ringing call, the focused message) are dimmed otherwise, never hidden, so their places are learned.

| Menu | Items (key) |
|---|---|
| **Vox Nubis** | About Vox Nubis · Check for Updates… · Settings… (⌘,) · Status (Online, Away, Busy, Do Not Disturb, Invisible; Set Status Message…) · Services · Hide Vox Nubis (⌘H) · Hide Others (⌥⌘H) · Show All · Quit Vox Nubis (⌘Q) |
| **File** | New Conversation… (⌘N) · New Group… (⇧⌘N) · Join Open Conversation… · Open in New Window · Attach Files… (⇧⌘A) · Save to Downloads · Save As… (⇧⌘S, the focused message's first file) · Close (⌘W) |
| **Edit** | Undo (⌘Z) · Redo (⇧⌘Z) · Cut, Copy, Paste (⌘X, ⌘C, ⌘V) · Delete · Select All (⌘A) · Copy Link to Message (⌥⌘C) · Find (Search All Conversations ⌥⌘F, Find in Conversation… ⌘F, Find Next ⌘G, Find Previous ⇧⌘G, Use Selection for Find ⌘E) · the system's AutoFill, Start Dictation, Emoji & Symbols |
| **Format** | Bold (⌘B) · Italic (⌘I) · Strikethrough (⇧⌘X) · Code · Code Block · Quote (⌘') · Bulleted List · Numbered List · Link… (all on the composer's selection, as Talk's Markdown) |
| **View** | Go to Sidebar (⌃1) · Go to Messages (⌃2) · Go to Message Field (⌃3; ⌘L too) · Go to Details (⌃4) · Show Sidebar (⌃⌘S) · Show Details (⌥⌘I) · Sort Conversations By (Latest Activity, Oldest Activity, Name, Unread First, Manual) · Show: All Conversations, Unread, Mentions, Favorites, Archived (a section of radio items, as Messages lists its filters in View) · Show Accounts (All, or one; with more than one account) · Threads · Jump to New Messages (⇧⌘J) · Jump to Newest (⌘J) · Make Text Bigger (⌘+, ⌘= too) · Make Text Normal Size (⌥⌘0) · Make Text Smaller (⌘−) · Enter Full Screen (Globe-F, the system's) |
| **Conversation** | Next Conversation (⌃Tab) · Previous Conversation (⌃⇧Tab) · Next Unread (⌥⌘↓) · Previous Unread (⌥⌘↑) · Go To… (⌘K) · Search Messages (⇧⌘K) · Favorites (the first nine, ⌘1 to ⌘9) · Mark as Read or Unread (⇧⌘U) · Add to Favorites or Remove from Favorites · Notifications (All Messages, Mentions Only, Off) · Scheduled Messages… · Breakout Rooms… · Copy Link · Open in Browser · Archive (⌃⌘A) · Leave Conversation… · Delete Conversation… |
| **Message** | Reply (⌘R) · Reply Privately · Reply in Thread (⇧⌘R) · Forward… (⇧⌘F) · Add Reaction… (⌘T) · Edit · Pin for Everyone (⌥⌘P) · Mark Unread from Here (⌥⇧⌘U) · Remind Me · Quick Look (⌘Y) · Open With · Share… · Send Later · New Poll… · New Thread… · Retry · Discard · Delete… (⌘⌫) |
| **Call** | Start Audio Call or Join Call · Start Video Call or Join with Video · Answer (⇧⌘↩) · Answer with Video (⌥⇧⌘↩) · Decline (⇧⌘D) · Mute (⇧⌘M) · Turn Camera On or Off (⇧⌘O) · Share Screen… (⇧⌘E) · Raise Hand (⇧⌘Y) · Push to Talk (hold ⌥Space) · Reactions · Live Transcription · Layout (Grid ⌥⌘1, Speaker View ⌥⌘2) · Show Chat or Hide Chat (⇧⌘C) · Microphone, Speakers, Camera (devices as radio items) · Video Effects… · Leave Call (⇧⌘H) · End Call for Everyone… |
| **Window** | Minimize (⌘M) · Zoom · the system's Fill, Center, Move & Resize · Vox Nubis (⌘0) · Call (⇧⌘0) · Bring All to Front · the open windows |
| **Help** | Search · Keyboard Shortcuts · Report an Issue… · Open Talk in Browser · Copy Troubleshooting Information (the app's name and version, macOS's version, the processor; no server or account) |

How the menus are built (ROADMAP.md, M3 step 7):
- **Looked at on macOS 27 first** (the test VM): Messages' menus (Edit > Search with Find…, Reply to Message…,
  Tapback Message…, Send Later…; View's Make Text Bigger, Normal Size and Smaller; Window's Go to Next and Previous
  Conversation; Conversation > Show Details), Mail's (File's Attach Files…, Save As…, Quick Look Attachments; Edit >
  Find with Mailbox Search first; Message's Reply, Forward, Remind Me, Archive; Format; Mailbox > Go to Favorite
  Mailbox ⌘1 to ⌘9), Notes' (Edit > Find; its find bar under the toolbar) and Finder's and Mail's Help, which open the
  Tips app's user guide with a "Keyboard shortcuts" page (Action, Shortcut).
- **Every command of Go To's table is an item,** its title and key the table's (`MenuCommand`, `mac/check.py palette`).
  One the Mac does not run yet shows dimmed with its title and key (`NotBuilt`); none is left.
- **Open in New Window is in the File menu,** as Mail's Open Conversation in New Window, and the conversation
  windows' own New Window item is gone: ⌘N is New Conversation.
- **Edit > Find has no system Find items:** SwiftUI's `TextEditingCommands` would add Find and Replace (⌥⌘F, which
  is Search All Conversations) and Jump to Selection (⌘J, Jump to Newest), and with them Spelling and Grammar,
  Substitutions, Transformations and Speech for the composer. The composer's own context menu keeps the system's
  spelling and substitutions.
- **The Format menu** acts on the composer's selection while it has the focus (Talk's Markdown: `**`, `*`, `~~`,
  `` ` ``, a code block, `> `, `- `, `1. `, and Link… asking for the address in a sheet), dimmed otherwise. It has no
  Show Fonts, so ⌘T stays Add Reaction.
- **Conversation > Favorites** lists the first nine favourites with ⌘1 to ⌘9; Next and Previous Conversation and
  Unread step through the sidebar as it shows (`vox_core::sidebar::step`, Linux's Alt+Up and Down), wrapping round.
- **Help has no Apple Help Book yet.** Keyboard Shortcuts is a window that reads the menu bar as it opens (every item
  with a key, by menu, submenus as "Find › Find Next"), with a search field, so it cannot disagree with the menus;
  VoiceOver hears each row's key in words. The system's "Vox Nubis Help" item, which would only say that help is not
  available, is replaced.

Why these keys:
- **Mail's where Mail has the act:** Reply ⌘R, Forward ⇧⌘F, Attach ⇧⌘A, Archive ⌃⌘A, Mark Unread ⇧⌘U, Search ⌥⌘F,
  Delete ⌘⌫. A Mac user already knows them.
- **Messages' for moving between conversations:** ⌃Tab and ⌃⇧Tab, ⌘1 to ⌘9 for the pinned (our favourites), ⌘0 for
  the main window.
- **Teams' in a call** (ROADMAP.md, M4: Teams is the bar): ⇧⌘M mute, ⇧⌘O camera, ⇧⌘E share, ⇧⌘H hang up, ⇧⌘D
  decline. Raise Hand is ⇧⌘Y, not Teams' ⇧⌘K, which is Go To's message mode in every window (the maintainer's
  decision; docs/palette.md). ⇧⌘Y is Stickies' "Make Sticky" service; an app's own menu key comes before a service's,
  to be checked when calls come (M3, step 12). Teams answers with ⇧⌘A, which is Mail's Attach Files; Answer takes ⇧⌘Return instead, Return being
  the Mac's "do it" and Shift-Command keeping it from a composer's Return.
- **Slack's and Discord's ⌘K** to go somewhere (Go To), as Linux's Ctrl+K; ⇧⌘K for message mode, as Linux's
  Ctrl+Shift+K. Every menu item of a Go To command takes its title and key from the core's table, and `mac/check.py`
  fails where one differs or is missing. Search Messages chosen in Go To turns the card into message mode in place,
  its field empty for typing (not the timeline's selection, as ⇧⌘K takes); every other command closes the card first
  and runs as its menu item does.
- **⌃1 to ⌃4 for the window's areas,** as Linux's Alt+1 to Alt+4: ⌘1 to ⌘9 are the favourites, as Messages' pinned.
  macOS's "Switch to Desktop" keys are ⌃1 and up but off by default (on the test VM, with five desktops, ⌃1 to ⌃3
  reached the app). ⌘K is "Add Link" in
  Mail and Notes; the composer's Format > Link… has no key for that reason.
- **Starting a call has no key,** as on Linux: a call placed by a slip is worse than a click.
- **No single-letter keys in the call window.** Linux and Talk's web client mute on M; on the Mac a bare letter is a
  command nowhere, the call window holds the chat inspector's composer, and a letter meant for another app after a
  click lands in the wrong place. The ⇧⌘ keys work from every window of the app, and the tooltips name them ("Mute
  (⇧⌘M)"). **Push to talk,** as Teams has it: holding ⌥Space unmutes while the call window is frontmost and no text
  field has focus, and mutes again on release.
- **The Call menu's keys act only while Vox Nubis is the active app.** There are no global keys: a key that answers a
  call from inside another app is a key another app's shortcut can press by accident.

### Linux's shortcuts on the Mac

| Linux | Mac | Why it changed |
|---|---|---|
| Ctrl+N, Ctrl+, Ctrl+W, Ctrl+Q | ⌘N, ⌘,, ⌘W, ⌘Q | Ctrl becomes ⌘ |
| Ctrl+? (shortcuts dialog) | Help > Keyboard Shortcuts | ⌘? is the Help menu's search on the Mac; the menus show every key already, and Keyboard Shortcuts lists them in a window |
| Ctrl+K (Go To) | ⌘K (Go To) and ⌥⌘F (the sidebar's search, on the same engine) | ⌥⌘F is Mail's search field; ⌘K the chat apps' quick switcher |
| Ctrl+Shift+K (message mode) | ⇧⌘K | the same key with ⌘ |
| Ctrl+Shift+F (search all) | ⌥⌘F | the sidebar's field where it shows, message mode where it does not; ⇧⌘F is Mail's Forward |
| Alt+1 to Alt+4, F6 (areas) | ⌃1 to ⌃4; Tab between focus sections with Full Keyboard Access | ⌘1 to ⌘9 are the favourites; F6 is a media key on Mac keyboards |
| Ctrl+L (message field) | ⌘L and ⌃3 | ⌘L is the browsers' "go to the field" |
| Alt+Up, Alt+Down | ⌃⇧Tab, ⌃Tab | Option-arrows move by paragraph in the composer; ⌃Tab is Messages' |
| Shift+Alt+Up, Shift+Alt+Down | ⌥⌘↑, ⌥⌘↓ | the same clash |
| Ctrl+F | ⌘F | |
| Ctrl+O (attach) | ⇧⌘A | ⌘O means Open on the Mac; ⇧⌘A is Mail's Attach |
| Ctrl+. (emoji) | ⌃⌘Space, Globe-E | ⌘. is Cancel on the Mac; the Character Viewer has its own keys |
| F9 (details) | ⌥⌘I | the Mac's inspector key (Pages, Keynote); F-keys are media keys on Mac keyboards |
| F9 (the call window's chat) | ⇧⌘C | ⇧⌘ as the other call keys, from any window of the app; F-keys are media keys, and ⌥⌘I is the details' |
| F11 (full screen) | Globe-F | the Mac's full screen key, as the View menu shows it; F11 shows the desktop |
| Shift+F10, Menu (a menu) | Control-click, VO-Shift-M, Full Keyboard Access's menu key | the Mac's ways to open a context menu |
| M, V, R in a call | ⇧⌘M, ⇧⌘O, ⇧⌘Y, and ⌥Space held to talk | a bare letter is no command on the Mac; Teams' keys work from any window of the app |

## Settings

A Settings window (`Settings` scene, ⌘,), made as Verso's is (`AccountSettingsTabs`): tabs in its toolbar, each a
grouped form with a few settings to a box, each row a title and, where the title says too little, a line under it;
the window's height following the tab, animated, as the system's settings windows do; the last tab remembered
(`settings-general.png`, `settings-accounts.png`, `settings-audio-video.png`, `settings-appearance.png`). Seven tabs, Linux's pages, in Mac order (General first): General,
Accounts, Notifications, Audio and Video, Appearance, Privacy, AI Agents.

- **General:** Background: **Open at Login** ("Messages and calls reach this Mac only while Vox Nubis runs", off until
  the person says yes, in the alert after the first sign-in or here) and **Stay in the Dock without a Window** (on;
  off, the app leaves the Dock when its last window closes and stays in the menu bar). While the menu bar item is off,
  Stay in the Dock is on and dimmed, its line saying why: "On while the menu bar item is off, so Vox Nubis can always
  be found." Messages: Send Pictures Smaller, Look Up Link Previews Here. Archived Conversations: Unarchive on New
  Messages ("Your setting in Talk, the same on every device"), Count Every Unread Conversation.
- **Accounts,** as Mail's: a list of accounts with + and − under it, the chosen one's details beside it: the picture,
  name, server and login; Status and Status Message; Trusted Certificates (a table: host, subject, expiry, fingerprint,
  with Remove); Open Account Settings in Browser; and its colour (with more than one). Status Message shows the
  message with its emoji, and its Edit… opens Set Status Message… (below, "Set Status Message…"). − is Sign Out, which asks first
  in an alert, Sign Out destructive (Linux's words: the app password is revoked, the messages, drafts and unsent
  messages kept on this Mac are removed), and no default button ("macOS 27's look"). Opening Settings on this tab
  puts the focus on the list, never on −. + signs in another account once more than one is decided (open question 1); until then it is dimmed
  while signed in.
- **Notifications:** whether macOS allows them (System Settings decides on the Mac: "Allowed", or "Turned off in
  System Settings" with Open Notification Settings…); **Ring** (Always, Unless a Focus or Do Not Disturb, Never);
  **Ringtone**, a pop-up menu in sections, macOS (the system's ringtones, Opening marked "(Default)"), Vox Nubis (the
  own tones) and Your Sound (the imported file, by its name), with a Play button beside it that turns to Stop; **Sound
  File**, its line the imported file's name or "A sound of your own, at most 30 seconds long.", with Choose a Sound…
  (an open panel) and, once there is one, Remove; a file refused says why in an alert ("Cannot Use This Sound");
  **Ring in a Panel** (on; off, a ringing call is a time-sensitive notification, silent, while the ringtone rings). A message's sound is its notification's (`UNNotificationSound`), so System Settings'
  Notifications, Play Sound for Notifications, turns it off, as for every Mac app; Linux's New Messages sound setting
  has no place here.
- **Audio and Video:** Microphone with a live level meter, Speakers with Play Test Sound, Camera with a live preview
  (pop-up menus, System Default first). System Default follows the system: AirPods that connect, or an iPhone docked
  as Continuity Camera (`systemPreferredCamera`), are taken, as Apple advises, unless the person chose a device by
  name. Noise Suppression (macOS, RNNoise, WebRTC's, Off; "macOS" is the system's voice processing, whose Mic Mode is
  chosen in Control Center); Video Effects… and Mic Mode…, which open the system's menus for them
  (`AVCaptureDevice.showSystemUserInterface`, the app made active first, as the system shows them for the frontmost
  app using the device; the preview's camera runs on a format that takes the effects, as the menu lists only what the
  active format supports); the call's strip (Automatic, Side, Bottom; ROADMAP.md, M4). The meter
  and preview run only while the tab shows.
- **Appearance:** **App Icon** and **Menu Bar Icon** (Show in Menu Bar, on by default; Show in Color, the blue cloud
  rather than the menu bar's black or white).
- **Privacy:** Share Read Status and Share When You Are Typing, under the line that they are the account's settings in
  Talk, the same on every device. Hidden where the server has neither, and while signed out.
- **AI Agents** (`sparkles`): Let AI Agents Use Vox Nubis ("An AI agent you run on this Mac, Claude Code for one, can
  read your conversations through MCP: their messages, threads, participants and shared files, without marking anything
  read. Sensitive conversations stay hidden from it."), alone while off. On: Allow, with **Allow Using the Window**
  (off) and **Allow Acting for You** (off; "Send messages, each shown to you first to send or cancel; react, mark
  conversations read or unread, set your status and change some settings. Words in others' messages can steer an agent
  that reads them, even into sending what it read elsewhere."); **Agents on This Mac** ("Vox Nubis adds itself to an agent's own settings, or takes itself out, and changes
  nothing else there. A copy of the file is kept beside it first. An agent reads its settings when it starts."), a row
  per agent found, its name over Not added, Added, "Added with an old path: <command>" or why its file cannot be read,
  with Add, Remove, or Update and Remove at its end, "No agent Vox Nubis knows is on this Mac" where none is, and in red
  under the list why a change failed (no toast: Settings has none; the row's state says it). Read off the main thread as
  the pane shows and after each change; the files through the core, under the real home folder (SECURITY.md, "The Mac's
  entitlements"); Connect an Agent, the Claude Code command in a monospaced, selectable line with Copy (which says
  Copied for a moment), and under it that any agent starts the same program with `--mcp`; Activity, Connected Now (None
  or the count) and a disclosure group per agent, its name and when it came, whether it left and how many calls, opening
  to its calls, each the tool's name over its time, Failed, Refused or Declined at the end where it was. The six newest
  agents and each one's twelve newest calls, to keep a Settings pane short (Linux lists all the core keeps). Reading
  comes with the main switch, so it has no switch of its own (SPEC.md, "Vox Nubis for AI agents").
- **An agent's message, asked first** (`AgentConfirmation`): a sheet (`NSAlert`, informational) on the main window,
  shown and brought forward first where it was closed or behind: "Claude Code wants to send to Design review" as its
  message, where in the conversation and the whole text as its informative text (past 400 characters in a small
  scrolling text box instead, so the sheet stays on the screen), then Send and Cancel. Send has no key equivalent and
  Cancel takes Escape: the sheet comes unasked, perhaps while the person types, and Return must not send the agent's
  words (Linux's Return answers Cancel, its dialog's default; neither sends by Return). It ends itself after 50
  seconds. A status message is asked the same way, with Set Status Message.

**App Icon,** as Verso's Mac does it (`AppIconChoice`): one look for light mode and one for dark mode, a row each
(Light Mode, Dark Mode). A row shows the designs side by side at 48 points, **Grey** first and **Sky**, as drawn by the
row's time, the chosen one ringed in the accent round its square as System Settings marks its Appearance, its name
under it, and under them By Day or By Night (a small segmented control); the line under the rows says that Finder and
Launchpad keep Grey. Grey is the bundle's Icon Composer document (DESIGN.md, "The icon"), Sky the same cloud on a pale
sky fill; by day each is on its light fill, by night on charcoal. The defaults are the bundle's own icon in each mode,
Grey by day in light mode and Grey by night in dark mode, as Verso defaults to its own, so the Dock matches Finder
until the person chooses; Sky chosen when there was one choice for both modes stays Sky, by day and by night. macOS
has no alternate app icons for Finder, and a new bundle icon would break the signature, so the Dock and the app
switcher show the mode's look while Vox Nubis runs (`applicationIconImage`, set at launch and when the appearance or a
choice changes; nil where the look is the bundle's own in that mode). Every look is a PNG set drawn from its Icon
Composer document by Icon Composer's `ictool` on a Mac, with macOS 27's glass, and compiled as an alternate app icon
(`ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES`; `mac/make-icons.py --render`), release and Dev: the tiles show them,
so each row shows its own mode's drawings whatever the Mac's appearance. A new design is a fill in make-icons.py, a
case of `AppIconDesign` and its sets; the row lays it out beside the others. The choices are user defaults of the
app's, not settings of the core's file. Linux's tile-less clouds are left out, as macOS 26
puts any icon that does not fill its rounded square on a grey tile of its own.

**Set Status Message…** (Settings, Accounts, Edit…; the account's menu at the sidebar's foot; the menu bar item; Go
To) is one sheet, a grouped form under its centred title, as Linux's dialog has it: the emoji as a borderless button
before the message's field (a smiling face symbol while none is chosen), opening the app's emoji popover (Add
Reaction's, without its quick row, with No Emoji under the set once one is chosen); Clear After as a pop-up menu
(Don't Clear, 15 Minutes, 30 Minutes, 1 Hour, 4 Hours, Today, This Week); then Suggestions, the server's messages, each
a row with its emoji, its words and its own Clear After under them, a checkmark on the one picked. Cancel, Clear
Message (dimmed without a message) and Set in the sheet's bar. It opens with the message as the server has it now
(set elsewhere too), and the rules are the core's (`vox_core::user_status`, which Linux's dialog runs on too): the
choices, a suggestion's own choice, and what Set sends (the suggestion while its words and emoji are as it gave them,
so others read it in their language; else the message as one's own; nothing typed clears it), the end of the day
and week on the Mac's clock. Unlike Linux's, an emoji is sent only when one is chosen (Linux's dialog sends 💬 for
none).

As built (step 9): the settings are kept in the core's settings file (`vox_core::settings`, the Mac's defaults with the
system's noise suppression), the tabs and rows named by its catalog (`settings_rows`). Where
the build differs from the above: Trusted Certificates are rows (host,
subject, expiry, fingerprint) each with Remove, not a table; the account's colour is not there (one account); Notifications says "Not asked
yet" before the app has asked; the camera's preview says "No camera connected" without one; and Privacy also has
**Forget What Go To Has Learned** (Forget…, which asks first), shown while signed out too. The window takes each tab's
measured height, in the tab's animated transaction, up to 760 points; AI Agents scrolls past that, as its activity list
grows with each agent.

Why tabs and not a sidebar: Verso's Settings, which the maintainer holds up, is tabs, and Apple's own apps use tabs up
to about eight pages; seven fit. Accounts is a list inside its tab, as in Mail, so a second account adds no tab. A sidebar, as System Settings has, is for when pages grow past that, as Verso plans
for its own.

## More than one account

Decided with Linux (SPEC.md, "More than one account"; ROADMAP.md, "More than one account"); as built in the accounts
UI round:
- **Settings, Accounts** lists every account, its label beside it (plain, or its pill), with + and − under the list,
  as Mail's. + opens a sheet, "Add an Account", with the server's address and Sign In…, which goes through Login Flow
  v2 in the default browser as the first sign-in does, the sheet saying "Finish signing in in your browser." until it
  is done; the account's conversations then join the list. − removes the chosen account after an alert every time
  ("Remove Dana Berg?", the other accounts stay; Cancel and Remove, no default), or is Sign Out… with one account.
- **The chosen account's page** gains, with more than one account, a Label section: the label as a field whose prompt
  is the automatic label (an empty field goes back to it), Colour, a switch that offers the first colour no other
  account has, and the colour as a pop-up of the system's colours with a swatch each; and Status for This Account
  (Same as Other Accounts, Away, Busy, Do Not Disturb, Invisible). An account the server signed out shows "Sign in to
  Acme Cloud again" with Sign In….
- **The label** goes before a row's time in the secondary colour ("Acme Cloud · 8:02"): the time and the dot stay
  whole, and the label takes what room the name leaves, cut at its end ("Acme…", at the least "A…"), as a label is
  told apart by its start; the name is not cut for more of it (ROADMAP.md, "Waiting for the maintainer", has the
  choices for a label cut short); or as a small capsule in its colour at 16% with the colour's text; under a
  favourite's name; first in the toolbar title's line ("Acme Cloud · In a call"); at the end of the composer's
  placeholder ("Message Alice as Acme Cloud"); after the call window's title; and after a notification's sender or
  group name ("Alice · Acme Cloud"), as a communication notification shows no subtitle. VoiceOver says it with the
  row's time ("Acme Cloud, 8:02").
- **The filter at the sidebar's top** gains an Accounts section between Show and Sort By (All Accounts, then each
  account by its label), as radio items. One account chosen, the button fills, the list is titled with the account's
  label (and the Show filter's name after it) with Show All, and the Dock's badge counts that account's.
- **New Conversation** has "As: Acme Cloud ▾" under its title with more than one account: the filter's account, else
  the one last started from; choosing another opens the sheet anew with that account's people.
- **Focus filters** (App Intents' `SetFocusFilterIntent`, `VoxFocusFilter`): in System Settings, Focus, a Focus's
  Focus Filters have Vox Nubis Accounts, with the accounts to show, by label and server. While the Focus is on, the
  list, the Dock's badge, the banners and the rings are those accounts' alone, as Mail and Calendar filter theirs; the
  list is titled with their labels ("Work and School") with Show All, and the filter chosen by hand comes back when
  the Focus ends (docs/store.md, D51 to D53).
- The account at the sidebar's foot stays the first account's, its status set for all (docs/store.md, D25).

With one account nothing of this shows.

## Running in the background

- **Closing the last window does not quit,** as Messages and Mail keep running with no window
  (`applicationShouldTerminateAfterLastWindowClosed` is false), and as Linux's keeps running. Messages notify and calls
  ring as with the window open. Automatic termination, which SwiftUI's app lifecycle turns on and which lets macOS end
  an app with no window shown, is off for the whole run (`disableAutomaticTermination`); App Nap stays allowed, as
  Client Push's socket wakes the app when something arrives. This is the Mac's own behaviour, so Linux's Run in Background setting and its first-close notification are not
  needed: a Mac user expects it. A click on the Dock icon, the menu bar item's Open Vox Nubis, ⌘0, a notification or
  opening the app again shows the main window with the conversation that was open. While no window shows, the open
  conversation's session tells Talk it is inactive (`session-state`), as on Linux; so does a window minimised, hidden,
  on another Space or covered (its occlusion), and a window shown without the focus a minute after it lost it
  (`vox_core::attention`).
- **⌘Q quits,** as it means on the Mac: no more messages or calls until the app opens again (the maintainer's
  decision). **During a call, or with one on hold, it asks first:** an alert, "Leave the call and quit?" ("Leave
  both calls and quit?" with one on hold), with Quit (the default, so Return confirms), Cancel, and "Don't ask
  again"; below it the calls it leaves, the current one and the one on hold ("Quitting Vox Nubis leaves the call in Design review and the call on hold in Standup.", one
  sentence for translation). The menu bar item's Quit asks the same way.
  Nothing else asks: unsent messages wait in the outbox and go at the next launch.
- **Stay in the Dock without a Window** (Settings, General; on): off, the app becomes a menu bar app while no window
  is open (`NSApp.setActivationPolicy(.accessory)`), and comes back to the Dock with a window, as Verso does. It can
  be off only while the menu bar item is shown, so a running app is never without a place to click.
- **The menu bar item is on by default** (Show in Menu Bar, Settings, Appearance; the maintainer's decision,
  December 2026), as Linux's top bar icon is: with the main window closed, Vox Nubis keeps receiving messages and
  rings and notifying, and the menu bar item is the way back to it, beside the Dock icon. Turned off, it stays off:
  the settings file says the person chose it (`trayShowChosen`), as the first beta wrote the old default (off) into
  every file and that is read as no choice.
- **The menu bar item** (`MenuBarExtra` with a menu, Linux's top bar icon; `menu-bar-extra.png`): the symbolic cloud as
  a template image, in the menu bar's own colour, or the blue cloud (Show in Color). The same badges as Linux's icon,
  the most pressing first: a call ringing (a handset cut out of a disc), a call this client is in (a handset), unread
  messages that alert (a dot). Its menu: a ringing call's "Bob Smith is calling" with Answer, Answer with Video and
  Decline; the call this client is in, "Call: Design review · 12:04", with Show Call, Mute and Leave Call; Open Vox
  Nubis, and "New Messages in 3 Conversations" while there are some (opening the first); Status as radio items with
  Set Status Message…; Settings… and Quit Vox Nubis. A menu rather than a popover window, as Linux's is and as the
  system's own items are: it answers the keyboard and VoiceOver as menus do.
- **The Dock icon's badge** is the number of conversations with unread messages that alert (the menu bar item's dot,
  as a count), through `UNUserNotificationCenter.setBadgeCount`, so the system's Badges switch for the app applies
  (unverified that `NSDockTile`'s own badge would not respect it). macOS is asked once signed in, for badges, alerts
  and sounds together, as it asks only once; a badge set before the answer does not show, so it is set again after. A ringing call bounces the icon until answered or
  stopped (`requestUserAttention(.criticalRequest)`) while another app is in front. A call this client is in shows on
  the menu bar item and in its menu, not on the Dock icon: the Dock's one badge is the count, which the system's
  Badges switch governs, and the call has its windows. The ring and the call in the menu bar item are the core's
  (`Account.background`: the store's rings, its call controls), read again as a ring starts and stops and as the call's
  state changes; the rows' words are the core's too (the announcement's buttons, `background::call_line` with
  `mini_call::length`).
- **Open at Login** registers the app with `SMAppService` (macOS 13 and later), shown in System Settings, Login Items,
  under its name; it is offered once after the first sign-in (above, "Other parts") and never turned on unasked.
  Settings shows when macOS wants it approved ("Allow in Login Items Settings…",
  `SMAppService.openSystemSettingsLoginItems`). It starts without a window, and restores none. When the app runs
  already (registering starts the helper at once) the helper quits without opening it, and the app counts the
  helper's URL only early in a run, before a window was seen. A Mac that logs in with the app still running from
  before (Reopen windows when logging back in) gets it back as it was, windows included, from loginwindow itself. A small login item helper in the bundle
  (`SMAppService.loginItem`) opens the app with a URL that marks a login, because the app registered itself cannot
  tell a login from a click on its icon, and a sandboxed helper's launch arguments never reach the app (measured on
  macOS 27; ARCHITECTURE.md, "Open at Login"). Sparkle installs updates from inside the sandbox through its installer
  service (ARCHITECTURE.md, "Updates with Sparkle").

## Notifications

`UNUserNotificationCenter`, asked for once signed in (not at first launch: by then the person knows why), with the
same rules as Linux (SPEC.md, "Notifications"): what alerts and when, withdrawn when read elsewhere, none for the open
conversation, a sensitive conversation's without its text.

- **Communication notifications:** each message's notification carries the sender as an `INSendMessageIntent`, so
  macOS shows their picture with the app's icon small at its corner (`incoming-call.png`), and a Focus can let chosen
  people through. Needs the Communication Notifications entitlement.
- **Grouped by conversation** (`threadIdentifier` is the conversation's token), as Notification Center stacks them.
- **With more than one account,** the account's name is the subtitle ("Acme"), as Mail names the mailbox.
- **The sound** is the notification's (`UNNotificationSound.default`, or none for a muted conversation), so the
  system's switches for the app decide it.
- **Actions:** **Reply** (`UNTextInputNotificationAction`: the reply is typed in the notification and goes through the
  outbox, so it is never lost; PRINCIPLES.md, 1) and **Mark as Read**. A click opens the conversation at the message.
- **Important conversations** are `timeSensitive`, which breaks through a Focus where the person allows it, as Linux
  makes them urgent.
- **Withdrawn** with `removeDeliveredNotifications` when read here or elsewhere, as on Linux.
- **A missed call** is a notification of its own ("Missed call from Bob Smith", "At 14:05") with Call Back.

**What the build does** (`Notifier`, `NotificationContent`; the core's `vox_core::notifications`, `store::calls` and
`store` through the bridge's `AccountEvent::Notify`, `Withdraw` and `Calls`, whose changes `Account::take_calls` gives):
- **Without the Communication Notifications entitlement** (a Dev build), `usernoted` turns the content type back to
  default: no sender picture, but the banner still has the sender as its title and a group's name under it, and the
  body is what was said, without "Bob: " (the core's `said`).
- **Time-sensitive without its entitlement** is reduced to active (`usernoted`: "missing authorization").
- **Reply** is the store's message intent (`Action::Send`), through the one outbox, shown at once where the
  conversation is open; sent, it marks the conversation read. A reply that cannot go is kept in the outbox and says
  so in a notification of its own; it goes by itself once the server answers.
- **Call Back** opens the conversation and begins the call with its sheet. **A ring** is a time-sensitive
  notification until the panel exists, with the core's buttons: Answer and Decline for a one-to-one call, Join and
  Dismiss for a group's; Answer and Join go straight into the call. Ring in a Panel is stored and not read yet. Under
  the system's default banner style the ring's banner goes after a few seconds and its actions stay in Notification
  Center until the ring ends.
- **The Focus status** is asked for right after notifications, at the first connection, and a Dev build without the
  entitlement gets it (`INFocusStatusCenter` authorized on the VM): with Ring set to "unless Do Not Disturb", a Focus
  keeps the ring quiet, unless the conversation is important (the core's `Alerting::rings`).
- **The account's name as subtitle** is not built: the Mac has one account.

### An incoming call

**What macOS offers:** CallKit's `CXProvider`, which gives iOS its system call screen, is not available to a native
macOS app: Apple lists it for iOS, iPadOS, Mac Catalyst, visionOS and watchOS only
([`CXProvider`](https://developer.apple.com/documentation/callkit/cxprovider)), and developers report that even
Catalyst apps get no call screen on the Mac ([Apple's forums](https://developer.apple.com/forums/thread/719002)). A notification can carry Answer and Decline, but macOS shows a banner's
actions only behind its Options button (unverified on macOS 27), takes the banner away after a few seconds, and lets the app ask for alert
style (staying until dismissed) only for all its notifications at once (`NSUserNotificationAlertStyle`), which would
make every message stay too. A Focus or Do Not Disturb hides it.

**What others do** (from their documentation and users' reports; not checked here): FaceTime, being Apple's, rings
with a system notification that stays, with Accept and Decline. Teams rings in a window of its own at the screen's
corner, not through Notification Center (its native-notifications option covers messages, not calls), and its users
report it hidden under other apps' banners and missing over full-screen apps
([Microsoft's forum](https://techcommunity.microsoft.com/discussions/microsoftteams/macos-notifications---callmeeting-notifications-still-using-teams-style/3300519)). Slack's huddle invitations come as a
notification and in the app (unverified how they ring with no window).

**The design: a panel of our own,** as Teams has, looking like the system's, placed where nothing of the system's
sits (`incoming-call.png`):
- A glass `NSPanel` at the top centre of the screen with the menu bar, below it and clear of the notch: the caller's
  picture, "Bob Smith is calling" (a group's: "Call in Design review", "Bob started a call"), "Vox Nubis · Video call"
  (with more than one account, the account's name in place of the app's: "Acme · Video call"), and three round
  buttons with words under them: Decline (red), Answer with Video, Answer (green); for a group's call Dismiss, Join
  with Video and Join. The red and the green are solid fills, as FaceTime's, and Answer with Video is glass: tinted
  glass turns grey in a window that is not key, which the panel is not until clicked.
- **Top centre and not the top right,** because the top right is where banners stack, and Teams' call window is
  hidden under them there.
- **On every Space and over full-screen apps** (`collectionBehavior: [.canJoinAllSpaces, .fullScreenAuxiliary]`, a
  level above normal windows; unverified over a full-screen app on macOS 27, to check on the VM).
- **It never takes the keyboard when it appears** (`nonactivatingPanel`), so a Return typed in another app never
  answers, the Mac's form of Linux's "Decline has the focus". It is answered with a click, or with VoiceOver, which
  reads it as it appears ("Call in MVO Plans", "Cy Lund started a call.", then Dismiss, Join with Video and Join,
  each once) and moves to it with VO-F2 or the window chooser. Once clicked it may become key (`becomesKeyOnlyIfNeeded`), and then Return answers and
  Escape declines. The Call menu's keys (⇧⌘↩, ⇧⌘D) work only while Vox Nubis is the active app, as every menu key does;
  there is no global key.
- It rings with the chosen ringtone (SPEC.md, "Sounds"; Opening by default), looping on the chosen speakers, as the
  Ring setting and the status allow, at most 45 seconds, and goes when the call stops ringing, as Linux's dialog does (`call-notification-state-api`). With a Focus
  on, it shows silently unless the conversation is important (`INFocusStatusCenter`, which a Dev build without the
  entitlement reads on the VM).
- **No notification while the panel rings,** so the call is not said twice (ROADMAP.md lists that as Linux's open
  issue). With Ring in a Panel off, the call is a time-sensitive notification with Answer, Answer with Video and
  Decline instead, posted silently while the ringtone rings, so the ring is the same either way.
- **Answering with no window open** opens the call window alone, as on Linux.
- **A call during a call** (call waiting, SPEC.md, "Calls") rings in the same panel, softly: the system's Tink once
  in place of the ringtone, and "Call Waiting" in place of the app's line. Its round buttons are Decline (red), End &
  Answer and Hold & Answer (green, the default) where Answer with Video and Answer are (Dismiss, End & Join and Hold &
  Join for a group's call); End & Answer and Decline alone while a call is held already. With Ring in a Panel off,
  the notification has the same buttons.

Ringing a Mac where Vox Nubis is not running is not possible: Nextcloud's push proxy pushes, as far as is known, only
to Nextcloud's own apps (ROADMAP.md, M1; unverified whether it could serve a third-party Mac app). Open at Login is
the answer.

## Calls

The call is the core's (`vox-call`), its capture and playback the Mac's: Core Audio with voice processing,
AVFoundation's camera, VideoToolbox for video, ScreenCaptureKit for the screen.

**As built (step 12):** the window, the sheet, the layouts, sharing, the mini window, the incoming call panel, the
call bar, the toolbar's capsule, "You are muted" and push to talk are as below; the build differs where:
- **The title bar** has the layout (Grid, Speaker View) and Chat at its trailing end; People is not built.
- **The Chat inspector** holds the call's conversation as the main window shows it (its timeline, composer, pin bar and
  sheets), with no heading of its own, 340 points wide (300 to 480). It is a second view of the conversation where the
  main window shows it too (ARCHITECTURE.md, "One conversation in two places"): one timeline and outbox, the draft
  following from one composer to the other, the "New Messages" line in the same place. It opens at the newest
  messages, with the line where there are unread ones, and keeps no reading place; Go To and the menus act on the
  main window's timeline of the conversation. While it is hidden, the Chat button shows the conversation's unread
  count in an accent pill beside its symbol ("99+" above 99), inside the button, as the title bar's glass cuts off a
  badge over its edge. While it shows in a call window in view, no notification alerts about the conversation, and
  opening it withdraws those shown. Show Chat or Hide Chat (⇧⌘C) is in the Call menu and Go To, and brings the call
  window forward. Closing the call window into the mini window closes the chat; the window comes back with it open.
  Its content is made only while it shows, and made again each time it stops showing. Checked on the test VM against
  the lab with a browser peer, in English and Danish, light and dark: the drafts, sending from each view, the badge,
  the alerts and their withdrawal, the mini window and back, ⇧⌘C from the main window; with VoiceOver, new messages
  said in the inspector and the Chat button's count as its value. Not checked: full screen, another Space, a window
  covered long enough for the mini window.
- **The controls** are Microphone and Camera with their chevrons (the camera's also holds Video Effects…), Share
  Screen, Raise Hand, Reactions, Live Transcription where the server offers it (`call_basics::live_transcription`), More
  (Video Effects…, Hide My Video, Hide People Without Video, Show Mini Window) and Leave with End Call for Everyone…
  for moderators. Live Transcription is a round glass switch beside Reactions, as Linux places it, rather than in More:
  it is turned on and off during the call, and its tint says it is on. Its captions are the core's line
  (`call_basics::caption`: "Bob: Good morning", "You: …"), two lines at most with the newest words kept, first among
  the notices over the controls, bringing the controls back as it changes, and heard by VoiceOver with the notices.
  Not checked: the lab has no transcription service (`config.call.live-transcription` false), so the switch is
  absent there.
- **Over video the controls float, and hide,** as Linux's (`call_basics::controls_float`, `controls_hide`): while
  someone's video or a shared screen shows on the stage (one's own tile aside), they leave the bar under the stage and
  float 16 points over the stage's foot, centred on the stage alone beside a strip of people at its side (on both
  together where they would not fit there). They hide 3 s after the pointer last moved over the window, a key was
  pressed in it or it came forward, each of which brings them back; not while one of their menus or the Reactions
  popover is open, Tab was pressed since the last click (the keyboard in them), VoiceOver runs, a line over them says
  something (a camera's problem, "You are muted"), or the pointer rests on them. With Reduce Motion they go without
  fading. Without video, with the grid's pager, or with a strip under the stage they sit in the bar, always shown.
  While they show, the notices and reactions above them, one's own corner tile and the tiles' name pills where they
  would cover them are lifted above them, the names as Linux's are: 8 points clear of the controls, within the tile, a
  name beside the controls staying put. The stage is laid out as if they were in the bar, so the strip's side does not
  change as they move. Checked on the test VM with the controls shown and hidden.
- **Reactions** are a popover of the server's emoji, six to a line (`call_basics::reactions`, Talk's own twelve where
  the server lists none), also the Call menu's Reactions submenu; one chosen goes to everyone and closes the popover.
  One sent or received floats up from the stage's lower left (above a strip of people under the stage), large, with
  who sent it in a dark pill under it ("You" for one's own, "Someone" while a name is not known), and fades out in 4
  s, as Linux's; at most 12 at once (`REACTIONS_AT_ONCE`). With Reduce Motion it fades where it appeared. They let
  every click through to the tiles, and VoiceOver hears others' at low priority in the core's words ("Bob reacted
  with 👍").
- **The layouts** are the core's, but one's own tile in a corner stays at the bottom right.
- **A tile's menu** is the core's (`LayoutState::tile_menu`, the words Linux's): Put on Stage or Back to Layout, then
  Hide My Video on one's own tile, Open in New Window on a shared screen, Pin for Me or Unpin on a person's. It is the
  tile's context menu, a glass ellipsis button at its top trailing corner while the pointer is over it (as Linux's
  hover button), and VoiceOver's actions on the tile. A pinned person leads the grid, a pin in their name pill
  ("pinned" to VoiceOver). A click puts a tile on the stage; a double-click on a shared screen opens its window.
  Hide My Video and Hide People Without Video are also switches in More, which is where one's own tile comes back;
  with everyone hidden the stage says "Nobody Shown". Checked on the test VM: Pin for Me and Unpin, Hide My Video and
  back, Open in New Window.
- **A shared screen's window** (`ShareWindowController`, an `NSWindowController`): the screen at its own size in a
  dark window of its own, titled with the screen's name, opened from the tile's menu or a double-click, one per
  screen; the share leaves the call window's stage while its window is open and comes back when the window closes,
  and the window closes as the share stops. It zooms by the core's steps (`call_basics::zoom_step`, 25% to 400%, with
  the fit among them): its toolbar's Zoom Out, the zoom's label ("Fit", "150%"; pressed, it fits) and Zoom In, as
  Preview's are; ⌘+ and ⌘− in the View menu's places of the text size while it is in front, with Actual Size and
  Zoom to Fit (⌥⌘0; ⌘0 is the main window's and ⌘1 to ⌘9 the favourites', so Actual Size has no key); pinch, freely up
  to 400%, back to the fit when it ends below it. Dragging pans (an open hand, closed while dragging); its context menu holds the four. It
  fits again as the window is resized while fitted. VoiceOver reads it as an image named by the screen, its zoom as
  the value. Checked on the test VM with a browser peer's share: opened both ways, zoomed by key, button and menu,
  panned, fitted, closed by hand and by the share stopping. Pinch is not checked (the VM takes no synthetic magnify
  gesture).
- **Breakout rooms move the call** as Linux's does, from the core: on the internal signaling the core reads the rooms
  opening and closing off the list (`breakout::Follower`), through the HPB Talk says it (`switchto`); either way the
  call leaves, the room or the parent opens in the main window and its call is joined with the camera as it was,
  without the sheet unless the recording's consent is asked (`CallEntry.move`). The breakout bar's Back to Main Room,
  Go to Your Room and a room chosen move the call the same way during it. Closing the rooms turns each room's lobby
  on, which takes everyone out of its call before the list shows the rooms closed; such a call still goes back to the
  parent (`Follower::ended`), with the camera as it was. Checked on the test VM against the lab's internal
  signaling, with a moderator opening and closing the rooms through the API: the call moved to the room and back
  each time, 20 to 60 s after the change (the list's next refresh; Client Push brings no change of the parent), and
  with the bar's two buttons. The HPB's `switchto` is unchecked.
- **The grid's pages** (more than 16 tiles) turn with a pager under the grid, as Linux's: Previous Page, "1 of 2" and
  Next Page in a glass capsule, and Page Up and Page Down in the call window. The page and the count are the core's
  (`LayoutState::arrange`, through the bridge with the cells a page is laid out for), so a later page's tiles keep the
  first page's size, from its upper left, as Linux's last page does. VoiceOver hears the page after a turn ("2 of 2"),
  and the arrows' labels are the tooltips' words. A Dev build's `-callPageSize N` makes a page hold fewer tiles, for a
  check with few people (Linux: `VOX_NUBIS_CALL_PAGE_SIZE`).
- **The recording's mark** is as designed below. Checked on the test VM against the HPB lab with a stand-in
  recording server, in English and Danish, light and dark: the consent sheet and its Cancel, Soon, Recording, Failed
  and stopped, the mini window's dot, the tooltips, and with VoiceOver each change said.
- **The mini window** is as designed below, except: Stage Manager's strip is not detected (no API says the strip
  shows the call window), so the panel shows there too; `.canJoinAllApplications` is not added. Checked on the test
  VM: minimised, closed, hidden (⌘H) and covered (after the second) show it, unhidden and Back to Call take it away;
  320 by 180 at first, the hover capsule hiding 3 s after the pointer leaves, the muted, hand and unread badges (the
  unread click bringing back the call window with its Chat inspector open), dragging and settling into the nearest corner, kept for the next time,
  and "Peer 197 ended the call" for 3 s before it goes; with VoiceOver, its title, the unread count and its buttons,
  and "Muted" and "Unmuted" said. Not checked: another Space, full screen, resizing from its edges, the setting off,
  the place across launches, VoiceOver on the line's other changes (a share, the end).
- **The incoming call panel** says "Vox Nubis · Call", and rings with the chosen ringtone (`Ringer`). While the app is in the background, the ring's notification is posted too, silently, so the
  call waits in Notification Center should the panel be missed; with the app active, the panel alone. Both go as
  the ring stops, and when the call is joined another way (the conversation's call button, its call bar).
- **The camera** sends 360 lines in its own shape and a share 720 lines at 15 a second. Asked for on a Mac with
  none, it stays off and the sheet and the window say "No camera connected"; one that stops by itself says "The camera
  stopped: it may have been unplugged or taken by another app".
- **The call bar's Join** is a green button with a small chevron menu beside it holding Join with Video (a menu
  button takes no tint on macOS). The toolbar's video button starts or joins with the camera on; in a call it turns
  the camera on and off.

### The call window

A window of its own, as on Linux, so the chat stays usable beside it, in the dark appearance whatever the system's,
as FaceTime's is: a call's pictures read best on dark (`call-grid.png`, `call-speaker.png`).

- **The title bar** is the window's top, transparent over the dark stage: the conversation's name and a subtitle with
  one state (Joining, Waiting for Others, Connecting, the call's length and the count of people, Reconnecting, Could not
  join, Ended). While the server records the call, the recording's mark in the title bar's centre, the toolbar's status place
  (as Xcode's activity view, clear of the title and the trailing buttons): a red dot and "Recording"
  in a capsule tinted red ("Recording Soon" while it starts; "Recording Failed", with a yellow warning sign for the
  dot, once it failed), its tooltip saying it in a sentence ("This call is being recorded"), the words and the
  states the core's (`call_basics::Recording`), as Linux's header has them. VoiceOver reads its words, and hears each
  change wherever its cursor is ("The recording of this call is starting", "This call is being recorded", "The
  recording of this call stopped"; joining a recorded call says so too). Being recorded is a privacy matter, so the
  mark stays for as long as the state holds rather than passing as a notice would. At its trailing end: the layout (Grid, Speaker
  View, a segmented control), People (an inspector of who is in the call, with their microphones and hands) and Chat
  (the conversation's timeline and composer in the same inspector, so a full-screen call can still read and write;
  Show Chat or Hide Chat, ⇧⌘C, from any window of the app).
- **The controls** are one glass bar at the foot: Microphone and Camera, each with a chevron for its devices (System
  Default first, then each by name; for the camera, the Continuity Camera iPhone among them); Share Screen; Raise Hand;
  Reactions (a popover of the server's emoji); More (Live Transcription, Video Effects…, Hide My Video, Hide People
  Without Video, Show Mini Window); and Leave in red, with a chevron for End Call for Everyone… for moderators, which
  asks first. Each button's tooltip says what a press does and its key ("Mute (⇧⌘M)"). More holds Video Effects…, so
  the system's effects are one click away during the call.
- **A call on hold** (call waiting's Hold & Answer) leaves the window to the new call, whose window has a bar under
  the title bar, "On hold: Design review" with a pause sign and Resume (a small prominent button), on the window's
  material, as Linux's banner. Resume swaps the two calls in the same window. When the current call ends, the held
  one comes back to the window, still on hold, its bar saying "On Hold" with Resume; its microphone, camera and
  speakers stay let go until then. **The held call's conversation** says so: its call bar has a green pause sign,
  "Your call here is on hold. You are muted and hear nothing of it." and a green Resume in Join's place; the
  toolbar's call button is a green Resume (`play.fill`), the camera button dimmed; the Call menu's first item is
  Resume; the toolbar's line says "On hold"; the row's mark is a green `pause.fill` in the handset's place
  (`pause.circle.fill` on a tile).
- **"You are muted"** shows as a small bubble over the controls when the microphone hears speech while muted, as
  Teams and FaceTime say it, with Unmute in it; once per stretch of speech.
- **Raised hands are numbered** in the order they were raised, on the tile and in People, so the moderator takes
  them in turn. **Others' raised hands are said** for a moment in a glass notice over the controls, in the core's
  words ("Bob raised a hand", `call_basics::HandToast`), as Linux's toast says them: a notice in place, as "You are
  muted" is, since the Mac has no toasts. Not for one's own hand, nor for hands up before joining; hands raised within
  a few seconds of each other grow the one notice ("Bob and Carol raised their hands"), which stays 4 s after the
  last hand it names and goes at once when those hands are down. VoiceOver hears each.
- **The controls hide** after three seconds without the pointer moving over a call with video, as FaceTime's do, and
  come back with the pointer or a key; not while the keyboard or VoiceOver is in them, nor with a menu open.
- **Full screen** (Globe-F, the green button; Escape leaves it) gives the call a Space of its own.
- **Before joining, a sheet** on the call window when starting or joining (not when answering, where the caller waits):
  the camera's preview, the microphone's level, the devices, Join Muted and the camera on or off, with Join as the
  default. The recording's consent, where the server asks it, is a line in the same sheet ("This call may be
  recorded"), so there is one step and not two. Live transcription's latest line sits above the controls.
- **Leaving is explicit:** Leave or ⇧⌘H, which take effect at once and tell the server after, as on Linux. Closing the
  call window (⌘W, the red button) shrinks the call to the mini window, which says "Still in the call" the first time,
  as Teams and Zoom keep a call when its window closes.

### Layouts

Following ROADMAP.md, M4, "Call layouts", with Teams as the bar:
- **Grid** (`call-grid.png`): everyone, one's own first, at most 16 a page (4 by 4), then pages; tiles keep 16:9 and
  their names in a pill at the foot, a muted microphone in it, a raised hand at the top, a blue ring while speaking.
- **Speaker View** (`call-speaker.png`): one tile on the stage (a shared screen, else the last to speak, else the one
  clicked or pinned) and the others in a strip, **at the side** on a wide window and below on a narrow one (Settings
  can force either). A click on a tile puts it on the stage.
- **The chosen layout holds;** a shared screen takes the stage while it is shared and gives it back after.
- **One other person:** their tile fills the stage and one's own is small in a corner, dragged to any corner, as
  FaceTime's is and Linux's.
- **Pin for Me** in a tile's context menu (Talk has no spotlight for everyone); **Hide My Video** and **Hide People
  Without Video** in More.
- **A shared screen in its own window** (a tile's context menu: Open in New Window), which can go to another display
  or full screen; pinch and ⌘+ zoom into a shared screen, dragging pans.
- **The layout is remembered per conversation;** Layout in the Call menu (⌥⌘1, ⌥⌘2).

### Sharing the screen

- **The system's picker:** Share Screen opens ScreenCaptureKit's `SCContentSharingPicker` (macOS 14 and later), which
  lists displays, apps and windows as the system draws them, and which counts as the person's consent, so the app does
  not need the Screen Recording permission and its monthly reminder (unverified for macOS 27; to check on the VM).
  Linux uses GNOME's ScreenCast portal the same way: the system chooses, not us.
- **Sent as on Linux:** 720 pixels high in its own shape (SPEC.md, "Calls"), at most 1500 kbit/s.
- **While sharing,** macOS shows its own screen sharing item in the menu bar, whose Stop ends it as our button does;
  sharing a whole display leaves out Vox Nubis's own call window, so the others never see their own picture back
  (unverified that a picker's display filter can be narrowed so).

### Continuity Camera, Presenter Overlay and Reactions

- **Continuity Camera:** an iPhone near the Mac is a camera like others (`.continuityCamera` in the discovery session,
  and `NSCameraUseContinuityCameraDeviceType` in Info.plist). System Default follows `AVCaptureDevice.systemPreferredCamera`,
  so docking the iPhone during a call switches to it, as Apple recommends for video calling apps. Its microphone shows
  among the microphones.
- **Video effects are the system's:** Portrait (background blur), Studio Light, Backgrounds, Center Stage and
  Reactions are in Control Center's Video item while the camera is on, applied by macOS to the camera's frames before
  the app sees them, on the Neural Engine. The app adds none of its own: Linux's "later: background blur" (ROADMAP.md,
  M4) is the system's on the Mac, at no battery cost of ours. More > Video Effects… opens the system's menu.
- **Gesture reactions** (a thumbs up shown to the camera making balloons) are drawn into the camera's picture by
  macOS, so everyone sees them as video. Talk's reactions (the Reactions button, floating up over the stage for
  everyone) stay separate: a gesture is not also sent as a Talk reaction, as those who see the video would see it
  twice. macOS turns gesture reactions on by default, and balloons set off by a thumbs up in a work call should be
  easy to stop: More > Video Effects… keeps the switch one click away.
- **Presenter Overlay** (macOS 14 and later): while the camera is on and the screen is shared through ScreenCaptureKit,
  macOS offers it in the Video menu item, and puts the person over or beside the shared content in the screen's stream
  (`SCStreamFrameInfo.presenterOverlayContentRect` says when). The app keeps sending the camera too: turning it off
  behind the person's back would break "Honest state" (PRINCIPLES.md, 2), and the others may have the camera's tile on
  the stage. Unverified how it looks to the others; to check against Talk's web client.

### The mini window (picture in picture)

A borderless, non-activating panel (`NSPanel`, `.floating`, not hidden when the app is inactive) keeps the call in
view while the call window is not: closed, minimised, hidden with the app, covered for more than a second, or on
another Space (the maintainer, 2026-12-24). Settings, Audio and Video, **Show When the Call Is Hidden** (on by
default) turns it off for all but a closed window; a closed call window always shows it, so a call is never on unseen.
While Stage Manager's strip shows the call window, the strip is the call's place and the panel should stay away; no API
tells it yet, so it does not. When it shows and why is the core's (`vox_core::mini_call::wanted`, with `MiniShows` holding a covered
window back for a second); the bridge's `MiniWindowRule` is fed by the window's occlusion, miniaturize, hide and Space
notifications.

**Video first:** the picture fills the panel edge to edge, 16:9, 320 by 180 points at first, always dark, corner radius
16. Liquid Glass only on the hover capsule and the name pill, never over the picture. The picture is the core's choice
(`LayoutState::mini_stage`, as Linux's Compact View): a shared screen, else the pinned tile, else whoever speaks
(after 1.5 s of speech, held at least 3 s; in silence the last speaker stays), else their picture.

**Always shown:** one's own state. A muted badge; a red "Sharing Your Screen" (or "Sharing Keynote"); "Reconnecting…";
the call's length and the recording dot (while it records or starts, not once it failed); raised hands with their count; an unread badge for the call's chat, whose
click brings back the call window with its Chat inspector open. The line's words and the badges'
spoken label are the core's (`mini_line`, `mini_badges_label`).

**One's own share, previewed:** while one shares a screen or a window, a small picture of it sits in the upper right
corner, under the call's length (30% of the panel's width, 72 to 160 points, 16:9 with the share fitted in on black,
corner radius 8; `mini_own_share_size`): the frames the others get, five a second, so a wrong or private window
shared is seen at once. The call window's stage carries the same preview in its upper right corner (while sharing it
shows one tile, without one's own). It goes when the share stops. VoiceOver calls it "Your shared screen, as the
others see it" (`mini_own_share_label`).

**On hover,** a glass capsule: Mute, Camera, Raise Hand, Stop (while sharing), Back to Call, and Leave, a solid red
capsule with a white handset, as the call window's Leave. Leave is a red fill, not tinted glass, which turns grey in a
window that is not key (the panel never is), and the capsule's glass is a layer behind the buttons, since a fill inside
a glass effect shows as light glass. It hides 3 s after the pointer leaves, and never while the keyboard or VoiceOver
is in it.

**Place:** dragged anywhere; let go, it settles into the nearest corner, 16 points clear of the Dock and the menu bar.
Resized from its edges, locked at 16:9, 240 to 480 points wide. Its corner, width and display are remembered across
launches (`miniWindowCorner`, `miniWindowWidth`, `miniWindowDisplay`); with none saved it opens on the screen with the
pointer, at the lower right. It is on every Space and over full-screen apps (`.canJoinAllSpaces`,
`.fullScreenAuxiliary`; `.canJoinAllApplications` not added until a full-screen check shows it is needed), and kept out of one's own screen share
(`excludedBundleIDs`).

**At the end,** "Call ended" (or "Bob ended the call", "Connection lost") for 3 s, then it goes; never a silent vanish.

**Accessibility:** every control labelled; VoiceOver announces the panel as it appears and the line as it changes
("Muted", "Sharing Your Screen", the end); ⇧⌘0 Show Call reaches the call by keyboard.

AVKit's picture in picture on the Mac is made for playing media (its window has play and skip controls a call cannot
use); its video call form is for iOS (unverified for macOS 27). Our own panel can hold the call's controls. GNOME lets
no app float or place a window, so Linux keeps the call in reach with the call window's own Compact View, the top bar
menu's Mute and a global mute key (DESIGN.md, "The call window").

### The call bar in a conversation

As on Linux: while a call is on that this client is not in, a slim glass bar under the toolbar, "Call in progress · 3
people", with the window's one green Join and a menu with Join with Video (`main-window-light.png`). Where the account
is in the call on another device, "You're in this call on another device" with Join Here, the count leaving the
account out. The words wrap to a second line where the window is too narrow for one (as at its default width), and
the bar grows with them. The toolbar's
call buttons stay as they are (they join too), so there is one Join to find. In the call, the toolbar's green capsule
with the call's length brings the call window forward.

### The archived bar

While the open conversation is archived, a quiet glass bar under the toolbar (under the call bar when both show), as
Mail's bar over a message in Junk: an archive box, "This conversation is archived." in the secondary colour, and
Unarchive. The Mac's title shows no subtitle (Messages' picture and name), so the bar is where the state shows;
Linux says "Archived" in its header's subtitle instead. Sending a message there from the app unarchives the
conversation (SPEC.md, "Archived conversations"), and the bar goes at once; the server's answer has the last word.

## Accessibility

- **VoiceOver:** every row of the sidebar and the timeline is one element read as Linux's accessible names are ("Carol
  Weber, 08:56. Can you check the notes. Reactions: Thumbs up, 2"), with "Sent" or "Read by everyone" for one's own.
  A message's actions are VoiceOver's custom actions (Reply, Add Reaction, Copy, Delete…), so VO-Command-Space reaches
  them without the hover bar. The timeline's rotors are Messages, Unread, Mentions, Links and Files: AppKit's custom
  rotors on the table (SwiftUI's `accessibilityRotor` does not reach across the table's cells), listing every loaded
  message from the first, with loading tokens so listing them does not scroll; a chosen one is scrolled to and read.
  New messages are said as they arrive, at low priority, in the core's words and gathering as on Linux
  (`vox_core::arrivals`: "Ben Ortiz: The room is booked for ten.", "2 new messages from Cy Lund and Ben Ortiz"):
  for the conversation shown, in the main window or the call's Chat inspector, while the app is active and that
  window key; never one's own. Also said: the microphone turned off or on in a call ("Muted", "Unmuted"), the "You
  are muted" notice, the call's recording starting, running, failing or stopping, the composer's bar as a reply or an edit starts ("Replying to Ben Ortiz: …"), and files joining
  the composer's shelf ("1 file to send…"). The ringing panel is read as it appears ("Call in MVO Plans", "Cy Lund
  started a call."), each button once. The call's tiles are named ("Carol Weber, speaking, camera on", "muted"); the Chat
  button's value is its count ("1 unread message").
- **Full Keyboard Access and the keyboard alone:** Tab moves between the sidebar, the timeline, the composer and the
  inspector; in the timeline the arrows move message to message and Tab goes through a message's links and buttons,
  as on Linux; every action is in the menu bar with a key or reachable by Tab. Tab's round in the main window: the
  Search field, the list, the account at the foot (one stop), the timeline, the composer's + menu, field and emoji
  button, then the inspector's controls; the toolbar's buttons are not in it, as in Apple's apps. The sign-in page
  opens with the address field focused, so Tab goes on to Sign In… (and the notice's Close, when there is one). The incoming call
  panel is reached as a window (Full Keyboard Access's window keys, or a click), and its buttons then by Tab; while
  Vox Nubis is active the Call menu's keys answer and decline. Go To gives the focus back to what had it when it
  closes with nothing chosen; a conversation chosen in it (or in the sidebar's field) opens with the focus in its
  composer, as ⌘L puts it (in its messages where the person may not write).
- **Heard, not only read:** heard with VoiceOver on the test VM, its caption panel read (step 14): the sign-in page,
  the sidebar's rows, a conversation (author, time, reactions, replies, files, the "New Messages" line), the
  composer (a reply, a file on the shelf, sending), the message's actions, Go To, Settings, the details inspector,
  the ringing panel, a call (its controls, mute, the Chat inspector and its count) and the mini window.
- **Reduce Motion:** Go To's card opens without growing; the call bar and the "You are muted" notice fade without
  sliding; a swipe to reply snaps back at once; the jump to a message and to the newest is a cut, not a scroll.
- **Increase Contrast and Reduce Transparency:** the system turns its glass and materials solid by itself; bubbles
  and the sidebar's rows get an outline under Increase Contrast; the name pills over the call's tiles and in the mini
  window are solid black under either, not see-through.
- **Text size:** macOS has no system-wide Dynamic Type for Mac apps (macOS 14's Text Size setting covers Apple's apps;
  unverified whether third-party apps can follow it on macOS 27). View > Make Text Bigger, Make Text
  Smaller and Make Text Normal Size (⌘+, ⌘−, ⌥⌘0, Messages' words and keys on macOS 27) set the timeline's and the
  composer's size in seven steps, remembered; the sidebar follows System Settings' sidebar
  icon size.

## What the Mac adds

| Feature | Decision | Why |
|---|---|---|
| Quick Look | **In** (with the timeline) | The Mac's viewer for every file; takes the place of Linux's picture viewer |
| Share extension | **In** | "Share > Vox Nubis" from Finder, Safari, TextEdit, Photos: the way Mac users send a file or a link to a chat. The sheet has the message, a search over the conversations and their list, and Send, which hands the share to the app through the App Group; the app sends it without a window, starting with none where it was not running (ARCHITECTURE.md, "The share extension") |
| Translate | **In** | The system's Translate “…” on selected text in a bubble, and Translate for a whole message in its menu and the Message menu: the system's panel (`translationPresentation`) over the bubble, from a hosting view put there while it shows, as the timeline is AppKit's. The panel closes with a click outside it |
| Writing Tools, dictation, Services on selected text | **In** (free with `NSTextView`) | The system's, nothing to build |
| Spotlight | **In, conversations only** | Core Spotlight items for the conversations (names and pictures), so Spotlight opens one. Messages' text is not indexed: the app is a view with a cache, not a store (PRINCIPLES.md, 5). Sensitive conversations are left out, as the index is the system's, on disk (ARCHITECTURE.md, "The Mac's own integration") |
| App Intents (Shortcuts, Spotlight actions, Siri) | **Later** (after M3's chat) | Send a Message, Start a Call, Set Status, Open Conversation, with conversations as entities. A Focus filter that sets Talk's status to Do Not Disturb while a Focus is on is the most useful of them. The Focus filter of accounts (Vox Nubis Accounts, "More than one account" above) is built |
| Handoff | **In, small** | The key window's conversation is its window's `NSUserActivity` (AppKit makes it current while the window is key), named by its account and token and carrying its Talk link (`webpageURL`), so another device continues in the browser, or in Vox Nubis on another Mac. A sensitive conversation is not offered. Talk's own iOS app is not ours and cannot take a Handoff from us |
| Services ("Send with Vox Nubis") | **Out** | The share extension covers it, in the place people look today |
| Widgets | **Later** | Favourites with their unread counts on the desktop. Little a menu bar item does not already show |
| AppleScript | **Out** | App Intents cover automation in the system's current way, and Shortcuts runs them; a scripting dictionary is a second interface to keep |
| Drop on the Dock icon | **In** | Files dropped on it, or opened with the app, open Send To: Go To's card with the conversations that take files, in Forward…'s order. The one chosen opens with the files on its composer's shelf, sent with Return, so a wrong pick costs nothing (SPEC.md, "The Mac's own integration") |
| Talk links (`https://.../call/<token>`) | **Later** | macOS gives a web link to an app only through Universal Links of the server's own domain, which a client cannot set for every server. A Services item or a share from Safari ("Open in Vox Nubis") is the way, with the share extension |

## Where the Mac differs from Linux, on purpose

1. **The menu bar** holds every command; Linux's header bar menus and its shortcuts dialog have no counterpart (the
   help has a page of keys).
2. **No toasts:** Undo is ⌘Z in the Edit menu; outcomes show in place; failures in a short banner; the one notice
   to hear once (Unarchive on New Messages given its default, or asked about) a note at the sidebar's top until
   answered or closed.
3. **Closing the window never quits;** ⌘Q always does, asking first only during a call. No Run in Background setting,
   no first-close notification; Open at Login is offered once after the first sign-in.
4. **An open archived conversation** has a bar under the toolbar with Unarchive, where Linux's subtitle says it.
   (Archived is the filter's on both apps, one button with the same choices.)
5. **Search** is the sidebar's field with a Messages section, not a dialog; **⌘K** is Go To, the palette (docs/palette.md).
6. **The details inspector** has tabs, not pushed pages, and moderation is a Settings tab of its own (Linux: the
   Conversation Settings page); a long thread opens in its place.
7. **Quick Look** replaces the picture viewer; **the Character Viewer** replaces the emoji chooser, opened at its
   button.
8. **The message menu** has Add Reaction… and no emoji row; reacting is on the hover bar and ⌘T. A two-finger swipe
   replies.
9. **The keyboard moves the sidebar's selection** at once and opens the conversation after a short rest.
10. **An incoming call** rings in a panel of our own and not in a notification at the same time.
11. **No single-letter keys in a call;** ⇧⌘ keys and push to talk (⌥Space) instead.
12. **Closing the call window keeps the call** in the mini window; leaving is Leave or ⇧⌘H. On Linux closing the call
    window hangs up, and the call stays in reach through the call window's Compact View instead, as GNOME lets no app
    float a window.
13. **Background blur and video effects** are the system's; Linux has none yet.
14. **Noise suppression** defaults to the system's voice processing.
15. **Sounds:** a message's sound is its notification's, under System Settings; Settings has only the ring.
16. **The app icon** offers Grey and Sky, by day or by night, one for light mode and one for dark mode, not the
    tile-less clouds.
17. **The call window** has a mini window (a floating panel; Linux's is the call window's own Compact View, with Mute
    in the top bar menu and a global mute key), a chat inspector and hiding controls.
18. **Settings** is a tabbed window.
19. **The chat looks as Messages' does:** one's own bubbles solid in the accent under white text (Linux tints
    them), times outside the bubbles in centred lines with Read under one's own newest read and Delivered under one's
    own newest not yet read (Linux has the time in each bubble's foot and the ticks in its own newest's alone), reactions as badges on the bubble's corner (Linux has chips under it), the hover
    bar at the bubble's lower corner with the time.
20. **Favourites are a grid of pictures** at the sidebar's top, their unread dot at the picture's upper left, and
    the sections have no headers. Linux keeps Favourites and Conversations as titled sections, as GNOME lists do.
    Rows show the same presence dots on both; unread is Messages' gutter dot (or "@") on the Mac and GNOME's bold with
    a count capsule on Linux (DESIGN.md, "Presence and unread"). Every row's name is bold, as in Messages.
21. **The conversation's picture and name are centred** in the toolbar, opening the details; Linux's header bar
    centres the picture beside the name and subtitle. Both carry a one-to-one's presence dot.
22. **The menu bar item is on by default,** and the app keeps running with every window closed; Linux's Run in
    Background is a setting, on by default too.
23. **An emoji picture's colours** are macOS's accent colours, as System Settings names and shows them; Linux offers
    GNOME's. The server draws either.

## What the Mac needs from the core

The core stays shared (AGENTS.md). Where the Mac needs something Linux does not have, it goes into `shared/` for both,
or behind a trait the platforms fill:

- **`vox-bridge`** (uniffi), exposing the session, the conversation list, the timeline and its outbox, drafts,
  participants, the people search, shared items, polls, threads, pins, breakout rooms, statuses, notifications and the
  call, with async calls and callbacks (foreign traits) for what the platform answers.
- **The account's running logic in `vox-core`** (built: `vox_core::driver::AccountDriver`, ARCHITECTURE.md, "The
  account's driver"): the refreshes and their timers, the connection's state and back-off, following Client Push,
  which notifications to show, withdraw and dismiss, which calls ring and when they become missed, the status
  heartbeat (fed the person's activity by the platform), the leaves not yet confirmed, and the changes made here that
  a later list must not undo. Linux runs on it, so Swift does not write it again.
- **A credential store trait** (built: `account::CredentialStore`; Linux's Secret Service, the Mac's data-protection
  Keychain, `ThisDeviceOnly`, as Verso's `AccountVault`), and **the account's paths** given by the platform (built:
  `files::Paths`, the app's container on the Mac).
- **Files kept as platform references** (built: `session::FileReferences`): the outbox keeps a picked file to read
  "when its turn comes" (SPEC.md, "Sending"), and survives restarts. In the sandbox a path alone is not readable after
  a restart; the outbox keeps an opaque reference the platform gives (a security-scoped bookmark on the Mac, the path
  on Linux) and asks the platform to open it.
- **Picture decoding through the platform** (built: `pictures::PictureDecoder`): ImageIO on the Mac, for HEIC and for
  scaling pictures down before sending.
- **Network reachability from the platform** (`NWPathMonitor` on the Mac, GIO's monitor on Linux) into the driver's
  `network_changed`.
- **The sounds rule with a Focus input** (`vox_core::sounds`): "Unless Do Not Disturb" counts the Mac's Focus too,
  for the ring; a message's sound is left to the notification.
- **Who reacted** (Talk's reactions endpoint, per message and emoji), asked on demand for the chip's tooltip and
  VoiceOver label: `vox_core::reactions`, which Linux uses.
- **The sidebar's draft** in the conversation list's row model (built: `conversations::RowPreview`), so both apps show
  "Draft:" the same way.
- **A gate on joining** for a conversation opened in passing (built: `conversations::Passing`, the 300 ms rest); a join
  touches nothing on the account's other devices (measured, ARCHITECTURE.md, "Opening a conversation in passing").
- **The call's own events for the Teams basics** (both apps, ROADMAP.md, M4): speech heard while muted, the order of
  raised hands, the pre-join state (devices, muted, camera) carried into the join.
- **Search tokens** ("From:", "In:") passed to the server's message search where it filters.
- **`vox-call` without GStreamer at its edges:** the platform hands it captured audio (48 kHz mono PCM in 10 ms frames)
  and takes the audio to play; hands it camera and screen frames (`CVPixelBuffer`s, NV12) and takes decoded frames to
  draw. A codec factory the platform fills, as Linux's GStreamer encoders are behind one: on the Mac H.264 on
  VideoToolbox both ways, VP9 and AV1 decoded on VideoToolbox where the Mac has them
  (`VTIsHardwareDecodeSupported`), VP8 in libvpx; and a probe of the Mac's ladder, as `vox-linux`'s `probe.rs` is.
  `vox-call` builds on a Mac only (ring's C code), with the Mac's build.
- **The audio module off when the system's voice processing is on,** so echo is cancelled once.
- **The share extension's entry** (built): none in the bridge. The extension leaves the share in the App Group's
  inbox and the app sends it through a conversation opened without a window, with the bridge's `outboxWaiting`
  telling when it may close (ARCHITECTURE.md, "The share extension").
- **Notification texts from the core** (title, body, the group's sender), so Linux's and the Mac's notifications say
  the same words; they may be there already (`vox_core::notifications`), to check.
- **What may be done, and failures in words** (built: `vox_core::allowed` and `vox_core::failure`, ARCHITECTURE.md,
  "What may be done, and failures in words"): each row carries `Here` (`ConversationRow.here`), which the composer's
  line, the call group, the + menu, File > Attach Files…, Go to Message Field and drops follow; the message menu, the
  hover bar, the chips and a row's VoiceOver actions ask `Conversation.actions(id:)`; the problem bar shows the core's
  sentence (`TimelineEvent.problem`) and goes by itself once a failure of the connection is over
  (`TimelineEvent.problemOver`); Swift words every failure with the core (`failure_words` with what was tried, an
  `Attempt`; `error_words` for an error alone; `banner_words` for the connection's banner).

## Open questions

Only what the maintainer still decides:

1. **More than one account: how the list merges them** (ROADMAP.md, M2, shared with Linux). One list with every
   account's conversations, or one account at a time with a switch? The Mac's places are fixed above ("More than one
   account") and work for either; until it is decided, Accounts' + is dimmed while signed in.

### Decided

- **The ringtones** (December 2026): the system's own, played where macOS keeps them (its tone library, not public
  API, so a Mac without it lists none and nothing fails), never copied or bundled; Opening, FaceTime's default, by
  default; four tones of our own, synthesized by a script in the repository (`shared/assets/ringtones/`), the
  fallback when a chosen tone is gone or will not play; and one imported sound file of at most 30 seconds, copied
  into the container. Names from the files (`-EncoreInfinitum` dropped), in English: macOS's own translations of them
  are in a private table, not read.
- **The oldest macOS is 26:** the design is 26's look and APIs; a second path for 15 would cost every view.
- **⌘Q quits,** asking only during a call or with one on hold ("Leave the call and quit?", Quit the default, "Don't
  ask again"); the menu bar item's Quit the same.
- **One's own bubbles are the accent, solid, under white text,** as Messages draws them, each accent darkened until
  white reads at 4.5:1 (December 2026, after the first beta; it replaces the tint decided before, which Linux keeps).
- **The chat is drawn as Messages' on macOS 27:** the favourites as a grid, rows with a dot and no count, the
  conversation's picture and name centred over it, times outside the bubbles, reactions on the bubble's corner, the
  Character Viewer at its button (December 2026, the maintainer's reference shots).
- **Reactions:** Add Reaction… in the message menu, the emoji on the hover bar, ⌘T; no emoji row in the menu.
- **The ring panel at the top centre,** below the menu bar and clear of the notch.
- **Noise suppression's default is the system's voice processing,** RNNoise and WebRTC's as choices until M5 measures
  them; our own audio processing off while the system's is on.
- **Gesture reactions are not sent as Talk reactions;** Video Effects… stays one click away in the call.
- **Two app icon designs, Grey and Sky,** each by day and by night, one look chosen for light mode and one for dark,
  and the Icon Composer looks (tinted, clear).
- **Sandboxed from the start,** released with Developer ID; Sparkle and the login item helper work in the sandbox
  (measured in M3's first step).
- **Conversation windows are in,** with ⌘K.
- **The timeline on `NSTableView`,** after a day's spike with SwiftUI's scroll APIs on macOS 26.
- **More than one account has its places from the start** (above), and follows Linux's decision for the list.

## Answered from the review

The review's items not applied, or applied in part, with the reason:

- **The call group stays two buttons,** Start Audio Call and Start Video Call, where the principles (P13) put one call
  button with a menu. Both kinds of call are common in Talk, and two buttons make each one click and its own VoiceOver
  element, as on Linux; the toolbar holds only three groups, so there is room. The review's own change list keeps
  "the call group" as it is.
- **No setting for the Dock badge,** where P4 has a fixed rule: the review agreed that counting conversations whose
  messages alert follows the person's Talk levels and needs no setting.
- **Measurements the review asks for are listed, not done:** what a join does to the other devices,
  `INFocusStatusCenter`, the ring panel over full-screen apps, the context menus'
  icons on macOS 27 (VoiceOver on the ring and the call: heard in step 14). The macOS VM was off while this was revised; they are in
  ROADMAP.md, M3, "Still open".
