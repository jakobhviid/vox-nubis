# Vox Nubis on the Mac: the design

The design of the Mac app, first draft (December 2026), for review before it is built. It is the same product as the
GNOME app (SPEC.md, "The window (Linux)"), on the same core (`shared/`), drawn and behaving as a Mac app. Each choice
says why, so it can be argued with. ROADMAP.md, M3, has the steps to build it.

**The mockups** in `docs/mac-design/` are mockups, drawn for this document in HTML and CSS
(`docs/mac-design/src/`, `render.sh` draws them again): Inter stands in for SF Pro, simple drawings of our own for SF
Symbols, Noto's emoji for Apple's, and the Linux tiles for the Mac's app icons, which are still to be drawn. They show
layout, hierarchy and words, not pixels. The macOS test VM was off while this was written, so nothing here was checked
against macOS 27 itself: claims about macOS that are not from Apple's documentation or Verso's own Mac app are marked
**unverified**, to be checked on the VM before the design rests on them (PRINCIPLES.md, 8).

| Mockup | Shows |
|---|---|
| `main-window-light.png` | The main window: sidebar, a conversation with a call on, the call bar, a pin, a thread, the "New Messages" line |
| `main-window-dark.png` | The same in dark mode, scrolled up (the jump button), the details inspector open |
| `message-menu.png` | A file message's context menu, Remind Me open |
| `settings-general.png`, `settings-appearance.png` | Settings: General, and Appearance with App Icon |
| `menu-bar-extra.png` | The menu bar item's menu during a call, and the app's own menu bar |
| `call-grid.png`, `call-speaker.png` | The call window in Grid and in Speaker View with a shared screen |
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
   restyling: the identity is the icon (DESIGN.md, "Principles").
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
- **Sandboxed from the start,** with the hardened runtime: network client, camera, microphone, user-selected files
  (read and write), downloads, and the App Group the share extension needs. Signed with Developer ID and notarized, in
  a disk image and the casks, updated by Sparkle, as Verso's Mac app is. Sandboxing costs little at the start and keeps the App
  Store possible; adding it later means finding every file path the app assumed.
- **Entitlements that need Apple's provisioning:** Communication Notifications (a sender's picture on a notification,
  and Focus) and Time Sensitive Notifications (important conversations, calls when the panel is off).
- **The time format** is the Mac's own (`Date.FormatStyle`, which follows System Settings' 24-hour choice), where Linux
  reads GNOME's `clock-format`.
- **Words** are Talk's and Linux's, in Apple's title case for menus and buttons, as the GNOME app already writes them.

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

- **Over the sidebar:** New Conversation (`square.and.pencil`) at its trailing end, as Messages and Mail put New
  Message, and the system's sidebar button. The search field sits under it at the top of the sidebar
  (`searchable(placement: .sidebar)`), as in Messages.
- **Over the conversation:** at the leading end, the conversation's name in bold and, under it, the line Linux has in
  its header subtitle ("5 people · 2 online", a one-to-one's status and message, "In a call"), as macOS 26 shows a
  title and subtitle. At the trailing end, in this order: Threads (a popover of the recent threads); the call group
  (Start Audio Call and Start Video Call; with a call on that this client is not in, a green **Join** capsule takes the
  audio button's place; in the call, a green capsule with the call's length, which shows the call window, and a red
  Leave Call); then Details (`sidebar.trailing`, ⌥⌘I) and a More menu (the Conversation menu's items, for those who
  look in the window rather than the menu bar).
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
- They are restored at the next launch (SwiftUI's scene restoration), as Mail restores its windows.

### Full screen, tiling and Stage Manager

- **Full screen** (⌃⌘F, the green button) is the system's: the main window with its sidebar; the call window in a
  Space of its own, its controls hiding with the pointer (below, "Calls").
- **Tiling** (Window > Move & Resize, dragging to the screen's edges, macOS 15 and later) and Split View need nothing
  but sensible minimum sizes: the main window 480 by 480 points, a conversation window 360 by 400, the call window 360
  by 300.
- **Stage Manager** keeps windows small: the main window stays usable at its minimum, a call window keeps calling
  while it is a thumbnail at the side (the mini window does not show then, as the stage shows the call already;
  unverified how occlusion is reported there).

### Narrow sizes

- **Below about 760 points** the sidebar hides by itself (the split view's column visibility goes to detail only)
  and the sidebar button brings it back. Linux's phone layout, one page at a time, has no Mac equivalent and is not
  copied.
- **The inspector** is 300 points wide, beside the conversation. Where the conversation would be left narrower than
  420 points, opening the inspector hides the sidebar first, as Notes and Mail make room (unverified that
  `inspector` does this by itself; else the app does).
- **The timeline** narrower than 520 points drops the hover bar's room, as Linux does, the context menu and the menu
  bar keeping every action.

## The sidebar

A source list (`List` with `.sidebar` style), as Mail's and Messages' sidebars are (`main-window-light.png`).

- **Sections,** each a disclosure the person can fold, as Mac sidebars nest: **Favorites** (Talk's favourites, the same
  on every device), **Conversations**, and **Archived** at the foot, folded by default, its header carrying the badge
  of those that need the person (an unread mention, an unread one-to-one, a call), in the accent colour. Linux's
  Archived is a page of its own, as GNOME's sidebars push sub-lists; a Mac sidebar folds instead, and a folded section
  costs one line. The section is not shown while there is nothing archived.
- **A row:** the conversation's picture (36 points; a one-to-one's with the other person's status dot), its name (bold
  while unread), the time, and the last message in up to two lines, as Messages shows them ("You: ..." for one's own,
  "Name: ..." in a group, `vox_core::conversations::last_message_preview`). At the trailing edge the unread count as a
  capsule, in the accent colour when the person was mentioned or in a one-to-one, grey otherwise; a small green
  handset by the time while a call is on. VoiceOver reads a row as one line, Linux's words ("Release planning, 12:48,
  Leon: can you check..., 3 unread messages, mentioned").
- **Selection:** the open conversation's row is selected, in the accent's fill. The keyboard moves the selection and
  opens the conversation as it goes, as Mail and Messages do: on the Mac the arrow keys in a source list choose, where
  GNOME moves a focus ring first. Opening is cheap (the cache shows at once), and the read marker moves only on what is
  seen, so passing through does not read anything.
- **Rows hold still under the pointer** as on Linux (`vox_core::conversations`' rule: rows wait while the pointer has
  moved over the list in the last 4 seconds), so a click aimed at one row never opens another.
- **Search** (the field at the top, ⌥⌘F, or ⌘K): the list filters by name as one types, archived conversations
  included (with a small archive box after the name); under the names, once typing pauses, a **Messages** section
  with the server's matches (the conversation, the author, when, the text around the match), as Messages and Mail
  show message hits in their sidebar. Choosing one opens the conversation at that message ("Going to a message",
  SPEC.md). Escape clears the field. This replaces Linux's separate search dialog: on the Mac the sidebar's field is
  where search lives.
- **Sorting** is View > Sort Conversations By (Latest Activity, Oldest Activity, Name, Unread First, Manual, as radio
  items), also in the context menu of a section's header. Manual is by dragging rows, as Linux does
  (`SortOrder::Manual`).
- **The row menu** (right click, or Control-click, or the Conversation menu for the open one): Open in New Window;
  Mark as Read or Mark as Unread (⇧⌘U); Favorite (a check); Notifications (a submenu: All Messages, Mentions Only, Off
  as radio items); Copy Link and Open in Browser; Archive or Unarchive (⌃⌘A, Mail's key for Archive); Leave
  Conversation…, last, which asks first and offers to archive instead. Each shows its result in the row at once, as
  on Linux.
- **Swipes,** as in Mail: a two-finger swipe right on a row marks it read or unread, a swipe left archives it
  (`swipeActions`). A trackpad's quickest way to tidy the list.
- **Drops on a row:** files, links, pictures and a message dragged onto a conversation go there, as on Linux
  (ROADMAP.md, "Drag and drop", cases 2, 8 and 9), the row lighting up as a drop target.
- **The account at the sidebar's foot,** as Linux and Verso have it: picture, name, status, and a menu: Status (as
  radio items: Online, Away, Busy, Do Not Disturb, Invisible), Set Status Message…, Settings…, Sign Out…. The same
  items are in the app menu and the menu bar item, so this is a shortcut.
- **The connection** (offline, the server unreachable or in maintenance) is a banner at the top of the sidebar, under
  the search field, with Try Again, as Verso's Mac app shows it (`ServerUnreachableBanner`).

## The conversation

### The timeline

- **Built on AppKit's `NSTableView`** (view-based rows hosting SwiftUI cells), not SwiftUI's `List` or `LazyVStack`.
  The timeline's hard parts are scroll anchoring: staying at the foot as messages come and pictures load, keeping the
  messages on screen still while older ones are put above them or a gap fills, holding still under an open menu, and
  one row's change not moving the focus or the scroll (DESIGN.md, "The timeline and the keyboard"). Linux needed
  `GtkListView`'s control for exactly these; `NSTableView` gives the same (rows reused, heights cached, the anchor
  ours), and VoiceOver and Full Keyboard Access know its rows. SwiftUI's lazy stacks are not relied on for it: Verso's card
  pages have to scroll again once laid out, as the lazy grid's first guess of the places can be off (Verso's
  ARCHITECTURE.md, "Verso on the Mac"), a guess a chat's anchoring cannot afford. To be weighed again after a spike.
- **Bubbles, as Messages shows them:** one's own on the right in the accent colour with white text, others' on the
  left in grey under their picture. In a group the sender's name is over the first bubble of a run, and their picture
  beside the run's last bubble, as Messages places it, where the eye ends. A bubble is at most about 60 characters
  wide; a run is one person's messages within a few minutes; days get a centred separator ("Today", "Monday 21
  December").
  - **One's own bubble is the accent made darker until white text reads at 4.5:1** (DESIGN.md, "Measured, not
    guessed"): the system blue (`#007aff`) gives 4.0:1 with white, so the bubble is drawn at about `#0b63ce` for it,
    and each of the Mac's accent colours gets the same treatment (a yellow or graphite accent takes dark text instead).
    The time and read mark in it are a light tint of the bubble that keeps 4.5:1.
  - **Why solid, where GNOME has a soft tint:** a solid bubble in the accent is what a Mac user reads as "mine" (Messages);
    a soft tint is GNOME's (Fractal, Chatty). Open question 3 below.
- **Each bubble's foot:** "edited", a small pin while pinned, the time, and for one's own the state (a clock while
  pending, one tick, two once read by everyone where read status is shared, an error with Retry and Discard beside a
  failed one), as Linux shows it.
- **Text** is Talk's Markdown drawn as text marks (bold, italic, struck, code, quotes, lists, headings, fenced code,
  tables), mentions in bold in the accent, a mention of the person on a faint tint of it, as Linux. Text in a bubble
  is selectable, so the system's Look Up, Translate, Speak and Services work on it.
- **Big emoji:** one to three emoji alone show large without a bubble.
- **System messages** are a quiet centred line; three or more in a row fold into one with "N more", as Linux.
- **Typing** is a dim line at the timeline's foot ("Leon is typing…"), always there so it never moves the messages.

### Pictures and files

- **Pictures** show the server's preview in the bubble, a run of pictures from one person as tiles in one bubble, a
  HEIC the server cannot preview decoded on the Mac (ImageIO decodes HEIC everywhere, so the Mac never falls back to a
  file card).
- **A click, or Space with the message focused, opens Quick Look** (`QLPreviewPanel`), with the conversation's other
  pictures and files as its list, so the arrow keys go through them, and Quick Look's own Share, Markup and Open With
  are there. This takes the place of Linux's picture viewer: Quick Look is the Mac's viewer for files, known from
  Finder and Mail, and shows PDFs, videos and documents too, which Linux sends to the browser.
- **Files** are cards with the file type's own icon (`NSWorkspace`), the name and size; a double click opens the file
  in its default app (downloaded to the cache first, with progress on the card).
- **Dragging out** a picture or file gives the file itself as a file promise (`NSFilePromiseProvider`, downloaded only
  when the receiver asks), as Verso drags originals; a link card gives its address; elsewhere on a bubble, its text.
- **Link previews** are cards as on Linux (the server's preview; the picture, the title and the site).

### Reactions

- **Chips under the bubble,** on its side, each the emoji and the count, one's own outlined in the accent; a click
  adds or takes back that reaction. Talk's reactions are any emoji with counts, which chips show honestly; Messages'
  Tapbacks are a fixed few on the bubble's corner and would hide the counts.
- **Adding one:** the hover bar's first button, or Add Reaction… (⌘T, as Messages' Tapback key, unverified) in the
  context menu and the Message menu, opens a small popover over the bubble: the six quick reactions (the person's
  most used, then 👍 ❤️ 😂 😮 😢 🎉, `vox_core::timeline::quick_reactions`), and a search field into the full emoji
  set. On a message with no focus, ⌘T reacts to the newest message from someone else, as Messages does.
- **Why not a row of emoji in the context menu,** as Linux's menu has: a Mac context menu is a list of words in groups
  (Verso's DESIGN.md), and an emoji row in it is an iOS and GNOME pattern. The hover bar and ⌘T keep reacting one
  click or one key away. Open question 4.

### The hover bar

A small glass bar at the bubble's upper inner corner while the pointer is over the message or the message has the
keyboard's focus: Add Reaction, Reply, Reply in Thread, More (the context menu). It keeps its room while hidden, so
nothing moves when it shows, as on Linux.

### Threads

As on Linux (DESIGN.md, "Threads"): a thread's replies fold under its first message into a summary ("4 replies",
"Last reply from Leon, 10:05", Reply); the disclosure opens the newest ten in place. **All Replies opens the thread in
the inspector's place,** at the window's trailing side, with its own composer, as Slack and Teams show a thread beside
the channel; Linux uses a dialog. The toolbar's Threads button lists the recent threads in a popover, each opening
there too. A side pane keeps the conversation readable beside the thread, which a sheet would cover.

### Pins

The newest pinned message is a slim glass bar under the toolbar: a pin, the author in bold, the text in one line; a
click goes to the message, the cross hides it for this account (`main-window-light.png`).

### "New Messages" and the jump button

- **"New Messages":** a line in the accent colour with the words in it, before the first unread message from someone
  else, the timeline opening with it at the top of the view, as on Linux (SPEC.md, "The read marker").
- **The jump button:** scrolled up, a round glass button with a down arrow at the timeline's lower trailing corner,
  with the count of unseen messages from others in an accent badge (`main-window-dark.png`). View > Jump to Newest
  (⌘J) and Jump to New Messages (⇧⌘J) do the same from the keyboard. Scrolling with the keyboard: Page Up and Down,
  Home and End when the timeline has focus.

### The message menu

A right click (or Control-click) anywhere on a message, the hover bar's More, or the context menu key of Full Keyboard
Access, opens a context menu in groups, by meaning (`message-menu.png`):

1. Reply (⌘R), Reply in Thread (⇧⌘R, on a thread's message), Forward… (⇧⌘F)
2. Add Reaction… (⌘T)
3. For each file: Quick Look "name" (⌘Y), Open With (a submenu of apps, as Finder's), Save "name" As… (⇧⌘S), Share
   (the system's share submenu)
4. Copy (⌘C: the selection, else the whole text), Copy Link to Message (⌥⌘C), Open in Browser
5. Edit (one's own), Pin for Everyone or Unpin (⌥⌘P; moderators, and both people in a one-to-one), Mark Unread from
   Here (others' messages), Remind Me (In an Hour, Tomorrow at 9:00, Next Monday at 9:00)
6. Delete… (one's own, ⌘⌫), last, which asks first, as it deletes for everyone

A message not sent yet has its own: Retry (failed), Edit (back into the composer), Copy, Discard. With text selected
in a bubble, the system adds Look Up, Translate and Services after our groups.

- **Order:** Mac menus group by meaning, the way the item is seen, what is done with it, then what takes it away
  (Verso's rule). Reply is first because it is the most common act on a message in a chat, and it is "what is done
  with it".
- **Icons beside the items,** as macOS 26 draws them in context menus.
- **What the menu acts on:** the message under the pointer, which gets a focus ring while the menu is open; the
  timeline holds still while the menu is open, as on Linux.
- **The Message menu in the menu bar** holds the same items for the focused message (a click on a bubble focuses it;
  the arrow keys move between messages), dimmed where they do not apply.

### The composer

The composer is AppKit's `NSTextView` in a capsule at the window's foot (`main-window-light.png`), not SwiftUI's
`TextField` or `TextEditor`.

- **Why `NSTextView`:** it brings what Mac users expect in any text field: spelling and grammar, substitutions,
  Writing Tools, dictation, Services, the Character Viewer, Undo, the input methods; and it gives the key handling
  the composer needs (Return sends, the mention list takes the arrows). SwiftUI's editors hide the key events.
- **Keys:** Return sends; Shift-Return and Option-Return break the line (Option-Return is the Mac's own in Messages);
  Up in an empty composer edits one's last message; Escape ends a reply or an edit and drops pasted files. ⌘B, ⌘I and
  the Format menu wrap the selection in Talk's Markdown (`**`, `*`, `~~`, `` ` ``), as text marks the person sees.
- **Replies and edits** show a bar above the composer ("Replying to Leon: Sure, I'll mock...", or "Editing message"),
  with a cross; as on Linux.
- **Mentions:** `@` and letters open a list under the caret with the matches' pictures and names; Tab or Return picks.
  A picked mention is a token (an attachment drawn as a tinted pill) that deletes as one, so the `@id` underneath is
  never half edited. Sent as `@id`, as Linux sends it.
- **Emoji:** the button in the field opens the system's Character Viewer
  (`orderFrontCharacterPalette`), as Messages' does; ⌃⌘Space and the Globe key do the same. Linux uses GTK's chooser;
  the Mac's own is better and known. Genmoji and other image glyphs are turned off in the field
  (`supportsAdaptiveImageGlyph = false`), as Talk sends text.
- **Attachments:** the + button's menu has Photos and Files… (`NSOpenPanel`, ⇧⌘A, File > Attach Files…, Mail's key),
  Poll…, and Send Later… while there is text. Chosen files are sent at once, as on Linux, as choosing is the act of
  sending.
- **Drag and drop:** files and pictures dropped on the timeline or the composer are sent, with a drop highlight that
  names the conversation ("Send to Design review"); a link or text goes into the composer; text dropped in the field
  lands where it is dropped (the text view's own). Dropped on the Dock icon, files open the Forward chooser to pick a
  conversation.
- **Paste:** text pastes as text; files copied in Finder and a picture on the clipboard (a screenshot with ⌃⇧⌘4, an
  image copied in Safari) wait as thumbnails in a shelf above the composer until Return sends them or Escape drops
  them, as on Linux, as a picture pasted by mistake would otherwise go at once.
- **Send Later** (Linux's scheduled messages): Message > Send Later and the + menu offer In an Hour, Tomorrow at 9:00
  and Custom… (a date and time picker, the system's `DatePicker`). Mail calls the same "Send Later". Conversation >
  Scheduled Messages… lists them, each with Edit and Cancel.
- **Drafts** are kept per conversation in the app's container, with the reply they answer, so they survive a quit, a
  crash and a restart (PRINCIPLES.md, 1).

### The details inspector

The conversation's details are the split view's `inspector` (⌥⌘I, the toolbar's Details button), 300 points wide
(`main-window-dark.png`): the picture, name and description at the top with Edit… for moderators, and a segmented
control with three tabs:

- **Info:** Notifications (Messages: All Messages, Mentions Only, Off; Calls; Important; Sensitive), Conversation
  Settings for moderators (Read-Only, Message Expiration, Lobby with its start time, Only Moderators Mention Everyone,
  Open Conversation, Permissions…, Guests with Password and Copy Link), then Clear History…, Leave Conversation… and
  Delete Conversation… in red at the foot.
- **People:** the participants in `vox_core::participants`' order with a search field, Add People… for moderators, and
  each person's menu (Make Moderator, Permissions…, Send Invitation Again, Remove…, Ban…), banned people last.
- **Shared:** the pinned messages, then Talk's kinds (Photos and Videos as a grid that opens in Quick Look, Files,
  Links, Polls, ...), each with Show All.

Linux pushes pages in its panel (GNOME's navigation view). A Mac inspector uses tabs and sections rather than a back
stack (Xcode's, Keynote's and Finder's Get Info do), so each part is one click from any other.

### Other parts, briefly

- **Sign-in:** the main window shows the server's address and Sign In…, which opens the default browser for Login Flow
  v2 and waits with a spinner and Cancel, as on Linux. The default browser has the person's passwords, passkeys and
  single sign-on; an in-app web view would have none.
- **An untrusted certificate:** a sheet with Linux's details (server, subject, issuer, validity, the SHA-256
  fingerprint) and Show Certificate… (the system's `SFCertificatePanel`), Cancel as the default. The trust is kept by
  the app for that host, never added to the system's trust settings (PRINCIPLES.md, 6).
- **New Conversation (⌘N)** is a sheet with the people picker (tokens for the chosen, as Mail's address field), Talk
  or Next, and Join an Open Conversation… and New Group… (⇧⌘N).
- **Forward…, Polls, Scheduled Messages, Breakout Rooms, Find in Conversation:** sheets as on Linux, in the Mac's
  controls. Find (⌘F) is a find bar under the toolbar, as Safari's and Mail's, with ⌘G and ⇧⌘G for the next and
  previous match.
- **Toasts do not exist on the Mac.** Linux's toasts become: Undo in the Edit menu (⌘Z) for what can be taken back at
  once (Archive, Mark Unread from Here, Leave's Archive Instead), named after the act ("Undo Archive"); the change
  itself, shown in place, for what needs no word ("Pinned" shows as the pin); and a short banner at the top of the
  conversation for a failure ("Could not pin the message: the server refused."), gone after a while or on a click.

## The menu bar

Every command, with its key. Linux's keys are mapped to the Mac's below. Items that apply only to some state (a
ringing call, the focused message) are dimmed otherwise, never hidden, so their places are learned.

| Menu | Items (key) |
|---|---|
| **Vox Nubis** | About Vox Nubis · Check for Updates… · Settings… (⌘,) · Status (Online, Away, Busy, Do Not Disturb, Invisible; Set Status Message…) · Sign Out… · Services · Hide Vox Nubis (⌘H) · Hide Others (⌥⌘H) · Show All · Quit Vox Nubis (⌘Q) |
| **File** | New Conversation… (⌘N) · New Group… (⇧⌘N) · Join Open Conversation… · Open in New Window · Close Window (⌘W) · Attach Files… (⇧⌘A) · Save As… (⇧⌘S, the focused message's file) |
| **Edit** | Undo (⌘Z) · Redo (⇧⌘Z) · Cut, Copy, Paste (⌘X, ⌘C, ⌘V) · Paste and Match Style (⌥⇧⌘V) · Delete · Select All (⌘A) · Copy Link to Message (⌥⌘C) · Find (Find in Conversation… ⌘F, Find Next ⌘G, Find Previous ⇧⌘G, Search All Conversations ⌥⌘F, Use Selection for Find ⌘E) · the system's Spelling and Grammar, Substitutions, Transformations, Speech, Writing Tools, AutoFill, Start Dictation, Emoji & Symbols |
| **Format** | Bold (⌘B) · Italic (⌘I) · Strikethrough (⇧⌘X) · Code · Code Block · Quote (⌘') · Bulleted List · Numbered List · Link… (all on the composer's selection, as Talk's Markdown) |
| **View** | Show Sidebar (⌃⌘S) · Show Details (⌥⌘I) · Sort Conversations By (Latest Activity, Oldest Activity, Name, Unread First, Manual) · Show Archived · Threads · Jump to New Messages (⇧⌘J) · Jump to Newest (⌘J) · Bigger (⌘+) · Smaller (⌘−) · Actual Size · Enter Full Screen (⌃⌘F) |
| **Conversation** | Next Conversation (⌃Tab) · Previous Conversation (⌃⇧Tab) · Next Unread (⌥⌘↓) · Previous Unread (⌥⌘↑) · Go to Conversation… (⌘K) · Favorites (the first nine, ⌘1 to ⌘9) · Mark as Read or Unread (⇧⌘U) · Favorite · Notifications (All Messages, Mentions Only, Off) · Scheduled Messages… · Breakout Rooms… · Copy Link · Open in Browser · Archive (⌃⌘A) · Leave Conversation… · Delete Conversation… |
| **Message** | Reply (⌘R) · Reply in Thread (⇧⌘R) · Forward… (⇧⌘F) · Add Reaction… (⌘T) · Edit · Pin for Everyone (⌥⌘P) · Mark Unread from Here (⌥⇧⌘U) · Remind Me · Quick Look (⌘Y) · Open With · Share · Send Later · New Poll… · Retry · Discard · Delete… (⌘⌫) |
| **Call** | Start Audio Call or Join Call · Start Video Call or Join with Video · Answer (⇧⌘↩) · Answer with Video (⌥⇧⌘↩) · Decline (⇧⌘D) · Mute (⇧⌘M) · Turn Camera On or Off (⇧⌘O) · Share Screen… (⇧⌘E) · Raise Hand (⇧⌘K) · Reactions · Live Transcription · Layout (Grid ⌥⌘1, Speaker View ⌥⌘2) · Microphone, Speakers, Camera (devices as radio items) · Video Effects… · Leave Call (⇧⌘H) · End Call for Everyone… |
| **Window** | Minimize (⌘M) · Zoom · the system's Fill, Center, Move & Resize · Vox Nubis (⌘0) · Call (⇧⌘0) · Bring All to Front · the open windows |
| **Help** | Search · Vox Nubis Help · Keyboard Shortcuts · Report an Issue… · Open Talk in Browser · Copy Troubleshooting Information |

Why these keys:
- **Mail's where Mail has the act:** Reply ⌘R, Forward ⇧⌘F, Attach ⇧⌘A, Archive ⌃⌘A, Mark Unread ⇧⌘U, Search ⌥⌘F,
  Delete ⌘⌫. A Mac user already knows them.
- **Messages' for moving between conversations:** ⌃Tab and ⌃⇧Tab, ⌘1 to ⌘9 for the pinned (our favourites), ⌘0 for
  the main window.
- **Teams' in a call** (ROADMAP.md, M4: Teams is the bar): ⇧⌘M mute, ⇧⌘O camera, ⇧⌘E share, ⇧⌘K raise hand, ⇧⌘H hang
  up, ⇧⌘D decline. Teams answers with ⇧⌘A, which is Mail's Attach Files; Answer takes ⇧⌘Return instead, Return being
  the Mac's "do it" and Shift-Command keeping it from a composer's Return.
- **Slack's and Discord's ⌘K** to go to a conversation, as Linux's Ctrl+K searches the list. ⌘K is "Add Link" in
  Mail and Notes; the composer's Format > Link… has no key for that reason.
- **Starting a call has no key,** as on Linux: a call placed by a slip is worse than a click.
- **Single keys in the call window,** as on Linux and Talk's web client: M, V and R act while the call window is
  frontmost (it has no text field), named in its buttons' tooltips. The menu's ⇧⌘ keys work from any window.

### Linux's shortcuts on the Mac

| Linux | Mac | Why it changed |
|---|---|---|
| Ctrl+N, Ctrl+, Ctrl+W, Ctrl+Q | ⌘N, ⌘,, ⌘W, ⌘Q | Ctrl becomes ⌘ |
| Ctrl+? (shortcuts dialog) | Help > Keyboard Shortcuts | ⌘? is the Help menu's search on the Mac; the menus show every key already |
| Ctrl+K (search the list) | ⌘K and ⌥⌘F | ⌥⌘F is Mail's search field; ⌘K the chat apps' |
| Ctrl+Shift+F (search all) | ⌥⌘F | one search field holds both on the Mac; ⇧⌘F is Mail's Forward |
| Alt+Up, Alt+Down | ⌃⇧Tab, ⌃Tab | Option-arrows move by paragraph in the composer; ⌃Tab is Messages' |
| Shift+Alt+Up, Shift+Alt+Down | ⌥⌘↑, ⌥⌘↓ | the same clash |
| Ctrl+F | ⌘F | |
| Ctrl+O (attach) | ⇧⌘A | ⌘O means Open on the Mac; ⇧⌘A is Mail's Attach |
| Ctrl+. (emoji) | ⌃⌘Space, Globe-E | ⌘. is Cancel on the Mac; the Character Viewer has its own keys |
| F9 (details) | ⌥⌘I | the Mac's inspector key (Pages, Keynote); F-keys are media keys on Mac keyboards |
| F11 (full screen) | ⌃⌘F | the Mac's full screen key; F11 shows the desktop |
| Shift+F10, Menu (a menu) | Control-click, VO-Shift-M, Full Keyboard Access's menu key | the Mac's ways to open a context menu |
| M, V, R in a call | the same, and ⇧⌘M, ⇧⌘O, ⇧⌘K | Teams' keys work from any window |

## Settings

A Settings window (`Settings` scene, ⌘,), made as Verso's is (`AccountSettingsTabs`): tabs in its toolbar, each a
grouped form with a few settings to a box, each row a title and, where the title says too little, a line under it;
the window's height following the tab, animated, as the system's settings windows do; the last tab remembered
(`settings-general.png`, `settings-appearance.png`). Six tabs, Linux's pages, in Mac order (General first):

- **General:** Background: **Open at Login** ("Starts with your Mac, without a window, so messages and calls reach
  you", off by default as on Linux) and **Stay in the Dock without a Window** (on; off, the app leaves the Dock when its
  last window closes and stays in the menu bar). Messages: Send Pictures Smaller, Look Up Link Previews Here.
  Archived Conversations: Unarchive on New Messages ("Your setting in Talk, the same on every device"), Count Every
  Unread Conversation.
- **Account:** the picture, name, server and login; Status and Status Message; Trusted Certificates (a table: host,
  subject, expiry, fingerprint, with Remove); Open Account Settings in Browser; Sign Out…, which asks first in an alert,
  Sign Out destructive (Linux's words: the app password is revoked, the messages, drafts and unsent messages kept on
  this Mac are removed).
- **Notifications:** whether macOS allows them (System Settings decides on the Mac: "Allowed", or "Turned off in
  System Settings" with Open Notification Settings…); Sounds: New Messages and Incoming Calls (Always, Unless Do Not
  Disturb or a Focus, Never); **Ring in a Panel** (on; off, a ringing call is a time-sensitive notification only).
- **Calls:** Microphone, Speakers and Camera (pop-up menus, System Default first; for the camera System Default
  follows the camera macOS prefers, so an iPhone docked as Continuity Camera is taken, as Apple advises); Noise
  Suppression (macOS, RNNoise, WebRTC's, Off; "macOS" is the system's voice processing, whose Mic Mode is chosen in
  Control Center); Video Effects… and Mic Mode…, which open the system's menus for them
  (`AVCaptureDevice.showSystemUserInterface`); the call's strip (Automatic, Side, Bottom; ROADMAP.md, M4).
- **Appearance:** **App Icon** and **Menu Bar Icon** (Show in Menu Bar; Show in Color, the blue cloud rather than the
  menu bar's black or white).
- **Privacy:** Share Read Status and Share When You Are Typing, under the line that they are the account's settings in
  Talk, the same on every device. Hidden where the server has neither, and while signed out (with Account).

**App Icon,** as Verso's Mac does it (`AppIconChoice`): a row for Light Mode and one for Dark Mode, each the drawings
side by side at 48 points, the chosen one ringed in the accent round its square, its name under it. The Dock and the
app switcher show the choice while Vox Nubis runs (`applicationIconImage`, set at launch and when the appearance or
the choice changes); Finder and Launchpad show the bundle's own icon, whose Icon Composer document has its light and
dark looks. The drawings are **Day** (the cloud on the light tile) and **Night** (the cloud on the charcoal tile), drawn
again on Apple's grid with a Dev variant; Linux's tile-less clouds are left out, as macOS 26 puts any icon that does
not fill its rounded square on a grey tile of its own. Day by day and Night by night unless chosen, as on Linux.

Why tabs and not a sidebar: Verso's Settings, which the maintainer holds up, is tabs, and Apple's own apps use tabs up
to about eight pages; six fit. A sidebar, as System Settings has, is for when pages grow past that, as Verso plans
for its own.

## Running in the background

- **Closing the last window does not quit,** as Messages and Mail keep running with no window
  (`applicationShouldTerminateAfterLastWindowClosed` is false). Messages notify and calls ring as with the window
  open. This is the Mac's own behaviour, so Linux's Run in Background setting and its first-close notification are not
  needed: a Mac user expects it. A click on the Dock icon, the menu bar item's Open Vox Nubis, ⌘0, a notification or
  opening the app again shows the main window with the conversation that was open. While no window shows, the open
  conversation's session tells Talk it is inactive (`session-state`), as on Linux.
- **⌘Q quits,** as it means on the Mac: no more messages or calls until the app opens again. Open question 2 weighs
  Verso's other way.
- **Stay in the Dock without a Window** (Settings, General; on): off, the app becomes a menu bar app while no window
  is open (`NSApp.setActivationPolicy(.accessory)`), and comes back to the Dock with a window, as Verso does.
- **The menu bar item** (`MenuBarExtra` with a menu, Linux's top bar icon; `menu-bar-extra.png`): the symbolic cloud as
  a template image, in the menu bar's own colour, or the blue cloud (Show in Color). The same badges as Linux's icon,
  the most pressing first: a call ringing (a handset cut out of a disc), a call this client is in (a handset), unread
  messages that alert (a dot). Its menu: a ringing call's "Bob Smith is calling" with Answer, Answer with Video and
  Decline; the call this client is in, "Call: Design review · 12:04", with Show Call, Mute and Leave Call; Open Vox
  Nubis, and "New Messages in 3 Conversations" while there are some (opening the first); Status as radio items with
  Set Status Message…; Settings… and Quit Vox Nubis. A menu rather than a popover window, as Linux's is and as the
  system's own items are: it answers the keyboard and VoiceOver as menus do. Hidden (Show in Menu Bar off), the app is
  reached from the Dock.
- **The Dock icon's badge** is the number of conversations with unread messages that alert (the menu bar item's dot,
  as a count), through `UNUserNotificationCenter.setBadgeCount`, so the system's Badges switch for the app applies
  (unverified that `NSDockTile`'s own badge would not respect it). A ringing call bounces the icon until answered or
  stopped (`requestUserAttention(.criticalRequest)`) while another app is in front.
- **Open at Login** registers the app with `SMAppService` (macOS 13 and later), shown in System Settings, Login Items,
  under its name; Settings shows when macOS wants it approved ("Allow in Login Items Settings…",
  `SMAppService.openSystemSettingsLoginItems`). It starts without a window. A small login item helper in the bundle
  (`SMAppService.loginItem`) opens the app with `--background`, because the app registered itself cannot tell a login
  from a click on its icon (unverified whether macOS 27 marks a launch at login).

## Notifications

`UNUserNotificationCenter`, asked for once signed in (not at first launch: by then the person knows why), with the
same rules as Linux (SPEC.md, "Notifications"): what alerts and when, withdrawn when read elsewhere, none for the open
conversation, a sensitive conversation's without its text.

- **Communication notifications:** each message's notification carries the sender as an `INSendMessageIntent`, so
  macOS shows their picture with the app's icon small at its corner (`incoming-call.png`), and a Focus can let chosen
  people through. Needs the Communication Notifications entitlement.
- **Grouped by conversation** (`threadIdentifier` is the conversation's token), as Notification Center stacks them.
- **Actions:** **Reply** (`UNTextInputNotificationAction`: the reply is typed in the notification and goes through the
  outbox, so it is never lost; PRINCIPLES.md, 1) and **Mark as Read**. A click opens the conversation at the message.
- **Important conversations** are `timeSensitive`, which breaks through a Focus where the person allows it, as Linux
  makes them urgent.
- **Withdrawn** with `removeDeliveredNotifications` when read here or elsewhere, as on Linux.
- **A missed call** is a notification of its own ("Missed call from Bob Smith", "At 14:05") with Call Back.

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
- A glass `NSPanel` at the top centre of the screen with the menu bar, below it: the caller's picture, "Bob Smith is
  calling" (a group's: "Call in Design review", "Bob started a call"), "Vox Nubis · Video call", and three round
  buttons with words under them: Decline (red), Answer with Video, Answer (green); for a group's call Dismiss, Join
  with Video and Join.
- **Top centre and not the top right,** because the top right is where banners stack, and Teams' call window is
  hidden under them there.
- **On every Space and over full-screen apps** (`collectionBehavior: [.canJoinAllSpaces, .fullScreenAuxiliary]`, a
  level above normal windows; unverified over a full-screen app on macOS 27, to check on the VM).
- **It never takes the keyboard** (`nonactivatingPanel`), so a Return typed in another app never answers, the Mac's
  form of Linux's "Decline has the focus". Its buttons are clicked, or the Call menu's keys used, or VoiceOver moves to
  it (it is announced: "Bob Smith is calling. Answer with Shift-Command-Return").
- It rings with the app's own ringtone (ours, never Apple's), as the Sounds setting and the status allow, at most 45
  seconds, and goes when the call stops ringing, as Linux's dialog does (`call-notification-state-api`). With a Focus
  on, it shows silently unless the conversation is important (`INFocusStatusCenter`, which needs the same entitlement).
- **No notification while the panel rings,** so the call is not said twice (ROADMAP.md lists that as Linux's open
  issue). With Ring in a Panel off, the call is a time-sensitive notification with Answer, Answer with Video and
  Decline instead.
- **Answering with no window open** opens the call window alone, as on Linux.

Ringing a Mac where Vox Nubis is not running is not possible: Nextcloud's push proxy pushes only to Nextcloud's own
apps (ROADMAP.md, M1). Open at Login is the answer.

## Calls

The call is the core's (`vox-call`), its capture and playback the Mac's: Core Audio with voice processing,
AVFoundation's camera, VideoToolbox for video, ScreenCaptureKit for the screen.

### The call window

A window of its own, as on Linux, so the chat stays usable beside it, in the dark appearance whatever the system's,
as FaceTime's is: a call's pictures read best on dark (`call-grid.png`, `call-speaker.png`).

- **The title bar** is the window's top, transparent over the dark stage: the conversation's name and a subtitle with
  one state (Joining, Waiting for Others, Connecting, the call's length and the count of people, Reconnecting, Could not
  join, Ended); "Recording" in red at the title's start while recorded. At its trailing end: the layout (Grid, Speaker
  View, a segmented control), People (an inspector of who is in the call, with their microphones and hands) and Chat
  (the conversation's timeline and composer in the same inspector, so a full-screen call can still read and write).
- **The controls** are one glass bar at the foot: Microphone and Camera, each with a chevron for its devices (System
  Default first, then each by name; for the camera, the Continuity Camera iPhone among them); Share Screen; Raise Hand;
  Reactions (a popover of the server's emoji); More (Live Transcription, Video Effects…, Hide My Video, Hide People
  Without Video, Show Mini Window); and Leave in red, with a chevron for End Call for Everyone… for moderators, which
  asks first. Each button's tooltip says what a press does and its key ("Mute (M)").
- **The controls hide** after three seconds without the pointer moving over a call with video, as FaceTime's do, and
  come back with the pointer or a key; not while the keyboard or VoiceOver is in them, nor with a menu open.
- **Full screen** (⌃⌘F, the green button; Escape leaves it) gives the call a Space of its own.
- **Recording consent** is a sheet on the call window before joining ("This call may be recorded", Cancel and Agree
  and Join). Live transcription's latest line sits above the controls.
- **Hanging up** (Leave, ⇧⌘H, closing the window, ⌘W) takes effect at once and tells the server after, as on Linux.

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
  twice. Open question 7.
- **Presenter Overlay** (macOS 14 and later): while the camera is on and the screen is shared through ScreenCaptureKit,
  macOS offers it in the Video menu item, and puts the person over or beside the shared content in the screen's stream
  (`SCStreamFrameInfo.presenterOverlayContentRect` says when). The app keeps sending the camera too: turning it off
  behind the person's back would break "Honest state" (PRINCIPLES.md, 2), and the others may have the camera's tile on
  the stage. Unverified how it looks to the others; to check against Talk's web client.

### The mini window (picture in picture)

When the call window is not visible (minimized, hidden, fully covered, or on another Space) and the call has video, a
small floating panel shows the stage's tile (the speaker or the shared screen) with Mute, Camera and Leave, in a corner
the person can drag it to, on every Space. A click brings the call window back. More > Show Mini Window turns it off.

AVKit's picture in picture on the Mac is made for playing media (its window has play and skip controls a call cannot
use); its video call form is for iOS (unverified for macOS 27). Our own panel can hold the call's controls. Linux
cannot do this, as GNOME lets no app keep a window on top (ROADMAP.md, M4).

### The call bar in a conversation

As on Linux: while a call is on that this client is not in, a slim glass bar under the toolbar, "Call in progress · 3
people", with a green Join and a menu with Join with Video (`main-window-light.png`), there exactly while the toolbar
offers Join. In the call, the toolbar's green capsule with the call's length brings the call window forward.

## Accessibility

- **VoiceOver:** every row of the sidebar and the timeline is one element read as Linux's accessible names are ("Carol
  Weber, 08:56. Can you check the notes. Reactions: Thumbs up, 2"), with "Sent" or "Read by everyone" for one's own.
  A message's actions are VoiceOver's custom actions (Reply, Add Reaction, Copy, Delete…), so VO-Command-Space reaches
  them without the hover bar. Rotors for the timeline: Unread, Mentions, Links, Files. New messages in the open
  conversation are announced at low priority; a ringing call at high. The call's tiles are named ("Carol Weber,
  speaking, camera on") and the stage's changes announced ("Carol Weber is sharing her screen").
- **Full Keyboard Access and the keyboard alone:** Tab moves between the sidebar, the timeline, the composer and the
  inspector; in the timeline the arrows move message to message and Tab goes through a message's links and buttons,
  as on Linux; every action is in the menu bar with a key or reachable by Tab. The incoming call panel is reached with
  the Call menu's keys.
- **Reduce Motion:** reactions in a call appear and fade without floating; the jump to a message and to the newest is
  a cut, not a scroll; the inspector and panels appear without sliding.
- **Increase Contrast and Reduce Transparency:** the system turns its glass and materials solid by itself; our own
  colours (bubbles, the badge, the "New Messages" line) take the darker or lighter variant of the asset catalog's
  high-contrast appearance, and bubbles get an outline.
- **Text size:** macOS has no system-wide Dynamic Type for Mac apps (macOS 14's Text Size setting covers Apple's apps;
  unverified whether third-party apps can follow it on macOS 27). View > Bigger, Smaller and Actual Size (⌘+, ⌘−) set the
  timeline's and the composer's size, remembered, as Messages and Mail do; the sidebar follows System Settings' sidebar
  icon size.

## What the Mac adds

| Feature | Decision | Why |
|---|---|---|
| Quick Look | **In** (with the timeline) | The Mac's viewer for every file; takes the place of Linux's picture viewer |
| Share extension | **In** (M3's last steps) | "Share > Vox Nubis" from Finder, Safari, Photos: the way Mac users send a file or a link to a chat. The extension shows a conversation chooser and a text field, and hands the item to the app's outbox in the App Group, sending it itself through the bridge when the app is not running |
| Translate | **In** (free) | The system's Translate on selected text in a bubble, and a Translate item for a whole message (`translationPresentation`) |
| Writing Tools, dictation, Services on selected text | **In** (free with `NSTextView`) | The system's, nothing to build |
| Spotlight | **In, conversations only** | `NSUserActivity` for the open conversation and Core Spotlight items for the conversations (names and pictures), so Spotlight opens one. Messages' text is not indexed: the app is a view with a cache, not a store (PRINCIPLES.md, 5), and sensitive conversations would leak into the index |
| App Intents (Shortcuts, Spotlight actions, Siri) | **Later** (after M3's chat) | Send a Message, Start a Call, Set Status, Open Conversation, with conversations as entities. A Focus filter that sets Talk's status to Do Not Disturb while a Focus is on is the most useful of them |
| Handoff | **In, small** | The open conversation's activity carries its Talk link (`webpageURL`), so another device continues in the browser. Talk's own iOS app is not ours and cannot take a Handoff from us |
| Services ("Send with Vox Nubis") | **Out** | The share extension covers it, in the place people look today |
| Widgets | **Later** | Favourites with their unread counts on the desktop. Little a menu bar item does not already show |
| AppleScript | **Out** | App Intents cover automation in the system's current way, and Shortcuts runs them; a scripting dictionary is a second interface to keep |
| Drop on the Dock icon | **In** | Files dropped on it open the Forward chooser |
| Talk links (`https://.../call/<token>`) | **Later** | macOS gives a web link to an app only through Universal Links of the server's own domain, which a client cannot set for every server. A Services item or a share from Safari ("Open in Vox Nubis") is the way, with the share extension |

## Where the Mac differs from Linux, on purpose

1. **The menu bar** holds every command; Linux's header bar menus and its shortcuts dialog have no counterpart.
2. **No toasts:** Undo is ⌘Z in the Edit menu; outcomes show in place; failures in a short banner.
3. **Closing the window never quits;** ⌘Q always does. No Run in Background setting, no first-close notification.
4. **Archived is a folded section** of the sidebar, not a page.
5. **Search** is the sidebar's field with a Messages section, not a dialog.
6. **The details inspector** has tabs, not pushed pages; a long thread opens in its place.
7. **Quick Look** replaces the picture viewer; **the Character Viewer** replaces the emoji chooser.
8. **The message menu** has Add Reaction… and no emoji row; reacting is on the hover bar and ⌘T.
9. **One's own bubbles** are solid accent with white text, Messages' convention, where GNOME's are a soft tint.
10. **The keyboard moves the selection** in the sidebar and opens as it goes, as Mac source lists do.
11. **An incoming call** rings in a panel of our own and not in a notification at the same time.
12. **Background blur and video effects** are the system's; Linux has none yet.
13. **Noise suppression** defaults to the system's voice processing (open question 6).
14. **The app icon** offers the two tiles, not the tile-less clouds.
15. **The call window** has a mini window, a chat inspector and hiding controls.
16. **Settings** is a tabbed window.

## What the Mac needs from the core

The core stays shared (AGENTS.md). Where the Mac needs something Linux does not have, it goes into `shared/` for both,
or behind a trait the platforms fill:

- **`vox-bridge`** (uniffi), exposing the session, the conversation list, the timeline and its outbox, drafts,
  participants, the people search, shared items, polls, threads, pins, breakout rooms, statuses, notifications and the
  call, with async calls and callbacks (foreign traits) for what the platform answers.
- **The account's running logic moved out of `linux/vox-nubis/src/window.rs` into `vox-core`,** before the Mac starts:
  the refresh loop and its timers, the connection's state and back-off, following Client Push, which notifications to
  show, withdraw and dismiss, which calls ring and when they become missed (`notify_calls`), the status heartbeat (fed
  the person's activity by the platform), the leaves not yet confirmed (`reconcile_leaves`), and the changes made here
  that a later list must not undo (`hold_change`, `keep_changes_made_here`, `keep_read_marks`). These are some 2,000
  of `window.rs`'s 3,400 lines of behaviour, not GTK; written again in Swift they would drift from Linux's.
- **A credential store trait** (Linux's Secret Service, the Mac's data-protection Keychain, `ThisDeviceOnly`, as
  Verso's `AccountVault`), and **the account's paths** given by the platform (the app's container).
- **Files kept as platform references:** the outbox keeps a picked file to read "when its turn comes" (SPEC.md,
  "Sending"), and survives restarts. In the sandbox a path alone is not readable after a restart; the outbox must keep
  an opaque reference the platform gives (a security-scoped bookmark on the Mac, the path on Linux) and ask the
  platform to open it.
- **Picture decoding through the platform** (`pictures::Decoded`, as Linux's HEIF path): ImageIO on the Mac, for HEIC
  and for scaling pictures down before sending.
- **Network reachability from the platform** (`NWPathMonitor` on the Mac, GIO's monitor on Linux) into the core's
  network-changed input.
- **The sounds rule with a Focus input** (`vox_core::sounds`): "Unless Do Not Disturb" counts the Mac's Focus too.
- **`vox-call` without GStreamer at its edges:** the platform hands it captured audio (48 kHz mono PCM in 10 ms frames)
  and takes the audio to play; hands it camera and screen frames (`CVPixelBuffer`s, NV12) and takes decoded frames to
  draw. A codec factory the platform fills, as Linux's GStreamer encoders are behind one: on the Mac H.264 on
  VideoToolbox both ways, VP9 and AV1 decoded on VideoToolbox where the Mac has them
  (`VTIsHardwareDecodeSupported`), VP8 in libvpx; and a probe of the Mac's ladder, as `vox-linux`'s `probe.rs` is.
  `vox-call` builds on a Mac only (ring's C code), with the Mac's build.
- **The audio module off when the system's voice processing is on,** so echo is cancelled once.
- **The share extension's entry:** a small part of the bridge that posts a file or text to a conversation from another
  process, through the outbox in the App Group's container.
- **Notification texts from the core** (title, body, the group's sender), so Linux's and the Mac's notifications say
  the same words; they may be there already (`vox_core::notifications`), to check.

## Open questions

1. **The oldest macOS.** Recommendation: **macOS 26**. The design is macOS 26's look, and its glass, toolbar and
   inspector APIs; supporting 15 means a second path for each, as Verso carries for its macOS 15 users (inherited from
   Immich Gallery). By the time the Mac app is out, 26 is more than a year old.
2. **What ⌘Q does.** Recommendation: **quit**, as the word means on the Mac and as Teams, Slack and Discord do; Open at
   Login brings it back. Verso instead makes ⌘Q close its windows and keep the menu bar item while its drive is on
   ("Quit Verso Gallery"). For a messenger, a quit that does not quit surprises more than a missed call that follows a
   quit the person chose.
3. **One's own bubbles: solid accent or Linux's tint.** Recommendation: **solid**, darkened to read at AA, as Messages
   teaches it. The tint is GNOME's; on a Mac it reads as unfinished.
4. **Reactions in the context menu.** Recommendation: **an Add Reaction… item**, the emoji on the hover bar and ⌘T. The
   UX review may prefer the emoji row at the menu's top that Linux has; it is quicker by one click and less Mac-like.
5. **Where the incoming call panel sits.** Recommendation: **top centre**, away from banners. The alternative is the top
   right, where FaceTime's call notification is, at the risk of being covered.
6. **Noise suppression's default on the Mac.** Recommendation: **the system's voice processing** (echo cancellation, and
   Mic Mode chosen in Control Center), RNNoise and WebRTC's as choices. It is what FaceTime uses, it puts the choice
   where Mac users look for it, and it saves our CPU. M5 measures it against the others before it is settled.
7. **Gesture reactions as Talk reactions.** Recommendation: **no**: the video shows them already.
8. **A third app icon drawing for the Mac** (something of the tile-less cloud on Apple's grid). Recommendation: **not yet**:
   Day and Night, and the Icon Composer looks (default, dark, clear, tinted) the system asks for, first.
9. **Sandbox and the App Store.** Recommendation: **sandboxed from the start**, released with Developer ID like Verso;
   the App Store is a later choice the sandbox keeps open.
10. **Conversation windows.** Recommendation: **in**, opened by a double click, tabbing as the system prefers. If they
    are not wanted, the main window alone is simpler.
11. **The timeline on `NSTableView`.** Recommendation: **yes**, for the anchoring reasons above; a spike with SwiftUI's
    scroll APIs on macOS 26 first, a day's work, could show it is not needed.
12. **More than one account** (ROADMAP.md, M2: merged in one list). The Mac follows whatever is decided for Linux; the
    sidebar's sections and the account foot are where it would show.
