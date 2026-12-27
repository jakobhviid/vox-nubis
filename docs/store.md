# The 3.0.0 store: the design

The design of 3.0.0's first part: one state for each account in the core, which both apps draw from, with every
change the person makes as a typed intent, targeted refresh, one persistence layer and the bridge as a feed of
changes; and what the second part, more than one account, needs from it. Written on 2026-12-25 from the code on
`develop` (c528c89), Talk's server code (nextcloud/spreed `main`, 26.0.0-dev, read for behaviour only) and the lab's
Nextcloud 35.0.4. Stage 0 is built (ARCHITECTURE.md, "The store"), with the refinements its section in 11 names;
the rest is built too (section 11), and ROADMAP.md, "Left open by 3.0.0", says what it left.

The scope, the requirements and the order are ROADMAP.md's, agreed with the maintainer on 2026-12-25, and are taken
as given. Where this document thinks one of them is wrong it says so in section 12 and the report to the
coordinator, not by changing ROADMAP.md.

How to read it: sections 1 to 10 are the design; section 11 cuts it into stages, each of which can be picked up and
built on its own once the stages before it are in; section 12 lists the decisions, all made. A claim marked
**(lab)** was checked on the lab's Nextcloud 35.0.4 with users of this round's own; **(Talk)** was read in Talk's
server code; **(analysis)** comes from the calls and notifications analysis of 2026-12-25, which checked it on the
lab; anything else is read in Vox Nubis's own code, with its file and line.

**The store and principle 5.** PRINCIPLES.md, 5, says the app is "a view with a cache, not a second store". The
store keeps that: it is the one place the app's view of the server lives, a cache of what the server said plus the
changes the person made that the server has not answered yet, plus the few facts Talk cannot hold. It never decides
anything the server would (it does not predict Talk's own rules, such as unarchiving on a new message: it fetches
them), and a server answer fetched after a change finished always wins over that change.

## Contents

1. Today's state
2. The model
3. Intents and the pending layer
4. Refresh
5. Writes only from the person's actions
6. Persistence
7. The bridge as a feed of changes
8. Calls and notifications in the store
9. More than one account
10. What MCP needs from it
11. Stages
12. Open decisions for the maintainer

**The design in short.**
- `vox_core::store` holds an `AccountStore` per account inside one `AppStore`: conversations (the server's fields
  with pending fields over them), messages in runs, read state, threads, notifications, rings and missed calls, the
  account's settings and status, and the facts only this device has (thread replies seen, drafts, reading places,
  the outbox). Pure, like today's `account_list` and `timeline`; the account's driver runs it.
- Every change is an `Intent` with an `Origin`. Applied at once to the fields it touches as `Pending`, queued in the
  intents' queue (the outbox, generalised), sent, and ended by the server: a value fetched by a request that left
  after the intent finished replaces it. This is `AccountList::hold_change` made per field and for every kind of
  state, with one request clock per account.
- Events mark conversations stale; a planner fetches `GET /room/{token}` for a few, an incremental list for many.
  The 30 s list poll and the 5 min full list stay, as Talk gives no other way to hear a group message without a
  mention or a conversation deleted elsewhere.
- Only intents write to the server; snapshot handlers are pure functions with no way to write, and a replay test
  proves that observing never writes.
- One persistence layer: SQLite per account (a file that must survive, a file that may go), in a crate of its own
  so the portable core stays pure Rust. It gives the cached list for an offline start, offline search, and the
  intents' queue.
- The bridge becomes a feed: the core wakes Swift once, Swift takes the changes since its last take as diffs of the
  rows it draws. Linux takes the same diffs.
- Rings come from the server's `call` notification where the notifications app runs (the analysis's Fix 3), from the
  list elsewhere; rings, missed calls and notifications are store entities; one call manager sits above the
  accounts.

## 1. Today's state

### 1.1 Where state is held

**The core (`shared/vox-core`).**

| Holder | Where | What it holds | Fed by | On disk |
|---|---|---|---|---|
| `ConversationList` | `conversations.rs:19-24` | The server's conversations by token, the incremental list's cursor (`modified_before`), Talk's hash, when the last full list came | `apply` (`:394`) from each list | No |
| `AccountList` | `account_list.rs:61-78` | The list above, plus `changed_here` and `gone_here` (whole conversations held against older lists), `read_marks` (the open conversation's marks the server has not taken), `thread_floors` (the open conversation's unseen thread replies), `followed` (the timeline's newest message for the row), `open`, the list request's single flight | The driver; the apps through the driver (`hold_change`, `read`, `threads_unread`, `timeline_newest`) | No |
| `AccountDriver` state | `driver.rs:185-217` | The session, the `AccountList`, the `Inbox`, the `Ringer`, this client's call (`CallControls`) and its unconfirmed leaves, the connection's banner, the heartbeat, `in_use`, `beside`, the network, the own status, the scheduled messages written here (`ScheduledHere`) | Requests it makes; the platform's calls | No |
| `Inbox` | `notifications.rs:33-42` | The notifications listed, their ETag, whether the first list came, what has alerted (by target), the newest id | `fetch_notifications` (`driver.rs:1044`) | No |
| `Ringer` | `ringing.rs:71-79` | Each conversation's known call start, the calls ringing, those that rang out and go on | Each list (`ringing.rs:82`), the server's `notification-state`, the platform's stop | No |
| `ScheduledHere` | `send_later.rs`, in the driver | Messages this app scheduled, to unarchive their conversation once Talk posts them | `talk_api::Writing` | No (ROADMAP.md, "Chat": lost at a restart) |
| `ConversationDriver` and `Timeline` | `conversation.rs:52` (commands), `:194` (shared), `timeline.rs` | The open conversation's messages in runs with gaps, its outbox, link previews, typing, the chat wait, the signaling session, the draft and "New Messages" line shared by its views (`views`) | History, the chat's long poll, the person's commands, signaling | Runs: `cache/<account>/timeline/<token>.json`; outbox: `data/<account>/outbox/<token>.json` (`files.rs:172-237`) |
| `ReadingPlaces` | `reading_place.rs:71` | Where each conversation was left | The views | `cache/<account>/place/<token>.json` (`files.rs:196-211`) |
| Drafts | `drafts.rs`, `files.rs:239-` | What is typed and not sent | The composers | `data/<account>/drafts/<token>.json` |
| Call layouts | `files.rs:213-220` | Each conversation's last call layout | The call windows | `data/<account>/call-layout/<token>.json` |
| `Settings` | `settings.rs:26-130` | The app's settings, the Linux window's size and open conversation, Linux's manual order per account | Preferences and Settings | `config/settings.json` |
| Account | `files.rs:127-135` | The one account signed in, its trusted certificates | Sign-in | `config/account.json` |
| Go To's learning | `quickpick/src/store.rs` | Frecency per entry and per typed text | The palettes | Its own JSON file |

**The bridge (`shared/vox-bridge`, 326 exported functions in 24 files).** `Account` (`account.rs:553-580`) keeps the
driver, the files, the reading places, the settings keeper, the open conversations' drivers, the Focus, this
client's call (`CallsShared`) and the certificates seen. `Conversation` (`timeline.rs`) keeps the rows Swift shows,
each with an identity, and turns each `Snapshot` into removals, insertions and changes for the table; it also works
out the open conversation's unseen thread replies from the laid-out rows and pushes them into the list
(`timeline.rs:556-560`). The list is read whole after each `AccountEvent::ListUpdated` (`conversations.rs:354`).

**The Mac (`mac/VoxNubis`).**

| Model | Where | Derived state it holds |
|---|---|---|
| `ConversationList` | `App/ConversationList.swift:14-110, 166-210` | The sections as last read, the selection and open token, Show Unread keeping the selected row (`keepingSelected`), the order held under the pointer, message hits, the order and manual order in `UserDefaults` (`conversationOrder`, `manualOrder.<account>`, `sidebar.show`, `conversation.open`) |
| `TimelineModel` | `App/TimelineModel.swift:13-97, 226-250` | Rows, `unreadBelow`, `unreadThreads`, the pill's words, link cards, progress, folds, the conversation's `Here`, the bridge's `Conversation` |
| `ThreadCounts` | `App/TimelineModel.swift:647-654`, read in `Views/MainWindow.swift:233` | A singleton of each open timeline's unseen replies, for the toolbar's Threads count |
| `AccountModel` | `App/AccountModel.swift:22-62, 293-355` | Phase, details, connected, banner, own status, notices; routes `ListUpdated` to `ConversationList.reload` and the Dock badge |
| `Notifier`, `CallModel` | `App/Notifier.swift:119-150`, `App/CallModel.swift:152-160` | The ring's panel and notification, posted notifications, pictures; `CallModel.begin` withdraws a ring the core stopped without an event |
| `DetailsModel`, `SettingsModel` | `App/DetailsModel.swift`, `App/SettingsModel.swift` | The details' participants and settings as last fetched; the app's and the account's settings |

**Linux (`linux/vox-nubis`).**

| Holder | Where | Derived state it holds |
|---|---|---|
| `Window` | `window.rs:35-128` | Rows and favourite tiles by token, their positions and the order last shown, the open view, avatars, Show Archived, the reading places, the selection's sync, the pointer's hold, the suspended and reopened conversation |
| `ConversationView` | `conversation.rs:122-304` | Its own copy of the conversation and its `Here` (`:133-135`), the read marker (`read`, `:235`), unread counts (`unread`, `unread_before`), the unseen threads and their `Seen` (`:233-238`), the pins (`:248-256`), who reacted, participants and settings seen |
| Row actions | `window.rs:1679-1800`, `2710-2780` | Mark read, mark unread, favourite, archive written with the client directly, beside the driver's own versions (`driver.rs:923-1020`) that the Mac uses |

### 1.2 How changes arrive

| Route | Where | When | What it changes |
|---|---|---|---|
| The person's actions | `driver.rs:918-1020` (row actions), `window.rs:1679-1800` (Linux's own), `conversation.rs:52` (timeline commands), and about 55 kinds of server writes called straight from Linux's views and the bridge (details, polls, threads, breakout rooms, statuses, scheduled messages) | At once | The server; the list through `hold_change` where the caller remembers to |
| The list's poll | `updates.rs:38-42, 127-131`, `driver.rs:618-740` | Every 30 s, Client Push or not; every 5 min while offline | Conversations with activity or attendee changes since the cursor (Talk's `modifiedSince`), every one-to-one (`includeStatus=true`, `talk-api/src/conversations.rs:23`), every conversation with a call |
| The full list | `conversations.rs:12-16, 382-391` | Every 5 min; on coming back to the window after a minute; after leaving | Everything, including what went |
| Client Push | `updates.rs:149-156`, `talk-api/src/push.rs:104-113` | `notify_notification`: notifications and the list; `notify_activity`: the list | Nothing by itself: the events name no conversation |
| Notifications | `driver.rs:1044-1098`, `notifications.rs:69-100` | On push, every 15 min with push, every 30 s without | Posts and withdrawals; nothing in the list |
| The chat's long poll | `updates.rs:334-370`, `conversation.rs` | The open conversation, 10 s while shown, 30 s hidden | Its timeline; its row's newest message (`timeline_newest`); a system message that changes the conversation fetches it in each app (`conversations.rs:155`) |
| The ring's chat wait | `driver.rs:1176-1210` | While a call rings | The ring's end |
| Signaling | `conversation.rs:1340-1360`, `talk-api/src/hpb.rs` | The open conversation's session (internal or the HPB); the call's | Typing, who is in the room, the call; the HPB's room list events are parsed (`hpb.rs:62, 423`) and used nowhere |
| `notification-state` | `driver.rs:1147-1235` | While a call rings, every few seconds | The ring |

### 1.3 The stale-state bugs and their root causes

The ROADMAP's examples, all fixed in the 2.0.0 rounds but one, and what this round found in the code.

| Bug | State | Root cause | What the store changes |
|---|---|---|---|
| A thread's count lost on the Linux row after a newer message was read | Fixed | The row's count is the server's number patched by two in-memory overlays (`read_marks`, `thread_floors`, `account_list.rs:72-75`) that every write path must re-apply; one that does not drops the count | The count is derived from one place on every change (section 2.4); no overlay to forget |
| The Mac's Threads count missing for a conversation opened after the window drew | Fixed | The count lived in a Swift singleton (`ThreadCounts`) filled as a side effect of the timeline applying rows, not as state of the conversation | The count is a field of the conversation's row in the feed |
| The ring's panel left after joining from the conversation | Fixed in `CallModel.swift:159` | The ring lived in two places: the core's `Ringer` and the Mac's panel; `begin_call` stopped the first without an event, so the second never heard | The ring is a store entity; the panel draws its state, so a ring stopped by any path goes from the screen |
| A timeline snapshot unarchiving on the server (B1) | Fixed | A server write derived from watching state (the timeline's newest message was one's own) | Writes come only from intents; observing has no way to write (section 5) |
| An archived conversation a new message brings back stays archived until the list's next refresh | Fixed in stage 1 (`store::refresh::arrival_marks_stale`) | The timeline hears the message at once through the chat's long poll, but the archive flag lives in the list, which only the 30 s poll refreshes; a group message without a mention makes no notification, so no Client Push either. Talk unarchives in the same request that posts the message **(lab)**: `GET /room/{token}` right after says `isArchived: false` | A message from someone else in an archived conversation marks it stale, and the planner fetches it (section 4) |
| A thread's summary moving the read marker past unseen messages (S2) | Fixed | What is read was worked out from the rows on screen in two views, each with its rules | The read rules run once in the core on what the views report seen (section 2.4) |
| The hover bar on two rows | Fixed | Each row kept its own hover: two owners of one fact | Not the store's: pointer state stays in the apps. The lesson (one owner per fact) holds inside a view too |

**Found in this round (not reported before).**

- **F1. An optimistic change can flicker back.** `AccountDriver::set_favorite` (`driver.rs:923-938`) and Linux's
  `set_favorite` (`window.rs:1719-1739`) hold the new value before the request leaves and never hold it again after
  the answer. `hold_change` counts lists asked for up to then (`account_list.rs:150-155`), and a list asked for after
  the hold but answered before the server applied the favourite is taken as the server's word
  (`keep_changes_made_here`, `:256-267`): the star goes off until the next list. A race the code allows; not seen in
  use. The pending rule in section 3.3 (a fetch overrides only once it left after the intent *finished*) closes it.
- **F2. A held conversation wipes the overlays.** `hold_change` upserts the whole conversation without re-applying
  `read_marks` or `thread_floors` (`account_list.rs:150-155`), and `answered` re-applies the held conversations
  after the overlays (`:139-146`). So a setting changed on the open conversation (its notifications, a favourite),
  Mark Unread's answer or a conversation fetched again after a refusal (`bridge/timeline.rs:984-991`) drops the row's
  thread count, and can raise its unread count above what the timeline has left, until a list asked for later (read in
  the code, not reproduced). The store has no whole-conversation holds: pending is per field (section 3).
- **F3. The open conversation's unseen thread replies are worked out from laid-out rows, twice:** in the bridge
  (`timeline.rs:556-560`) and in Linux's view (`conversation.rs:2244`), each with its own `threads::Seen`, which is
  why the call's chat and the main window disagree (ROADMAP.md, "Threads").
- **F4. A read or a send on another device leaves notifications up for up to 15 minutes** with Client Push
  connected (the analysis: no event comes; `updates.rs:40`). Fix 4, a pure rule being built beside this design, moves
  into the store as it is (section 4.5).
- **F5. A refused change is undone by fetching the whole list** (`refresh_fully` after a failed favourite, read or
  unarchive, `driver.rs:877, 936, 967`): the person waits for the largest request there is to see one row
  put back.
- **F6. The open conversation is copied into each view** (Linux's `ConversationView::conversation` and `here`, the
  Mac's `TimelineModel.here`), and each app applies a conversation fetched again (`ConversationEvent::Changed`) on
  its own route (`window.rs:3256-3270`, `bridge/timeline.rs:984-987`).
- **F7. The manual order is kept in two places:** Linux's `settings.json` (`manual_order`, per account) and the Mac's
  `UserDefaults` (`manualOrder.<account>`). It is the account's, and belongs in the store.

### 1.4 Talk's limits that shape the design

- **No version per conversation, and no ETag on the list.** The list answers `X-Nextcloud-Talk-Hash` (the
  capabilities') and `X-Nextcloud-Talk-Modified-Before` (the next cursor), no ETag, and a 200 to `If-None-Match`
  **(lab)**. `lastActivity` is in seconds; the attendee's `lastAttendeeActivity` is not in the answer **(Talk,
  `RoomFormatter.php`)**. So nothing tells two snapshots of one conversation apart except when they were fetched:
  hence the request clock (section 3.3).
- **An incremental list carries attendee changes.** `modifiedSince` keeps rooms with a call, rooms with activity
  since, every one-to-one when statuses are asked, and rooms whose attendee changed since **(Talk,
  `RoomController.php:282-301`)**: favourite, read marker, notification level, archive, important, sensitive, tags,
  muted, hidden pin, permissions. Checked: an archive, a read marker and a favourite set on another device each came
  in the next incremental list **(lab)**.
- **A room change that posts no system message is missing from incremental lists.** A lobby timer set alone did not
  come in the next incremental list; a description and the lobby's state did (they post a message) **(lab)**. Such a
  change waits for the 5 min full list, or a targeted fetch.
- **Client Push names nothing.** `notify_notification` and `notify_activity` carry no body **(talk-api `push.rs`)**,
  and Talk sends no push messages of its own **(Talk: no `notify_push` use outside its setup check)**. A push event
  can only lead to the notifications' list, whose entries name their conversation, or to a list.
- **A group message without a mention notifies nobody** (no notification, so no push) **(analysis)**: only a list or
  the chat's poll shows it. So the 30 s poll stays.
- **One read marker per conversation, none per thread.** A thread's attendee has only its notification level
  **(Talk, `ResponseDefinitions.php:830-833`)**.
- **The HPB tells a user's sessions about the room list:** `roomlist` events (`invite`, `disinvite`, `update`) name
  the room **(the signaling protocol's docs; Talk, `BackendNotifier.php:161-330`)**. `update` follows room property
  changes, not attendee ones. Not checked on the lab's HPB.
- **The federated copy of a conversation carries the host's server and token** (`remoteServer`, `remoteToken`)
  **(Talk, `ResponseDefinitions.php:636-637`)**; `talk_api::conversations::Conversation` does not read them yet.
- **Talk 24 has conversation tags** (`conversation-tags`, `tagIds` on the conversation, tags with `favorites` and
  `other` as fixed ones) **(Talk)**: server state the sidebar's filters may use; the store models them as attendee
  fields.

## 2. The model

### 2.1 The shape

```text
AppStore                                  (one per app run)
├── accounts: AccountKey → AccountStore   (one per account signed in; one today)
├── identities, pairs                     (whose message is one's own; one conversation seen from two accounts)
├── app settings and app-wide intents     (status for all, settings for all)
├── CallManager                           (one call at a time across accounts; call waiting and Hold)
└── views and subscriptions               (the merged list, timelines, details: section 7)

AccountStore
├── account: details, capabilities, Talk's own settings, own status, connection, request clock
├── conversations: token → Conversation   (server fields + pending fields + local facts)
├── messages: token → runs                (Timeline, as today, for open ones; cached runs for the rest)
├── threads: (token, root) → ThreadInfo   (+ seen, local)
├── notifications: Inbox                  (server list, ETag, alerted)
├── rings and missed calls                (section 8)
├── intents: the queue                    (the outbox generalised: section 3.6)
└── local facts: drafts, reading places, call layouts, scheduled here, manual order
```

The store is pure, in the pattern the core already has (`account_list`, `timeline`, `ringing`): functions take the
state and an input (a server answer, an intent, an event) and return what changed. `AccountDriver` runs it: it does
the requests the store asks for, feeds the answers in, and tells the subscribers. `ConversationDriver` keeps running
an open conversation's chat (waiting, sending, uploads, signaling), with its output going into the store rather than
to the views straight (stage 4).

Proposed module layout:

```text
shared/vox-core/src/store/
  mod.rs        AppStore, AccountStore, apply_* functions
  keys.rs       AccountKey, ConversationKey, MessageKey, ThreadKey, RingKey
  clock.rs      Clock: the account's request clock
  pending.rs    Pending<T>, the override rule
  intents.rs    Intent, Action, Origin, IntentId, each action's fields and endpoint
  read.rs       read state: the marker, what was seen, unread counts, thread replies seen
  refresh.rs    stale marks and the fetch planner
  views.rs      the list's sections and order, the timeline's rows, details (from sidebar.rs, rows.rs)
  calls.rs      rings, missed calls and the CallManager (section 8)
  feed.rs       subscriptions, changes, effects
  disk.rs       the Disk trait the store persists through
shared/vox-disk/            a crate of its own: Disk on SQLite (section 6)
```

### 2.2 Keys

```rust
pub struct AccountKey(String);                                        // Account::key(): "user@host/path"
pub struct ConversationKey { pub account: AccountKey, pub token: String }
pub struct MessageKey { pub conversation: ConversationKey, pub id: i64 }
pub struct ThreadKey { pub conversation: ConversationKey, pub root: i64 }
pub struct RingKey { pub conversation: ConversationKey, pub call_start: i64 }   // one ring per call
```

Every new type takes a `ConversationKey`, never a bare token, from stage 0, with one account. A token is unique on a
server, not across servers.

### 2.3 Entities

| Entity | Key | Server truth | Local only | Derived (never stored as truth) | Kept |
|---|---|---|---|---|---|
| Account | `AccountKey` | Capabilities, Talk's user settings (read privacy, typing privacy, unarchive mode, sort order), own status and message, statuses offered | Label and colour (multi-account), trusted certificates | Banner, `Here` per conversation | Config (account list), data |
| Conversation | `ConversationKey` | Room fields: name, type, description, last activity, last message, call (`hasCall`, `callStartTime`, `callFlag`), lobby, read-only, permissions, listable, expiry, `remoteServer`/`remoteToken`. Attendee fields: read marker, unread count, unread mention (direct), favourite, archived, important, sensitive, notification level, call notifications, tags, hidden pin, muted until, participant type, `lastCommonReadMessage` | Pending fields; manual order place | The row: preview, unread shown, new thread replies, badge, section, `Here` | Cache (snapshot), data (manual order) |
| Messages | `MessageKey`, in runs per conversation | Messages, reactions, edits, deletions, the thread a message is in | Outgoing messages (the outbox) until confirmed | Rows (`rows::layout`), "New Messages" line | Cache (runs), data (outbox) |
| Read state | `ConversationKey` | The marker, the unread count, `lastCommonReadMessage` | What the views have seen and not sent; thread replies seen past the marker (`threads::Seen`); Mark Unread from Here's hold | Unread shown on the row, the jump button's count, new replies per thread | Data (thread seen) |
| Threads | `ThreadKey` | `ThreadInfo`: title, last message, replies, last activity; the thread's notification level | Seen up to (above) | "2 new replies", the pill, the Threads count | Cache (infos) |
| Archive | Conversation field | `isArchived` | Pending | Section | With the conversation |
| Settings | App / account / conversation | Talk's user settings; per conversation: attendee fields above; per thread: its level | The app's settings (`settings.json`) | The value shown where app and accounts differ | Config, server |
| Calls | `ConversationKey` | The call's flags from the list; peers and their sessions from the call API and signaling | This client's call (`CallControls`), leaves not confirmed | "In this call on another device" (the analysis's Fix 6) | No |
| Rings | `RingKey` | The `call` notification (where the notifications app runs), `notification-state`, the call's end | Declined here, rang out here | Ring or not (the gate) | No |
| Missed calls | `RingKey` | The call ended without this account | Shown, dismissed | The announcement | No (the system keeps posted ones) |
| Notifications | `(AccountKey, id)` | The list and its ETag | Alerted (by target), the first list seen | What to post and withdraw | No |
| Intents | `IntentId` | The answer | The queue and each one's state | Pending fields | Data (messages and those that must survive) |
| Drafts, reading places, call layouts, scheduled here | `ConversationKey` | Scheduled messages themselves are the server's | All of them | | Data, cache (places) |

### 2.4 Server truth, local facts, derived values

**A conversation as shown** is worked out on every change, never patched in place:

```text
shown = server snapshot
      + pending fields (section 3), each until a later fetch says otherwise
      + newest message: the larger by id of the list's lastMessage and the timeline's newest
        (Talk keeps some out of the list's last message, an unpin's notice: today's `followed`)
      + unread: the read rules below
```

**The read rules** (today spread over `ReadMark::lowers`, `threads_unread`, `floor_threads` and the views):
- The server's count, unless a pending read marker knows better: the server has not taken it, has nothing newer than
  the timeline had when it was set, and counts more than the timeline has left (`ReadMark::lowers`,
  `account_list.rs:34-39`, unchanged).
- At least the thread replies not seen: replies held in the conversation's messages (open or cached), from others,
  in a thread whose summary has not been seen up to them (`threads::Seen`), at or before the server's marker. This is
  what Talk cannot hold, merged over its count; with the seen marks kept on disk it holds after the conversation is
  closed and after a restart, which ROADMAP.md's "Threads" asks for.
- One conversation has one `ReadMarker` (what is seen, its hold for Mark Unread from Here) and one `Seen` in the
  store, whatever the number of views: each view reports what it has on screen (`seen(newest, keys on screen)`), and
  the store merges. The call's chat and the main window then agree.

**Kept local because Talk cannot hold it:** thread replies seen past the one read marker; drafts; the outbox until
confirmed; reading places; call layouts; the manual order; messages scheduled here (to unarchive once posted, Vox
Nubis's own rule); what has alerted; a ring declined or rung out here; an account's label and colour; which of two
paired copies is shown.

**What stays in the apps:** the window's size and place, the sidebar's width, the selection and the keyboard's
focus, scroll positions (a reading place is the store's once saved), the pointer and hover, open menus and popovers,
toasts' timing, the platform's notifications and sounds.

### 2.5 Views over the store

A view is a query with parameters, whose result the feed diffs (section 7):
- **The list:** accounts (all, or one: the per-account filter and the Mac's Focus filters), what to show (all,
  unread, favourites, archived, a tag: the sidebar's filter), the order (Talk's or Vox Nubis's orders, manual), the
  search text, and the row to keep where it is (Show Unread keeps the selected row until the selection moves, today
  the Mac's `keepingSelected`). Rows are ordered as today (`sidebar::sections`, `ConversationList::sorted_by`); the
  order held under the pointer stays the apps' (it is about the pointer), with `sidebar::held_order` doing the work.
- **A timeline:** one conversation's rows (`rows::layout`), its typing line, pin, unread below, threads with new
  replies.
- **Threads, details, the account's summary** (banner, own status, the Dock's and the top bar's counts, the archive's
  badge), **calls** (rings, missed calls, this client's call, call waiting).

The merged list of several accounts is the list view over every `AccountStore`, with one row for a federated pair
(section 9).

## 3. Intents and the pending layer

### 3.1 The type

```rust
pub struct Intent {
    pub id: IntentId,           // unique in the app run; kept with the intent on disk
    pub origin: Origin,         // who asked (section 5)
    pub action: Action,         // what, on which ConversationKey or AccountKey
}

pub enum IntentState {
    AwaitingConfirmation,       // an agent's send, until the person confirms in the app (section 10)
    Waiting,                    // queued: offline, or behind another in its lane
    InFlight { sent: Clock },
    Done { finished: Clock },   // answered; its pending fields stay until a later fetch
    Failed { words: String, kind: FailureKind },
}
```

`AccountDriver::act(intent) -> IntentId` is the one way in, for both apps and the bridge (`Account.act`), with the
outcome in the feed (section 7). Where the caller needs the answer itself (a new conversation's token, a poll's id),
`act_and_wait` returns it too.

### 3.2 The intents

What each one shows at once, what ends it, and how it coalesces. "Pending" is the fields shown before the server
answers; "answer-first" means nothing changes on screen until the server answers (the intent still exists, for
ordering, failure and the log).

| Intent | Talk endpoint | Pending | Answer | Coalesces | Undo | Survives a restart |
|---|---|---|---|---|---|---|
| `SetFavorite` | `POST/DELETE room/{t}/favorite` | `is_favorite` | None (no conversation): stays pending until a later fetch | A newer one not yet sent replaces it | The opposite | No |
| `SetArchived` | `POST/DELETE room/{t}/archive` | `is_archived` | The conversation | As above | The opposite (Linux's toast) | No |
| `SetImportant`, `SetSensitive` | `room/{t}/important`, `sensitive` | The field | The conversation | As above | The opposite | No |
| `SetNotificationLevel`, `SetCallNotifications` | `room/{t}/notify`, `notify-calls` | The field | The conversation | As above | The level before | No |
| `SetTags` | Talk 24's tags | `tag_ids` | The conversation | As above | The tags before | No |
| `MarkRead { up_to }` (row, notification, timeline seen) | `POST chat/{t}/read` | The marker with the timeline's left count | The conversation (`federation-v1`) or none | To the largest; never behind the server's | `MoveReadMarker` to the marker before | No |
| `MarkUnread` (row) | `DELETE chat/{t}/read` | Unread shown as the server answers | The conversation, or a list without `federation-v1` | No | `MoveReadMarker` | No |
| `MarkUnreadFrom { message }`, `MoveReadMarker { to }` | `POST chat/{t}/read` | The marker, the hold | As above | A barrier: nothing coalesces across it | Each other | No |
| `HidePin`, `Pin`, `Unpin` | `pin` endpoints | Hidden pin; the message's pin | The message or none | No | The opposite | No |
| `Leave`, `DeleteConversation` | `DELETE room/{t}/participants/self`, `DELETE room/{t}` | Answer-first; then the conversation's absence is pending against older lists (today's `gone_here`) | None | No | None | No |
| `StartOneToOne`, `CreateConversation` | `POST room` | Answer-first; then its presence is pending against older lists (today's `changed_here`) | The conversation | No | None | No |
| Room settings: rename, description, lobby, read-only, listable, password, permissions, expiry, mention permissions, picture | `room/{t}/...` | Answer-first (a moderator's change, refused often; the details show a spinner) | The conversation | No | None | No |
| Participants: add, remove, promote, demote, ban | `room/{t}/participants...`, `ban` | Answer-first | The participant or none | No | None | No |
| `Send` (text, reply, thread reply, private reply), `SendFile`, `SendVoice` | `POST chat/{t}`, the attachment flow | The outgoing message in the timeline (today's outbox entry) | The message | No: order is kept (PRINCIPLES.md, 1) | Take Back before it leaves | **Yes** |
| `Edit`, `DeleteMessage`, `React`, `Unreact` | `chat/{t}/{id}`, `reaction/{t}/{id}` | The message as changed | The message | A reaction toggled twice before it leaves cancels out | The opposite | Today no; decision D5 |
| Polls: create, vote, close | `poll/{t}` | Answer-first | The poll | No | None | No |
| Scheduled messages: schedule, change, delete; reminders | `chat/{t}/schedule...`, `reminder` | Answer-first | The message | No | Delete | No |
| Threads: rename, level | `chat/{t}/threads/{id}` | The title; the level | The thread | A newer level replaces | The level before | No |
| `SetStatus`, `SetStatusMessage`, `ClearStatusMessage` | `user_status` | The own status | The status | Newer replaces | The status before | No |
| `SetTalkSetting` (read privacy, typing privacy, unarchive mode) | `settings/user` | The setting | None | Newer replaces | The value before | No |
| Calls: answer, decline, hold, resume, leave | `call/{t}` and signaling | The call manager's state (section 8.4) | The join's answer | No | None | No |

App-wide intents (multi-account, section 9) are one intent fanned out to one per account, each with its own state;
the person sees one outcome with the accounts it failed for.

### 3.3 Pending per field, and when the server wins

```rust
/// Ticks when a request leaves for this account's server: a list, a room, an intent.
pub struct Clock(u64);

pub struct Pending<T> { pub value: T, pub intent: IntentId, pub state: IntentState }

impl<T> Pending<T> {
    /// Whether a value of this field fetched by a request that left at `sent` replaces this pending one.
    pub fn yields_to(&self, sent: Clock) -> bool {
        matches!(self.state, IntentState::Done { finished } if sent > finished)
    }
}
```

**The rule.** Each fetch (a list, `GET /room/{token}`, the notifications) records the clock as it leaves. Each
intent records the clock as it leaves and again as its answer is applied (`finished`). A server value of a field
replaces that field's pending value only when the fetch left after the intent finished. A value fetched earlier, or
while the intent was waiting or on its way, is kept as the server's snapshot underneath and shown once the pending
field goes.

**The intent's own answer** is a snapshot taken at `finished`: where it carries the conversation, its fields
replace the pending ones it touched (the server has spoken for that moment), and the others pending stay.

**The read marker** yields by its own rule as well as the clock: once the server's marker is at or past it, or the
server has messages newer than the timeline had when it was set (today's `ReadMark::lowers`).

**Absence and presence** are fields too: a conversation left here is absent, pending against lists that left before
the leave finished; one made here is present the same way. This is today's `gone_here` and `changed_here`
(`account_list.rs:68-71`) without holding a whole conversation.

**Built as `Field<T>`** (stage 0): the server's value with the clock its fetch left at, and a `Pending` over it, with
`change`, `sent`, `answered` (with the answer's value where it carries the field), `failed` and `fetched`. A fetch
older than the server's value already held does not replace it either.

**Tested in every order** (`store::interleaving`): seeded schedules of the person's changes to two conversations
(the six settings and Mark as Read), a server that takes, refuses or loses them, another device changing the same
conversations, and lists and conversations fetched alone answering in any order, through the calls the account's
driver makes. After every step a pending field is gone exactly when its own answer carried it, it failed, or a
snapshot that left after it finished came in, and what shows is the pending value or the server's snapshot; once
every intent is answered and a list that left after the last is in, nothing is pending and every field is the
server's, as it still is once every answer on its way is in; a refusal, or an intent dropped after waiting for the
server, is told once, and nothing else is. A thousand seeds run with the tests; `VOX_INTERLEAVE_SEEDS` runs more,
`VOX_INTERLEAVE_SEED` replays one.

**Why per field.** Holding a whole conversation (today's `hold_change`) keeps an old unread count, last message and
call state along with the one field changed (F2), and needs every overlay re-applied after it. Per field, the server's
snapshot keeps moving under the pending field.

**Two intents on one field:** the newer is shown; a waiting older one is dropped unsent where the action coalesces
(the table); one already on its way goes, and its answer is taken for the fields no newer intent touches.

### 3.4 Failure and undo

- **A refusal or a failure** ends the intent as `Failed` with the core's words (`failure::say`, as today), drops its
  pending fields so the server's snapshot shows again, and marks the conversation stale (section 4), so it is fetched
  alone rather than with the whole list (F5). The feed says it once (`IntentOutcome::Failed`), and the app shows it
  as it does today (a toast on Linux, the sheet's or the window's notice on the Mac).
- **A refusal that says the person may no longer do this** (403, 412, `failure::Kind`) also fetches the conversation,
  as `ConversationEvent::Changed` does today, so `Here` follows.
- **A signed-out answer** (401) stops everything as today.
- **Undo** is a new intent with the person as its origin (the toast's Undo is a person's action), built by
  `Action::undo(&self, before: &Conversation) -> Option<Action>` from the value before. It is never a rollback of the
  first intent's request.

### 3.5 Ordering

- **Lanes.** Intents on one conversation go in order within their lane: **messages** (sends, edits, deletions,
  reactions: first in, first out, as the outbox is today; a file's upload runs beside, as it does today), and **state**
  (everything else on the conversation: per field, newest wins). Lanes of different conversations, and the account's
  own lane (status, Talk settings), run side by side.
- **Barriers.** `MarkUnreadFrom` and `MoveReadMarker` are barriers in the state lane: a `MarkRead` queued after one is
  not merged into one queued before it.
- **Across accounts** nothing is ordered; an app-wide intent's parts go in each account's lane.

### 3.6 The outbox as the intents' queue, and offline

The outbox (`Timeline::outbox`, kept on disk before each send, tried again every 10 s, `session.rs`) is the messages
lane of the intents' queue. Its rules stay as they are: a send whose outcome is unknown is unconfirmed and checked for
its echo before it goes again (PRINCIPLES.md, 2); failed sends stay with Retry, Discard and Take Back. What changes is
where it lives (the store's queue and its table on disk, section 6) and that other intents share its machinery.

**Offline.** While the server cannot be reached:
- Sends wait in the queue, on disk, as today.
- State intents show at once as pending (the row moves, the star lights) with the waiting look the pending message
  has, wait in memory, and go when the connection is back. One that has waited longer than 10 minutes since it first found
  the server out of reach (a try in between included), or whose run ends, is dropped with a notice ("Not archived: the server could not be reached"), its
  pending fields with it. Decision D5: today state intents fail at once offline.
- Answer-first intents fail at once offline, as today, with the core's words.

**As built** (sends and the person's changes to messages as intents, 2026-12-26; ARCHITECTURE.md, "The outbox, and
honest sending"):
- *One queue, run by the account's driver* (`driver::messages`): every message is an `Action::Send` intent carrying a
  `NewMessage` (its reference id, the text or file, the reply, the thread, silent), in its conversation's messages
  lane: the composer's (text, reply, file, voice message), a notification's reply (`Gesture::NotificationAction`; the
  bridge's own path and `replying.rs` are gone) and an agent's once confirmed. The driver runs every conversation's
  lane whether a view of it is open or not, so the conversation's driver keeps no outbox: it hands its sends and
  changes over (`ConversationStore::send`, `change`) and draws what the store gives (`Timeline::show_outbox`,
  `show_changes`, told through `OpenConversations::from_store` with the server's answers to put in, so a sent message
  replaces its pending row in one step).
- *The disk keeps the outbox as before* (`Outgoing` rows of the intents' table, one per conversation, written whole
  before each request under one lock, so an older snapshot never lands over a newer one): 2.0's migration and the
  format stay as they were, with the thread added. The queue keeps the intent's state; the disk gets the outbox's
  state from it (`NewMessage::outgoing`, `NewMessage::kept`). Restored at a start and as the account connects, each
  message once by its reference id; one on its way is unconfirmed, and so is one on its way at a new sign-in
  (`Queue::carried_over`, which keeps only the sends).
- *The outbox's rules are the module `sending`'s* (they were `session.rs`'s): a send refused at the connection waits
  for the server (D5) and never expires; an unknown outcome is unconfirmed, and the lane looks for its echo among the
  newest 100 messages before anything behind it goes (a text not found goes again, a file waits two minutes for its
  echo, then fails); a refusal fails it with its words, and a failed message blocks nothing, waiting for Retry,
  Discard or Take Back. An upload runs beside the lane: a change behind it may go meanwhile, no message overtakes it.
  An echo the open timeline holds (`timeline_held`) confirms its message too.
- *Edits, deletions and reactions are intents of the lane* (`EditMessage`, `DeleteMessage`, `React`), each shown over
  the server's message until answered (`MessageChange`, applied in `rows::items_of`, so the timeline itself stays the
  server's). A newer edit of a message carries an older one waiting; a reaction given and taken back before either
  left cancels both (`Action::cancels`). Offline they wait (D5) and expire after `OFFLINE_LIMIT`, in memory only.
- *Waiting looks:* a lane waiting for the server gives its row the clock (`conversations_waiting_for_server`), as a
  state intent's does; the pending message keeps its own "Waiting to send". No look per edited message: the edit
  shows already, and the row says something waits.
- *The intents' outcomes in the feed* (7.1): an intent asked through `act` with no one waiting, of the person (not
  what was seen) or of an agent, ends in the account's feed (`IntentOutcome`: the intent, its conversation, what it
  did, and the sentence where it failed); `AccountEvent::Intents` wakes the app once until it takes them
  (`AccountDriver::take_outcomes`, the bridge's `Account::take_outcomes`). A failure of the messages lane is said once:
  to the open views of its conversation (`ConversationEvent::Problem`, `EditFailed`) where there are any, else in the
  feed. Both apps' row settings and read markers now go through `act` and take their refusal from the feed (Linux's
  toast, the Mac's line at the sidebar's top); archive (whose Undo needs the answer), Leave, Delete and a new
  one-to-one still wait for their answer (`act_and_wait`), as 7.3 allows where the caller needs it.
- *An agent's message* (`mcp::act`, `send_message`) is the same intent with `Origin::Agent`, held until confirmed;
  its answer names the message's id (`Acted::message`) or says it waits (`Acted::waiting`). An `act_and_wait` on a
  send answers once it is posted, once it waits for the server or its echo (its caller hears it waits; those queued
  behind hear the same), or with its refusal (`Acted::not_sent`, or the error).
- *Reading after writing* is the send's consequence, named (`Origin::Consequence { of: Some(send) }`); the old path
  through the conversation's driver (`read_by_writing`) is gone. Writing still ends Mark Unread from Here's hold.
- *A reply from the thread pane* (both apps) is a send with its thread (`threads::reply`, a `NewMessage`), through
  the same lane. *Not moved:* starting a thread, a poll, Send Later and forwarding are direct writes with the
  person's ticket, shown after the answer, as before (ROADMAP.md, "Left open by sends as intents").
- *From the lab run* (both apps, 2026-12-26): a start offline gave a conversation with kept messages no waiting look
  until the account connected, as only a lane that had tried and found the server out of reach counted; now every
  conversation with a kept message waits so before the account connects (`AccountDriver::waiting_for_server`). The
  Mac's problem bar kept a refusal's sentence after Retry had sent the message; Retry, Discard and Take Back now tell
  the open views `ProblemOver` with the same sentence (`failure_said`).
- *The lab run* (vf-ann on the GNOME VM and the macOS test VM, vf-ben's API as the other side; offline by a refused
  route on GNOME and by stopping the reverse tunnel on the Mac): on each app a message online; two messages, a reply
  and a file offline, shown at once in order, kept across a quit and start offline, sent in order with the reply's
  parent once back; an edit, a reaction and a deletion offline, shown at once and sent in that order once back (a
  quit in between drops them, as D5 has it); a send refused when vf-ben made the conversation read-only, "Not sent"
  with its words and Retry, which sent it once writable again; each app seeing the other's results; an agent's
  `send_message` answered with the message's id (and offline, that it waits), and its `set_setting` of `callSound`
  refused. The Mac's row clock, left unseen by stage 4a's lab, showed on the row of the conversation waiting.

## 4. Refresh

### 4.1 Stale marks

```rust
pub enum Stale {
    Conversation(ConversationKey),   // fetch GET /room/{token}
    List,                            // an incremental list
    FullList,                        // the full list
    Notifications(AccountKey),       // the notifications, with their ETag
}
```

The store marks; the planner (`store::refresh`) turns marks into requests: within a quarter of a second, or at once
for the open conversation, it fetches each stale conversation alone while there are a few (four is the proposal),
and one incremental list instead where there are more. One list or room fetch per conversation at a time; a mark made
while one is on its way asks for another after it, as `AccountList::request` does for the list.

A conversation's fetch records the clock like any fetch, replaces only that conversation, and does not move the
list's cursor or remove anything. A 404 for it (not a 401, not a failure) removes the conversation: deleted, or the
account removed from it. Its answer, a 404 too, changes nothing where a list that left after it carried the
conversation (or, a full list, left it out): the list has spoken for it since (`AccountList::fetched_alone`). This shortens ROADMAP.md's "A conversation deleted elsewhere ... waits for the full list"
wherever something marks it stale.

### 4.2 What each event marks

| Event | Marks | Why |
|---|---|---|
| An intent answered with the conversation | Nothing | The answer is a snapshot |
| An intent answered without it (favourite, a read without `federation-v1`) | Nothing at once | The pending field holds until a later fetch; the next poll ends it |
| An intent failed | The conversation | Section 3.4 |
| A new message from someone else in an archived conversation (the chat's poll, the ring's wait) | The conversation | Talk unarchives as the message is posted, by the account's unarchive mode **(lab)**; the store does not predict it (PRINCIPLES.md, 5) |
| A system message that changes the conversation (`conversations::changes_conversation`: read-only, the lobby, a moderator, a call) | The conversation | Moved from both apps into the core (today `window.rs` and the bridge each fetch) |
| `call_started`, `call_ended`, `call_ended_everyone`, `call_missed` in a chat being read | The conversation | The call's flags; the ring's end (section 8) |
| A notification added about a conversation (message, mention, reply, reaction, invitation, call) | The conversation | Its unread count, mention, call |
| A notification gone (read, dismissed or joined on another device) | The conversation | Read or joined elsewhere; Talk processes call notifications when the account joins **(analysis)** |
| `notify_notification` | Notifications | Push names nothing (section 1.4); the notifications' diff marks conversations |
| `notify_activity` | List | Names nothing |
| A read marker that rose in any snapshot (list, room, answer) | Notifications, and withdraws locally at once | Fix 4 (section 4.5) |
| The HPB's `roomlist`: `invite`, `update` / `disinvite` | The conversation / the conversation (removed on 404) | Only with an account-level HPB session, decision D8: not built in 3.0 |
| The window comes back after a minute | Full list | As today (`due_on_return`) |
| The network comes back; push connects or drops | List and notifications | As today (`updates::Schedule`) |
| Timers | List every 30 s (5 min offline); full list every 5 min; notifications every 15 min with push, 30 s without | As today: a group message without a mention, and a conversation that went, are heard no other way |

### 4.3 What stays as it is

- **The polls.** Targeted refresh shortens the time to the events that arrive; it cannot replace the 30 s list,
  which is the only way to hear a group message without a mention, nor the 5 min full list, the only way to hear a
  conversation that went where nothing else says so. The design does not lengthen either.
- **`includeStatus=true` on every list** makes every incremental list carry every one-to-one, for their people's
  statuses (`talk-api/src/conversations.rs:23`; Talk, `RoomController.php:284-287`). Correct, but the largest part of
  a quiet poll; asking for statuses on every other poll is a separate, measured change, not the store's.
- **ETags:** the notifications keep theirs; Talk has none for the list or a room (section 1.4).

### 4.4 Talk's limits, restated as rules

- A snapshot is ordered only by when its request left (no version): the clock rule.
- Attendee changes made on another device arrive in the next incremental list **(lab)**; a room change that posts no
  system message waits for the full list or a targeted fetch **(lab)**.
- One read marker: a folded thread reply passed by it is the store's to remember (section 2.4).

### 4.5 Fix 4 in the store

The analysis's Fix 4 (`ListChanges.read_further` with `a_read_marker_moved_elsewhere_names_its_notifications`) is
being built in `AccountList::answered` beside this design. In the store the same pure rule runs on every snapshot
that carries the read marker, not only lists: a room fetch, an intent's answer. When the server's marker rises, the notifications
about messages at or before it (not reactions, not calls: Talk drops chat notifications at or before the marker when
the list is next read, but keeps reactions **(analysis, Talk `Notifier.php:520-531`)**) are withdrawn from the
desktop at once and the notifications are marked stale, so the server's list confirms it.

## 5. Writes only from the person's actions

**The rule** (ROADMAP.md, B1's lesson): the app writes to the server because the person did something, never because
it saw something. A server answer, a list, a timeline snapshot, a notification or a signaling event never causes a
write.

**Origins.** Every intent says why it exists:

```rust
pub enum Origin {
    /// The person did it: which kind of gesture, for the log and the tests.
    Person(Gesture),                     // Click, Key, Menu, Drag, NotificationAction, Undo, Confirm
    /// An agent through MCP's Act, confirmed by the person where the action needs it (section 10).
    Agent { client: String, confirmed_by_person: bool },
    /// A consequence of an intent the person made, named here so the list stays short.
    Consequence { of: IntentId, rule: ConsequenceRule },
    /// What the protocol needs, not a change of state the person sees.
    Protocol(ProtocolWrite),
}
```

The non-person writes, the whole list, each written down in ARCHITECTURE.md with its reason:

| Write | Origin | Why it is allowed |
|---|---|---|
| Unarchive after the person wrote in an archived conversation, also once a message scheduled here is posted | `Consequence` of the send | SPEC.md, "Archived conversations": writing says it is in use again |
| The read marker moved to the newest message after the person sent one, from the conversation or a notification's reply | `Consequence` of the send | Sending a message reads the whole conversation (ARCHITECTURE.md, "Chat"); found in stage 0, missing from the first list |
| Dismissing a conversation's notifications once the person read it | `Consequence` of the read | History and waiting never mark them read |
| The read marker following what the person has seen | `Person(Seen)` | Seeing on screen while the window is active is the person's act (SPEC.md, "The read marker") |
| Session state (active, inactive), joining the conversation's room for chat signaling and its typing messages, a call's own session (joining the conversation for it, its signaling messages, joining again after its connection came back, letting it go), the status heartbeat, leaving a call on quit, leaves tried again | `Protocol` | Presence and protocol, not state the person changes; a call's join and leave themselves are the person's |
| Unarchive on New Messages given at connect (B2) | `Protocol(UnarchiveDefault)` | Decided with the maintainer; told once, with Undo (ROADMAP.md, "Waiting for the maintainer") |

**How it is enforced.**
- **Types.** Server snapshots enter through `apply_*` functions that take `&mut AccountStore` and the answer and
  return what changed; they get no `Client` and no intent queue, so they cannot write. Only `act` enqueues, and only
  the driver's intent runner holds the client's write methods. Talk-api's write methods take an `&IntentTicket`
  (made by the runner from the intent being sent), so a write without a ticket does not compile; the protocol
  writes have tickets of their own kinds. A ticket can be made anywhere (Rust has no visibility across crates
  narrower than public), so the type makes each write say why, in code a review can grep, rather than proving who
  may write; stage 1 makes the runner the one place the list's writes get theirs.
- **Tests.** `observing_never_writes`: the driver against the `counting_server` harness (`driver.rs` tests) fed
  lists, room answers, notifications, push events, chat pages and signaling events, random and recorded, with no
  intent; the server must see no `POST`, `PUT` or `DELETE` but the protocol's (session state, heartbeat), which the
  test names. Run in every stage from stage 0, and again with every new event kind.
- **Review.** The adversarial review before each release checks the list above against `Origin`'s uses; the apps'
  code calls `act` only from a gesture's handler (an action, a button, a menu, a key, a notification's action), never
  from `onChange`, `didSet`, `.task`, an observer or a GTK `notify` signal. `mac/check.py` gains a check that flags
  `act(` inside those Swift constructs; Linux's is a review item.

## 6. Persistence

### 6.1 One layer: SQLite

**Recommendation: SQLite**, through `rusqlite`, with SQLite compiled in (`bundled`), WAL mode, in a crate of its
own (`shared/vox-disk`) implementing the store's `Disk` trait, so `vox-core` stays pure Rust and its portability
check (`cargo check -p talk-api -p vox-core --target aarch64-apple-darwin`) is untouched.

Why, against files (today's JSON written whole and renamed):
- **One transaction for what belongs together:** an intent queued with its pending fields, a page of messages with
  its run's bounds, the cursor with the list it came with. Files give one file at a time.
- **Writes of what changed,** not whole files: a new message is a row, not the conversation's 400 cached messages
  written again; better for the battery (PRINCIPLES.md, 14) and the SSD.
- **Search offline** with FTS5 over cached messages, which files cannot give without loading everything.
- **An offline start** reads the list and the newest run of each conversation in a few queries.
- **Many small files** become two per account; signing out deletes them.

Against a pure-Rust store (`redb`, a key-value store): no SQL, no full-text search, and a format few tools read when
something goes wrong. Against the system's SQLite: one version and FTS5 everywhere is what PRINCIPLES.md, 11,
"Compatibility before size", asks; the release tarball, the Flatpak, Homebrew and the Mac app all compile C already
(opus, libvpx, the audio processing). Decisions D1 and D2.

**Flatpak:** no impact; the database is in the app's own data and cache folders. **The Mac's sandbox:** the
container's folders, as today.

### 6.2 Files

Per account, under the platform's folders (`files::Paths`):
- `data/<account>/state.sqlite3`: **what must survive** (the intents' queue with the outbox, drafts, thread replies
  seen, messages scheduled here, call layouts, the manual order, the agents' log).
- `cache/<account>/cache.sqlite3`: **what may go** (conversations' snapshots and the list's cursor, messages and runs,
  threads, reading places, the search index). The OS may empty the cache folder (the Mac's `Caches`); the app then
  starts as after a first sign-in, losing nothing typed.

Both are opened in one connection (`ATTACH`), so a query can join them. App-wide: `config/accounts.json` (the
accounts signed in, their labels and colours, trusted certificates: today's `account.json`, made a list) and
`config/settings.json`, which stays a file (decision D4). Go To's learning stays in its file (it is the `quickpick`
crate's, and app-wide).

### 6.3 Schema sketch

```sql
-- state.sqlite3: what must survive
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);         -- schema version, what was migrated
CREATE TABLE intents (
  id INTEGER PRIMARY KEY, lane TEXT NOT NULL, token TEXT, action TEXT NOT NULL,   -- action: JSON of Action
  origin TEXT NOT NULL, state TEXT NOT NULL, queued_at INTEGER NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0, error TEXT);                    -- today's Outgoing rows live here
CREATE TABLE drafts (token TEXT PRIMARY KEY, draft TEXT NOT NULL);
CREATE TABLE thread_seen (token TEXT NOT NULL, root INTEGER NOT NULL, seen INTEGER NOT NULL, PRIMARY KEY (token, root));
CREATE TABLE scheduled_here (token TEXT NOT NULL, id TEXT NOT NULL, send_at INTEGER NOT NULL, PRIMARY KEY (token, id));
CREATE TABLE call_layouts (token TEXT PRIMARY KEY, layout TEXT NOT NULL);
CREATE TABLE manual_order (place INTEGER PRIMARY KEY, token TEXT NOT NULL UNIQUE);
CREATE TABLE agent_log (id INTEGER PRIMARY KEY, client TEXT NOT NULL, at INTEGER NOT NULL, intent INTEGER, what TEXT NOT NULL);

-- cache.sqlite3: what may go
CREATE TABLE conversations (token TEXT PRIMARY KEY, snapshot TEXT NOT NULL,       -- the server's JSON
  last_activity INTEGER NOT NULL, archived INTEGER NOT NULL, favorite INTEGER NOT NULL, sensitive INTEGER NOT NULL);
CREATE TABLE list_cursor (id INTEGER PRIMARY KEY CHECK (id = 1), modified_before INTEGER, talk_hash TEXT, last_full INTEGER);
CREATE TABLE messages (rowid INTEGER PRIMARY KEY, token TEXT NOT NULL, id INTEGER NOT NULL, at INTEGER NOT NULL,
  actor_type TEXT NOT NULL, actor_id TEXT NOT NULL, thread_id INTEGER, body TEXT NOT NULL, UNIQUE (token, id));
CREATE TABLE runs (token TEXT NOT NULL, from_id INTEGER NOT NULL, to_id INTEGER NOT NULL, PRIMARY KEY (token, from_id));
CREATE TABLE threads (token TEXT NOT NULL, id INTEGER NOT NULL, info TEXT NOT NULL, last_activity INTEGER NOT NULL, PRIMARY KEY (token, id));
CREATE TABLE reading_places (token TEXT PRIMARY KEY, place TEXT NOT NULL);
CREATE VIRTUAL TABLE message_text USING fts5(text, content='messages', content_rowid='rowid',
  tokenize='unicode61 remove_diacritics 2');                           -- not for sensitive conversations
```

Snapshots and messages are kept as the server's JSON (the `talk_api` types serialised), with the columns the start and
the search need beside them: the schema does not follow every field Talk adds.

**Writing.** One writer task per account takes batches from the store: an intent is written before it is sent (as
the outbox is today); the rest is written at most once a second while it changes (today's cache: at most every ten
seconds), and on quit. **Limits:** the runs per conversation as today (`CACHED_RUN`, `CACHED_RUNS`, `timeline.rs:171-177`);
conversations not opened for 90 days lose their messages (a proposal). **Versions:** `meta.schema`; a cache of another
version is dropped and fetched again; the state file is migrated forward by numbered steps, each tested.

### 6.4 Migration from today's files

On the first start of the stage that brings the database, per account, in one transaction:

| Today | Into | How |
|---|---|---|
| `data/<account>/outbox/<token>.json` | `intents` | Every `Outgoing`, in order, state as it was (unconfirmed stays unconfirmed) |
| `data/<account>/drafts/<token>.json` | `drafts` | As they are |
| `data/<account>/call-layout/<token>.json` | `call_layouts` | As they are |
| `cache/<account>/place/<token>.json` | `reading_places` | As they are |
| `cache/<account>/timeline/<token>.json` | `messages`, `runs` | Read with today's reader (`files.rs:172-185`), both versions |
| `settings.json`'s `manual_order` (Linux), `UserDefaults`' `manualOrder.<account>` (the Mac, through the bridge) | `manual_order` | The app hands it over once |

The old files are renamed (`.migrated`), not deleted, for one release, so going back to the release before finds the
outbox and the drafts; the release after deletes them. A migration that fails leaves the files as they were and runs
the store without a disk for that run, saying so in the log.

### 6.5 Offline start, reading and search

- **Start:** the accounts, the list from `conversations` (the rows drawn at once, the banner saying it is not
  connected), drafts and the queue; each conversation opened shows its cached runs (as today). The first fetch
  replaces the list. This is ROADMAP.md 2.1's "A cached conversation list" on Linux, for both apps.
- **Reading offline:** every cached run, every conversation in the list; opening one not cached says it needs the
  server.
- **Search offline:** FTS over cached messages, sensitive conversations left out, shown as Go To's local results at
  once with the server's below (docs/palette.md, "Message mode": "local results at once, the server's below").

### 6.6 Privacy

The database holds message text, as today's cache does: files private to their owner (0600, folders 0700, as
`files.rs` makes them). Signing out closes and deletes both files with their `-wal` and `-shm`. `PRAGMA
secure_delete = ON` on the cache, so pages freed while signed in do not keep text. SECURITY.md says what is kept.

## 7. The bridge as a feed of changes

### 7.1 Shape: a wake, then a take

```rust
/// Told that something changed for this subscription. At most one wake is outstanding: until `take`, further
/// changes only mark it.
pub trait Listener: Send + Sync { fn changed(&self); }

pub struct Subscription { /* the view's parameters, what was delivered */ }
impl Subscription {
    pub fn set_view(&self, view: View);   // the list's accounts, filter, order, search, row kept; a conversation
    pub fn take(&self) -> Changes;        // what changed since the last take, as diffs of what was delivered
}

pub struct Changes {
    pub reset: bool,                                     // first take, or too far behind: everything, no diff
    pub list: Option<ListDiff>,                          // per section: removed, inserted, moved, changed rows
    pub timelines: Vec<(ConversationKey, TimelineDiff)>, // rows::changes, as the bridge's TimelineChange today
    pub threads: Vec<(ConversationKey, ThreadsDiff)>,
    pub account: Option<AccountSummary>,                 // banner, own status, badges and counts
    pub calls: Option<CallsState>,                       // rings, missed calls, this client's call, call waiting
    pub intents: Vec<IntentOutcome>,                     // failed (words, kind), undo offered, waiting for confirmation
    pub effects: Vec<Effect>,                            // one-shot: post, withdraw, sounds, a notice to say once
}
```

**Recommendation: a wake, then a take** (decision D7). The core keeps, per subscription, what it last delivered (rows
with their keys and fingerprints, as the bridge's timeline keeps the rows Swift shows today) and computes the diff from
that to now at `take`. Several changes between two takes are one diff; nothing piles up. The alternative, pushing
each change set as it happens (as `TimelineEvent` does today), needs a queue that can grow while the main thread is
busy, and diffs that are merged or replayed in order.

**As built for the intents' outcomes** (2026-12-26, section 3.6's "As built"): `IntentOutcome` in a queue of the
account's (`AccountDriver::take_outcomes`), woken by `AccountEvent::Intents` once until taken; not yet a field of a
`Changes` with the rest, as there is no `Subscription` yet.

**Granularity: rows as drawn.** A `ConversationRow` (as `bridge/conversations.rs:103-143` has it, with the new
thread replies and the account's label added), a timeline `Row` (`rows::layout`), a thread's row: the core makes
them, as it does today, so Swift and GTK draw and never derive. Raw server objects do not cross.

### 7.2 Threading and back-pressure

- `changed` is called on the core's runtime. Swift hops to the main actor (`Task { @MainActor in model.apply(sub.take()) }`),
  as `AccountListener.event` does today; Linux hops to GLib's main context.
- `take` runs on the caller's thread (the main actor, GTK's main thread): a diff of the view's rows against what was
  delivered, cheap for a list of hundreds and a timeline's laid-out rows. Where the rows need the platform's day and
  clock (`TimelineListener.day`, `clock` today), the subscription holds a formatter the platform gave it, called
  during `take` on the same thread.
- **Back-pressure** is the single outstanding wake: a slow main thread gets one larger diff, never a queue of them.
  Effects are a queue (they must not be lost), bounded: past 100, the oldest posts become one "and N more" post;
  withdrawals are never dropped.
- `reset` after a sign-in, a new subscription, or a view whose delivered state was dropped.

### 7.3 What it replaces

| Today (bridge) | In the feed |
|---|---|
| `AccountEvent::ListUpdated` + `Account.conversations(order, manual, filter, archivedBadgeAll)`, `Account.conversation(token)`, `Account.background()` | The list view's `ListDiff` and `AccountSummary` |
| The row actions: `set_favorite`, `set_archived`, `mark_read`, `move_read_marker`, `mark_unread`, `set_notifications`, `leave` (`conversations.rs:394-460`) | `Account.act(Intent)`, outcome in `intents` |
| The details' setters (`details.rs`, 21 functions), threads' (`threads.rs`, 13), scheduled messages' (`scheduled.rs`), polls' (`polls.rs`), status (`conversations.rs:545-603`) | `act`; their reads become views where they change while shown, queries where they are read once |
| `TimelineChange.unread_threads`, `threads_unread` pushed into the list (`timeline.rs:556-560`), the Mac's `ThreadCounts` | Fields of the row and of the timeline view |
| `AccountEvent::Ringing`, `RingEnded`; `Notifier.ring`, `ringEnded`, `withdrawRing` | `CallsState` (the ring's state, drawn by the panel), effects for the sound |
| `AccountEvent::Notify`, `Withdraw` | Effects |
| `AccountEvent::OwnStatus`, `Account.own_status()`, `statuses_offered()` | `AccountSummary` |
| `TimelineEvent` (the timeline's events) | The timeline view's diffs; its one-shot events (a message taken back, an edit refused, a revealed message) become effects addressed to the view that asked, as `views` does today |
| Pure helpers (words, labels, status looks, failure words, `held_order`, `step_conversation`) | Stay as they are |

About 60 of the 326 functions go or become `act` and views; the helpers stay. `AccountListener` keeps the account's
own events (sign-in, certificates, banner) or folds them into `AccountSummary`; that is the stage's call.

### 7.4 Linux

Linux calls the core straight (no uniffi), so it subscribes with a closure that wakes GLib's main context and takes
the same `Changes`. `Window::render_list` becomes applying a `ListDiff` to the rows it keeps by token (`window.rs:48,
58-62`), which is the shape it already has; the conversation view applies `TimelineDiff` as the Mac's table does.
The view's own copies (F6) go.

## 8. Calls and notifications in the store

### 8.1 Notifications

The account's `Inbox` (`notifications.rs`) moves into the `AccountStore` as it is, with its rules (the first list
alerts nothing; a notification alerts once by target; withdrawn when gone; the page limit). What changes:
- The diff marks conversations stale (section 4.2).
- Fix 4 runs on every snapshot (section 4.5).
- The analysis's Fix 2 (a reaction worded as a reaction, deduplicated by id) belongs in its rules before the store
  and moves with them.
- What to post is an effect worked out from the store, the app's settings (`Alerting`) and, with several accounts,
  the account's Focus filter (section 9).
- `call` notifications are a ring source (8.2).

### 8.2 Rings

**Where they come from** (the analysis's Fix 3, deferred to here):
- **With the notifications app** (as Talk's own clients ring): a new `call` notification rings; its removal
  (`call_gone`: Talk processes it when the account joins on any device **(analysis)**) ends the ring as answered
  elsewhere, at once, without the chat wait; a new `call` notification for a call already known rings again (Talk's
  ring again); a call with no notification does not ring. The server's own rules (`silentFor`, the lobby, file
  conversations, the call's initiator, calls turned off) come with it for nothing **(analysis)**.
- **Without it:** the list's `hasCall`, behind the analysis's Fix 1 gate (`ring_decision`: not one the account
  started, not one it is in on another device, not silent, not a file conversation, calls on), as `Ringer::list`
  with the gate.
- The list's call flags show the call on the row and end it either way; `notification-state` is asked at once when a
  ring starts and every 2 s after, with `stopped_by_the_account` before a stop is believed (`driver.rs:1147-1235`),
  as the analysis proposes.

**The ring entity** (`RingKey`: conversation and call start):

```text
Noticed (a call notification, or hasCall)
  → Checking (the gate, the immediate notification-state)
      → Withheld(why)                       (StartedByAccount, InCallElsewhere, Silent, FileConversation, CallsOff)
      → Ringing { source, audible, caller }
           → Answered here | Declined here  (local: Talk has no decline state)
           → Elsewhere                      (the call notification gone, or a stop the account caused)
           → RangOut (45 s; the call goes on: a missed call one can join)
           → Missed (the call ended, or notification-state said missed)
  RangOut → Over(missed) when the call ends
  Ringing again: a new call notification for a known RingKey, from any state but Ringing
```

The panel, the ring's notification and its sound draw this state from `CallsState`; a ring that leaves `Ringing` by
any path leaves the screen (the ring's panel bug cannot come back). Declining stays local (the analysis's boundary 3,
decision D12).

### 8.3 Missed calls

An entity per `RingKey`, made when a ring ends `Missed` or `Over(missed)`, never for a call the account started or
was in (the gate). Posted as an effect; dismissed when the conversation is opened or the call joined
(`forget_missed`).

### 8.4 One call manager above the accounts

`CallManager` lives in the `AppStore`, not in any account:
- **This client's call** (today `CallControls` in the driver's state, `driver.rs:200`, and its unconfirmed leaves),
  keyed by `ConversationKey`, one at a time across accounts.
- **Rings from every account** come to it; it decides how each shows: as a ring, or softly as call waiting during a
  call, offering End & Answer, Hold & Answer and Decline (SPEC.md, "More than one account": designed once, needed with
  one account too).
- **Hold** is its state: the held call stays connected with the microphone and camera off, its sound muted, no video
  received (unsubscribed with the HPB, muted locally peer to peer); Resume brings it back. The call window draws
  "On hold: Design review".
- **In a call shows every account in a call** (the status setting): the manager tells the app-wide status intent.
- Intents: `Answer(RingKey)`, `AnswerHolding`, `AnswerEnding`, `Decline(RingKey)`, `Resume`, `Leave`. vox-call stays
  below it, one call engine per account's session.

## 9. More than one account

What the store holds for it, so stage 1 does not paint it into a corner:
- **Everything keyed by account** (section 2.2), one `AccountStore` each, one database pair each, one request clock
  each, one driver each. The `AppStore` holds the map; one account is the case N = 1, not a special case.
- **The merged list** is the list view over every account, with the account filter (one, all) as a parameter and the
  account's label on the row. The Mac's Focus filters narrow it over the filter chosen by hand (D51), and the
  Dock's count, the banners and the rings follow them (D52; the effects carry the account).
- **Identities across accounts:** the set of one's actors (`users`/user id on each server, and the `federated_users`
  ids under which one's other accounts appear) answers "is this message mine" everywhere. Code that compares
  `actor_id` with the session's user id goes through it.
- **Federated pairs:** a conversation whose `remoteServer` and `remoteToken` are another signed-in account's server
  and a token in it is the same conversation seen from two accounts. One row (the copy the person chose, kept
  locally; the host's by default), notifications and unread counted once, the other copy kept quietly for sending as
  the other identity. Built in round 5b (below).
- **App-wide intents:** `SetStatus { scope: AllAccounts }` and settings for all fan out to each account's lane, with
  one outcome listing the accounts it failed for (`FanOut`), which both apps say by their labels where it failed on
  some and not all (`FanOut::say`: "On Work: Cannot set your status: …"; the Mac shows the bridge's sentence as given,
  `sayingAsGiven`); an account's lasting override is a local fact the fan-out skips.
  A status set elsewhere is not fought: nothing writes on observing. **Built in round 5:** In a Call on Every Account
  (`store::in_call`, D33, D34): the call manager's join and leave start the other accounts' "In a call" and its
  undoing, as intents (`Action::SetWholeStatus`) of the consequence `InCallForAll`; the foot's line for all (D35).
- **Capabilities per conversation:** `Here` takes the conversation's key and asks the store for that conversation's
  capabilities (the account's, narrowed for a federated conversation), never the session's alone. Stage 1 makes this
  the only way `Here` is computed.
- **One call manager above accounts** (section 8.4).
- **What stage 1 must already do:** keys with the account in them; the database per account; `act` taking keys; the
  list view merging N stores; `Here` per conversation key; the `CallManager` type in the `AppStore` (even if it only
  holds today's `CallControls` at first).
- **Built** in the accounts stage (section 11): the `AppStore` holding N accounts, the merged list with the account
  filter, intents reaching their own account's lane, `Here` per conversation key, the identities, the fan-out of
  status and Talk's settings, and the call manager keyed by `ConversationKey`; the labels, adding and removing an
  account in the apps in the accounts UI round; the pairs in round 5b.
- **As built in the accounts UI round** (2026-12-26; SPEC.md, "More than one account"):
  - *One app store per run:* Linux's window makes the `AppStore` once and each account's driver with
    `AccountDriver::in_app`; its accounts are a list of entries (driver and open conversations), the first made before
    any sign-in. The Mac's bridge has one `VoxApp` per run holding the app store, the files, the settings, Go To's
    learning and the call, and each `Account` is made in it (`Account::in_app`, `start_kept` for the accounts kept
    after the first).
  - *How the Mac names a conversation:* Swift keeps calling the first account's `Account`; a conversation of another
    account is named by its token, a space and its account's key (`ConversationKey::id`), and the first account routes
    a call naming one to its account (`crate::app::Routed`); every account names what it hands Swift so (rows, outcomes,
    notifications, rings, conversations started). Spotlight and Handoff name conversations by `ConversationRef`,
    account and token apart.
  - *Rows keyed by `ConversationKey`:* Linux names its rows, tiles, notifications' targets and the open conversation by
    `ConversationKey::id` (`"{token} {account}"`, read back by `from_id`); a bare token still names the open
    conversation's or the first account having it, as a view names its own.
  - *Labels:* `vox_core::accounts::labels` over the accounts and their settings; the server's theming name is read at
    connecting (`Client::capabilities_named`) and kept as the account's `serverName`. The words around a label
    (`label_and_time`, `titled`, `composer_placeholder`, `spoken_time`, `as_account`) are the core's.
  - *Per-account settings* in `settings.json` (`accounts`, by key: `label`, `colour`, `status`, `serverName`), with
    `accountFilter` and `lastAccount`; the status override goes on disk there and into the app store at each start
    (D16 closed).
  - *Removing* is `AccountDriver::remove`: out of the app store, signed out (the app password revoked and deleted) or,
    while not connected, the credential deleted, then the account's files (`AccountFiles::forget`); Linux drops its
    drafts, Go To's places and its settings.
  - *Go To and the desktop's search* fold every signed-in account's places, each entry already naming its account
    (`palette::conversation_id`), the label on the row's second line.

- **As built in round 5b** (2026-12-26; SPEC.md, "More than one account", "Two of one's accounts in one
  conversation"):
  - *The pairs* (`store::pairs`): `talk_api`'s `Conversation` reads `remoteServer` and `remoteToken`; each copy's
    origin is its host's server (scheme, trailing slash and case dropped) and its token there, a host's copy its own
    account's server and token. Copies of one origin on two or more accounts are a pair (`Pairs::of`, over every
    account's list each time it is asked, as the lists are small), the host's copy first, then the accounts' order.
  - *What shows* (`Pair::shown`): the person's choice (`AppStore::choose_copy`, `settings.json` `pairs`, D44), else the
    first copy (D45); with the accounts a filter or a Focus keeps, the chosen copy where kept, else the first kept
    (D46). `AppStore::rows`, `summary` and `shown_list` (Go To, the desktop's search, Spotlight) leave the quiet
    copies out.
  - *Alerts* (D47): a message alerts once, the first copy to tell it posting (`AppStore::first_alert`, by the origin
    and the message's id); a quiet copy's alert opens the shown copy (`AppStore::opens`) and carries the shown copy's
    label (Linux's `post_notifications`; the Mac's by the conversation it opens, named so in the bridge). Why the shown
    copy's: which copy tells first is a race between two servers, so its own label would change from one message to the
    next, while the row, the header and what opens all say the shown copy's account. Rings and missed calls come from
    the shown copy alone (`AccountDriver::ringing`, `take_calls`).
  - *Reading* (D48): a `MarkRead` of a copy queues one on each other copy behind it, of the consequence
    `ReadPairedCopy` (`AccountDriver::read_other_copies`), where its server has `chat-read-marker`; a read of that
    rule is not read back. Mark as Read from the list (a row, a notification, an agent) on a proxy's copy, whose last
    message names no id, is a read to the newest (`intents::NEWEST`, `Action::mark_read_from_list`): `POST
    chat/{token}/read` without `lastReadMessage` (`chat-read-last`, which every server with federation has), which the
    proxy's server passes to the host; the answer's `lastReadMessage` (the host's id) is the marker the read state
    takes, and the host's copy is read up to the last message it names. Why not the timeline's newest: the row's menu
    works without the conversation open, and the server knows its newest better than a cache.
  - *Sensitive once*: a pair is sensitive where any copy is, by its own flag (the
    server's, or an intent's on its way). `AppStore::sync_paired_sensitive` works out the copies to mark
    (`Pairs::sensitive_by_pair`) after any account's list changed and as an account joins or leaves, and each
    account's list shows them sensitive (`AccountList::set_paired_sensitive`, a layer of what shows; the copy's own
    flag stays `AccountList::own_sensitive`): its row, the agents' tools, a picture's covers, banners and the
    offline search (which keeps the flag as it shows) all read one flag. Marking a copy sensitive, or not, marks its
    other copies so where theirs differ, of the consequence `SensitivePairedCopy`
    (`AccountDriver::mark_other_copies`), as the person acted on the conversation; a copy's server that refuses it
    leaves the copy marked by the pair's rule all the same. Read and Write As the other copy therefore keeps the
    conversation sensitive. Why both rather than one: the person's act should reach every server, so other clients
    agree, and a copy marked before the pair was one (or elsewhere) must not leak before anyone acts.
  - *One's other identity* (D50): `Own` compares cloud ids without their scheme, and `Own::other_account` names the
    account a federated actor is, whose label the apps draw with the message. The mention list leaves it out
    (`composer::mention_choices` takes the `Own`), and Add People hides every federated participant by its cloud id
    compared so (`identities::same_cloud_id`, in `people::Picker`), as the autocomplete answers the cloud id as typed;
    one's other account not yet in the conversation is offered, as adding it is how a pair is made. Go To's people are
    the account's own server's users alone (its search asks for `users`, and the members it keeps are `users`), so one's
    other account, a federated actor there, is never among them, and comparing with the account's user is the whole
    rule.
  - *The choice in the apps* (D49): Read and Write As in the conversation's menu (Linux's header menu; the Mac's
    Conversation menu, `VoxApp::read_as_choices` and `read_as`), choosing a copy opening it in place. Linux's section
    follows the store as the view does (`ConversationView::show_read_as`, with each account's list), so a pair formed
    while the conversation is open offers the choice at once; the Mac's menu works the choices out as it is drawn. As
    the labels change (an account connected), Linux draws one's other accounts' messages again (`ConversationView::relabel`), so a
    timeline opened from the cache before that account connected shows its label, not its name.
  - *Tests:* `store::pairs` (the probe's fields, a choice, a filter, a third server's conversation, the scheme and
    case), `identities` (a cloud id with a scheme), and against two fake servers
    `a_federated_pair_is_one_row_counted_once_and_read_on_both_copies` and
    `a_federated_pair_is_sensitive_where_either_copy_is_and_marked_on_both` (`driver/accounts.rs`).
  - *Go To with every account* (D26, D43): on the Mac, `Palette::server_people` asks every account's server at
    once, `messages` reads every account's offline index and `more_messages` pages each account's server
    (`Paging::pages`), each result named as Swift knows it (`Palette::named`); a row carries its account
    (`PaletteRow::account`), which the Mac's `PersonDraft`, Reply Privately and `conversations_with` take. Linux's
    Conversations with takes the row's account from its entry's id.
  - *The Mac's Focus filter* (D51 to D53): `VoxFocusFilter`, an App Intents `SetFocusFilterIntent` in the app's
    bundle, with one parameter, the accounts (`AccountEntity` over `VoxApp::kept_accounts`). The system performs it as
    the Focus starts and ends, and the app reads `VoxFocusFilter.current` as it starts; it sets
    `ConversationList.focusAccounts`, which gives `VoxApp::set_focus_accounts` the keys (those still kept) and
    `AppStore::set_focus` them. `list_filter::Accounts::under_focus` makes the accounts shown from the filter chosen
    by hand and the Focus's (`Several` where it keeps more than one), and the list's view, the summary and the Dock's
    count take them (`VoxApp::shown_accounts`). `AppStore::hidden_by_focus` quiets the rest: their posts are dropped in
    `AccountDriver::tell`, and `quiet_tokens` holds every conversation of theirs, so they neither ring nor post a
    missed call. Tests: `a_focus_keeps_its_accounts_and_the_hands_choice_within_them` (`list_filter`),
    `a_focus_filter_keeps_its_accounts_and_quiets_the_others` (`driver/accounts.rs`), and the bridge's two accounts.

**The federation probe** (lab, 2026-12-26, for the pairing): one conversation hosted on Nextcloud 35.0.4 with Talk
25.0.10 (`ind-vox-nc-1`) with a user of Nextcloud 34.0.7 with Talk 24.0.11 (`ind-vox-nc-old-1`) invited, and one the
other way round; a message sent from each side of each. What pairs the two copies, alike on both Talk versions:
- **The proxy's copy** (the invited account's) carries `remoteServer`, the host's base URL with its scheme
  (`http://ind-vox-nc-1.incus:8280`), and `remoteToken`, the conversation's token on the host. Its own `token` is its
  own. **The host's copy** has both null. So a copy whose `remoteServer` (scheme dropped) and `remoteToken` are another
  signed-in account's server and one of its tokens is that account's conversation: the pair, from the proxy's side
  alone.
- **The invitation** (`GET federation/invitation`) says the same before it is accepted: `remoteServerUrl`,
  `remoteToken`, `localToken` (the proxy's token to be), `localCloudId`, `inviterCloudId`, and `remoteAttendeeId`.
- **Message ids are the host's on both copies** (a message is 2741 on the host and on the proxy), as are the
  participants' `attendeeId`s, and the proxy's conversation's own `attendeeId` is its attendee on the host. A message
  of a pair is one key: the host's conversation and the id.
- **Actors:** each copy names its own account `users`/its user id and the other side `federated_users`/the cloud id
  (`sb-ann@http://ind-vox-nc-1.incus:8280`), in messages, `lastMessage` and participants. The cloud id is user `@`
  server as the invite named it: with `http://` in the lab, where Talk only federates over HTTP when the invite names
  the scheme (it puts `https://` before a server without one); with HTTPS, as on any real server, without a scheme,
  which is the form of `AccountKey` (`user@host/path`). So "is this message mine" across two accounts is the other
  account's key compared with the `federated_users` id, scheme dropped, which `store::identities` does.
- **What differs:** the proxy's `lastMessage` has no `id` (nor `token`) on either version, the host's has, so
  `talk_api` reads a last message without them as id 0 and an empty token rather than leave the conversation out of
  the list (a Mark as Read from the list reads such a copy to its newest, below, and an open copy's row follows its
  timeline by the last message's time rather than its id, `conversations::follow_timeline`); Talk 25
  lists `federation-v1`, `federation-v2` and `federated-shared-items` as Talk 24 does, and its `features-local` names
  what a proxy does not have (favourites, archiving, sensitive, important, tags, read status and others), which
  `ConversationCapabilities` already narrows. Talk 25 keeps a read marker on a proxy's copy (`chat-read-marker` is
  not in `features-local`), and the marker's ids are the host's.
- **Alerts differ by copy** (round 5b, Nextcloud 35.0.4 with Talk 25.0.10 on both): the host notifies its own user as
  its notification level says; the proxy's server notifies its user only of mentions of its own identity, not of
  every message, whatever its level. Each copy's unread count and `lastMessage` follow the host's messages.
- **What the lab needs** (the `lab-nextcloud-server` skill has the steps): `federation_enabled` in Talk's app config
  on both servers; between two Nextcloud 35 servers OCM's signed requests off too (`ocm_signed_request_disabled`),
  as each signs for an `https://` key id the other cannot fetch over HTTP. A server names itself (the cloud ids, the
  invitation's `remoteServerUrl`, its notifications) by the host the request came in on, so every request on either
  side goes to the instance's own name (`ind-vox-nc-1.incus:8280`), never the tunnel's `127.0.0.1`: a proxy that
  cannot match a host's notification answers `RESOURCE_NOT_FOUND`, and the host then drops the federated
  participant. The lab leaves federation off; a check sets it back.

## 10. What MCP needs from it

ROADMAP.md, "Vox Nubis for AI agents": the app serves MCP on its own socket; Read, Act and Interface tools in groups.

- **Read** is queries over the store, with an `Audience::Agent` that leaves out sensitive conversations and their
  messages at the query, not in each tool:
  - what is open and unread, the list: the list view's rows (all accounts, labelled);
  - a conversation's messages before or since a point: the store's runs, fetched through the driver where not held;
  - search: the offline index, then the server's search;
  - threads, participants, shared items: the store's threads; participants and shared items fetched through the
    driver.
  Messages go to the agent marked as untrusted content.
- **Act** is intents with `Origin::Agent`: `Send` (into a thread too), `React`, `MarkRead`, `SetStatus`. A send
  starts in `AwaitingConfirmation`; the app asks ("Claude Code wants to send to Design review: ... Send / Cancel"),
  and the person's Send is a `Person(Confirm)` intent that releases it; Cancel ends it. Agents are one more writer
  through the same path as the person: the same lanes, pending fields, failures and log.
- **What each agent did:** the `agent_log` table, written as each agent intent is queued and ends.
- **Act as built** (ARCHITECTURE.md, "Vox Nubis for AI agents"): `Send`, `React`, `SetStatus` and `SetStatusMessage`
  are actions of the store's (`MarkRead`, `MarkUnread` were already), sent by the account's driver for an agent while
  the person's own sends stay in the conversation's outbox until 4a. `Origin::Agent` carries the agent's number in the
  activity, which the ticket carries (`Why::Agent`). A message and a status message are queued
  `AwaitingConfirmation`; the person's Send is a call that releases it (`AccountDriver::confirm`), not an intent of its
  own, as it writes nothing; Cancel or no answer drops it unsent (`decline`). A message to Note to self, and Do Not Disturb from an agent the
  person allowed it for good, are queued already released (`confirmed_by_person`, D30 to D32). Stage 2's database has an `agent_log` table
  (`vox-disk`) that nothing writes yet: the activity stays in memory for the run.
- **Interface:** "what the app reports" (ROADMAP.md's order, step 2) is a subscription's `take` with `reset`: the same
  rows on both apps, which is what lets agents verify the store's stages without screenshots alone.

## 11. Stages

ROADMAP.md's stages (the list and archive; read state and threads; the apps' derived state; targeted refresh),
refined: a groundwork stage first, persistence as a stage of its own, the apps' derived state in two parts, and the
smallest targeted refresh (the archived lag) moved into stage 1, where the list is. Each stage goes through the gate
(clippy, `cargo test --workspace`, the i18n check; the Mac's unsigned build and `mac/check.py` where Swift or the bridge
changes), docs in the same commits (ARCHITECTURE.md's "The store" section grows with each, SPEC.md where behaviour
changes, `docs/parity.md`), and the lab on both apps, with the UI rules (a screenshot right after each action, again
after about 40 s, then the reverse action). "Another device" below is curl with its own cookie jar as the same lab
user, as the analysis did.

### Stage 0: groundwork (no change a person sees)

- **Scope:** `store` with keys, `Clock`, `Pending`, `Intent`/`Action`/`Origin` (the list's actions only), `Disk` as
  a trait with an in-memory implementation; `AccountList` moved under `store` with its request counter as the
  `Clock`; talk-api's write methods taking an `IntentTicket` (section 5); the replay harness.
- **Files:** `shared/vox-core/src/store/{mod,keys,clock,pending,intents,disk}.rs`, `account_list.rs` (moved),
  `driver.rs`, `shared/talk-api/src/lib.rs` and its write methods' signatures, their callers in `linux/` and
  `shared/vox-bridge/` (mechanical), ARCHITECTURE.md ("The store", the non-person writes table).
- **Moves out of the apps:** nothing.
- **Tests:** `account_list`'s tests pass unchanged; `a_pending_field_is_kept_against_a_fetch_sent_before_the_intent_finished`;
  `a_fetch_sent_after_the_intent_finished_is_the_servers_word`; `a_waiting_intent_never_yields`;
  `observing_never_writes` (section 5).
- **Lab:** `driver_contract` and `conversation_contract` against the lab's Nextcloud.
- **Risk:** low; the tickets touch many call sites. **Back out:** revert the merge.
- **As built:** `AccountList`'s `Request.number` stays a count, its reading given by `Request::sent`, so its tests
  pass byte for byte (a `Clock` in their tuple comparisons would not compile). The tickets are `talk_api::ticket`
  (`IntentTicket`, `Why`, `ConsequenceRule`, `ProtocolWrite`), which `Origin` maps onto; `Call::start`,
  `Call::leave` and `Call::leave_answered` take the person's ticket. The replay harness is `driver::replay`, on the
  account's driver: the conversation's driver joins it in stage 4a. `CallControls` keeps its own list counter until
  stage 4b.

### Stage 1: the conversation list and archive state

- **Scope:** every attendee-level change on a conversation through `act` with per-field pending (favourite,
  archive, important, sensitive, notifications, call notifications, tags, mark read and unread from a row, leave,
  delete, a new one-to-one); whole-conversation holds gone (F1, F2); a refusal fetches the conversation, not the list
  (F5); the list view in the core with its diffs (filters: all, unread, favourites, archived, tags; orders; search;
  the row kept under Show Unread); `Here` per conversation key; the minimal targeted refresh: a message from someone
  else in an archived conversation and a system message that changes the conversation mark it stale, and the planner
  fetches it (the archived lag).
- **Files:** `store/{intents,pending,views,refresh,feed}.rs`, `driver.rs` (row actions become `act`),
  `sidebar.rs`, `conversations.rs`; `shared/vox-bridge/src/conversations.rs` (`act`, the list subscription),
  `account.rs`; `mac/VoxNubis/App/ConversationList.swift`, `AccountModel.swift`, `Views/Sidebar.swift`;
  `linux/vox-nubis/src/window.rs` (`mark_read_here`, `mark_unread_here`, `set_favorite`, `set_archived`,
  `apply_conversation`, `render_list`), `conversation.rs`, `details.rs`, `palette.rs` (their calls).
- **Moves out of the apps:** Linux's row actions (ROADMAP.md, "Chat": "Linux's row actions ... which the Mac takes
  from `AccountDriver`"); the Mac's `keepingSelected` and the sections it re-reads after each `ListUpdated`; each
  app's fetch on a system message that changes the conversation.
- **Tests:** `a_list_sent_while_a_favourite_is_on_its_way_does_not_undo_it`;
  `a_list_sent_after_the_favourite_finished_is_the_servers_word`;
  `a_setting_answered_keeps_the_rows_read_mark_and_thread_count`;
  `an_archive_refused_shows_the_server_value_and_says_why`; `a_refusal_fetches_the_conversation_not_the_list`;
  `two_archives_before_the_first_left_send_only_the_last`; `undo_of_archive_is_an_intent_of_the_persons`;
  `a_conversation_left_here_stays_out_of_older_lists`; `a_conversation_made_here_stays_in_older_lists`;
  `a_message_from_someone_else_in_an_archived_conversation_fetches_it`;
  `a_message_of_ones_own_in_an_archived_conversation_fetches_nothing`;
  `the_list_view_moves_rows_rather_than_replacing_them`;
  `show_unread_keeps_the_selected_row_until_the_selection_moves`; `the_filters_sections_and_counts` (each filter);
  `observing_never_writes` with the new events.
- **Lab, on Linux (GNOME VM) and the Mac (test VM):** archive and unarchive from the row, the header and the details,
  with Undo; favourite from the row and the header; Mark Read and Mark Unread from the row; the notifications level;
  each filter; another device archiving and favouriting (the row follows within 30 s); the network off and a
  favourite (the words, the row back); Unarchive on New Messages at All Messages, the conversation archived and open,
  another user writing (the row back in Conversations within about a second, the header's "Archived ·" gone).
- **Risk:** high: the most used part of both apps. **Back out:** revert the merge; nothing on disk changes.
- **As built** (what the design left open, decided as its reasoning points):
  - *An intent's outcome goes to its caller* (`AccountDriver::act_and_wait`), which words a refusal with
    `failure::say` as before; the feed carries the rows, not yet the intents and outcomes of 7.1, which wait for the
    Mac's other models to move onto the feed (4a).
  - *Offline, an intent fails at once,* as in 2.0 and as the lab row (the words, the row back) expects; D5's pending
    queue joins the outbox in 4a.
  - *`Origin::Consequence`'s `of` is optional:* Unarchive after writing is an intent of the consequence, with no
    intent to point at until sending is one (4a).
  - *Writes outside the intents* (the conversation's own settings, a conversation made or found by a link, a
    breakout room, a notification's reply read) go in through `AccountDriver::answer`: a server snapshot as of the
    clock's now, held against lists that left before it, never over a pending field or the open row's read mark. It
    replaces `hold_change`.
  - *The conversation's driver saying it changed* (a refusal there, `ConversationEvent::Changed`) marks it stale
    rather than applying the conversation it carries, so the fetch is on the clock; its `Gone` (a 404 in the chat)
    does too, and the fetch's 404 takes it out.
  - *Mark Unread and moving the marker answered without the conversation* (no `federation-v1`) mark it stale, not the
    whole list.
  - *What a timeline's messages mark,* looked at once each per conversation (`Refresh::arrived`): a changing system
    message newer than the list's last message (an older one the list has, so opening fetches nothing, as both apps'
    `settings_seen` started at the list's last message), and, archived, someone else's message newer than the list's.
    Looked at before the row follows the timeline, so the list's own last message is the one compared.
  - *The tag filter* is in the view (`ListView::tag`) and `SetTags` is an intent, with no UI: the Show menu stays
    its five choices (ROADMAP.md).
  - *Linux reads the view, the Mac takes the diffs:* Linux's `render_list` takes `views::rows` on each change and
    keeps its widgets per row as before; the Mac applies `ListFeed`'s per-section changes (rows new or changed, and
    the order), keeping its rows still under the pointer as before.
  - *`Here` per conversation:* `allowed::ConversationCapabilities`, the account's capabilities until a federated conversation has
    its own, made per conversation (`Session::capabilities`, `AccountDriver::here`), so a federated conversation's own server's can
    come in without changing a caller.
  - *`mac/check.py`'s `intents`* reads the app's sources: no `act(` or list action inside `onChange`, `didSet`,
    `willSet`, `.task`, `.onReceive` or an observer.

### Stage 2: one persistence layer

- **Scope:** `shared/vox-disk` (SQLite, section 6); the store loading at start and writing in batches; the intents'
  queue with the outbox in it; drafts, reading places, call layouts, the manual order, messages scheduled here (closing
  ROADMAP.md, "Chat": "A message scheduled in an archived conversation ... while the app is closed"); the cached list
  for an offline start on both apps (closing ROADMAP.md 2.1's Linux item); the offline search index; the migration.
- **Files:** `shared/vox-disk/` (new), `shared/vox-core/src/{files,drafts,reading_place,send_later,session}.rs`,
  `store/disk.rs`, `driver.rs`, `conversation.rs`; `linux/vox-linux/src/store.rs`; `shared/vox-bridge/src/account.rs`,
  `reading.rs`; the Mac's `manualOrder` hand-over; SPEC.md ("what it keeps"), SECURITY.md.
- **Moves out of the apps:** the Mac's `manualOrder.<account>` and Linux's `manual_order` in `settings.json`.
- **Tests:** `the_migration_keeps_the_outbox_in_order_with_its_states`; `the_migration_keeps_drafts_places_and_layouts`;
  `a_failed_migration_leaves_the_files_and_runs_without_a_disk`; `the_old_files_are_renamed_not_deleted`;
  `a_start_without_the_server_shows_the_cached_list`; `an_intent_is_on_disk_before_it_is_sent`;
  `a_scheduled_message_posted_while_closed_unarchives_at_the_next_start`;
  `signing_out_deletes_both_databases`; `an_emptied_cache_folder_starts_like_a_first_sign_in_and_keeps_the_outbox`;
  `offline_search_finds_cached_messages_but_not_sensitive_ones`; `a_cache_of_another_version_is_dropped`.
- **Lab, both apps:** an unsent message (the network off), quit, the update installed, the message still there and
  sent once the network is back; a start with the server unreachable (the list drawn, the banner); search offline;
  sign out and the account's files gone; the Flatpak on Linux (the database in its folders).
- **Risk:** data loss in the migration. **Back out:** revert; the renamed files are taken back by a one-off rename in
  the revert, or by the release before, which ignores the database.
- **As built** (what the design left open, decided as its reasoning points):
  - *One door:* `files::AccountFiles::with_disk` takes the platform's `Disk` (`vox_disk::SqliteDisk` on both apps);
    every read and write of an account's state goes through it, and the first in a run opens the database and runs
    the migration (`vox_core::migration`). Its answer holds for the run: the database, or 2.0's files.
  - *The old files are renamed, not left in place:* left, 2.0 would send the outbox a second time. Each file read is
    renamed to `<name>.migrated` once what it held reads back from the database. The migration takes whatever files
    of 2.0's shape are there at each first use, merged with the database (the outbox by each message's reference, the
    rest the file's), so it is idempotent and going back to 2.0 and forward again keeps what 2.0 wrote. A run
    without the database (a failed migration) writes 2.0's files, and two of its own for what 2.0 had none of
    (`manual-order.json`, `scheduled-here.json` in the account's data folder), which the next migration takes in.
  - *How long the renamed files stay:* through 3.x; a later release deletes them (ROADMAP.md). Going back to 2.0.0
    runs on whatever files 2.0 finds, without what moved; WORKFLOWS.md says how to rename them back, deleting the
    databases with it, as a database kept beside an outbox renamed back would send its messages a second time. A
    file 2.0.0 wrote after going back is moved at the next start too, and its copy replaces the earlier `.migrated`
    one, whose contents the database already held.
  - *The tables are one shape,* `(token, item, row)` with the store's JSON in `row`, and typed batches
    (`store::disk::Write`), rather than 6.3's columns: messages carry their words for the index, conversations
    whether they are sensitive. A field Talk adds needs no step.
  - *No list cursor is kept:* the first list after a start is a full one (`AccountList::restore` forces it), so a
    cursor from the last run is never trusted.
  - *The cached list* is the server's snapshots, without a pending field, written at most once a second while it
    changes (`driver::KEEP_LIST_EVERY`), only the rows that changed or went. Drafts, places, layouts, the outbox and
    the messages scheduled here are written when they change, as the files were. There is no write on quit: a list
    change of the last second may be lost, and is fetched again.
  - *The index holds folded words* (`palette::messages::indexed_words`, as Go To folds them), each word typed matching
    the start of a word. Go To's message mode shows what it finds beside the open conversation's messages and the
    server's, connected or not; sensitive conversations, and those not in the cached list, are left out.
  - *Messages scheduled here* (`send_later::Waiting`) are written as they change and read at start, so one posted
    while the app was closed unarchives its conversation at the next start (`follow_scheduled`).
  - *The manual order* moves into the database: Linux hands `settings.json`'s `manual_order` over once and never
    writes it again, the Mac `UserDefaults`' `manualOrder.<account>` (the bridge's `Account::manual_order`);
    both are left as they were, for 2.0.0.
  - *Conversations not open for 90 days* lose their cached messages at the first use in a run
    (`files::CACHE_KEPT_FOR`, D14); the list keeps them.
  - *A state file of a later version* is refused (`DiskError::Later`) and the run keeps to the files; a cache of
    another version, or one that will not open, is deleted and made again.
  - *Tables for later stages* (`thread_seen`, `threads`, `agent_log`) are made with the first version, so they need
    no step; nothing writes them yet. The intents' queue holds the outbox; D5's pending intents join it in 4a.

### Stage 3: read state and threads

- **Scope:** one `ReadMarker` and one `threads::Seen` per conversation in the store, the views reporting what they
  have seen; `MarkRead` from what is seen, `MarkUnreadFrom`, `MoveReadMarker` as intents; unread counts and new thread
  replies derived in the core (section 2.4) for the row, the timeline's jump button, the Threads count and the pill;
  thread replies seen kept on disk; Fix 4 on every snapshot.
- **Files:** `store/read.rs`, `threads.rs`, `timeline.rs` (`ReadMarker`), `conversation.rs`, `views.rs`;
  `shared/vox-bridge/src/timeline.rs` (no more `threads_unread` push), `threads.rs`; `mac/VoxNubis/App/TimelineModel.swift`
  (`ThreadCounts` goes), `Views/MainWindow.swift`, `Views/ThreadPane.swift`; `linux/vox-nubis/src/conversation.rs`
  (`read`, `unread`, `unread_threads`, `seen_threads` go), `threads_panel.rs`, `details.rs`.
- **Moves out of the apps:** each view's read marker and `Seen`, the Mac's `ThreadCounts`, Linux's thread count
  push (F3).
- **Tests:** `a_reply_seen_in_the_calls_chat_is_seen_in_the_main_window`;
  `a_folded_reply_passed_by_the_marker_stays_new_after_reopening`;
  `a_folded_reply_passed_by_the_marker_stays_new_after_a_restart`;
  `the_rows_thread_count_survives_a_setting_change_and_a_newer_read`;
  `the_threads_count_is_there_for_a_conversation_opened_before_its_window`;
  `a_summary_reads_up_to_its_root_only` (S2, moved); `mark_unread_from_here_holds_every_views_marks`;
  `a_read_marker_moved_elsewhere_withdraws_its_notifications_not_reactions_or_calls`;
  `a_room_fetch_with_a_higher_marker_withdraws_too`.
- **Lab, both apps:** a thread reply folded off screen, a newer message read at the foot (the row and the pill keep
  the reply); the call window's chat and the main window on one conversation (one seen); quit and reopen (the reply
  still new); Mark Unread from Here and Undo; another device reading (the notifications go within seconds with Client
  Push: the analysis's L7).
- **Risk:** medium (the read marker is PRINCIPLES.md, 2's). **Back out:** revert; the `thread_seen` table is left
  unread.
- **As built** (what the design left open, decided as its reasoning points):
  - *Where it lives:* `store::read::Reads`, inside `AccountList`, so a row is worked out from the read state in the
    same step as everything else. Per conversation: the `ReadMarker` (seen, told, the hold), the `Seen`, what was
    asked of the server and what this device told it, Mark Unread from Here's Undo (the marker and the line), and,
    while a view shows it, the open timeline's facts (`read::Held`: which messages are others' and shown, each
    thread's replies, the newest the server gave).
  - *The views report, the store decides:* `AccountDriver::saw` (the newest message on screen, the rows' keys, at
    the foot or not), `saw_thread`, `read_seen` (sends the marker for what was seen, as `MarkRead` of
    `Gesture::Seen`, half a second after the view rests, as before). Every view of the conversation hears
    `ConversationEvent::ReadChanged` and draws `AccountDriver::reading` (`OpenConversations::read_changed`, given to
    the driver with `watch_views`); a view never keeps a copy. `ConversationDriver` lost its read commands; it keeps
    `Read { marker }` for the marker writing set, which one view hands the store (`read_by_writing`).
  - *The store needs the timeline's facts* to count the jump button and the replies, and to choose the marker
    (`Held::marker_for`, `marker_before`, moved from `Timeline`). `timeline_held` takes the snapshot's items and its
    `read_to` (the newest message the server gave; none from the cache, so nothing is sent before the server gave the
    timeline anything), before the view lays the snapshot out.
  - *The row's count* is the server's, or what the open timeline leaves after a marker the server has not taken
    (`ReadMark::lowers`, as stage 1), plus the threads' replies not seen at or before the marker (`Reads::passed`),
    added rather than a floor: the server's count holds the replies after its marker already.
  - *What is kept on disk:* in `thread_seen` (item 0 per conversation), only while a reply passed by the marker is
    unseen: the `Seen`, the unseen replies by thread, and the marker this device told. It is written with the list
    (`keep_list_soon`, the changed rows and the gone ones) and read at start, so the row counts the reply before the
    conversation opens.
  - *Another device's read:* a marker that rose beyond what this device told, while no view shows the conversation,
    reads its threads too (`Seen::read_to`), as the person read them there; with a view open, the marker takes it and
    the view's own `Seen` stays.
  - *Fix 4 on every snapshot:* a list, a conversation fetched alone and an answer each give the markers that rose
    (`AccountList::take_rises`); the notifications about messages at or before them are withdrawn at once (never a
    reaction's or a call's) and the list fetched to confirm. Mark Read's own dismissals are told by the driver itself
    (`AccountEvent::Withdraw`); the apps no longer pass them on.
  - *Offline:* intents still fail at once (D5 waits for 4a). A refused or offline seen marker puts what was asked
    back to the server's, so the next `read_seen`, and every list answered (`read_seen_everywhere`), sends it again.
    Mark Unread from Here (`Action::MarkUnreadFrom`, a barrier, undone by `MoveReadMarker`) failing puts the line
    back in every view and says why.
  - *The row's Threads count* is `ConversationRow::thread_replies` on the Mac (`AccountDriver::threads_replies`), and
    the details' Threads row on Linux; a change of it alone touches the list (`AccountList::read_state`).
  - *Left out:* the threads' list, a thread's messages and replies stay fetched as before, and `threads` unwritten
    (ROADMAP.md, "Left open by stage 3"). A reply is a send (4a).

### Stage 4a: the apps' derived state into the core (timeline, details, summary)

- **Scope:** the open conversation, its `Here`, pins, typing line, unread below and details come from the store's
  views; `ConversationEvent::Changed` handled in the core (F6); the account's summary (Dock badge, top bar, archive
  badge) from `AccountSummary`; `ConversationDriver` writes into the store.
- **Files:** `conversation.rs`, `views.rs`, `pins.rs`, `details.rs`, `allowed.rs`; `shared/vox-bridge/src/{timeline,details,background}.rs`;
  `mac/VoxNubis/App/{TimelineModel,DetailsModel,Background}.swift`; `linux/vox-nubis/src/{conversation,details,window,tray}.rs`
  (the `vox-linux` tray).
- **Moves out of the apps:** Linux's view copies (`conversation`, `here`, `pins`, `participants`, `settings_seen`),
  the Mac's `TimelineModel.here` and the details' cached reads; the badge counts.
- **Tests:** `a_refused_action_updates_here_in_every_view`; `the_badge_counts_follow_the_filter_and_the_setting`;
  `the_pin_hidden_on_another_device_goes_at_the_next_list`; `one_timeline_diff_per_take_however_many_changes`.
- **Lab, both apps:** a moderator making the conversation read-only from another device (the composer goes in the
  main window and the call's chat); pins hidden elsewhere; the Dock badge and Linux's top bar count with the
  setting.
- **Risk:** medium, wide. **Back out:** revert.
- **As built** (what the design left open, decided as its reasoning points):
  - *Offline (D5), built on the intents' queue, not the outbox:* an intent whose fields show at once
    (`Action::waits_offline`, D6's attendee fields and Mark Read) whose request found the server out of reach goes
    back to wait first in its lane (`Queue::wait_for_server`), with the error that held it, its pending fields still
    held against lists (their state stays on its way, which no fetch yields to). Every intent is tried once, so each
    has its own error to give; a lane whose first intent waits for the server sends nothing more until a list is
    answered (`AccountDriver::resume_intents`), when every lane waiting goes in order. After `OFFLINE_LIMIT` from its
    first such failure it is dropped unsent (`Queue::expired`), its fields put back, and its caller hears the error,
    which the apps word as before ("the server cannot be reached"). A timer per intent, as such failures are few.
    Answer-first intents fail at once. The row's waiting look is the pending message's: a small clock before the
    row's time (before a favourite's name on its tile), "Waiting for the server" in its tooltip and for the screen
    reader, while any intent of that conversation waits for the server (`Queue::conversations_waiting_for_server`,
    `AccountDriver::waiting_for_server`, the list touched as one starts and stops waiting, the bridge's
    `ConversationRow.waiting`). Not a dimmed row or an italic name: the clock is the one sign both apps already give
    for "not yet on the server", and the row stays readable. Not built: the person's edits, deletions and reactions,
    which are the conversation's commands and not intents yet. A start without the server has no session, so an intent then
    fails at once as signed out.
  - *`ConversationDriver` writes into the store through a trait* (`conversation::ConversationStore`), which the
    account's driver attaches to the open conversations (`OpenConversations::attach`, from `watch_views`) and holds
    weakly: the views' shared state (`crate::views`) gives the store each snapshot before any view hears it, so the
    read state and the row are the store's when a view lays it out; the marker writing set; and the conversation
    stale (a refusal, a 404 from the chat, the server answering again after a failure of the connection). So
    `ConversationEvent::Read` and the conversation `Changed` carried are gone, and neither app calls `timeline_held`,
    `read_by_writing` or `stale` for the conversation's driver any more. A driver opened alone (the contract tests)
    tells no store.
  - *`ConversationEvent::Changed` is the store's:* the account's driver remembers what it last told each open
    conversation's views (`open_view`) and tells them when that changes, after each change of the list, a pin's
    notice in a timeline and the pins answered; a view opened draws the store as it opens and is told from the first
    change on. Linux's window still has its open views draw the store with each list (for what follows the window's
    own state: the call buttons, the participants' count), now from the store rather than with a conversation passed.
  - *The open conversation's view* is `store::open::OpenView` (the conversation as the list works it out, `Here`, the
    pin), not a feed with diffs: a view draws three values, and a change notice with a read is enough for them. The
    timeline's rows stay the conversation's driver's snapshots, laid out by each app.
  - *Pins* (`store::open::OpenPins`) move into the store with Linux's rule, the richer of the two apps' (the Mac's
    took `hiddenPinnedId` once, as it opened, so a pin hidden on another device stayed until it opened again): the
    list asked for when the conversation names a pin the store does not know, notices followed after it, a pin
    hidden here an intent (`Action::HidePin`, pending `AttendeeField::HiddenPin`, no Undo as Talk has no unhide).
    They are kept per conversation while a view shows it, and forgotten as the last view closes.
  - *The typing line stays the conversation's driver's:* one per conversation already, shared by its views
    (`crate::views` keeps it for a view that joins); it is the chat's signaling session's, not the account's state.
  - *Unread below* (the jump button's count) is the store's since stage 3 (`Reading::unread_below`).
  - *Linux's view copies:* `ConversationView` keeps the conversation it opened with only for while the store does
    not have it, and draws `AccountDriver::open_view` (`follow_store`); its `here`, pins, the pin hidden and the
    details panel's conversation are read from the store, and so are the participants (the header's count, the
    Participants page, Go To's members; below); `participants` and `settings_seen` are gone from the view.
  - *The Mac's `TimelineModel.here`* is told by the bridge from the store (`TimelineEvent.here`, as the conversation
    opens and as it changes), so the call's chat follows without its list row; the conversation pane draws it, the
    list row's before the conversation is open. `ConversationPane` still takes the row's `here` for that moment, so
    the call window's code is unchanged.
  - *The account's summary* is `store::summary::AccountSummary` (the count of conversations whose messages alert,
    the newest of them, the menu bar item's badge), read by `AccountDriver::summary` from the list as it shows, so
    a conversation read here leaves the Dock's and the top bar's count at once; `vox_core::background` keeps only the
    menus' words. The Mac's `Account.background()` and Linux's `tray_view` read it, and neither app counts. The ring is
    still each app's ringer, passed in (Linux's is its sound's), until rings are the store's (stage 4b). "The
    setting" the count follows is each conversation's notification level (Talk's, on every device), as the Mac's
    design has the Dock badge with no setting of its own. It is read again where the apps read the background before
    (each list, a ring, the call's stage), not fed: the menus are drawn as they open.
  - *The Archived filter's badge stays the list view's* (`ListRows::archived_badge`), not the summary's: it follows
    that view's filter and Count Every Unread, and two views (the Mac's windows) may differ. The rule that none shows
    while Archived shows moved into the view (`views::rows`), out of both apps. Both apps word it from the setting:
    "unread" while Count Every Unread is on, "need attention" otherwise (the Mac's from the take's
    `ListChanges.archived_counts_all`, as the count is the view's).
  - *The timeline's feed is a wake and a take* (D7), in the bridge where the Mac's rows are kept: a change marks the
    rows waiting and tells `TimelineEvent::Changed` once; `Conversation::take` lays them out on the main actor as one
    diff from what Swift shows (the newest snapshot's `cached`, a gap filled by any of them), so a burst of
    snapshots, read changes and line moves is one diff and the bridge's view of Swift's rows stays what Swift
    shows. The timeline's other events (the typing line, a card, Revealed) stay events, in order after the wake,
    and their take sees rows at least as new. Not a `store::feed` subscription: Linux lays its rows out in its own
    view (`rows::layout`), so the bridge is the one place that diffs; the rows, laid out from the conversation's
    driver's snapshots, are not store entities yet.
  - *The participants are the store's* (`store::participants`), per open conversation while a view wants them, as
    the pins are: Linux's header (for its count) and either app's details (for the People page, with the bans where
    the account may ban) ask (`AccountDriver::want_participants`); they are fetched where none are known, the bans
    are newly wanted, or what is known is older than `FRESH` (five minutes), and again after a
    membership notice (`MEMBERSHIP_CHANGES`: someone added, removed, promoted or demoted, seen in the open
    timeline's messages from the server or as the list's last message, so a change on another device reaches every
    view) or a change made here (`participants_changed`, after the answer, refused or not). One fetch at a time per
    conversation; one wanted meanwhile follows it and only its answer shows, so an answer that left before a change
    never shows after it. A failure is kept, worded (`failure::say`, `ShowParticipants`), for the People page; the
    count keeps what was known. Every view hears through `ConversationEvent::Changed` (the open view's `people`),
    and they are forgotten as the last view closes. Not entities on disk: they are read where shown, and Talk's
    list does not carry them.
  - *The details' cached reads are gone:* the Mac's `DetailsModel.details` is the store's conversation as the bridge
    tells it (`TimelineEvent::Details`, as the conversation opens and as what the details show of it changes), and
    its participants come the same way (`TimelineEvent::People`, with the failure), so the inspector follows a
    setting or a person changed on another device without reading the bridge again with each list (the old
    `conversation_details` and `participants` calls are deleted). A change made in the inspector shows from its
    answer until the store has it. Linux's panel draws the store's people (`Details::show_people`) on the
    conversation's `Changed`, keeping its page's scroll.
  - *Opening a conversation holds nothing the store waits for:* a cached timeline tells the store as the
    conversation opens (`ConversationStore::held`), and the store asks which conversations are open
    (`OpenConversations::tokens`); `OpenConversations::open` held its map across the opening, so a conversation
    opened from its cache hung the app. Seen on the Mac test VM at a restart with the conversation selected; the
    driver is opened with the map let go, and a second view that opened it meanwhile joins that one
    (`a_conversation_opens_again_from_its_cache`).
  - *The Mac's timeline keeps its foot across a pane* (ROADMAP.md, stage 3's leftover): a layout (the split view
    settling as the thread pane or the inspector opens or closes) moved the view about 80 points up without the
    person, and `TimelineTable.scrolled` let go of the foot on any move; it lets go only for the person's own (the
    wheel, a trackpad, the scroller, a key with the timeline focused, or VoiceOver, whose moves carry no event), as
    Linux's view does, and a place that ends at the foot (the "New Messages" line with every new message shown)
    follows it from then on.
  - *The intents' outcomes in a feed were not built* in the stage, as its scope did not name them; they were built
    with sends as intents (section 3.6, "As built").
  - *Not built in the stage:* sends as intents and the intents' outcomes in a feed, built after it (section 3.6,
    "As built").
  - *Lab, both apps (GNOME 50 VM and the macOS test VM, two lab users of their own):* a moderator locking the
    conversation from another device took the composer away within seconds in the main window, and on the Mac in
    the call window's chat too (Talk ends the call for everyone as it locks, and Linux's call window closes with
    it); unlocking brought both back. A pin hidden on another device went at the next list on both (on the Mac, it
    stayed until the conversation opened again before); a pin hidden here went at once and stayed. The Dock's badge
    and the top bar's "New Messages in N Conversations" fell by one when a conversation was muted on another device,
    and back when unmuted, at the next list; and at once when one was read here. A favourite set with the server
    out of reach showed at once, stayed for the 40 s looked at with the server's value unchanged, and went to the
    server once it answered again.
  - *Lab of the stage's rest, both apps (the same VMs, three lab users of their own):* someone added, promoted and
    removed from another device showed in the open Participants page (and Linux's header count) within three
    seconds on both, and stayed so 40 s on; a description set and a notifications level changed elsewhere showed in
    the details within seconds, and so did their reversal. Offline, a favourite and a level set here showed the
    clock (Linux on the tile and the row, the Mac on the tile once its request had failed), kept it for the 40 s
    looked at, and lost it as the changes went once the server answered. On the Mac, the inspector and the thread
    pane opened and closed with the timeline at its foot kept it there, and the wheel still left it; a sidebar saved
    at 144 points opened at 220 with its tiles two across, three from 250; the Archived badge's VoiceOver name said
    "1 unread" with Count Every Unread on and "1 needs attention" with it off. The Mac's row clock (not the tile's)
    was not seen in the lab: the VM is driven over the network the check cuts.

### Stage 4b: rings, notifications and the call manager

- **Scope:** rings, missed calls and notifications as store entities (section 8); Fix 3 (the call notification as
  the ring's source, `call_gone`, ring again) with the list and Fix 1's gate where the notifications app is missing
  (Fix 1 and 2 are built before the store, as the analysis proposes, and move in); the panel and notifications
  drawing `CallsState`; `CallManager` in the `AppStore` with today's `CallControls` and leaves; call waiting and Hold
  as its pure rules and tests (the interface for them is its own step, ROADMAP.md's call waiting).
- **Files:** `ringing.rs`, `notifications.rs`, `calls.rs`, `driver.rs`, `store/calls.rs`; `shared/vox-bridge/src/{account,notifications,calls}.rs`;
  `mac/VoxNubis/App/{Notifier,CallModel}.swift`, `Views/IncomingCallPanel.swift`; `linux/vox-nubis/src/{window,ring_notification,call_window}.rs`.
- **Moves out of the apps:** the ring's panel and notification state; `CallModel.begin`'s own withdrawal
  (`CallModel.swift:159`).
- **Tests:** the analysis's `a_call_notification_rings_and_its_removal_stops_it`, `ring_again_rings_a_known_call`,
  `a_missed_call_notification_does_not_ring`, `the_first_notifications_list_rings_nothing`,
  `without_the_notifications_app_the_list_rings`; `a_ring_stopped_by_starting_the_call_leaves_the_screen`;
  `a_call_ringing_during_a_call_rings_as_waiting`; `hold_and_answer_holds_the_first_call`;
  `an_own_unanswered_call_ending_is_not_a_missed_call` (moved).
- **Lab, both apps:** the analysis's L1 to L10 (L8, ring again, newly passing); Linux and the Mac signed in as one
  user (a call rings both, answered on one, gone from the other).
- **Risk:** medium; calls are PRINCIPLES.md, 4's. **Back out:** revert.
- **As built** (what the design left open, decided as its reasoning points):
  - *The notifications and the rings are store modules:* the account's `Inbox` is `store::notifications`, as it was
    with its rules, and the words of what it posts stay in `vox_core::notifications`. The rings are `store::calls`'s
    `Rings`, one state per conversation for its current call (`RingState`: checking, withheld, ringing, stopped here,
    elsewhere, rang out, done), so a ring leaves ringing once by whichever path comes first; the gate and the chat's
    rules stay pure helpers in `vox_core::ringing`, which the store calls. Keyed by the conversation's token within
    the account, not by `RingKey`: one ring per conversation at a time, a new call starting it again, which is what
    the call start in the key was for.
  - *Fix 3, the call notification as the ring's source* (`store::calls::Source`): `Notifications` where the
    capabilities name the notifications app's endpoints and its last fetch answered, `List` otherwise, and while a
    fetch fails, so a server whose notifications cannot be read still rings. The inbox's changes carry the new call
    notifications after the first list (`InboxChanges::rings`, with the server's time) and the conversations whose
    last call notification went (`calls_gone`). A new one is checked as a list's new call is (`Rings::notified`, then
    `checked`), for a call already rung too (Talk's ring again), never while it rings or is checked; one gone stops a
    ringing call as `Elsewhere` at once (`Rings::call_gone`), from either source. The list's new calls only become
    known with the notifications as the source, and still end rings. A ring keeps the start of its call (the list's,
    else the notification's time), so a list that sees an earlier call end, or the next call start, leaves a ring whose
    call started more than two seconds later. A call notification of a conversation the list lacks fetches it alone
    first (`AccountDriver::ring_unlisted`). The server's notification says the call's calls ring, so a list older than
    it does not hold it back as calls off.
  - *The apps draw the calls' state as a wake and a take* (`store::calls::CallsFeed`, D7), not as `CallsState` in a
    snapshot: `AccountEvent::Calls` (one outstanding), then `AccountDriver::take_calls` gives the rings stopped, the
    missed-call effects in their order (`CallEffect`: post, post again without Join as its call ends, take away as it
    is joined here) and the rings started, each ring numbered so one stopped and started again between two takes is
    both. Whether a ring sounds and whether it waits behind this client's call are read at the take. The bridge's
    `Ringing` and `RingEnded` and the core's `Ring`, `RingStopped` and `CallOver` events went with the apps' own
    withdrawals (`CallModel.begin`'s, the panel's, the menu bar item's, Linux's `start_call` and `dismiss_call`):
    Decline is `decline_call`, and starting or answering is `start_call`, which ends the ring and the missed call in
    the store. The Mac leaves a missed call as it was when its call ends (its `MissedOver` is dropped in the bridge),
    as before. Linux's `sounds` keeps the rings it drew, which the incoming call dialog closes with: what was drawn,
    not a second answer to whether it rings, which the tray and `summary` read from the store.
  - *The call manager is in the app's store, keyed by token:* `store::app::AppStore`, one per driver today (the
    driver makes it; a second account will share the first's), holds `store::calls::CallManager` behind its own
    lock, taken after a driver's state and never before. The manager has today's `CallControls`, the unconfirmed
    leaves' call sessions the driver kept (`leave_sessions`), and the call on hold. With one account it keys by the
    conversation's token, not `ConversationKey`; the key comes with the second account (section 9).
  - *The list counter is the request clock:* `CallControls::joined` takes the clock as the join came through
    (`AccountDriver::call_joined`, which both apps call), and `list_answered` the list's `Request::sent`, so a list
    that left after the join and shows no call ends it, as the counter did; `list_requested` went.
  - *Call waiting and Hold:* `CallManager::ring_look` says how a ring shows (a ring, or waiting with its offers: End &
    Answer always, Hold & Answer only while the current call is up and none is held, Decline); `answer_ending`,
    `answer_holding` (the current call held, the new one started replacing nothing), `resume` (held and current
    swapped, each with its generation; refused while a call is on its way in) and `held_over`. One held call at most.
    The take's `waiting` is `ring_look` not being a ring, `holdable` its offering Hold & Answer. Built in round 6 on
    both apps (below, "Made in round 6"): the driver's `answer_holding`, `resume_held`, `held_call`, `held_over` and
    `ring_look`; the held call's media in `vox_call::call::Call::set_held`; the dialog's, the panel's and the
    notifications' buttons, the soft ring, and the call window's "On hold: …" bar with Resume. A leave while a call is
    held gives the other accounts' "In a call" to the held call (`AccountDriver::leaving`), and Resume starts it for
    the resumed one.
  - *Lab, 2026-12-26* (GNOME 50 VM and the Mac's test VM, one user on both): L1 to L10 pass on both, L8 (ring again
    after Dismiss) newly. A call rings both and answered on either is gone from the other within 3 s; a missed call
    shows on both; Decline on one leaves the other ringing; a call started again at once after a Decline rings at once
    on both (it rang after about 50 s before, ROADMAP's item is gone); the Mac starting a call never rings Linux. L9
    needs the window a minute without the focus: a message sent sooner makes no notification, as with Talk web. A
    call during a call rings with today's look; the take says it waits, which nothing draws yet.

### Stage 5: targeted refresh on every event

- **Scope:** the planner for every source of section 4.2: the notifications' diff, a notification gone, the read
  marker's rise, call messages in a chat being read, intents' outcomes, a room's 404; the HPB's `roomlist` events if
  decision D8 says so; the budget (four rooms, then a list) and the quarter-second coalescing.
- **Files:** `store/refresh.rs`, `driver.rs`, `updates.rs`, `notifications.rs`; with D8, `talk-api/src/hpb.rs` and
  an account-level signaling session in the driver.
- **Moves out of the apps:** nothing left by then.
- **Tests:** `a_new_notification_fetches_its_conversation_not_the_list`; `five_stale_conversations_fetch_one_list`;
  `a_room_fetch_does_not_move_the_lists_cursor`; `stale_marks_coalesce_within_a_quarter_second`;
  `a_room_fetch_answered_404_removes_the_conversation`; `a_room_fetch_answered_401_signs_out_and_removes_nothing`;
  `the_polls_keep_their_intervals`.
- **Lab, both apps:** a mention from another user (the row's mention within a second of the notification);
  a conversation deleted elsewhere while another is open, with a notification about it (gone at once); with the HPB
  lab (`--hpb`) and D8, a rename elsewhere.
- **Risk:** low to medium (more requests if coalescing is wrong: watch the request counts in the log on the lab).
  **Back out:** revert.
- **As built** (what the design left open, decided as its reasoning points):
  - *The planner is pure and owns its timer's deadline* (`store::refresh::Refresh`): `mark(key, at_once, now)`,
    `plan(now)` giving the rooms to fetch alone, or a list, and the time to plan again, `woke` when the driver's one
    timer fires, `back` when a fetch comes back (due again at once where it was marked meanwhile). Marks gather from
    the first for `GATHER` (250 ms); a mark of the conversation open in the main window is due at once, and takes
    what gathered with it. More than `ROOMS_AT_MOST` (four) due together plan one incremental list and nothing on its
    way; the list's own single flight follows a list on its way. The open timeline's own marks are due at once
    (whichever view shows it is being looked at); the ring's chat's only where it is the open one.
  - *The notifications' diff names the conversations* (`InboxChanges::stale`): added after the first list, or gone,
    each once per list. Not one dismissed here (Mark Read takes it from the inbox first), nor one a read marker
    settled (`Inbox::settled_by_read` remembers them until the server drops them): the snapshot that showed the
    marker had the conversation. A call's for a conversation the list lacks is fetched for its ring
    (`ring_unlisted`), and an alert's for one the list lacks is fetched before it is posted (`post_unlisted`, a
    second at most, so it is titled with the conversation's name rather than the server's subject), neither through
    the planner, which would fetch it a second time.
  - *Client Push's notification event fetches the notifications alone* (`updates::Schedule::push_event`), so the
    list keeps its 30 s timer; an activity event still fetches the list, as it names nothing either and Talk sends one
    at a call's end.
  - *Paths replaced:* the list fetched after a ring the server stopped (`ask_ring`) and after these changes made
    outside the intents, in both apps: a scheduled message changed or cancelled, someone added, the history cleared
    (a full list before), a message forwarded (each conversation marked: a few fetched alone, more as one list), a
    conversation started or joined (its answer is the snapshot), asking for help in a breakout room (its answer is
    applied); Linux's room settings, whose answer or mark already was. Breakout rooms made, started or stopped still
    fetch the list: they change several conversations at once.
  - *The ring's chat marks too* (`AccountDriver::chat_arrived`): a call's end read there, or someone else's message
    while the list has it archived, as the open timeline's messages do.
  - *Request counts, the lab's Apache log* (one Linux app, no conversation open, Client Push, four minutes: a
    mention, a message in a one-to-one, that one read on another device, five mentions in five conversations at
    once, a conversation deleted elsewhere with a notification about it, a group message without a mention): before
    (develop 1b0b345) 34 requests and 140 KB, 12 lists, 7 notifications lists, no conversation alone; after, 31
    requests and 118 KB, 9 lists (eight on the timer and one for the five), 6 notifications lists, 5 conversations
    alone. Before, each notification event fetched the list beside the notifications, and a list on its way fetched
    another after it, three in one second once. The status, read after each list, fell from 13 to 10.
  - *Lab, Linux (GNOME 50 VM, three lab users of its own, Client Push):* a mention's row showed its @ together with
    the notification, both within 2 s of the message (the conversation fetched alone the second the notifications
    came), and a read on another device took it away within 2 s; a conversation deleted elsewhere, with a mention
    and an invitation from it shown, left the list within 2 s while another stayed open (before, at the next full
    list, up to five minutes); five conversations mentioned at once showed their @ within 2 s from one list and no
    conversation alone, and read elsewhere lost them the same way. Each held for the 40 s looked at, the list's timer
    at its 30 s throughout.
  - *Lab, the Mac (the macOS test VM, the same users, Client Push):* the same rows passed: a mention's row came to
    the top unread within 1.5 s, the conversation fetched alone in the second the notifications came, and a read
    elsewhere took it away as fast; a conversation deleted elsewhere left within 1.5 s while another stayed open;
    five mentions at once came from one list and no conversation alone, and so did their reads elsewhere. Each held
    for the 40 s looked at.
  - *D8 stays (a)* (section 12): no account-level signaling session, so a rename elsewhere still waits for its
    system message in an open conversation, the 30 s list, or the 5 min full list where it posts none.

### The threads stage: threads in the store

- **Scope:** the Threads list, a thread's messages and replies as the store's (`store::threads`); the `threads` table
  written and read, so the list shows from the cache at a start without the server; renaming a thread and its
  notification level as intents with tickets, shown at once; both apps reading it (Linux's Threads list and thread
  page in the details panel, the Mac's Threads popover, its thread pane and the toolbar's Threads count). A reply in a
  thread is a `Send` of the messages lane (section 3.6).
- **Files:** `store/threads.rs`, `store/intents.rs`, `driver.rs`, `driver/threads.rs`, `files.rs`, `conversation.rs`;
  the bridge's `threads.rs`; Linux's `threads_panel.rs`; the Mac's `ThreadPane.swift`.
- **Tests:** `the_list_shows_from_the_cache_until_the_server_answers`;
  `a_failed_fetch_is_said_and_what_was_known_stays`; `a_rename_shows_at_once_and_the_answer_is_the_servers_word`;
  `a_refused_rename_shows_the_servers_title_again`; `a_level_shows_at_once_and_a_newer_one_wins`;
  `the_timeline_moves_a_thread_up_and_a_page_takes_its_messages`; `the_caches_runs_seed_a_page_and_fetch_nothing`;
  `a_page_wanted_after_the_timeline_came_shows_what_it_held`; `what_failed_is_asked_again_once_where_a_view_still_wants_it`;
  against a fake server, `a_rename_and_a_level_show_at_once_and_a_refusal_shows_the_servers_title_again` and
  `a_start_without_the_server_shows_the_threads_as_last_kept`.
- **Lab** (2026-12-26, GNOME and the Mac's test VM, as sb-ann in S5 G1): the Threads list and a thread's pane from
  the cache with the server cut after the connection, the failure said under the list and the pane, and both
  filling in once the server answered; a rename and a level shown at once with the server slowed by 4 s, then the
  server's echo; a rename refused (sb-ann demoted while it was on its way) showing the server's title again with the
  core's words; the participants kept across a restart; the Mac opening a conversation picked at the start with no
  "opening failed"; Linux's account foot before the first connection; a message pinned a second after posting with
  its mark.
- **As built** (what the design left open, decided as its reasoning points):
  - *One `Held` per conversation a view wants the threads of or a timeline shows* (`store::threads::Threads`), so a
    list or page wanted after the timeline came starts from what it holds: the list as the server
    last gave it (`threads::ThreadList`, the 50 with the newest activity), whether it is the cache's or this run's,
    one fetch at a time with another after it where one was wanted meanwhile (only its answer shows), and the pages
    of the threads a pane shows. Views draw `ThreadsView` and `ThreadPage` and hear `ConversationEvent::Threads`
    (the bridge's `TimelineEvent::Threads`), so a call's chat and the main window draw one list.
  - *The list is fetched each time a view wants it* (the popover opening, the Threads page shown), and followed
    between fetches by the open timeline (`Threads::timeline`): a reply moves its thread up and counts, a thread
    started shows, a rename retitles it. A failed fetch is said under the list, and what was known stays. Once the
    server answers again (the connection banner goes), a list or a page an open view wants whose fetch failed is
    fetched once more (`Threads::retry_failed`), so neither waits for the person to reopen it.
  - *A thread's page shows the timeline's messages first:* what the conversation's timeline holds of the thread,
    its cached runs too, until the newest page (`thread_history`, 100) and the thread itself (`Client::thread`, its
    title, count and level) answer; older pages as the person scrolls. A message of the thread that comes or changes
    in the timeline has the newest page fetched again (an edit or a reaction a page holds); the cache's runs fetch
    nothing. A page goes once no view shows its conversation, or the pane closes.
  - *Kept on disk:* each conversation whose list changed is written with the list's batch (`keep_list_soon`, at most
    once a second), replacing what was kept of it, at most 50 threads. It goes with the conversation when the list
    drops it (`Write::Unlisted`), and with the cache.
  - *Rename and level are intents* (`Action::RenameThread`, `Action::SetThreadLevel`), each a `pending::Field` over
    the server's value on the list's clock: shown at once in the list and the page, gone once the answer (the
    thread) or a fetch that left after it is in. A newer one of the same thread replaces one not yet sent. A refusal
    drops it, so the server's title or level shows again; Linux says why in a toast, the Mac under the list or in
    the pane, each with the core's words.
  - *Offline (D5):* the level waits for the server as the conversation's own level does (it is the person's own); a
    rename fails at once, as a title everyone sees is not replayed minutes later. Neither has an undo (no app offers
    one; the bell and the rename field are where the person changes it back), and neither survives a restart.
  - *The rename's own checks stay in the views* (`Here::rename_thread`: who may, a title that differs, fits and is not
    empty), so a title the core refuses never becomes an intent.
  - *The bridge's thread calls are the store's:* `Conversation::want_threads`, `threads`, `want_thread`,
    `unwant_thread`, `older_thread` and `thread_page`, `Account::rename_thread` and `set_thread_level`, with no
    fetch of its own. A reply is a `Send` intent; starting a thread is a direct write (ROADMAP.md, "Left open by sends as intents").
  - *A conversation fetched alone runs the rings' list rules* (`Rings::fetched_alone`, left open by stage 5): a call's
    start in it is checked before it rings, and its end stops the ring and tells a missed call, without waiting for
    the next list. Nothing before the first list, which rings nothing. Test:
    `a_conversation_fetched_alone_runs_the_lists_rules`.
  - *Participants are kept across a restart* (left open by stage 4a): each answer replaces the conversation's rows in
    the cache's `participants` table (bans are not kept), and a view that wants them before any answer this run is
    drawn from what was kept (`OpenParticipants::cached`), the server's answer replacing it. The cache's version is
    2 for the table, so a cache of version 1 is dropped and made again once, as any cache of another version is. Tests:
    `what_the_disk_kept_shows_until_the_server_answers`,
    `a_start_without_the_server_shows_the_participants_as_last_kept`. A fetch that failed while a view wants them is
    made once more when the server answers again (`OpenParticipants::retry_failed`), as the threads' is.
  - *Linux's account foot before the first connection* (left open by stage 2): the name of the account kept from the
    last run, and its picture as last fetched, kept as a file in the account's cache folder
    (`AccountFiles::own_picture`, written once fetched, gone with the cache). Test:
    `keeps_the_own_picture_for_a_start_without_the_server_and_forgets_it`.
  - *The Mac opens a conversation once the account connects* (left open by stage 4a): a conversation picked, or
    selected at start, before the session exists waits for `AccountModel.connected` and opens then, so nothing asks
    the bridge before (the "timeline: opening failed" logged about 80 ms after the credential was read). An opening
    that fails once connected says why in the problem bar, and the next connection tries again.
  - *Left:* see ROADMAP.md, "Left open by the threads stage".

### The accounts stage: N accounts in the core

- **Scope** (section 9): one `AppStore` per app run holding every account's driver, each with its own database pair,
  request clock and refresh; the call manager keyed by `ConversationKey`; the merged list with the account filter as a
  parameter and each row carrying its account; intents reaching their own account's lane; `Here` per conversation
  key; one place answering "is this message mine" across accounts; status and Talk's settings for all accounts as
  fan-outs; both apps working with one account through it. No add-account interface, labels or filter interface.
- **Files:** `store/app.rs`, `store/identities.rs`, `store/views.rs`, `store/feed.rs`, `store/summary.rs`,
  `store/calls.rs`, `calls.rs`, `list_filter.rs`, `driver.rs`, `files.rs`, and every view that told one's own messages
  by the session's user (`rows.rs`, `timeline.rs`, `threads.rs`, `composer.rs`, `reactions.rs`, `arrivals.rs`,
  `reading_place.rs`, `ringing.rs`, `store/read.rs`, `store/refresh.rs`); the bridge's `conversations.rs`,
  `background.rs`, `settings.rs`, `timeline.rs`, `threads.rs`; Linux's `window.rs`, `conversation.rs`,
  `preferences.rs`, `message.rs`. Swift is unchanged.
- **Tests:** against two fake servers in one app store (`driver/accounts.rs`):
  `the_merged_list_holds_both_accounts_and_the_filter_narrows_it`,
  `an_intent_on_one_account_never_reaches_the_others_server`,
  `the_status_for_all_reaches_both_and_names_the_one_that_failed`,
  `the_call_manager_keys_calls_by_conversation_across_accounts`, `mine_holds_across_both_identities`,
  `one_accounts_refresh_does_not_mark_the_others`; on disk, `two_accounts_are_held_at_once_and_come_back_after_a_restart`
  (`vox-disk`); pure, `the_call_manager_keys_by_conversation_across_accounts`,
  `the_summary_of_two_accounts_adds_their_counts_and_follows_the_filter`, and the identities' own.
- **Lab:** (2026-12-26, Linux in a GNOME VM as sb-ann and the Mac's test VM as sb-ben, on the lab's
  Nextcloud 35.0.4 with Talk 25.0.10): each app's 2.1 build signed in through Login Flow, then this build started on
  its database, with the list, unread counts, favourites and "You:" as the 2.1 build showed them; a favourite and its
  reverse (Linux); reading a conversation and Mark as Unread, the Dock's badge following (Mac); a message each way,
  each then deleted by its author, the menus offering Edit and Delete on one's own alone; a call rung each way,
  declined, then answered and hung up; the person's status through the fan-out and an agent's `set_status` through
  Act on both apps, each checked on the server and set back; a sign-in from scratch, which writes `accounts.json`.
  Each action screenshotted at once, again after about 40 s, then reversed.
- **As built:**
  - *The `AppStore` holds its accounts weakly.* Each platform owns its account's driver (the bridge's `Account`,
    Linux's window), and the driver holds the app store, so the app store keeps a weak handle (`WeakDriver`) per
    account key, in the order they joined. A driver joins as it starts from a kept account, connects or signs in, and
    leaves as it signs out or the server signs it out; its identity goes with it. Locks: a driver's state first, the
    app store's after, never the other way. `AccountDriver::new` makes an app store of its own, one per app run with
    one account; `AccountDriver::in_app` joins a given one, as the tests' two accounts do.
  - *Accounts on disk:* `accounts.json` lists every account kept by a sign-in (one kept by 2.x is read from
    `account.json` until then), and `account.json` stays the first, so a 2.x build and the database migration read
    what they always did. Each account's database pair is under its own key;
    forgetting one account drops its pair, its folders and its line, and forgetting the last one is signing out as
    before.
  - *The call manager is keyed by `ConversationKey`* (`store::calls::CallManager`, `calls::CallControls`): this
    client's call, its leaves and its rings carry the account. A list from one account reconciles only that
    account's call and leaves. The apps reach their account's part by token through `calls::AccountCalls`, which
    answers `busy` for a call on any account.
  - *The merged list* is `AppStore::rows`: each account's rows by `views::account_rows`, merged per section by the
    order's own comparison (archived matches last while searching), then the accounts' join order, then each
    account's place; Manual keeps each account's own order, accounts in join order. Rows carry their
    `ConversationKey`, and the feed's diffs are keyed by it, so two accounts' conversations of one token stay two rows.
    `ListView::accounts` (`list_filter::Accounts`, all or one) narrows it, and changing it starts the filter's rows
    anew. The bridge maps the keys to tokens for Swift (`KeyedRow`), which shows one account.
  - *The summary follows the filter:* `AppStore::summary(&Accounts)` adds the accounts' counts, opens the newest
    counted conversation of any account, and badges a ring on any account or this client's call. The Mac's menu bar
    and Dock and Linux's top bar take it for all accounts.
  - *Intents on the app store* (`AppStore::act`, `act_and_wait`) go to the driver of `Action::account`; with that
    account not signed in nothing is queued anywhere and the caller hears signed out.
  - *`Here` is asked by key* (`AppStore::here`, `AccountDriver::here`): the store's conversation with its own
    capabilities, none for a conversation another account holds. The bridge's message menu, private reply, thread
    rename and Go To's breakout rooms ask so, and Linux's view as it opens; Linux's view follows the store after.
  - *Identities* (`store::identities`): `Identities` holds each signed-in account's user and cloud id; `Own` is what
    one account's views ask. `is_mine` (the timeline's own side, New Messages, unread, the list's "You:", arrivals,
    rings) holds one's user and one's other accounts' cloud ids as `federated_users`; `is_account` (editing,
    deleting, the read state's ticks, a thread's first author, Mark Unread) is this account's user alone, as only it
    may change its messages.
  - *Fan-out* (`AppStore::set_status`, `set_talk_setting`): one intent per account in that account's lane, run
    together, with one outcome (`FanOut`) naming the accounts sent to and those that failed with their errors. The
    status skips accounts with a lasting override, without a session, or whose server has no statuses; a Talk
    setting skips servers that lack it (Unarchive on New Messages before Talk 25.0.6, read status and typing privacy
    where Talk has neither), and the attachments folder goes to one account only. The person's status on both apps and
    the Talk settings in Settings go through it; Linux's first-archive question sets its own account's alone, and
    an agent's `set_status` goes to every account as the person's does. Nothing writes on observing, so a status set
    elsewhere stays until the next one set here.
- **Left:** nothing of this stage; what more than one account leaves is in ROADMAP.md, "Left open by 3.0.0".

After the store, in ROADMAP.md's order: MCP's Read and Act on the intents (section 10), then more than one account
(section 9), whose core is the accounts stage above.

## 12. Decisions

**Decided by the maintainer on 2026-12-25: every recommendation below, D1 to D14.** The options are kept for the
reasoning.

| # | Decision | Options | Recommendation |
|---|---|---|---|
| D1 | The persistence layer | (a) SQLite; (b) JSON files as today; (c) a pure-Rust key-value store (`redb`) | (a): one transaction for an intent and its fields, writes of what changed, offline search with FTS5, an offline start in a few queries (section 6.1) |
| D2 | Which SQLite | (a) compiled in (`bundled`) in a crate of its own, outside the portable core; (b) the system's library | (a): one version and FTS5 everywhere (PRINCIPLES.md, 11); every package compiles C already; the core's portability check stays as it is |
| D3 | How many databases | (a) per account, one that must survive (data) and one that may go (cache); (b) one for the app with an account column | (a): signing out deletes files; the OS may empty the cache without losing what was typed; several accounts stay apart |
| D4 | The app's settings | (a) `settings.json` stays a file; (b) into SQLite | (a): app-wide, small, read at once by both apps' preferences, and readable by a person; the store's one layer is for the account's state |
| D5 | State intents while offline | (a) fail at once, as today; (b) shown pending and kept in memory up to 10 minutes or the run; (c) kept on disk across restarts | (b): the person's change shows and goes when it can; on disk, an archive replayed hours later would fight what was done elsewhere meanwhile. Sends stay on disk (PRINCIPLES.md, 1). Edits, deletions and reactions: (b) too |
| D6 | Which intents show before the answer | (a) attendee changes (favourite, archive, important, sensitive, levels, tags, read marks) at once, room settings and participants after the answer; (b) all after the answer | (a): what is the person's own shows at once; what a moderator changes for everyone is refused often enough to wait for |
| D7 | The feed's shape | (a) a wake, then a take of diffs from what was delivered; (b) pushed change sets in order | (a): coalesces by itself, no queue to grow, the same for Swift and GTK (section 7) |
| D8 | The HPB's room list events | (a) not in 3.0; (b) an account-level signaling session where the HPB runs, for `roomlist` events | (a) for 3.0: a second always-open connection costs battery, and the events miss attendee changes and messages; measure its cost on the HPB lab before (b). Kept by stage 5: what the events would bring sooner (a rename or a lobby change that posts no message, a conversation one was added to or removed from without a notification) is rare, the planner already fetches what the notifications name, and an HPB-only path would make the two kinds of server differ. The measurement (the session's keepalives and reconnections over a day on the HPB lab, against the requests it saves) is the next step, in ROADMAP.md |
| D9 | Sensitive conversations | (a) cached as today, left out of the search index and of agents; (b) not cached at all | (a): the cache is what makes them open at once; Talk's "sensitive" hides previews, it does not forbid keeping |
| D10 | 2.1's "A cached conversation list" on Linux | (a) built in the store's stage 2 for both apps; (b) built on files in 2.1 | (a): built once, on the layer that stays, and the Mac gets it too |
| D11 | The non-person writes | The list in section 5 | Confirm it; anything not on it is a bug. Stage 0 added two the apps already made, accepted 2026-12-25: sending a message reads the conversation (`ReadAfterWriting`), and a joined call's own session (`CallSession`) |
| D12 | Rings | (a) from the server's call notification where the notifications app runs, the list elsewhere; Decline local; (b) the list always | (a), the analysis's Fix 3: Talk's own clients' way, with `silentFor`, ring again and the lobby for nothing. "Decline everywhere" (deleting the call notification) stays local, as the analysis recommends |
| D13 | A paired federated conversation's row | (a) the person's choice per pair, the host's copy by default; (b) always the host's | (a), after the probe ROADMAP.md asks for |
| D14 | Old messages in the cache | (a) as today per conversation, and a conversation not opened for 90 days loses its messages; (b) kept until signing out | (a): the cache stays small on a laptop open all day |

**Made in the accounts stage (2026-12-26),** each where the design left it open; the maintainer may change any:

| # | Decision | Options | Made |
|---|---|---|---|
| D15 | Who owns an account's driver | (a) the platform, the `AppStore` holding weak handles; (b) the `AppStore` | (a): the driver holds the app store for the call manager and the identities, so a strong handle back would be a cycle; each app already owns its driver |
| D16 | An account's lasting status override | (a) in memory in the `AppStore` until the settings page exists; (b) in `settings.json` from the start | (a): no interface sets it yet; it goes on disk with the per-account settings of the next round |
| D17 | Talk's settings for all | (a) to every account whose server has the setting, the attachments folder to one; (b) to all, failing where a server lacks it | (a): SPEC.md, "Settings unified": a server without a setting shows less rather than failing |
| D18 | The merged list's order across accounts | (a) the order's comparison, then the accounts' join order; (b) one account after the other | (a): one list, as the design's merged view; Manual is per account, so it keeps each account's own order, accounts in join order |

**Made in the accounts UI round (2026-12-26),** each where the design left it open; the maintainer may change any:

| # | Decision | Options | Made |
|---|---|---|---|
| D19 | Where an account's label, colour and lasting status are kept | (a) `settings.json`, by the account's key; (b) the account's database | (a): read before the account's database opens (the list's labels at once), and with the app's other settings, which round 5 unifies (D4) |
| D20 | The default label | (a) the server's theming name, else its host's distinctive part (a host too long for a label cut after the start another account's host shares), the user's first name on a shared server; (b) the host always | (a): the design's; the theming name is "Nextcloud" on most servers, so the host stands in there; two long hosts alike in their start would otherwise both show that start, and two candidates still alike take the host's name in full, then with its port (an IP address is never cut) |
| D21 | The colours | (a) GNOME's accent palette, matched by the Mac's system colours, in an order that puts far colours first; (b) any colour | (a): each platform's own colours, the same names on both, the one offered the first unused |
| D22 | A label on a GNOME notification | (a) after the title, "Design review · Work"; (b) a line of the body | (a): GNOME notifications have no subtitle; the title is what shows in the banner and the list |
| D23 | Rings and sounds with two accounts in one conversation | (a) keyed by token: once; (b) by `ConversationKey`: twice | (a) until the pairs (D13): two rings for one call would be wrong, and a token in two accounts is the federated case |
| D24 | Sign Out with more than one account | (a) Remove per account, in its settings; Sign Out only with one; (b) Sign Out of all | (a): signing out of everything at once is rare and drastic; removing the last account is signing out |
| D25 | The account menu's picture and status line | (a) the first account's, the status set there going to all; (b) one line per account | (a): one status for all (the design); each account's own is its settings' lasting override |
| D26 | Go To's message search, the people the server finds, and the MCP tools | (a) the first account's alone; (b) every account's, each result naming its account | (b): what is looked for may be on any account, and each result opens, or is written to, on its own (D43) |
| D27 | The account filter and the counts | (a) the top bar's or Dock's count follows the filter, notifications come from every account (Linux), Focus takes the banners too (the Mac); (b) all follow the filter | (a): a filter chosen by hand is a view of the list; a Focus is a choice to be left alone, as Apple's filters work |
| D28 | How the Mac's Swift names another account's conversation | (a) its token with its account's key after it, routed by the bridge; (b) every Swift call site given its account's `Account` | (a): Swift's 200 uses of a row's token stay as they are, the routing is Rust's and tested on Linux, and one account names nothing new; the system's names are `ConversationRef` |
| D29 | A label in a Mac notification | (a) after the sender's or the group's name ("Alice · Work"); (b) the subtitle | (a): a communication notification shows no subtitle on macOS 27, as the lab showed; it is the GNOME form too |

**Made in round 5 (2026-12-26),** each where the design left it open; the maintainer may change any:

| # | Decision | Options | Made |
|---|---|---|---|
| D30 | Where an agent's lasting allowance (Always Allow) is kept, and by what | (a) `settings.json` (`aiAgentsAllowed`), by the name the agent's client gives; (b) the store's `agent_log` table, by the run's agent number | (a): it must outlive the run, which the agent's number does not, and the AI Agents page reads the settings already; the name is unchecked, which the main switch already trusts (SECURITY.md) |
| D31 | Do Not Disturb asked together with a status message | (a) one question of the first kind, every time, no Always; (b) Always offered, remembering Do Not Disturb alone | (a): the message is words others read, asked every time, and one button that half remembers would be hard to read; once allowed, only the message is asked |
| D32 | How an agent's message to Note to self goes without the dialog | (a) queued with `confirmed_by_person` set, as an allowed Do Not Disturb is; (b) a rule in the store's `needs_confirmation` on the conversation's kind | (a): the store keeps one rule for an agent's writes (held until released), and the release names why in `mcp::act`; the store's action does not carry the conversation's kind |
| D33 | Which accounts show "In a call" while this client is in a call | (a) the status for all's accounts but the call's own (Talk sets it), each showing online or away, with Talk's own predefined `call` message; (b) every account, whatever its status, with a message of Vox Nubis's own | (a): what Talk does for the call's own account, so the accounts agree; a chosen busy, do not disturb or invisible says more and stays; Talk's message is the one its clients render, and names no account |
| D34 | When the earlier status comes back | (a) as the call is left (and on quitting), only where the account still shows busy with `call`; (b) always; (c) kept on disk to put back after a restart | (a): "only if nothing changed it meanwhile" (the design), which the server's own status tells without a record of who changed it; on disk would put back hours later over what was set since |
| D35 | The account menu's status line with more than one account (D25 left it the first account's) | (a) the first account that takes part in the status for all, and each account that differs by its label ("Online · Work: Away"); (b) one line per account | (a): one status for all is the design, and a difference (set elsewhere, or an account's own) is what the person needs to see; the picture and name stay the first account's (D25) |
| D36 | Where the Mac shows In a Call on Every Account | (a) in Settings, Accounts, under each account's details; (b) General | (a): Linux has it on Preferences' Account page, with the statuses; the Mac's Accounts tab has no place for the app's own rows outside an account's form |
| D37 | Which of Talk's settings are one for all, and the app's value | (a) read status, typing and Unarchive on New Messages, the app's value the one last set here, else the first account's; (b) the first account's always | (a): the app's value is the preference (the design); a change made in Talk Web on the first account is "changed elsewhere", not a change for all |
| D38 | When an added account takes the app's values | (a) once, as it first connects after the person added it, with a notice and Undo; (b) at every connection | (a): adding is the person's action (the design); at every connection it would fight a change made elsewhere |
| D39 | How a value changed elsewhere shows | (a) the row keeps the app's value and says "Differs on Work" beneath; (b) the row shows a mixed state | (a): one value for all stays readable, and the next change made here goes to all |
| D40 | How the MCP tools name an account | (a) its key (`user@server`) in every answer and an optional `account` argument, the first account holding a token when none is given; (b) tokens prefixed with the account | (a): agents written for one account keep working, and the key does not change when the person relabels an account |
| D41 | Go To's members seen | (a) by account and token; (b) by token | (a): two accounts with one token (a federated pair) have members of their own, and a person on one server is not the same user id on another |
| D42 | Message mode's server search with more than one account | (a) every account's server at once, a page each, and the next page of each with more as the list nears its end; (b) one account at a time | (a): one list of results, ranked as they come, and no account waits behind another's slow server |
| D43 | Whose account a person or a message Go To found is | (a) the account it was found on: a person is written to as it (the Mac's `PersonDraft.account`), a message's Reply Privately goes from it, Conversations with someone lists that account's; (b) the first account | (a): a user id is a user on one server, so the same id on another account's server may be someone else |

**Made in round 5b (2026-12-26),** each where the design left it open; the maintainer may change any:

| # | Decision | Options | Made |
|---|---|---|---|
| D44 | Where the person's choice of a pair's copy is kept | (a) `settings.json` (`pairs`), by the pair's origin (its host and token there); (b) each account's database | (a): read before any account's database opens, as the labels are (D19), and the origin names the pair whichever account lists it first |
| D45 | Which copy shows where none was chosen | (a) the host's, else (a third server's conversation) the first account's; (b) always the first account's | (a): D13's, and the host's copy has everything a proxy lacks (favourites, archiving, read status) |
| D46 | A filter or a Focus that leaves the chosen copy's account out | (a) the copy of an account it keeps shows; (b) the pair is hidden | (a): the conversation is that account's too, and a filter or Focus on it would otherwise lose a conversation it is in |
| D47 | How a pair's alerts are told once | (a) each copy's server alerts what it alerts, and a message alerts once, the first copy to tell it posting; (b) only the shown copy alerts | (a): the copies' servers alert differently (the host by its level, a proxy only the mentions of its own identity), so (b) would lose a mention of the other identity, or every message where the proxy's copy shows |
| D48 | Which reads reach the other copies | (a) every read marker moved forward (`MarkRead`, the person's and what was seen), to copies behind it; (b) Mark Unread too | (a): reading once is what the design asks; Mark Unread is the person's choice on the copy they see, and the quiet copy counts nothing anyway |
| D49 | Where the copy is chosen | (a) the conversation's menu, Read and Write As, its accounts by label; (b) the details pane | (a): a choice made rarely, beside the conversation's other states (its notifications); the composer's placeholder already names the account |
| D50 | How one's other identity's message shows | (a) one's own, on the trailing side, its account's label before the time (Linux) or over the bubble (the Mac, whose bubbles show no time), no read mark; (b) another person's | (a): the design's; the read mark is the account's own messages', which the other identity's are not |
| D51 | How a Focus filter and the filter chosen by hand combine | (a) the Focus narrows the hand's choice: its account where the Focus keeps it, else the Focus's accounts, and the hand's choice is back when the Focus ends; (b) the Focus replaces the hand's choice, which stays changed after | (a): a Focus is for its time, as Apple's filters are, and the person's own choice is not lost to it |
| D52 | What a Focus filter hides | (a) the other accounts' rows, their part of the Dock's count, their banners, rings and missed calls, the accounts staying connected; (b) their rows alone, as the filter chosen by hand | (a): a Focus is a choice to be left alone (D27), as Mail's and Calendar's filters quiet the badge and the banners too; connected, the list is current when it ends |
| D53 | How the sidebar shows a Focus filter | (a) the list titled with its accounts' labels, with Show All, which leaves the Focus out until it changes; the Accounts picker keeps the hand's choice; (b) nothing shows it | (a): a list missing accounts with no word of why reads as a fault; Show All is the way out the hand's filter has too |

**Made in round 6 (2026-12-26),** call waiting and Hold, where the design left it open; the maintainer may change any:

| # | Decision | Options | Made |
|---|---|---|---|
| D54 | A held call's video | (a) each receiving connection paused through the HPB (`selectStream`, `video` false, where it has `update-sdp`), and what arrives dropped before decoding, peer to peer too; (b) its subscriptions closed through the HPB | (a): the media server stops sending video either way, which is the bandwidth and the battery; Resume is one message per connection rather than a new offer per participant, so the tiles come back at once. The audio still arrives (small), dropped undecoded |
| D55 | How a waiting call sounds | (a) one short sound once (the message sound; the system's Tink on the Mac); (b) the ringtone, softer, looping; (c) nothing | (a): neither app's player has a volume per sound, a loop over the call's audio would drown it, and the dialog or panel stays while it rings |
| D56 | The held call when the current one ends | (a) it stays held, its window back with On Hold and Resume; (b) it resumes by itself | (a): resuming by itself would unmute the person to others without their act (a write from watching state); FaceTime and Teams keep it held too |
| D57 | The held call's devices | (a) the microphone, the speakers and the camera let go, opened again at Resume; (b) kept open, their frames dropped | (a): the microphone's and the camera's indicators would say Vox Nubis listens and looks while it does not, and open devices cost the battery; opening again takes a moment at Resume |
| D58 | Joining the held call's conversation | (a) it is Resume; (b) a second call in the same conversation | (a): one call per conversation; the header's Join and a ring of it bring the held call back |

**Made after 3.0.0 (2026-12-27),** for what rounds 5b and 6 and the accounts UI round left open; the maintainer may
change any:

| # | Decision | Options | Made |
|---|---|---|---|
| D59 | The label on a federated pair's quiet copy's notification | (a) the shown copy's, whose conversation it opens; (b) the telling copy's own | (a): which copy tells first is a race between two servers, so (b) would change from one message to the next, while the row, the header and what opens say the shown copy's account |
| D60 | A conversation open as a Focus starts that hides its account | (a) it stays open, its row gone from the list; (b) it closes | (a): as with the filter chosen by hand; a Focus that starts on a schedule must not take away what the person is reading or writing, and its banners, rings and count are quieted all the same. What is opened next comes from the accounts shown |
| D61 | A conversation dragged among another account's rows in Manual order | (a) it stays where it was, and the app says why; (b) one Manual order across the accounts | (a): each account keeps its own order in its own database (D18), which an account removed takes with it; one order across accounts would be an app-wide order to keep beside them, for a list that is mostly sorted by activity. Next to a row of its own account it moves, so the end of an account's rows can be reached on the Mac |
| D63 | A held call's conversation: its call bar, header and row | (a) a call state of its own, On Hold, from the call manager (`CallManager::buttons`, `call_mark`): the bar says the call is on hold with Resume, the header's call button is Resume and its subtitle "On hold", the row's call mark a pause; (b) Join, which resumes it (D58) | (a): Join says one is not in the call, while one is, muted; the state is the core's, so both apps say it alike, and every path that still joins it is Resume (D58) |
| D62 | A message dragged onto another account's conversation | (a) not taken, and the app says why; (b) forwarded as the other account, its text and files downloaded and uploaded again | (a): Talk forwards within one server (files are shared from the account's own files); (b) would be a new kind of sending, copying files across servers, for a drag |
