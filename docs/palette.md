# The palette and keyboard areas: the design

The design of the palette (⌘K / Ctrl+K), its message mode (⌘⇧K / Ctrl+Shift+K) and the window's keyboard areas, for
both apps, December 2026. Being built, Linux first; ROADMAP.md says how far. It works out what the maintainer agreed
in conversation on 2026-12-23
(ROADMAP.md, M3, step 5b, "The palette and keyboard areas (both apps)"); those decisions are taken as given here, and
where this document thinks one is wrong it says so in ROADMAP.md's "Waiting for the maintainer" list, not by changing it.
Each choice says why, so it can be argued with.

Claims about other products are from their own documentation, fetched on 2026-12-23, unless marked otherwise.
Claims about macOS 27 that Apple's pages did not settle are marked **unverified**, to be checked on the macOS test VM.

The palette is called **Go To** (Go To… in menus) where a person sees it, the maintainer's choice.

**Settled with the maintainer** (2026-12-23), the ground the rest stands on:

- One flat list in VS Code's style, no sections, ordered by how well a row matches and how much it is used.
- ⌘K / Ctrl+K opens the palette; ⌘⇧K / Ctrl+Shift+K opens message mode. No ⌘⇧P / Ctrl+Shift+P. Ctrl+Shift+F and the
  Mac's ⌥⌘F may keep working quietly. `>` narrows to commands; no other prefix.
- Raise Hand gives up ⇧⌘K on the Mac and gets a new key.
- Every row shows its kind (icon and dim label) and its shortcut, always, on the right.
- It learns what is picked, how often and how recently, and per typed text; on the device only, with a Forget button
  in Privacy.
- Destructive commands are in, with the app's usual confirmation.
- Aliases, used with care: a few real words per command, translated, the real name always shown.
- No fixed number of commands; each passes the rules and the inventory says why.
- Settings are found by name and open their page with the row highlighted; the daily toggles (status, Do Not
  Disturb) are commands.
- Message mode: search, Enter, write; local results at once, the server's below; never mixed into the main list.
- Search bars: "take me somewhere" searches move into the palette; "narrow what I am looking at" (Find in
  Conversation) stays; pickers inside a task keep their dialogs but use the same engine.
- People and conversations follow points 1 to 6 (section 4).
- Keyboard areas: ⌘L / Ctrl+L to the composer, Escape back to it, typing in the timeline goes to the composer, message
  actions on modifier keys.
- The engine is a shared Rust crate inside this repository first, with no Vox dependencies.
- Every list on the engine follows the rules in section 2, "The rules every list on the engine follows" (settled
  2026-12-26).

**Decided by the maintainer** on the design's questions (2026-12-23); the sections below follow them:

1. Enter on a person with no one-to-one opens an empty composer for them; the conversation is made with the first
   message. No conversation is created from the list.
2. Destructive commands learn like any other command, not pinned low: a "never rises" rule would sink Delete under
   anything else that matches "trash". The safety is the confirmation, always. They are left out of the list shown
   before anything is typed.
3. Call commands show only while in a call, with their keys.
4. What it learns is kept per device, not per account: it is one person, with the same habits. Sign Out keeps it,
   dropping the places of the account that left; Forget in Privacy empties it.
5. The English title also matches in a translated app (not the aliases).
6. The Mac's ⌥⌘F focuses the sidebar's field where it shows, and opens message mode where it does not.
7. Linux's sidebar search button, and type to search, open Go To. The Mac keeps its sidebar field on the same engine.
8. The name is "Go To".
9. Raise Hand on the Mac: ⇧⌘Y.

**Decided by the maintainer** on Go To against its rules (2026-12-27), for section 4, "Actions on a picked row":

10. **A person's and a conversation's rows keep Enter opening the conversation** (a person's one-to-one, or the
    empty composer): in a chat app that is the act people want most (rule 3). Their other actions leave → and Tab:
    - **Call rows below the best match:** only the first person or conversation in the list gets them, and only when
      it matches well (the whole name, the start of the name, the initials, or a pick learned for the text), right
      below it, two at most: "Call Anna Berg" and "Video Call Anna Berg", or "Join Call in Design review" and "Join
      with Video" while a call is on. Only where a call can start, so never for a person found on the server with no
      one-to-one. They learn as any row does, so someone always called rises above their conversation for that text.
      To call the second Anna, one types more. Cera lists no verbs on its people, who run to thousands with no act
      people want most; Vox's matches are few and calls are the frequent verb.
    - **The rest are commands on the open conversation:** Details, Search Messages Here and Open in New Window, and
      on a one-to-one Conversations with Anna › and Messages from Anna ›.
11. **⌘ + Return goes from Go To on the Mac** (a modifier on Enter, rule 1); Open in New Window stays a command on the
    open conversation, in the menus and in the sidebar's menu.

## 1. Prior art

| Product | What it holds | What it leaves out | Ranking and shape |
|---|---|---|---|
| **VS Code**, Quick Open (Ctrl+P) and the Command Palette (Ctrl+Shift+P) | Files with no prefix; every command after `>`, extensions' too; symbols (`@`, `#`), a line (`:`), help (`?`) | Commands whose `when` clause is false: "the Command Palette filters them" where menus grey them out, and "the `when` clause prevents clutter" ([extension guide](https://code.visualstudio.com/api/extension-guides/command)) | One flat list. Recently used first (50 kept by default, `workbench.commandPalette.history`; each recent row can be removed), then the rest by fuzzy score. "You can see the default keyboard shortcut alongside the command" ([tips](https://code.visualstudio.com/docs/getstarted/tips-and-tricks)). Pressing Ctrl+P again steps through recent files |
| **Spotlight** (macOS 27's guide) | Apps, files, mail, messages, clipboard history, a calculator, conversions, actions; quick keys such as "ft" for a FaceTime call, assigned after an action is run once ([Spotlight](https://support.apple.com/guide/mac-help/mchlp1008/mac), [actions](https://support.apple.com/guide/mac-help/mchl4953dfeb)) | Nothing an app does not index | Best match on top. Tab shows a result's quick actions; ⌘3 narrows to actions. How use affects order is not documented |
| **Raycast** | Apps, commands, extensions, files, favourites ([search bar](https://manual.raycast.com/search-bar)) | | Sections: favourites in their own block above the rest, ⌘↑ and ⌘↓ jump between sections. Order: exact alias, alias prefix, fuzzy title, keywords, then frecency, learned per query. Aliases match strictly, "more predictable than fuzzy", shown as a badge. A command's hotkey shows only on the selected row. The action panel (⌘K) shows each action's key, and its sections fold into "a single flat list" once one types ([action panel](https://manual.raycast.com/action-panel)) |
| **Slack** | ⌘K starts a search with suggestions and recent searches; `in:` and `from:` narrow it; results in tabs (Messages, Files, People, Channels) ([search](https://slack.com/help/articles/202528808)) | Commands | Jump to a conversation is folded into it on the Mac ([shortcuts](https://slack.com/help/articles/201374536)) |
| **Linear** | "Execute any command with just a few keystrokes" ([changelog](https://linear.app/changelog/2019-12-18-new-command-menu)); recent searches and issues ([search](https://linear.app/docs/search.md)) | | Grouped by function, groups ordered by what has focus; one-letter scope prefixes |
| **GNOME** | The Shell's search asks each app's search provider and shows five results per app (GNOME 50; the tutorial says "a maximum of three"), apps ordered in Settings ([provider](https://developer.gnome.org/documentation/tutorials/search-provider.html)). The HIG's search pattern: type to search, Ctrl+F, a search bar that slides down, results as one types, an explicit "No results" ([HIG](https://developer.gnome.org/hig/patterns/nav/search.html)) | The HIG has no command palette pattern. GNOME Settings finds its own settings by name | Builder has a global search (Ctrl+.) and had a separate command bar |
| **Superhuman** (a write-up, not docs) | "The one place where users can find every command", synonyms ("archive" finds "mark done"), the shortcut on every row so people learn it ([blog](https://blog.superhuman.com/how-to-build-a-remarkable-command-palette/)) | | Ranking tuned per command |

**What makes VS Code's stick.** No source compares it with Raycast's root directly; Retool argues the opposite way
(a flat list "felt overwhelming", so they chose sections; [Retool](https://retool.com/blog/designing-the-command-palette)).
The pattern across the sources, and the maintainer's own experience, point the same way:

- **One list, one order.** The best match is always the first row; the eye never has to pick a section first. Even
  Raycast drops its sections once one types in its action panel. Sections help a list one browses; a palette is a
  list one types into.
- **Predictable.** The same letters give the same first row, so the hands learn them. Raycast calls strict aliases
  "more predictable than fuzzy" for the same reason.
- **Only what applies.** Hidden, not greyed: the list is short because it is about now. The one exception is what
  waits for something the person cannot change but that passes (Vox's lobby, DESIGN.md, "What cannot be done"): it
  shows dim with why as its line, and choosing it says why rather than doing it.
- **It teaches its keys.** Every row shows its shortcut, so the palette is how the keys are learned, and then used
  without it.
- **Recently used first,** and it holds still otherwise.
- **Everything that is a command, nothing that is content.** VS Code's palette holds the commands; files are in Quick
  Open beside it, symbols behind a prefix. It never mixes the editor's text into the list.

## 2. The guidelines (for any app)

Written for any app built this way (a Rust core, a GTK window, a native Mac app): Vox Nubis, Verso, a photo library
client. Vox's choices are in sections 3 and 4.

### What the palette is for

Getting to a place, or starting something done often, in a few keystrokes, faster than the mouse. It is not a second
settings window and not a search engine. It is fast because what it returns is predictable, not because it holds
everything. It is also how a person learns the keys: every row shows its key, so the next time the palette is not
needed.

### The rules every list on the engine follows

Settled with the maintainer on 2026-12-26 in Cera, the same author's app on this engine, after a picker there was
built as a checklist with an Apply button and Shift+Return to turn a check: a form inside a palette, the opposite of
what a palette is for. It was built as briefed and reviewed against the brief, because nothing written said what a
palette is for in a way a review could check a picker against. These rules are that. They hold for the palette, for
every picker on its engine and for every search field's suggestions, on both platforms, in every app built this way
(Vox Nubis, Cera, Verso), and this document is their source. AGENTS.md makes them a hard rule. Where Vox's palette
departs from them, ROADMAP.md says so ("Go To against its rules").

**The test** every list, and every change to one, must pass: **from what is on the screen, can the person tell exactly
what Enter will do, without remembering anything done earlier in the list?**

1. **Enter is the only key that acts on a row.** A click is the same as Enter. ↑ and ↓ (and Page Up, Page Down, Home,
   End) move the highlight; Escape goes back a level, and at the top closes, the focus going back where it was;
   Backspace in an empty field goes back a level too. No modifier changes what Enter does, and no other key acts on a
   row: no Shift+Return, no Tab or → for actions, no key that forgets a row, nothing that is not on the screen. The
   keys that open the palette, switch it to another of its lists or close it (⌘K, ⌘⇧K) do not act on a row and stay.
2. **A row shows what Enter does.** No mark: Enter does it now ("Mark as Read", "Start Call", a conversation's name).
   A title ending in "…": Enter opens a window that asks for more ("New Group…", "Rename Conversation…"). A "›" at the
   row's end: Enter opens a list in the same place (a row's actions, "Conversations with Anna"). Its kind is dim at the
   end, with its key. A screen reader hears the mark too: "Anna Berg, Person, opens actions".
3. **An object with one act people want most acts on Enter;** one without opens its actions, marked "›". The question
   is asked of each kind of object in each app: a place goes there, a command does itself, a message found opens. An
   actions list shows at the top which one it is (the name and what tells it apart from others of that name), then
   its actions, each with its key, the most used first, filtered by typing; at most about seven.
4. **Verbs on what is selected or open are rows,** shown only where there is something for them to act on.
5. **A verb with an opposite** shows the row that applies and says which way it goes ("Mute" or "Unmute", "Add to
   Favorites" or "Remove from Favorites"), never "Toggle". On a selection of several where only some have it, both
   rows show, each saying how many it changes ("adds to 3", "removes from 2"), adding first; Enter makes every
   selected item match the row picked.
6. **No modes:** no checkboxes, no selecting several rows, no Apply or OK button, no key that changes what Enter does.
   Two things are two picks; learning makes the second a keystroke or two. A task that truly needs several items at
   once (a group's members, the conversations a message is forwarded to) is not a palette list but a form with a
   token field, completed by the same engine, as the people picker is (DESIGN.md, "The people picker").
7. **Rows hold still.** What is searched is gathered as the list opens and ordered only by what is typed and what is
   learned; nothing that arrives later moves a row under the highlight (a server's results are appended, section 4,
   "Ranking"). The first row is highlighted from the start, also before anything is typed.
8. **A typed value shows what it was read as before Enter** (a time, as the day and hour it was read as); text that
   cannot be read gives no row. Nothing acts on a guess the person cannot see.
9. **A creation row** shows only when nothing matches the text exactly, always last, and says what it makes.
10. **Commands that do not apply are left out,** not dimmed; a row is dimmed only while it waits (offline, in a
    lobby), saying why. Destructive commands are in, with the app's usual confirmation; what can be undone is undone
    with ⌘Z or Ctrl+Z and the toast, as from its button.

How searching fits is each app's: Vox's is message mode (section 4), which follows rules 2, 7 and 8.

### What goes in

An entry is a **place** (somewhere to go: a conversation, an album, a person), a **command** (a verb that does
something now), or a **setting** (found by name, opened where it lives). Every entry has a kind, a translated title,
and, if it has one, its shortcut.

1. **A name people would type:** a place, or a verb of one to three words ("Design review", "Call", "Do Not
   Disturb"). If nobody would type it, it is out.
2. **It saves real effort:** two or more clicks or a hunt otherwise. A common verb counts even with a visible button,
   because a keyboard user cannot see buttons.
3. **It applies now:** filtered by the context; dimmed only where it waits, with why (above).
4. **Used often, or hard to find.** Rare and easy to find stays out.
5. **Destructive commands are in,** always with the app's own confirmation.
6. **Aliases with care** (below).
7. **No fixed number.** Each entry passes these rules on its own, and the inventory says why each one is in.

### What stays out

- Actions on one item inside a view (a message, a photo in a grid): they belong to the focused item and its menu.
- Plumbing and debugging: certificates, logs, troubleshooting.
- Stepping keys (next, previous): one step through a search is slower than the key.
- Content found by the server, mixed into the main list: it arrives late and would move the rows. It gets a mode of
  its own (Vox's message mode).
- Searches that narrow what is being looked at (find in the open page): they mark matches in place, and a floating
  window would hide them.

### Aliases

- Only words people really use for the act, at most three per command, none shorter than three letters.
- Translated with the title, as one text per command, so each language has its own words.
- Matched strictly, as the start of a word, never as scattered letters: an alias makes a command findable, not
  everything matching.
- The row always shows the real name, never the alias.
- No alias may equal another entry's title or alias (a test checks it).

### Destructive commands

- In the list, with "…" on the title as menus mark a command that asks first.
- Picking one closes the palette and shows the same confirmation as everywhere else in the app, the safe choice
  focused.
- Never in what shows before anything is typed. Otherwise they rank and learn like any other entry: a rule that
  kept them low would sink the one meant under anything else that matches the word. The confirmation is the safety.

### Learning

- The order follows what is picked, how often and how recently (frecency), for places, commands and settings alike.
- Typing the same text and picking the same entry a few times makes it the first row for that text.
- It stays on the device: never sent, never synced, never in a backup the app makes. A Forget button in the privacy
  settings empties it.
- It decays, so last month's habit gives way to this week's.
- It never reorders rows while the person is choosing among them.

### Speed

- It opens at once, prepared before it is asked for.
- Local results within one frame (16 ms) for a few thousand entries.
- About eight to ten rows show without scrolling; the first letters or the initials hit.
- The server is asked only where local results cannot answer, after a pause in typing, with stale requests cancelled.

### Accessibility

- The entry is labelled with what can be found; the focus stays in it while the arrows move the selection.
- The selected row is announced as one line: title, kind, why it matched if not by name, shortcut in words.
- Changes in the list (results arriving, a mode changing) are announced, briefly and not on every key.
- Everything works by keyboard alone; nothing depends on the pointer or on colour.
- No motion beyond the system's; Reduce Motion shows and hides it at once.

### The test for a proposed entry

Answer each; any "no" keeps it out.

1. Would someone type its name, in one to three words?
2. Does it save two clicks or a hunt, or is it a common verb?
3. Is it about the whole window or app, not one item in a view?
4. Is it used often, or hard to find?
5. Can its "applies when" be said in one line?
6. If destructive: does the app already have a confirmation for it?
7. Does it have a name and aliases that do not collide with an entry already in?
8. Does it pass the rules' test (above): can the person tell from the screen what Enter on it does?

## 3. The inventory for Vox Nubis

Kinds: **P** place, **C** command, **S** setting. Keys: Linux / Mac; "none" where there is none on purpose; "Mac
only" or "Linux only" where the other app has no such entry. Names follow each platform's menus where they differ
(Preferences on Linux, Settings on the Mac).

### Before anything is typed

- **Up to eight places opened last** (conversations, wherever they were opened from: the sidebar, a notification, the
  palette), most recent first, the open one left out. A first run shows the unread conversations, then the latest
  activity, until there is history.
- Nothing else: no commands, no sections. VS Code's empty Ctrl+P shows recent files the same way.
- With `>` alone: the commands that apply, most used first, then the rest in alphabetical order, destructive ones
  among them (they confirm).

### Places

| Entry | Kind | In | Linux / Mac | Applies when | Why |
|---|---|---|---|---|---|
| Each conversation, archived ones too | P | in | none | always; archived lower, marked | The main reason the palette exists |
| Each person (the one-to-one with them, or a new one) | P | in | none | always | One person, one row (section 4, "People and conversations") |
| People from the server's directory | P | in, appended | none | two or more letters typed | Someone never talked to yet; Talk's autocompleter |
| Archived (the list's filter) | P | in | none | something is archived | A place people name; a choice inside the filter's menu is easy to miss |
| A conversation's breakout rooms | P | out | | | Reached from the main conversation (Breakout Rooms), as the list does |
| A conversation's threads | P | out | | | Per conversation; the Threads command opens them |
| Open conversations to join | P | out | | | A picker inside a task; the command Join Open Conversation… opens it |
| Messages | | out of the main list | | | Message mode (section 4) |

### Commands

| Command | In | Linux / Mac | Applies when | Why |
|---|---|---|---|---|
| New Conversation… | in | Ctrl+N / ⌘N | signed in | Daily verb; alias "chat", "message" |
| New Group… | in | Linux: none (New Conversation makes groups; "group" is its alias) / ⇧⌘N | signed in | Mac's File menu has it |
| Join Open Conversation… | in | none / none | the server lists open conversations | Hard to find (inside New Conversation) |
| Search Messages | in | Ctrl+Shift+K / ⌘⇧K | signed in | Message mode; also the main list's last row |
| Find in Conversation | in | Ctrl+F / ⌘F | a conversation is open | Common verb |
| Conversation Details | in | F9 / ⌥⌘I | a conversation is open | Common, behind a button; alias "info" |
| Threads | in | none / none | the conversation has threads | Behind a button |
| Scheduled Messages | in | none / none | the conversation has some | Hard to find |
| Breakout Rooms… | in | none / none | a moderator, or rooms exist | Hard to find |
| Add People… | in | none / none | a moderator in a group | Hard to find (in Details); alias "invite" |
| Rename Conversation… | in | none / none | the account may rename it | Hard to find (in Details) |
| Mark as Read, Mark as Unread | in | none / ⇧⌘U | a conversation is open; the one that differs from now | Common |
| Add to Favorites, Remove from Favorites | in | none / none | a conversation is open; the one that differs | Common; alias "pin", "star" |
| Notifications: All Messages, Mentions Only, Off | in | none / none | a conversation is open; the two that differ | "Mute this conversation" is the example; "mute" on Off, "unmute" on All Messages |
| Archive, Unarchive | in | none / ⌃⌘A | a conversation is open and may be archived | Common |
| Copy Link | in | none / none | a conversation is open | Common, two clicks otherwise |
| Open in Browser | in | none / none | a conversation is open | Two clicks otherwise |
| Open in New Window | in, Mac only | ⌘ + Return on the row too | a conversation is open | Mac's conversation windows |
| Attach File… | in | Ctrl+O / ⇧⌘A | the composer can send files | Common verb, button hidden from keyboard users |
| New Poll… | in | none / none | a group where polls are allowed | Two clicks |
| New Thread… | in | none / none | the server has threads and the person may write | Two clicks; dim with the lobby's words in the lobby |
| Leave Conversation… | in | none / none | the account may leave | Destructive, asks first |
| Delete Conversation… | in | none / none | the account may delete it | Destructive, asks first; aliases "trash", "remove" |
| Start Call, Join Call | in | none / none (on purpose) | a conversation that allows calls | Daily verb; a call by a slip is worse than a click, and Enter on a typed name is no slip; aliases "phone, dial" |
| Start Video Call, Join with Video | in | none / none | the same | The same; alias "video", "camera" |
| Mute, Unmute | in | M (call window) / ⇧⌘M | in a call (as every call command: never shown outside one) | Common in a call |
| Turn Camera On, Off | in | V (call window) / ⇧⌘O | in a call | Common |
| Share Screen… | in | none / ⇧⌘E | in a call, sharing allowed | Common |
| Raise Hand, Lower Hand | in | R (call window) / ⇧⌘Y (section 7) | in a call | Hard to find for those who need it |
| Grid View, Speaker View | in | L (call window) / ⌥⌘1, ⌥⌘2 | in a call; the one that differs | Common |
| Show Call | in | none / ⇧⌘0 | in a call | The call's window lost behind others |
| Show Chat, Hide Chat | in | F9 / ⇧⌘C | in a call; the one that differs | The call window's chat panel (the Mac's inspector) |
| Leave Call | in | none / ⇧⌘H | in a call | Common; alias "hang up" |
| End Call for Everyone… | in | none / none | a moderator in a call | Destructive, asks first |
| Online, Away, Busy, Do Not Disturb, Invisible | in | none / none | signed in; the four that differ | The daily toggles are commands; "dnd" on Do Not Disturb |
| Set Status Message… | in | none / none | signed in | Two clicks |
| Preferences (Linux) / Settings… (Mac) | in | Ctrl+, / ⌘, | always | Each name the other's alias |
| Keyboard Shortcuts | in | Ctrl+? / none (the help's page) | always | Hard to find; where the keys are learned |
| Answer, Decline | out | | | A ringing call wants one key or click, not a search |
| Previous, Next Conversation; Previous, Next Unread | out | | | Stepping keys |
| Sort Conversations By | out | | | Rare, in the list's filter menu |
| Show Sidebar, Full Screen, Bigger, Smaller, Jump to Newest | out | | | View keys that are easy to find |
| Edit Your Last Message, Insert Emoji, Send Later, Schedule Message, Bold, Italic, Strikethrough | out | | | The composer's, on the text in it (the emphasis keys, Ctrl+B, Ctrl+I and Ctrl+Shift+X, act on its selection; the shortcuts dialog lists them) |
| Reply, Forward, React, Pin, Delete, any message action | out | | | The focused message's (message menu, hover bar, keys) |
| Microphone, Speakers, Camera (choosing a device) | out as commands | | | Submenus with a list; the settings rows are found by name |
| Sign Out… | out as a command | | | Rare, in the account settings; found as a setting row, which asks first |
| Quit, Close Window, About | out | | | Rare or easy to find, with well known keys |
| Trusted certificates, troubleshooting, Report an Issue, Copy Troubleshooting Information | out | | | Plumbing and debugging |

### Settings

Every row of Preferences (Linux) and Settings (Mac) is a searchable source, found by its title, its subtitle and a few
keywords, shown with the page it is on ("Start at Login · General"), after its group where the title says little
alone ("Colour · Top Bar Icon · Appearance"). Picking one opens its page with the row
highlighted (section 4). Rows the platform does not show are not in it (the App Icon in the Flatpak, Noise Suppressor
where there is no choice, Privacy where the server has neither setting).

| Page (Linux / Mac tab) | Rows |
|---|---|
| Account / Accounts | Sign Out…, Trusted Certificates (when there are some) |
| General | Run in Background, Start at Login, Send Pictures Smaller, Look Up Link Previews Here, Unarchive on New Messages, Count Every Unread Conversation |
| Notifications | Show Notifications, Sounds: New Messages, Incoming Calls |
| Calls / Audio and Video | Noise Suppression, Noise Suppressor, Push to Talk, Microphone, Speakers, Camera, People Strip |
| Appearance | App Icon, Top Bar Icon (Linux) / the menu bar item (Mac) |
| Privacy | Share Read Status, Share When You Are Typing, Forget What Go To Has Learned |

Keywords are few and translated, like aliases, in the same "keywords" context: "sound, chime" on New Messages,
"ringtone" on Incoming Calls, "autostart" on Start at Login, "mic" on Microphone (`vox_core::settings_rows` has them
all; "ring" stays with no row, as Start Call's alias was moved off it). A conversation's own settings (lobby, guests, permissions) are not in it: they are the conversation's,
reached through Conversation Details.

## 4. Behaviour

### Opening

- **⌘K / Ctrl+K** opens the palette, empty, the entry focused. Pressed again while open, it closes it.
- **⌘⇧K / Ctrl+Shift+K** opens it in message mode, with the selected text in the timeline as the term if there is
  any.
- **Linux:** the sidebar's search button opens the palette, and typing in the sidebar's list opens it with the letters
  typed (GNOME's type to search). The sidebar's own search bar goes: its filter and its "Search messages for" row are
  the palette's. Ctrl+Shift+F opens message mode too, unlisted.
- **Mac:** the menu item and ⌘K, from every window, conversation and call windows too. The sidebar's search field
  stays (section 6); ⌥⌘F focuses it, as the HIG's "jump to the search field" key does, and opens message mode where
  no sidebar shows (a conversation window, full screen, a narrow window).
- `>` typed first narrows to commands. No other prefix.
- **While it shows:** in the main list ⌘⇧K / Ctrl+Shift+K goes to message mode with the text typed; in message mode
  ⌘K / Ctrl+K goes back to the main list with the text, and ⌘⇧K / Ctrl+Shift+K closes.

### Matching

Everything is matched by the shared crate (section 5), the same way in every place that finds conversations or people.

- **Folding:** case, accents and width are folded on both sides (Unicode NFD with the marks dropped), so "cafe" finds
  "Café" and "Mueller" or "Muller" finds "Müller" (ä, ö, ü fold to a, o, u and also match ae, oe, ue).
- **Danish letters,** and others NFD does not split or that have a second spelling: æ matches "ae"; ø matches "o" and
  "oe"; å matches "a" and "aa"; ß matches "ss". Typing the letter itself matches it, and "Aarhus" and "Århus" find
  each other. The table is small, kept in the crate, and extended per language when a translator asks.
- **Initials:** "dr" finds "Design review", "dnd" finds "Do Not Disturb", from the first letter of each word (word
  starts are spaces, punctuation, and a lowercase to uppercase change).
- **Words in any order:** each word typed must match; "review design" finds "Design review", and "anna bo" finds the
  conversation with both (below).
- **Subsequence, last:** letters in order anywhere ("dsgn") match, ranked below everything above. No typo tolerance:
  it makes everything match.
- **Aliases** match as the start of a word only, ranked just below the same match on the title.
- **The English title** matches too in a translated app, as the title does, so a habit or a guide in English still
  works. The row shows the translated title; aliases are matched in the app's language only.
- **Highlight:** the matched letters are marked in the title, mapped back from the folded text to the original.

### Ranking

1. **A learned pick for this exact text** goes first: an entry picked at least twice for the same folded text, and
   picked for it more than any other. Destructive commands too: they confirm.
2. **Then by how well it matches, in coarse tiers:** the whole title or an alias exactly; the start of the title or the
   initials; the start of a word (every word typed); anywhere in a word, for words of three letters or more; a
   subsequence. Coarse, so frecency can order within a tier and the order stays easy to predict.
3. **Within a tier, frecency:** a score that grows by one with each pick and halves every 14 days.
4. **Then the finer match score** (contiguous letters, earlier position, shorter title).
5. **Then a stable order:** places, then commands, then settings; then the title; then the id. The same text over the
   same data always gives the same list.

**Server results are appended** after the local ones (above only the last row, below), never in between, so the row
under the selection does not move.
A person already shown (a one-to-one, or a local person) is not added again. A footer row says "Searching the
server…" while a request is out, and goes when it is answered.

**The order changes only when the text does.** Results arriving, the list changing behind the palette (a new message
reordering conversations) or a count changing do not move rows while it is open; they apply at the next keystroke.

**The last row** of the main list, whenever text is typed, is "Search messages for "budget"". It is last on purpose,
even after server people, so its place is learned.

### Actions on a picked row

- **Enter** does the row's one thing, always the same kind of thing: a place opens, a command runs, a setting's page
  opens. On a person, Enter opens the one-to-one, or, where there is none, an empty composer for them (the row says
  "New Conversation"): the conversation is made with the first message sent, never from the list.
- **→** (only with the caret at the end of the text and nothing selected) or **Tab** (caught on the entry, as the
  mention popover does) shows the row's actions in the same window, the row's name at the top. ← or Shift+Tab, or
  Escape, goes back to the list with the text and selection kept. Screen readers hear "Actions for Anna Berg, 5
  actions".
- **⌘ + Return** on the Mac opens a conversation in a new window; Linux has no such key.
- The palette closes after Enter, except where the action opens another list in it (Conversations with Anna, message
  mode).

| Row | Actions, about five at most |
|---|---|
| Conversation | Open, Call, Video Call, Details, Search Messages Here, and on the Mac Open in New Window |
| Person | Chat, Call, Video Call, Conversations with Anna, Messages from Anna |
| Message found (message mode) | Show in Conversation (what Enter does), and Reply Privately where the message menu offers it |
| Command, setting | None; Enter only |

A one-to-one's row is the person's, so it offers the person's actions (Chat opening the one-to-one); Call and Video
Call show only where a call can start, so someone without a one-to-one has neither.

"Search Messages Here" and "Messages from Anna" open message mode narrowed to the conversation or the author, the
filter shown as a chip in the entry (the Mac sidebar's In: and From: tokens), removed with Backspace at the start. A
filter is never typed as a prefix.

**Forgetting one row:** ⌘⌫ / Ctrl+Delete on a row in the empty list (what shows before typing) removes it from there
and from what was learned about it, as VS Code's "Remove from Recently Used" does. A plain Backspace never forgets.

**Against the rules** (section 2): → and Tab, ⌘ + Return and ⌘⌫ / Ctrl+Delete are keys not on the screen (rule 1),
and the rows that open a list in place (Conversations with Anna, Search Messages Here) carry no "›" (rule 2).
They go as decided (decisions 10 and 11, at the top): forgetting one row goes, Forget in Privacy staying; → and Tab
give way to call rows below the best match and commands on the open conversation; ⌘ + Return goes (ROADMAP.md, "Go
To against its rules").

### Message mode

Search, Enter, write: the person stays in one typing flow from the key to the message.

- **Way in:** "Search messages for "budget"" (the main list's last row) carries the text over; ⌘⇧K / Ctrl+Shift+K
  opens it straight away; the Search Messages command switches the open palette to it in place, with an empty
  entry (the text typed was the command's name); Backspace in an empty entry goes back to the main list.
- **The entry** shows a "Messages" chip at its start, and its placeholder says "Search messages".
- **Results fill in as one types:**
  1. **Local first:** messages already loaded in the app (the timelines held in memory), matched by the crate at
     once. The app keeps no store of messages on disk, so these are what is open or recently open.
  2. **Then the server's** through Talk's unified search (`talk-message` provider, capability `unified-search`;
     `Client::search_messages`), appended below, the ones already shown left out.
- **Requests:** two letters at least; sent once typing rests for 250 ms; each has a number, and an answer to an older
  number is dropped. On the Mac the bridge's `Cancel` stops the request itself (a Swift task's cancellation does not
  reach Rust; ARCHITECTURE.md, "The bridge"). Pages of 25; the next page is asked for when the selection reaches the
  last few rows.
- **Each result:** the conversation's name and picture, who wrote it, when (the sidebar's time words), and the
  server's excerpt (`SearchHit::excerpt`) with the typed words marked, two lines at most. A message in a thread says
  so.
- **Enter** jumps to the message in its conversation ("Going to a message", SPEC.md), loading it if it is older than
  those loaded, and the composer has the focus, so the next keys write the answer.
- **States:** "Type two letters to search" before; "Searching the server…" as a footer while out; "No messages found" when the
  server answered none; offline, "Not connected: only messages already loaded are searched".
- **Never mixed into the main list:** messages come late and would push the names down.

### People and conversations

The six agreed points (ROADMAP.md), as the engine does them:

1. **The pattern of message mode.** The main list fills in as one types: local conversations and people at once, the
   server's people below after the pause, nothing moving under the selection. A conversation that matched other than
   by its name says why on a second line: "Anna Berg is in it" (a member). Aliases are for commands only, so a
   conversation never matches by one.
2. **One person, one row.** A person and their one-to-one are one row, deduplicated by user id; Enter opens the
   one-to-one, or an empty composer for them where there is none.
3. **No flood.** A person's row does not bring their groups. "Conversations with Anna" is an action on it, which lists
   the conversations both are in, in the same window, ranked by frecency.
4. **Two names find both:** with two or more words that each match a member, conversations holding all of them rank in
   the word-start tier. Unnamed groups are named after their members already; named groups match by members the app
   knows (the participants of conversations opened or listed this session). The app does not fetch participants to
   search; a group whose members it has not seen matches by name alone. A test fixes the case.
5. **Same names told apart:** two rows with the same name show what differs on the second line: the user id, the
   server for a federated user, "Guest" for a guest, an email address for an email invitee. A person found later on
   the server with a shown row's name gives that row its line at once.
6. **Archived lower and marked:** archived conversations rank one tier lower than the same match unarchived, with the
   archive mark the sidebar uses.

Every place that finds conversations or people uses the one engine: the palette, the Mac's sidebar field, New
Conversation, Add People and Forward. The pickers keep their dialogs and their sources (Forward lists only where one
can write) but match and rank the same way, so the same text never gives different results in two places.

### Settings rows

- Each settings page declares its rows to the settings source: an id, the title and subtitle as shown, keywords, and
  whether it shows now.
- Picking one opens Preferences or Settings at that page, scrolls to the row, focuses it, and highlights it briefly,
  as macOS System Settings' search highlights its match. Linux: the row gets the accent colour's background for about
  two seconds (none with Reduce Motion beyond the colour). Mac: the system's focus ring and a short highlight
  (**unverified** that SwiftUI's `Form` has a public way to scroll to and highlight a row; else the row is scrolled to
  with `ScrollViewReader` and focused).
- The setting is never changed from the palette: the person sees it in its place, with its explanation.

### Confirmation

- A destructive command (Leave Conversation…, Delete Conversation…, End Call for Everyone…) closes the palette, then
  shows the app's own dialog for it, over the window: Linux's `AdwAlertDialog` with Cancel the default and the act
  destructive; the Mac's confirmation dialog, as in the Conversation menu.
- The dialog names what it acts on ("Delete "Design review"?"), as the palette may have been opened far from it.
- A conversation's commands are in the list only while a conversation is open, and act on that one, never on the
  selected row.

### The Forget button

- In Privacy (both apps): **Forget What Go To Has Learned** (the name follows the
  palette's), subtitle "The order Go To learned from what you picked. Kept only on this device."
- It asks first, then empties the store; the empty list shows the first-run order again.
- The store is per device, not per account, in the app's own data folder. Sign Out keeps it, dropping the places of
  the account that left (their ids carry the account); Forget empties all of it.

## 5. The shared crate

### Name and place

**`quickpick`**, in `shared/quickpick/` (the name is free on crates.io). Generic: no dependency on `talk-api`,
`vox-core`, GTK, uniffi or any OS code, and no Vox words in it. `vox-core` depends on it; the bridge wraps it. If
Verso takes it up, it moves to its own repository unchanged.

### What is in it, and what is not

| In the crate | Per app |
|---|---|
| Folding and matching (initials, word starts, subsequence, aliases, the letter table), with highlight ranges | The sources: Vox's conversations, people, settings, messages; Verso's albums, people, places, dates |
| The entry model: id, kind, title, aliases, keywords, detail, shortcut, destructive | The titles and aliases, translated by the app before they reach the crate (it holds no catalog) |
| The command registry: commands with their "applies when" as a predicate over the app's context | The context itself (a conversation open, a moderator, in a call) and what a command does |
| Ranking: tiers, frecency, learned picks, stable order, appending late results | The native UI and its keys |
| What shows before anything is typed | Which places count as "opened" |
| The frecency store and its file format, behind a trait for where it is kept | Where the file goes (the app's data folder) |
| Tests and a fixed corpus of names (Danish, German, initials) | Bridge types for Swift |

### API sketch

Not code to copy, the shape of it:

```rust
pub struct EntryId(pub String);                 // "conv:<token>", "cmd:delete-conversation", "set:start-at-login"
pub enum Kind { Place, Command, Setting, Custom(u8) } // the app names Custom kinds (Vox: Person, Message)

pub struct Entry {
    pub id: EntryId,
    pub kind: Kind,
    pub title: String,          // translated
    pub aliases: Vec<String>,   // translated, at most three, three letters or more
    pub keywords: Vec<String>,  // matched like aliases, for settings
    pub detail: Option<String>, // second line: "General", a user id, "Anna Berg is in it"
    pub other_title: Option<String>, // the untranslated title, matched as the title, never shown
    pub extra_terms: Vec<String>, // matched, never shown as the title: members' names
    pub shortcut: Option<Shortcut>,
    pub destructive: bool,
    pub rank_offset: i8,        // archived: -1 tier
}

pub struct Shortcut { pub key: Key, pub modifiers: Modifiers } // the app formats it per platform

pub trait Source {
    fn entries(&self, query: &Query) -> Vec<Entry>;  // local, synchronous, cheap
}

pub struct Command<C> {
    pub entry: Entry,
    pub applies: fn(&C) -> bool,  // the app's context type C
}
pub struct Registry<C> { /* commands by id */ }
impl<C> Registry<C> { pub fn applicable(&self, context: &C) -> Vec<&Entry>; pub fn get(&self, id: &EntryId) -> Option<&Command<C>>; }

pub struct Query { pub text: String, pub commands_only: bool }  // ">" parsed by `Query::parse`

pub struct Hit { pub entry: Entry, pub tier: Tier, pub score: u32, pub highlights: Vec<Range<usize>> } // char ranges in the title

pub struct Ranker<'s, S: Store> { store: &'s S, now: SystemTime }
impl<S: Store> Ranker<'_, S> {
    pub fn rank(&self, query: &Query, entries: Vec<Entry>) -> Vec<Hit>;
    pub fn initial(&self, places: Vec<Entry>, limit: usize) -> Vec<Hit>; // before typing
}

pub struct Results { hits: Vec<Hit>, generation: u64 }
impl Results { pub fn append(&mut self, late: Vec<Hit>); } // below, deduplicated by id, nothing above moves

pub trait Store {
    fn frecency(&self, id: &EntryId, now: SystemTime) -> f32;
    fn learned(&self, folded_query: &str) -> Option<EntryId>;
    fn picked(&mut self, id: &EntryId, folded_query: &str, now: SystemTime);
    fn forget(&mut self, id: &EntryId);
    fn forget_all(&mut self);
}
pub struct FileStore { /* JSON at a path the app gives */ }
pub struct MemoryStore { /* tests */ }

pub fn fold(text: &str) -> Folded;   // with the map back to the original's chars
```

### The frecency store

- **What it keeps:** per entry id, a decayed score and the last pick's time; per folded query (at most 64 characters),
  the ids picked for it with counts. Nothing else: no text typed that led nowhere, no message content.
- **Size:** at most 500 entries and 1,000 queries, the oldest dropped first; a few tens of kilobytes.
- **Decay:** the score halves every 14 days, computed when read, so no timer runs.
- **Persistence:** one JSON file (`quickpick.json`) with a version number, written through a temporary file and a
  rename, at most once every few seconds after a pick and when the app quits. Read once at start. A file that cannot be
  read is set aside and the store starts empty: losing an order is harmless.
- **Where:** per device, in the app's data folder (Linux's `$XDG_DATA_HOME/vox-nubis`; the Mac's `Application
  Support/data` in the container), beside the accounts' files, not in one of them. Sign Out keeps it and drops the
  entries of the account that left; the Forget button empties it.
- **Flatpak:** the account's data folder is inside the sandbox already; nothing new.
- **Battery:** no timer, no polling, a write only after a pick.

### Across the bridge to Swift

`quickpick` itself knows nothing of uniffi. `vox-bridge` adds a `Palette` object over `vox-core`'s palette (which holds
Vox's sources, registry and store):

- `query(text) -> PaletteResults`: records of `PaletteRow { id, kind, title, detail, why, shortcut: Option<KeyCombo>,
  destructive, highlights }`, the highlights as UTF-16 ranges for `AttributedString` (Linux converts the same char
  ranges to Pango's byte offsets), and a generation number.
- `server_people(text, cancel) async -> Vec<PaletteRow>` and `search_messages(text, filter, cursor, cancel) async ->
  MessagePage`, each with the bridge's `Cancel`; Swift appends what comes back with the generation it was asked for.
- `picked(id, text)`, `forget(id)`, `forget_all()`.
- `actions(id) -> Vec<PaletteAction>` and `run(id, action)` where the core can do it (favourite, archive, mark read);
  the rest are Swift's (opening a window, a call).
- `set_context(PaletteContext)`: the open conversation, whether a call is on, the window kind, so "applies when" is
  decided in the core for both apps.
- The command table (ids, titles, aliases, keys per platform) is read by Swift once to label its menu items and checked
  against them (section 6).

### Matching crates: licences and the choice

| Crate | Licence | Notes |
|---|---|---|
| `nucleo`, `nucleo-matcher` | MPL-2.0 | Fast (Helix's), built for hundreds of thousands of items with threads. MPL is copyleft per file: usable in an MIT app unchanged, but any change to its files is MPL. A decision, and more than a palette needs |
| `fuzzy-matcher` | MIT | skim's and clangd's algorithms. Last release 2020 |
| `frizbee` | MIT | Active (2026), SIMD Smith-Waterman, typo tolerant by design: the opposite of predictable for a palette |
| `skim` | MIT | A whole fuzzy finder; the matcher is `fuzzy-matcher`'s |
| `sublime_fuzzy` | its own licence ("non-standard" on crates.io) | Out until read; not worth it |
| `simsearch`, `fuse-rust`, `strsim` | MIT | Similarity scores, not word starts and initials |
| `unicode-normalization` | MIT or Apache-2.0, with Unicode-3.0 data | For folding |
| `deunicode` (BSD-3-Clause), `any_ascii` (ISC) | permissive | Transliteration; broader than needed |

No GPL anywhere in the list.

**Recommendation: write our own matcher, about 300 lines, with `unicode-normalization` for folding and our own small
letter table.** The lists are small (hundreds to a few thousand entries); the behaviour wanted is specific (tiers,
initials, aliases as word starts only, words in any order, Danish letters both ways, archived one tier down); and it
has to be explainable row by row and fixed by tests, which a general fuzzy score is not. A single-threaded pass over
a few thousand entries is well under a millisecond, so nucleo's speed buys nothing and its threads cost battery. If our
own proves weak on long titles, `fuzzy-matcher`'s skim scorer (MIT) is the fallback for the subsequence tier only,
copied with its notice into `THIRD-PARTY-NOTICES.md` rather than depended on, since it is unmaintained.

## 6. Per platform

### Linux (GTK 4 and libadwaita)

- **The window:** an `AdwDialog` of a fixed size (about 560 by 480), so it does not jump as the list changes. Its
  content: an `AdwToolbarView` whose top bar holds a `GtkSearchEntry` in a flat header without title buttons, and a
  `GtkListView` with a `GtkSingleSelection` over a `gio::ListStore` below. It is built once and kept, so it opens at
  once. On a narrow window libadwaita shows it as a bottom sheet, which suits a phone-sized window. Escape closes it;
  focus goes back where it was.
- **Why `GtkListView`:** rows are recycled, and appending server results is a splice at the end of the store that
  leaves the rows above untouched. The focus stays in the entry; Up, Down, Page Up, Page Down, Home and End on the
  entry move the selection and `scroll_to` it.
- **A row:** a 24 pixel picture or symbolic icon for its kind; the title with the matched letters in bold (Pango
  markup); the detail or "why" line dim below when there is one; the kind as a dim label ("Conversation", "Command",
  "Setting"); and the shortcut in a `GtkShortcutLabel` at the end, the way GNOME's own shortcuts dialog draws keys.
  Unread counts and the archive mark as the sidebar draws them.
- **Message mode** is the same dialog: the chip at the entry's start is a small `GtkLabel` pill, results are taller
  rows.
- **Not used:** `GtkPopover` (tied to one widget, and a sidebar widget is hidden in a collapsed window or a
  conversation's own view), `GtkEntryCompletion` (deprecated), a second window.
- **Orca:** the entry has an accessible label ("Go to a conversation, person, command or setting"). The selected row
  is set as the entry's active descendant (`GTK_ACCESSIBLE_RELATION_ACTIVE_DESCENDANT`), and as a fallback announced
  with `gtk::Accessible::announce` (GTK 4.14 and later; CI builds with GTK 4.18): "Design review, conversation, 3
  unread". Results arriving are announced once, at low priority ("12 more results"). **Unverified** whether Orca
  follows the active descendant from a GTK 4 entry; to be heard on the GNOME VM in the step that builds it.
  A conversation chosen selects its sidebar row without telling screen readers of the list's selection (it is told
  only on the row with the focus), so Orca says the conversation's header and the composer, not the list.

### Mac (macOS 27)

What Apple's pages say, as read on 2026-12-23 (the HIG pages' change logs run to June 2026, none of them for macOS 27
in particular):

- **The menu bar is the list of commands:** "Even when commands are available elsewhere in your app, it's important to
  list them in the menu bar … Excluding commands from the menu bar (even infrequently used or advanced commands) risks
  making them difficult for everyone to find" (Apple's dashes as parentheses) ([the menu bar](https://developer.apple.com/design/human-interface-guidelines/the-menu-bar)).
  So every palette command is a menu item first, with the same name and key. The menus dim what does not apply; the
  palette hides it, as VS Code does beside its menus. The Help menu's system search already finds menu items by name;
  the palette adds places, people, settings, learning and the context.
- **Defined once:** the core's command table holds each command's id, title, aliases and Mac key. The Swift menu items
  are written by hand where the menus need their order, dividers and submenus, each naming its command id and taking
  its title and key from the table; `mac/check.py` fails when a palette command has no menu item or a different key.
  Linux does the same with its `GAction` names and `set_accels_for_action`, and `shortcuts.rs` lists the keys from the
  same table.
- **The sidebar's search field stays.** The HIG: "Include search at the top of the sidebar when filtering content or
  navigation there" ([search fields](https://developer.apple.com/design/human-interface-guidelines/search-fields)),
  and "Aim to make your app's content searchable through a single location"
  ([searching](https://developer.apple.com/design/human-interface-guidelines/searching)). The field is the visible
  way in and filters the list; its Messages section is message mode's source. Both use the one engine, so the field
  and the palette give the same conversations for the same text. ⌥⌘F focuses it ("jump to the search field" in the
  HIG's key table).
- **The window:** a card over the top centre of the key window, about 600 points wide, in the system's glass
  (`glassEffect(.regular, in: .rect(cornerRadius:))`, macOS 26 and later), with a plain `TextField` at its top and a
  list of rows below, replacing Go to Conversation's sheet. The HIG's materials page puts Liquid Glass on "controls and
  navigation" and the regular variant on components with much text, which a palette is. Not an `NSPanel`: the HIG's
  panels page says to "avoid including controls that require typing text" in one. Not a sheet: a sheet is a task bound
  to its window that slides in and blocks it, heavier than a quick jump. An overlay in the window works the same in a
  conversation window, a call window and full screen. **Unverified:** how a glass card over the timeline's own glass
  (the pin bar, the jump button) looks on macOS 27; the HIG does not address glass on glass.
- **Rows:** a picture or SF Symbol, the title with the matched letters in bold (`AttributedString`), the dim kind,
  and the key as menus draw it (⌘K, ⇧⌘M), in the secondary colour. macOS 27 hides menu item symbols by default (release
  notes); the palette keeps its icons, as they say the row's kind.
- **No new macOS 27 API for this** was found: no palette or command scene in SwiftUI or AppKit, nothing new for
  `searchable`.
- **VoiceOver:** the card is modal for VoiceOver (`.accessibilityAddTraits(.isModal)`) while it shows. Each row is one
  element ("Design review, conversation, 3 unread, Command K" for a command's key in words), the selected row has the
  selected trait, and changes are told with `AccessibilityNotification.Announcement` at low priority. Actions on a row
  are also its VoiceOver custom actions. The HIG's VoiceOver page asks for grouping rows into one item and announcing
  changes, and says nothing about focus. Heard on the test VM (VoiceOver's caption panel): the field by its name as
  the card opens, the selected row as the arrows move it ("Search messages for "des", Shift Command K"), and the list
  with nothing matched.

**Built on the Mac** (steps 10 to 12; ARCHITECTURE.md, "Go To on the Mac"; `docs/mac-design.md`, "The sidebar"):
the bridge's `Palette`, the card in each window (⌘K, ⇧⌘K, ⌥⌘F where no sidebar shows), the commands from the table
with `check.py` holding the menus to it, the sidebar's field on the engine, writing to someone with no one-to-one,
⌃1 to ⌃3 and ⌘L, typing in the timeline going to the composer and Escape back to it. The card is 600 points at its
widest, over the timeline's bubbles in both appearances on macOS 27; over the pin bar and the jump button's glass not
looked at yet. Settings rows wait for the Mac's Settings (M3, step 9), Go to Details (⌃4) for the details (step 8);
the call's commands and a row's Call, Video Call and Details for their steps (they open the conversation meanwhile).

### Both

- The same rows, kinds, order and words; only the drawing and the keys' glyphs differ.
- The palette opens in the window it was asked from; a place picked in a conversation or call window opens in the main
  window, as the Mac's Go to Conversation did.

## 7. Keyboard areas

### The areas and how to move between them

| | Linux | Mac |
|---|---|---|
| Straight to sidebar, timeline, composer, details | Alt+1, Alt+2, Alt+3, Alt+4 (primary; F6 is a laptop's media key behind Fn), also Go To's Go to Sidebar, Go to Messages, Go to Message Field and Go to Details | ⌃1, ⌃2, ⌃3, ⌃4 (⌘1 to ⌘9 are the favourites), in View and as Go To's commands; ⌃4 comes with the details |
| Cycle sidebar, timeline, composer, details | F6, Shift+F6 (secondary, GNOME's convention) | Tab, Shift+Tab with Full Keyboard Access (as `docs/mac-design.md` has it); the system's own keys (Control-F6, F6 "first or next panel" in the HIG) left to the system |
| The composer | Ctrl+L | ⌘L |
| Back to the composer from the timeline | Escape | Escape |
| The sidebar's search | Ctrl+K opens the palette | ⌥⌘F (message mode where no sidebar shows) |
| Details | F9 | ⌥⌘I |

- **Linux, Alt+1 to Alt+4** (the maintainer, 2026-12-23): the primary keys, as a laptop's F6 needs Fn. Each goes to
  its area's place as F6 does, bringing its page forward in a narrow window as Ctrl+L does, and Alt+4 opens the
  details first when they are closed. Alt with a digit is free in the window: GTK's mnemonics are Alt with a letter,
  and nothing in the window has tabs (`AdwTabView` binds Alt+1 to Alt+9). They are Go To's commands too, so "side"
  typed in Go To shows Alt+1.
- **Linux, F6:** the window has no `GtkPaned` (its tree is an `AdwNavigationSplitView` for the sidebar and an
  `AdwOverlaySplitView` for the details, and nothing in `linux/vox-nubis/src/` uses `GtkPaned`, which is what binds F6
  in GTK), so F6 is free and the window adds it as a shortcut on itself: sidebar, timeline, composer, details if shown, round;
  Shift+F6 backwards. Collapsed to one page, only what shows is in the cycle. libadwaita binds no F6 of its own (its
  1.8 and 1.9 sources read; F6 went round on GNOME 50's libadwaita 1.9.4).
- **Mac, F6:** not taken. It is Do Not Disturb on Apple's keyboards and needs fn, and the HIG lists F6 and Control-F6
  as the system's "move to the next panel" keys. The window's areas are focus sections (SwiftUI's `focusSection()`),
  so Tab and the system's keys move between them in the right order.

### Typing in the timeline

- **Letters, digits and punctuation typed while the timeline has the focus go to the composer,** which takes the focus
  with them, as in Slack and Telegram. Only keys without ⌘ or Ctrl (Shift and Option for the character are fine), and
  only where the composer can write; a read-only conversation does nothing.
- **Kept for the timeline:** the arrows (message to message), Page Up and Page Down, Home and End, Enter (the
  message's menu), Space (the focused message's default, or scrolling), Tab (its links and buttons), Escape (to the
  composer), Shift+F10 and the Menu key (Linux's menu). Not single letters.
- **Message actions use modifiers,** never bare letters: Mac ⌘R reply, ⌘T reaction, ⇧⌘F forward, ⌘⌫ delete, as
  `docs/mac-design.md` has them; on Linux they are in the message's menu (Enter, Shift+F10), and any keys Linux adds
  for them take Ctrl, never Ctrl+Shift+F, which stays message mode's quiet key. This settles the pull between typing
  and single keys: typing wins.
- Screen readers: VoiceOver's and Orca's own single-key navigation take keys before the app does, so they are not
  affected.

### → and Tab in the palette's entry

- **→** moves the caret while there is text after it, and opens the selected row's actions only with the caret at the
  end and nothing selected, so editing is never interrupted.
- **Tab** is caught on the entry and opens the actions; it does not move the focus out of the palette, which has
  nowhere else to go. Shift+Tab or ← goes back. With no row selected, Tab does nothing.

### Raise Hand's new key on the Mac

**⇧⌘Y** (decided). It keeps the Call menu's ⇧⌘ family (Teams'), and Y is Zoom's raise hand letter (⌥Y there, which
would type ¥ in the call window's composer). Checked against `docs/mac-design.md`'s tables: ⇧⌘Y is not taken; and
against the HIG's key table: not a standard key. ⌘Y is Quick Look, so this adds Shift to an unrelated command, which
the HIG advises against; every key in the Call menu's family does the same (⇧⌘M, ⇧⌘O, ⇧⌘H), so the family is the rule
here. **Unverified:** macOS's Stickies service offers ⇧⌘Y ("Make Sticky") in Services; an app's own menu key should
win over a service's, to be checked on the VM when the Call menu comes (M3, step 12): `docs/mac-design.md` has the
key in the Call menu's row and its tables. Fallback: ⌃⌘H (Google Meet's), which adds Control, which the HIG
discourages. Linux keeps R in the call window.

## 8. The system's search

Built on Linux for GNOME Shell and KRunner (DESIGN.md, "The desktop's search"); Spotlight is not built (ROADMAP.md).

- **What goes there:** conversations and people (places) only. Not commands (the app's own window is the place for
  them), not settings, not messages (server load, and message text in a system index is a privacy question of its
  own). A row's second line is the list's preview of the last message, as the conversation list shows it, and none
  for a conversation marked sensitive.
- **The same sources:** `vox-core`'s places and the crate's matching and ranking (frecency and learned picks
  included, on the device) answer it (`vox_core::palette::system`), so the system's results match Go To's. The
  subsequence tier is left out: the system's search shows every app's results for every word typed, where letters
  scattered over a name would only be noise. A pick from the system's search is learned for its words as a pick in
  Go To is.
- **GNOME Shell:** a search provider (`org.gnome.Shell.SearchProvider2`: `GetInitialResultSet`,
  `GetSubsearchResultSet`, `GetResultMetas`, `ActivateResult`, `LaunchSearch`) at `/dev/hviid/VoxNubis/SearchProvider`
  on the app's D-Bus name, put there before the name is taken, with its `.ini` in
  `share/gnome-shell/search-providers` and a D-Bus service file that starts the app for a search
  (`vox-nubis --search-provider`, the window hidden). The Shell shows five results per app (GNOME 50's
  `MAX_LIST_SEARCH_RESULTS_ROWS`) and the provider answers no more; a subsearch is searched over every place again,
  as the rows before were cut. `LaunchSearch` opens Go To with the terms. A Flatpak exports both files, so it works
  sandboxed. It answers only while signed in, from what is in memory, never by asking the server; a search asked as
  the app starts waits for the first list, ten seconds at most. GNOME reads providers from the system's data folders
  only (`/usr/share`, `/usr/local/share`, Flatpak's exports), never from `~/.local/share`, so the Homebrew casks,
  which install into the user's folders, cannot add it.
- **KRunner:** a D-Bus runner (`org.kde.krunner1`: `Match`, `Actions`, `Run`, `Teardown`) at
  `/dev/hviid/VoxNubis/KRunner`, declared by `dev.hviid.VoxNubis.desktop` in `krunner/dbusplugins`, the same answers
  and the same service file to start the app: each match the app's icon, the conversation's name, the preview as its
  subtext, KRunner's category highest for the whole name and high otherwise, and a relevance falling with the order.
  No actions beside opening. KRunner reads the user's data folder too, so a cask could install it; the tarball and
  the Flatpak carry it. Not yet seen in Plasma (its lab VM can check it).
- **Spotlight:** conversations and people as `IndexedEntity` App Entities (macOS 15 and later), indexed with
  `CSSearchableItem(appEntity:)`, opened through `NSUserActivity`; App Intents for a few verbs ("Call Anna", "Set Do
  Not Disturb") as App Shortcuts. Off until the step that adds them; what is indexed stays on the device.
- **What this asks of the design:** sources do not depend on the window; ids are stable strings
  (`conv:<account>:<token>`); the store can be read by a part that is not the window.

## 9. Build order

Each step is testable on its own and leaves both apps working.

1. **`quickpick`'s folding and matching,** with the corpus test (Danish and German names, initials, words in any
   order, aliases as word starts, highlights mapped back). `cargo test`.
2. **Ranking and the store:** tiers, frecency with its decay, learned picks, stable order, appending, the file store
   with its atomic write and its limits; destructive entries out of the empty list. `cargo test` with a fixed clock.
3. **Vox's sources in `vox-core`:** conversations (with why matched, archived a tier down, two names), people (one row
   per person), and `sidebar::quick_switch`, `sidebar::matches` and `forward::targets` moved onto the engine, their
   tests kept. The pickers on Linux (New Conversation, Add People, Forward) use it. The Mac's Go to Conversation and
   sidebar field use it through the bridge.
4. **The command registry in `vox-core`:** ids, translated titles, aliases, keys per platform, "applies when" over a
   context, destructive. A test holds the alias rules (three at most, three letters or more, no collisions). Linux's
   `shortcuts.rs` and `main.rs`'s accelerators read the table. `po/i18n.py extract` and `check`.
5. **Keyboard areas on Linux:** F6 and Shift+F6, Ctrl+L, Escape to the composer, typing in the timeline going to the
   composer. Checked on the GNOME VM, with screenshots after each key.
6. **The palette on Linux:** Ctrl+K, places, people and commands, the empty state, `>`; the sidebar's search bar
   replaced by it (the search button and type to search open it). The shortcuts dialog updated. GNOME VM, Orca heard.
7. **Settings rows on Linux:** the settings source, opening the page with the row highlighted.
8. **Message mode on Linux:** Ctrl+Shift+K and the last row, local then the server, Ctrl+Shift+F quietly; `search.rs`'s
   dialog replaced. Against the lab's Nextcloud.
9. **Actions, confirmation and Forget on Linux:** → and Tab, the action lists, Conversations with Anna, the filters in
   message mode, destructive commands through their dialogs, the Forget button in Privacy.
10. **The bridge:** `Palette` in `vox-bridge`, its records and cancellable calls, tested on Linux with the rest of the
    workspace.
11. **The palette on the Mac:** ⌘K replaces Go to Conversation's sheet with the glass card; commands from the table
    with `mac/check.py` holding the menu bar to it; settings rows once Settings exists (M3, step 9). The macOS test VM,
    VoiceOver heard.
12. **Message mode and keyboard areas on the Mac:** ⌘⇧K, ⌥⌘F's two meanings, the sidebar field on the engine, focus
    sections, ⌘L, typing to the composer; Raise Hand's key moved in `docs/mac-design.md` and taken when calls come
    (M3, step 12).
13. **The system's search** (section 8): GNOME Shell's provider and KRunner's runner are built on Linux; Spotlight later.

Each step's doc changes go with it: SPEC.md for behaviour, DESIGN.md's "Search" and "Keyboard shortcuts",
`docs/mac-design.md`'s sidebar, menu bar and key tables, and ARCHITECTURE.md for the crate.
