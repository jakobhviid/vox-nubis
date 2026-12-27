# ROADMAP

What is left: what is still to build, to check and to decide. There is no TODO.md and there are no stray TODO
comments. What is built is described in SPEC.md, ARCHITECTURE.md, DESIGN.md and `docs/parity.md`; how it was built
and checked is in git's history. An item goes from here once it is done.

How it is organized:
- **Now:** the way to the next release.
- **To build,** by area. Each item starts with where it applies: (both), (Linux), (Mac) or (lab).
- **To check,** by what the check needs (a VM, real hardware, a screen reader, a person): built, not yet seen there.
- **Watch for:** seen once or twice, not explained, not reproduced.
- **Waiting for the maintainer:** decisions of taste, and what only the maintainer does.
- **Parked on purpose.**

Older docs and code comments name finished milestones and steps: M0 the foundation, M1 the API and the lab, M2 chat
and calls on GNOME, M3 chat on the Mac, M4 calls, M5 audio processing. M3's steps: 1 the Mac's setup, 2 the core
made ready for a second app, 3 sign-in, 4 the main window and the sidebar, 5 the timeline, 5a the design pass for
macOS 27, 5b Go To and the keyboard areas, 6 the composer, 7 the menu bar, 8 the rest of the chat (details, sheets,
polls, threads, breakout rooms), 9 the app icons and Settings, 10 running in the background, 11 notifications, 12
calls, 13 what the Mac adds, 14 accessibility, 15 the release, 16 videos, 17 the first beta's review, 18 presence and
unread. What is left of a step is below under its area.

## In flight, to resume

2.1.0 is out as stable. 3.0's seven rounds are merged up to round 6 and Go To's rules; round 7, the release pass, is
under way:
- **The adversarial review is done,** and its fixes and the lab checks before the beta (the review's fixes on the
  Mac, a held call through both apps' update restarts, the share sheet with two accounts, round 6's Mac rows) are on
  develop. Left of the review: below, under its items (M6, M9).
- **The build 3.0.0-202612270303** (318c6df, `--version 3.0.0`) is made and checked: the gate, the disk image
  notarized and accepted by Gatekeeper, the packaging matrix on its files (Fedora 44, Ubuntu 26.04 and Arch
  installed and started, Ubuntu 24.04 refused with its reason, the Flatpak there), and both apps signed in to two
  accounts with labels and messages both ways. **Next:** publish it to beta (`ci/release.sh publish 202612270303
  beta`, waiting for the maintainer), then the beta's checks: Sparkle from 2.1.0 to it on the test VM and `brew
  upgrade` of the beta cask on GNOME; stable with `docs/releases/3.0.0.md`.
- **Left of rounds 5b and 6:** "Left open by round 5b", "Left open by the accounts UI round" and "Left open by round
  6" below; Move Here is not built (below, under its item).
- **Left of Go To's rules:** the two matters of taste under "Waiting for the maintainer"; VoiceOver and Orca not
  heard on the new rows ("opens a list", the call rows, Forward's highlight); Linux's shortcuts dialog's key names
  (libadwaita's, under "Waiting for the maintainer").
- **The lab, as the review's fixes left it:** the Talk servers' federation is off; "Federated review" (host
  `jougsmda` on nc-1, proxy `zq3cja4g` on release-1) is the pair; the lab users sb-ann, sb-ben and sb-cat (nc-1) and
  sb-ann (release-1) stay, passwords in `~/scratch/round-5b/creds.env` (0600).
- (Lab) `lab/slot.sh start` linked `lab/mac-vm/.env.local` into slot a on 2026-12-26 (`link_env` links it where the
  main checkout has the file); if a slot cannot reach test VM 2, look at whether the main checkout's file is there.
- (Lab) A release build (`ci/release.sh build`) needs 15 GB free in `target/release-tmp`; the host's disk was full on
  2026-12-26 (cargo's incremental folders in the slots and `target/release-cache` were cleared, 46 GB).
- (Lab) Erebus `docs/traps.md`: record that a guest restart shows STOPPED and fails `wait_for`, once the file's
  uncommitted edit by someone else is settled.

## Now: after 2.0.0

2.0.0 is out (2026-12-25): build 202612252007, published to beta as `v2.0.0-build.202612252007` and then to stable as
`v2.0.0` with the same files (digests identical), through `ci/release.sh`. Checked live: the files against the
manifest, the packaging matrix on the published files, both casks moved, the appcast's item, GitHub Pages building
from `gh-pages` on its own after a push, and Sparkle from 2.0.0-beta.2 to the build on the test VM (beta.2 predates the
restart after an update, so that one hop took a click on "Install and Relaunch"). Left of the release flow:
- (Mac) **Sparkle from 1.2.0 to 2.0.0** on the test VM, and the restart after an update with a signed build during a
  call (tested with Dev builds and a local feed alone, with a window and in the background).
- (Linux) **`brew upgrade` of both casks** on the GNOME VM, with the running app restarting as the new version.
- (Linux) **The Flatpak's restart after an update** is not built (the tarball's is).
- A beta.2 install checks for updates on its own only from its second launch (Sparkle asks then), then every 24 hours.

## 2.1: the Mac's group calls first

Agreed with the maintainer on 2026-12-25, after 2.0.0, in this order:
- (both) **The website** (a priority before the public release, the maintainer, 2026-12-23): the full page is built in
  `site/` and checked locally (DESIGN.md, "The website"): the page, `style.css`, screenshots of both apps from the lab,
  `llms.txt` and the social preview, built by `site/build.py` with the feed. Not done:
  - **Publishing it**, with the release that carries what it describes (MCP's act switch, voice messages recorded in
    the field and the rest of develop past 2.0.0): `ci/release.sh publish` for 2.1, or `ci/release.sh page` once 2.1
    is out. `jakob.hviid.phd/vox-nubis` serves the first page until then.
  - **Its place on `jakob.hviid.phd`** (the `jakobhviid.github.io` repository), beside Verso and Immich Mount: waiting
    for the maintainer.
  - **The Mac's screenshots from a 2.1 build** (they are of 2.0.0), and a Mac screenshot of an agent's message waiting
    for Send beside Linux's.

## 3.0.0: one state for each account in the core, and more than one account

3.0.0 is these two (agreed with the maintainer on 2026-12-25), after 2.0.0: the store first, then more than one
account on it.

### One state for each account, in the core

**The design is `docs/store.md`** (2026-12-25): today's state and its routes with file and line, the model, intents
and the pending layer, refresh, the rule that only the person writes, SQLite as the one persistence layer, the bridge
as a feed, calls and notifications, what more than one account and MCP need, the stages (0 groundwork; 1 the list
and archive; 2 persistence; 3 read state and threads; 4a the apps' derived state; 4b rings, notifications and the
call manager; 5 targeted refresh) each with its files, tests, lab checks and how to back out, and the decisions D1 to
D14, **decided by the maintainer on 2026-12-25: all fourteen as the design recommends** (SQLite, compiled in, in
a crate of its own; per account a data and a cache file; `settings.json` stays; offline state changes pending in
memory up to 10 minutes; attendee changes shown at once; the feed as a wake and a take; no HPB room list events in
3.0; sensitive conversations cached but out of search and agents; Linux's cached list built in stage 2 for both apps;
the non-person writes as listed; rings from the call notification, Decline local; a federated pair's row chosen per
pair; messages of a conversation unopened for 90 days dropped from the cache). Stages 0 (the groundwork), 1 (the
list and archive state), 2 (one persistence layer) and 3 (read state and threads) are in (ARCHITECTURE.md, "The
store"), and stages 4a (the apps' derived state) and 4b (rings, notifications, the call manager) as far as their
"As built" says, stage 5 (targeted refresh), the threads stage (the Threads list and a thread's messages, renames
and levels as intents) and the accounts stage (N accounts in the core, `docs/store.md`, 11), with what they left
below. Where this section and the design differ,
the design is the later word: Client Push names no conversation (only the notifications list's diff does), and the 30
s list poll stays with Client Push too.
- **Left open by stages 0 and 1, for the stages that follow:**
  - *A ticket can be made anywhere* (`IntentTicket::person`): the type makes each write say why, it does not prove
    who may write. The intent runner is the one place the list's writes get theirs, and `mac/check.py`'s `intents`
    finds `act(` and the list's actions inside `onChange`, `didSet`, `.task` and observers; Linux's stays a review
    item. The conversation's own settings (read-only, the lobby, the name) and the participants' changes are not
    intents yet: they go in as the server answers them (`AccountDriver::answer`), held against older lists; the
    design names only attendee-level changes for stage 1.
  - *Tags:* the list's view has a tag filter and `SetTags` is an intent, with no UI (the Show menu is fixed at its
    five choices); a tag picker is a design question for later.
  - *Linux reads the list's view on each change* (`views::rows`) and keeps its widgets per row; the feed's diffs are
    the Mac's. Linux could take them too when its sidebar moves to a `GListModel`.
  - *`observing_never_writes` covers the account's driver and, since stage 4a, an open conversation's* (the
    replay opens and closes views, so the chat's pages, its stale conversation and its marker run under it); the
    chat's typing and signaling events are not in the world. The HPB's WebSocket messages carry no ticket
    (signaling, not `talk_api` writes).
  - *Seen once in stage 1's Mac lab, not explained:* the first favourite change after the app restarted failed with
    "the server cannot be reached" while the list kept loading; the same change a minute later went through. A pooled
    connection the server had closed, through the lab's SSH forward, is the likely cause; an intent is not retried on
    such an error. Watch for it on a real server before adding a retry.
  - *Not checked in the Mac lab:* Unarchive on New Messages set to Mentions Only with the conversation open (the
    default setting was, and comes back at once).
- **Left open by stage 2** (`docs/store.md`, 11, stage 2's "As built"):
  - *2.0's renamed files* (`<name>.migrated` in the account's folders) and the manual order 2.0 kept (`settings.json`'s
    `manual_order` on Linux, `manualOrder.<account>` in the Mac's defaults) are kept through 3.x, so going back to
    2.0.0 can have them (WORKFLOWS.md). The first release after 3.x deletes them, with a line in its notes.
  - *No write on quit:* the cached list is kept at most once a second, so a change of the last second before Quit
    may be lost (it is fetched again). Drafts, the outbox, places and layouts are written as they change.
  - *No list cursor is kept:* the first list after a start is a full one. Keeping the cursor would make it
    incremental, at the risk of trusting a stale one.
  - *A table made for a later stage,* written by nothing yet: `agent_log` (MCP's log, kept in memory meanwhile).
  - *Drafts are written on the caller's thread,* as their files were (a small transaction); batching them with the
    list is open if it shows in a profile.
  - *A conversation picked before the first connection* does not show its cached messages: Linux opens nothing until
    connected (picked again then), the Mac opens it by itself once connected; the banner says the server cannot be
    reached meanwhile. Reading the
    cached runs before connecting is a later stage's.
  - *The Mac's sidebar search asks the server only;* cached messages are found by Go To's message mode (⇧⌘K), as on
    Linux, where the search button opens Go To.
  - *Back to 2.0.0 and forward twice:* a file 2.0.0 writes after going back is moved again at the next start, and
    its `.migrated` copy replaces the earlier one (the database already held what that one had).
  - *Not checked in the lab yet:* the Mac's message scheduled here and posted while the app was closed
    (docs/parity.md).
- **Left open by stage 3** (`docs/store.md`, 11, stage 3's "As built"):
  - *Mark Unread from Here offline fails at once,* the line put back and the error said, as it waits for the
    server's answer (D6).
  - *A Threads count needs the timeline:* the store counts the replies of a conversation whose timeline it has held
    this run, or kept on disk; one never opened since a reply came counts none (Talk keeps no mark per thread, and
    fetching every conversation's threads would cost a request each).
- **Left open by stage 4a** (`docs/store.md`, 11, stage 4a's "As built"):
  - *Offline (D5):* only messages wait across a restart (the outbox); a state intent made during a start without the
    server fails as signed out.
  - *A change in the Mac's inspector shows from its answer,* not at once as an intent: the conversation's own
    settings (name, description, the moderators' switches) are direct writes with the answer put into the store,
    as on Linux.
- **Left open by sends as intents** (`docs/store.md`, 3.6, "As built"):
  - *Still direct writes, shown after the answer:* starting a thread (its first message with a title), a poll, Send
    Later, forwarding, and the Mac's details' own settings (`details.rs`, through `act_and_wait`). They do not wait
    offline or across a restart; each could become an intent of the messages lane.
  - *The outcomes' feed is a queue of the account's* (`AccountDriver::take_outcomes`), not yet a field of 7.1's
    `Changes`, as there is no subscription yet. Archive (its Undo follows the answer), Leave, Delete and a new
    one-to-one still wait for their answer on both apps.
  - *A pending reply shows no quote* (both apps): the row waiting to send has the reply's text alone, and the quote
    of the message it answers shows once the server has it. The outbox keeps `reply_to`, so the row could draw it.
  - *Before the account connects, nothing opens* (both apps, as before this change): a start offline lists the
    conversations from the cache, with the waiting look where messages wait, but a conversation does not open
    (Linux ignores the click, the Mac opens it once connected), and an agent's tools answer that no account can reach
    its server.
  - *Linux tries to connect again after 10, 20, 40, 80 and 160 s* (as before): back online, the window waited up to
    that long unless the person pressed Retry.
  - *Seen in the Mac's lab, not explained:* in the group conversation opened offline, synthetic typing (`vm.sh
    type`) hid the window or went to the Dock after a letter or two, while the same typing in the one-to-one
    worked; the refused send was then made by an agent instead. Likely the VM's input, not looked into.
  - *The thread pane does not show its own pending reply:* the reply is in the outbox (the main timeline shows it
    under the open thread), and the pane shows it once the server has it.
  - *Not covered by a unit test:* a failure of the messages lane told to the conversation's open views rather than
    the feed, and its words taken back on Retry (the core's tests cover the feed's half; the lab rows cover the
    views').
  - *Seen in stage 4a's lab on Linux, not explained:* a message the moderator pinned a second after posting it
    showed the bar but no pin mark on its bubble, while one pinned later had it. The timeline's parent replacement
    (`timeline::Change::Replace`, skipped for a message in the same batch) is the likely place. Not seen again in the
    threads stage's lab (GNOME, 2026-12-26): a message pinned a second after posting had its mark at once and 40 s
    later, and lost it with the unpin. Kept until it is seen again or explained.
  - *The call's chat read-only on Linux is not seen:* Talk ends the call for everyone when a moderator locks the
    conversation, and Linux's call window closes with the call, so only the main window shows the composer gone
    (the Mac's call window stays with The Call Ended, and its chat drew read-only and back).
- **Left open by stage 5** (`docs/store.md`, 11, stage 5's "As built"):
  - *D8, the HPB's room list events, not built* (kept at (a)): measure on the HPB lab (`up.sh --hpb`) what a
    signaling session per account costs over a day (its keepalives, reconnections, the wakeups on a laptop) against
    the requests and the delay it saves (a rename or a lobby timer that posts no message waits for the 5 min full
    list, a conversation one was added to without a notification for the 30 s list), then decide (b) with the
    maintainer. The `roomlist` events are parsed (`talk_api::hpb`) and used nowhere.
  - *An incremental list cannot say what went:* five conversations deleted at once with notifications plan one
    list, which does not carry them; they leave at the next full list (5 minutes), or one by one where something
    marks them again. Fetching each of them alone past the budget, or a full list for a burst of notifications gone,
    is open if it shows in use.
- **Left open by the threads stage** (`docs/store.md`, 11, the threads stage's "As built"):
  - *Not at a start without the server:* the store reads the kept list without it
    (`a_start_without_the_server_shows_the_threads_as_last_kept`), but neither app opens a conversation before the
    first connection (above, "A conversation picked before the first connection"), so the Threads list shows from the
    cache only once connected, or with the server cut after it.
  - *A thread's pages are not kept on disk:* without the server a pane shows what the conversation's cached runs hold
    of the thread; the newest replies of a thread whose messages were never in the timeline are not there.
  - *Followed threads* (Talk's `threads/followed`, across conversations) are not in the store; they go with "A
    Threads view across conversations" (below, "Threads").
  - *A reply in a thread is a `Send` of the messages lane:* the page fetches the thread's newest page again once the
    server has it, rather than taking the message from the lane's answer (and shows no pending reply, above).
  - *The Mac's account foot before the first connection* has the kept name and "Connecting…" but the initials'
    placeholder, not the picture: Linux shows the picture kept from the last run (`AccountFiles::own_picture`), and
    the Mac could read the same through the bridge.
  - *The Mac opens no conversation before the first connection,* so its Threads button is dimmed until then (the
    server's capabilities are not known), as its timeline waits (above, "A conversation picked before the first
    connection"). The lab rows ran with the server cut after the connection, on both apps.
  - *A rings' rule for a conversation fetched alone* is covered by its unit test only
    (`a_conversation_fetched_alone_runs_the_lists_rules`): the lab rows did not ring a call.
  - *A thread's new replies seen in the last run* show as new in the timeline's summaries after a restart until the
    timeline's newest page is in, while the Threads list does not mark them: the read state counts from the cached
    runs (stage 3's rules, not this stage's).
  - *Linux's details panel goes back to its first page on a role change* (it is rebuilt), closing a Threads page or a
    rename dialog open in it; the Mac's pane follows the role in place.
  - *No undo for a level or a rename:* the design's table names "the level before" as the undo; no app offers one,
    and the bell and the rename field are where it is changed back.
- **Left open by the accounts stage** (`docs/store.md`, 11, the accounts stage's "As built"):
  - *Account-scoped comparisons left as the account's user:* the mention list leaving oneself out
    (`composer::mention_choices`), the participants one may add (`details::already_in`), Go To's people and its found
    messages' actions (`palette::sources`, `palette::messages::actions`), and Linux's palette and call window, compare
    with the account's user id. Right for one account; with federated pairs they go through `store::identities`
    too.
  - *Fan-out outcomes:* the apps show the first failure's words as before; naming the accounts that failed waits for
    a second account.
- **Left open by the accounts UI round** (`docs/store.md`, 9, "As built in the accounts UI round"; SPEC.md, "More
  than one account"):
  - *One account's still:* the account menu's picture (D25).
  - *An account that needs signing in again* is named at the foot and in Linux's account menu, but Linux's
    Preferences, Account list does not mark it.
  - *In a Call on Every Account after a crash:* the earlier statuses are kept in memory (D34), so a crash or a kill
    during a call leaves the other accounts busy with "In a call" until the person changes it; quitting puts them back
    within its few seconds.
  - *Untried in the lab:* Spotlight's items of a second account (no Spotlight search was run on the test VM), and
    Trusted Certificates per account (the lab has no HTTPS).
  - *A certificate refused on another account* (its server, Client Push or the HPB on another host) is asked about,
    and trusted, on the first account's session (Linux's `certificates::refused`); Preferences lists and removes
    each account's own.
  - *Manual order across accounts:* each account keeps its own (D18); a row dragged onto another account's row
    stays where it was, with nothing said.
  - *Forwarding stays in one account* (Talk forwards within a server): the dialog lists the message's account's
    conversations, and a message dragged onto another account's row is not taken.
- **Left open by round 5b** (`docs/store.md`, 9, "As built in round 5b"):
  - *The pairs, account-scoped still:* the mention list offers one's other identity in a pair's conversation, and
    the participants one may add and Go To's people compare with the account's user alone (above, "Left open by the
    accounts stage").
  - *Linux's Read and Write As* is in the conversation menu as the view opens: a pair formed while it is open (an
    invitation accepted meanwhile) shows the choice once the conversation is opened again.
  - *A quiet copy's notification* shows its own account's label, though it opens the shown copy.
  - *Mark as Read from the list on an invited server's copy* (a proxy) does nothing: Talk names no id for a proxy's
    last message, and the row's Mark as Read marks up to it. Opening the conversation reads it. Talk's `POST
    chat/{token}/read` without `lastReadMessage` (reading to the newest) would do, with the store's marker rules
    taught a read to an unknown id.
  - *Linux, the other identity's label on a message drawn before its account connected* (the timeline opened from
    the cache at a start): the account's name shows in place of its label until the row is drawn again.
  - *A conversation open as a Focus starts* stays open in its window, though its account is hidden, as with the
    filter chosen by hand.
- **Left open by round 6** (call waiting and Hold; docs/store.md, "Made in round 6"):
  - *The held conversation's call bar and header* offer Join, which resumes the held call (D58), rather than saying
    "On hold" with Resume.
  - *Untried on GNOME:* a third call while one is held (End & Join and Dismiss alone), and a hold across two
    accounts; both were seen on the Mac and have Rust tests (`store::calls`, `driver::accounts`).
  - *The Mac's Quit with a current and a held call* names only the current call in its alert ("leaves the call in
    Hold B"), though both are left.
  - *Linux, GNOME's Add Keyboard Shortcuts* (the global mute key) asked for at each call's start once cancelled,
    Hold & Join's call too.
  - *The account's own status after a hang-up with a call held* showed Online on both apps until the next join: the
    "In a call" status is Talk's, which follows the last leave.
  - *A held tile:* Linux keeps the last frame of a held call's video, the Mac shows the person's letter.
- **The rest of the plan, below, is the agreed scope the design follows.**

Why: many of the bugs fixed in the
2.0.0 rounds were state that went stale or was fought over, because state is derived in several places (the core,
the bridge, the Mac's Swift models such as `ThreadCounts` and `TimelineModel`, Linux's widgets) and changes arrive by
several routes (the person's actions, the list's poll, Client Push, signaling) with no one place deciding what is
true. Examples: a thread's count lost on the Linux row after a newer message was read; the Mac's Threads count missing
for a conversation opened after the window drew; the ring's panel left after joining from the conversation; a
timeline snapshot unarchiving on the server (the review's B1); an archived conversation a new message brings back
kept archived until the list's next refresh; a thread's summary moving the read marker past unseen messages (S2); the
hover bar on two rows.
- **One store per account in the core:** conversations, read state, threads and their counts, archive state, the
  account's settings. The apps draw what it says and keep no derived copies; the bridge hands Swift the store's
  changes rather than many separate answers. Both apps then agree by construction, and the rules are tested in Rust
  once.
- **Every change as a typed intent** (archive, mark read, send, a setting): applied at once to a layer of changes
  waiting for the server, then sent; the server's answer replaces it, a failure undoes it and says so. A server answer
  overrides a waiting field only when it was fetched after the intent finished: per field, for the list's attendee
  fields since stage 1, and for every kind of state as the stages go on.
- **Targeted refresh on events:** a message, a Client Push notice or a signaling change marks that one conversation
  stale, and the core fetches it then, rather than at the next 30 s poll (Talk's own rules, such as unarchiving on a
  new message, then show at once).
- **Writes come from the person's actions alone,** never from watching state (B1's lesson); in ARCHITECTURE.md and
  checked in reviews.
- **What Talk cannot hold, kept locally and merged over the server's state:** a thread reply not yet seen past Talk's
  one read marker (on disk since stage 3).
- **Move Here** for a call the account is in on another device, Vox to Vox: a signaling message to the account's own
  old session telling it to leave, after Join Here. Talk's phone and web clients cannot follow it, so they keep Join
  Here alone (what 2.0.0 offers, as Talk does). Optional, and not built in round 6: it needs a message of Vox Nubis's
  own over both signalings (the HPB's `message` to a session, the internal signaling's to a session id), which the
  old session must trust as the same account's, handled in `vox_call` on both apps, and a check with two Vox Nubis
  clients on one account; the round went to call waiting on both apps.
- **Out of scope:** Talk's own limits (one read marker, no version per conversation, polling where Client Push does
  not run), and decisions of what Vox Nubis may change on the server (the review's B2).
- **Design requirements, decided with the store:**
  - *More than one account* (below, the second part of 3.0.0): the store keyed by account, with the merged list a
    view over them.
  - *One persistence layer:* the core's state on disk is in separate places today (the outbox, a conversation's
    cached runs, reading places, the settings file); the store persists through one (SQLite or files, decided in the
    design), for a start from what is kept, reading and searching offline, and the outbox as the intents' queue.
  - *The bridge as a feed of the store's changes,* in place of most of its many separate functions, so the Mac's
    Swift draws what the core says (and an iPad or iPhone app, parked, would cost much less).
- **In stages, each shippable, each through the gate and the lab:** the conversation list and archive state; read
  state and threads; the apps' derived state moved into the core; targeted refresh.
- **The order around it, after 2.0.0:**
  1. CI on GitHub: green since 2026-12-25 (9334654 and 13cfcec made it run); it covers pull requests and the weekly
     contract run. Each store stage goes through the local gate, the Mac's build and the lab's contract tests.
  2. MCP's interface tools (below, "Vox Nubis for AI agents"): agents check both apps through what the app reports
     (its state, a picture of its window) rather than synthetic clicks and screenshots alone, which makes the store's
     stages much easier to verify.
  3. The store, designed with the requirements above, built in its stages.
  4. MCP's Act on the store's intents (agents as one more writer, through the same path as the person), and Read's
     answers moved onto the store's queries (Read is built on Talk's API).
  5. More than one account (below), on the store.

### More than one account

Decided with the maintainer on 2026-12-25. Several accounts signed in at once, mostly one person on several servers
(work and private), their conversations in one list. One is signed in at a time today.
- **Which account: a label.** Nothing while there is one account. With two or more, each account has a short label,
  as iPhone's dual SIM labels conversations ("Work", "P"): plain text in the secondary colour beside the row's time
  ("Work · 12:57"), the least added to a row and no new shape around the picture. A label may be empty, so the
  account one mostly lives in can go unmarked and only the others show; when a second account is added both are
  labelled. Its first text is the server's own name from its theming, shortened, or the user's name where both
  accounts are on one server; changeable. A colour is optional: given to an account, its label becomes a small tinted
  pill; colours offered are chosen automatically from a set that tells apart well, and changeable; none is forced.
  The label shows in the row, the conversation's header, the composer's placeholder ("Message Design review as
  Work"), notifications (as their subtitle), Go To and search, the desktop search providers and the call window.
  Being text, screen readers have it.
- **One list, a filter per account;** on the Mac, Focus filters (Work Focus hides Private), which take the Dock's
  count and the banners with them, as Apple's Focus filters do. Linux has no Focus: the filter by hand, an Accounts
  section in the list's filter menu beside Show and Sort By (`vox_core::list_filter::ListFilter` takes its choice).
- **Starting something:** New Conversation (and Go To's new ones) takes the filter's account where one is on, else the
  last used, with a small "As: Work" choice in the sheet.
- **Two of one's accounts in one conversation** (federation): one row, not two. Two would notify each message
  twice, count it unread twice, and reading one copy would not read the other. Talk tells enough to pair them (the
  federated copy carries the host's server and token): one row shows the conversation from the account one chooses,
  which is also whom one sends as; notifications and unread counted once; the other copy kept quietly; messages from
  one's other identity drawn as one's own (trailing side, with its label). To probe before the design: the federation
  fields across Talk versions, on two lab servers.
- **One status for all:** set once, it goes to every account. An account may have a lasting override in its settings
  (Always Away, say); no managing of each account's status in the main interface, and a status set elsewhere is not
  fought: the next one set in Vox Nubis goes to all again. An account whose server has statuses off takes no part.
  Being in a call on any account shows every account in a call (a setting, on by default, as it tells work contacts
  "busy" during a private call and nothing more); the earlier status comes back after only if nothing changed it
  meanwhile.
- **One call at a time across accounts, and call waiting,** as Teams and FaceTime: a call from another conversation
  (any account) rings softer during a call, offering End & Answer, Hold & Answer and Decline. Talk has no hold:
  holding keeps the first call connected with the microphone and camera off and its sound muted (the others see one
  muted), receiving no video (with the HPB unsubscribed; peer to peer, muted locally); the call window says "On hold:
  Design review" with Resume. One account needs call waiting too: designed once, above the accounts. The rules are
  built on both apps (store stage 4b's `store::calls::CallManager`, keyed by `ConversationKey`; docs/store.md, "Made
  in round 6"); above, "Left open by round 6".
- **Settings unified as far as they can be:** the app's value is the preference; changed in Vox Nubis it goes to every
  account. An account added gets the app's values then (the person's action), with a notice listing what changed and
  Undo. A value changed elsewhere is not fought. What cannot be one: a path on one server (the attachments folder),
  and what a server lacks (an older Talk without threads or archiving): the interface asks per conversation what it
  can do, so it shows less there rather than splitting. Notification levels and bells stay per conversation.
- **What the store holds for it** is built (`docs/store.md`, 11, the accounts stage): everything keyed by account, the
  merged list a view over them with the account filter as a parameter; the set of one's identities across accounts
  (whose message is one's own); status and Talk's settings as app-wide intents that reach each account and answer for
  each; one call manager above the accounts; capabilities per conversation; the pairs of one conversation seen from
  two accounts (`store::pairs`, round 5b). What a person sees of it is built on both apps (SPEC.md, "More than one
  account"); above, "Left open by the accounts UI round" and "Left open by round 5b".

## To build

### Chat and the timeline

- (both) **A first-frame picture for a video** where the server makes no preview; and Open With… and a drag out of a
  large video still fetch it whole (trimmed at the next start to the core's limits).
- (Linux) **The "New Messages" line's placement:** opening with unread messages puts it at the view's top in some runs;
  in most it ends 250 to 300 points above it as link cards fill in. The view does not hold while rows above it grow.
- (Linux) **A fast wheel at the top** (40 steps at once) shows the top of the page that landed rather than holding the
  rows that were on screen (the wheel lets go of `edge_hold` at the edge). Look with a real wheel and touchpad before
  changing it.
- (Linux) **The timeline's read logic** stays in its view; the Mac's comes from `ConversationDriver`. Moving Linux's
  onto it is a change of its own, with its checks. (The pins are the store's on both since stage 4a.)
- (Linux) **The video player:** zero copy (dmabuf) for VA-API decoders; the window does not take a portrait video's
  shape; an MP3 without a Xing header shows an estimated length that settles as it plays.
- (Linux) **The December 2026 UX review's 18 open items** (`docs/ux-review-2026-12.md`, each with its state; all polish
  but the videos' length): emoji as icons (the poll card's 📊 and the status dialog's 💬 need an emoji font), bubble
  corners in a run, a floating date, a video's length, a picture's placeholder, the top of the timeline while an older
  page loads, the editing bubble's mark, the reply bar's quote, the read-only bar, Scheduled Messages' empty page, the
  details panel's width, Shared Items' square tiles, the devices' level meter and test sound in Preferences, the corner
  tile's size, Reply on a message's notification (below, the maintainer's), the composer's paging keys, the mention
  popover's transition. Go through the review again before a stable release.
- (Linux) **A run's picture menu** opened with the Menu key in a window 800 pixels tall is squeezed and scrolls.
- (Mac) **Quick Look** holds the clicked message's files, not the conversation's; a drag out gives the downloaded
  file, not a file promise.
- (Mac) **The Edit menu** lacks the system's Spelling and Grammar, Substitutions, Transformations and Speech: SwiftUI's
  `TextEditingCommands` brings them only with Find items that take ⌥⌘F and ⌘J. The composer's context menu has them.
- (Mac) **Window > Show Call** sits at the Window menu's end, not beside Vox Nubis (⌘0).
- (Mac) **A reply from a notification that waits** (not connected) goes when its conversation is opened, not by itself.
- (Mac) **"Scheduled for ..."** is formatted in Swift (`ScheduledMessages.swift`, `ComposerModel.swift`); the bridge's
  `scheduled_notice` has "today at 15:00" and "tomorrow at 09:00" in the core's words, as Linux says them.
- (Mac) **Texts with their own words:** "Its text is on the clipboard." after a failed edit, the sign-out and Keychain
  notices (English, no core sentence yet); a status message's failure uses `SetStatus`'s words ("status" for both);
  the server's own prose (a password policy's reason) does not cross the bridge; the player window's Save As toast
  shows in the main window.
- (Mac) **Seen, not fixed:** a Keyboard Shortcuts window restored at launch, invisible yet holding the keys, until
  brought forward from the Window menu and closed; the Edit Scheduled Message sheet has empty room above its title; a
  sidebar row grows when its last message wraps; the certificate sheet's details sit on a darker band (the grouped
  form's background).
- (Mac) **A bubble that is only a file** drags as a file by its card alone; Linux drags it from anywhere on the bubble.
- (both) **Pausing a voice message's recording** and going on (Talk's web client does not; the core's `Recorder` has
  no paused state yet). Built in 2.1 without it.
- (Mac) **A voice message records from the system's input,** not the call's chosen microphone (`AVAudioRecorder` takes
  the default input; Linux uses the chosen one). An `AVAudioEngine` on the chosen device would follow it.
- (Linux) **A voice message GStreamer cannot play for a missing AAC decoder** (Ubuntu's desktop has none; the Mac's
  and Talk's mobile apps' are AAC) only says "Cannot play the voice message." The video player offers GStreamer's
  codec installer for the same (`vox_linux::player::install_codecs`); the voice message's toast could offer it too.
- (Mac) **A voice message carries about 54 KB more than its sound:** `AVAudioRecorder` reserves a `free` box at the
  file's start (177 KB for 15 seconds, Linux's MP3 121 KB). Rewriting the file without it before it is sent (an
  `AVAssetExportSession` passthrough) would save that; small enough to leave until it matters.
- (Mac) **The soft edge** Messages draws where the timeline runs under the toolbar: macOS 27's scroll edge effect does
  not reach the `NSScrollView` inside SwiftUI, and a mask with a gradient showed nothing.

### Threads

- (both) **A conversation row's preview names the thread** ("Carol in Release date: Friday works"). Design review
  1.6, after 2.0.0.
- (both) **A Threads view across conversations** (followed threads, the API wrapped). Design review 2.4; large.
- (both) **Thread replies said to the screen reader** like any other new message (`vox_core::arrivals`); as
  threads have a view of their own, a reply in a thread not shown could be left out.
- (Mac) **The thread pane's field** has no mentions, files or Send Later (plain text, decided for now).
- (both) **Talk 25 notifies a thread set to Off or Mentions Only** where the conversation's level is Default and the
  server's group default is all messages (ARCHITECTURE.md, "Pins and threads are messages too"). Report it upstream.

### The sidebar, the details and Go To

- (both) **Go To against its rules** (docs/palette.md, "The rules every list on the engine follows"): built on both
  apps, the GNOME and Mac rows of the audit on screen are "In flight, to resume". The matters of taste it found are
  under "Waiting for the maintainer".
- (Mac) **The title's pill hangs below the toolbar** (`TitleHang`, `ConversationTitle`): macOS 26's toolbar stays 52
  points high, so the 40-point picture fills it and the pill sits over the conversation's top, with a hidden copy
  there taking its clicks. It assumes the 52 points; a toolbar of another height (a later macOS, a compact toolbar)
  needs it measured instead.
- (both) **A one-to-one's details show the person** (status, status message, profile), not "Participants · 2". Design
  review 3.4.
- (Linux) **The newest shared pictures and the first avatars** on the details' first page. Design review 3.5.
- (both) **A person's status in Go To** is as last told (their conversations' participants, the server's search), not
  followed live.
- (Mac) **Go To's settings rows:** the Mac's Settings rows (the core's `settings_rows`) and Privacy's Forget What Go
  To Has Learned as Go To's rows, a row opening Settings at its tab with the row in focus (whether SwiftUI's `Form`
  can scroll to and light a row is the open part). `docs/parity.md`, "Settings found by name".
- (Mac) **The members of every group are not gathered when Go To opens** (only by Conversations with).
- (Mac) **The sidebar's Messages section** takes both of Mail's tokens; message mode takes one filter, so "Search
  messages for" with both narrows by the conversation only.
- (Mac) **Participants** asks for the people when its tab shows, so a status that changes while it shows is seen only
  when the tab is shown again.
- (Mac) **The inspector:** a picture dropped on the conversation's picture; links in the description (plain text);
  Copy Link gives no visible confirmation.
- (Mac) **Copy Link while the browser signs in,** beside Open the Page Again and Cancel, as Linux's waiting block has
  it.
- (Mac) **Reordering favourites by dragging** outside Manual sorting.
- (Linux) **A group's picture in the desktop's search** shows only where the app has fetched it; a group without one
  shows the app's icon rather than its initials.
- (Linux) **The desktop search's result** does not raise a window shown behind another app's: the Shell passes no
  activation token (`ActivateResult` has none). Recommend: ask GNOME for a token in the interface.
- (Linux) **A moderator has no breakout bar** in the main conversation while its rooms are open (the dialog says it).
  A participant's bar, when rooms are first made in Free mode while the main conversation is open, changes only with
  the whole list (every 5 minutes).
- (both) **Breakout rooms:** a room more or less without configuring them again is not offered (Talk 25 refuses
  adding one).
- (Linux) **The details panel's Add People page:** the search's placeholder and its toasts are cut short by the
  panel's width.

### Calls

- (both) **End-to-end encrypted calls** (`call-end-to-end-encryption`, Olm and frame keys), HPB only.
- (both) **A call following breakout rooms on the internal signaling** moves at the list's next refresh: on the Mac's
  test VM 20 to 60 s after the moderator opened or closed them (Client Push brings no change of the parent), on GNOME
  within 10 to 30 s. Talk's web client is no faster there (it offers a button). Asking for the parent while in a
  call would be quicker, at a request every few seconds (ARCHITECTURE.md, "Breakout rooms move calls").
- (both) **The account shows Offline for up to 30 s while a call moves** between a breakout room and its parent: on
  the Mac's test VM the server's own status went to offline as the old call was left and back to busy, "In a call",
  after the new one was joined. Not yet read: whether Talk does it, and whether Linux shows the same.
- (Linux) **A preview of one's own share in the full call window:** only the Compact View has it; the Mac's call
  window shows it on its stage too.
- (Linux) **Background blur or replacement,** later, for its cost in battery.
- (Linux) **Plasma's real floating window** for the compact call: a layer-shell surface or the `xx-pip` protocol where
  KWin offers it, so it floats without Always on Top.
- (Linux) **In a Flatpak a camera plugged in during a call** shows in the camera menu only the next time the camera
  turns on (the cameras are listed then).
- (Linux) **Compact View alone in a call:** with no one else in the call, one's own tile covers the expand button;
  once a peer joins the layout is right (seen in the voice round's lab, 2026-12-26).
- (Linux) **With Run in Background off,** closing the main window during a call leaves the open conversation's own
  session in the call until the app quits.
- (Linux) **The Flatpak sends no H.264:** its runtime decodes it but has no encoder the probe takes (no OpenH264).

### Video efficiency

- (Linux) **The camera to the encoder without a copy:** dmabufs from the camera or `vapostproc` straight into a
  hardware encoder, rather than I420 in memory through `videoconvert`.
- (Linux) **Publishing more than VP8 through the HPB by default,** once Talk's other clients decode AV1 or VP9 (a
  publisher's one codec is what every subscriber gets; Talk's mobile clients were not checked).
- (both) **SVC and simulcast:** one stream per codec; a receiver on a poor link lowers everyone's bit rate on that
  encoder.
- (Linux) **`svtav1enc`:** left out, as its low-delay mode hangs (ARCHITECTURE.md); try again with a newer SVT-AV1.
- (Linux) **Chromium's AV1 under heavy loss** arrives less smoothly than its VP8 or VP9 (about 60 to 90 % of pictures
  at 10 % loss in the lab, none garbled).
- (Linux) **Intel's hybrid chips:** runtime-dispatched AVX2 and AVX-VNNI for our hot loops (nnnoiseless, the audio
  level); fewer timer wakeups, so the package reaches its deep idle states between frames; the audio thread realtime
  through rtkit, and background work at low priority.
- (Mac) **No copies:** each picture is copied between I420 and NV12 once each way; the decoder's own pixel buffers to
  the view, and the camera's to the encoder, without it.

### Audio

- (Linux) **Two clocks drifting apart:** with a microphone and speakers on two sound cards, AEC3 holds 49 dB at 100
  ppm but in double talk takes only 17 dB off at 300 ppm and 16 dB at 1000 ppm (simulated). Resampling the far end
  to the microphone's clock, from how the speakers' queue moves, would close it.
- (Linux) **Double talk:** speaking over a loud echo, the person is 2 to 4.5 dB quieter. A filter that grows only once
  the delay has held for a while would need AEC3's code, not its configuration.
- (Linux) **Reverberant rooms:** a 0.6 s reverberation keeps more echo (23 dB off, against 46 dB in an office); a
  40-block filter takes 1.6 dB more.
- (Linux) **PipeWire's echo-cancel below the app** left the echo only 6 to 18 dB down in the GNOME VM, and AEC3 after
  it adds 2 to 18 dB; opening the module's own devices directly would give AEC3 the clean path, against what the person
  chose. Decide after a real room (`docs/echo-test-plan.md`, run 7).
- (Linux) **Gain control** is off, as it raises what is left of the echo and the noise. A preference for it (the
  module's adaptive gain) could come later.
- (Linux) **More recordings for the measurement:** other languages, children's voices, music and a noisier microphone.
- (both) **Echo cancellation in hardware,** only if real rooms show AEC3 harming a USB speakerphone (its own DSP): a
  list of such speakerphones to skip AEC3 for. The saving in battery is small (the audio chain takes 0.7 % of one
  core).
- (Mac) **macOS 27 deprecates** `installTap`, `connect(_:to:format:)` and `auAudioUnit` for throwing forms macOS 26
  lacks: `CallAudio.swift` keeps the old ones until the oldest macOS is 27 or an `#available` branch is worth it.

### Notifications and running in the background

- (both) **Push notifications while the app is closed:** Nextcloud's hosted push proxy cannot serve us (APNs takes
  only pushes signed with the app's own key), so it needs our own proxy (the iPhone entry under "Parked on purpose"
  has the protocol). Until then the apps listen to Client Push, or poll, while they run.
- (both) **A burst larger than the server's list** (25) between two refreshes alerts the newest 25; the rest never
  reach the app, and on the Mac 25 banners can come at once. A summary ("and 5 more") would need the server's count.
- (Linux) **A missed call dismissed by hand on GNOME comes back** quietly (in the list, no banner) when its call ends:
  GNOME does not tell an app that its notification was dismissed.
- (Linux) **Mark as Read on a notification** while the app is not running starts it, signs in and marks nothing; on a
  message newer than the list's last it reads up to the list's last only.
- (Linux) **A "Vox Nubis is still running" notification** that GNOME keeps shows as a count on Dash to Dock while the
  launcher's count is 0 (Dash to Dock's rule).

### Accounts and sign-in

- (Linux, lab) **The credential file's old single entry** (`VOX_NUBIS_CREDENTIAL_FILE`, which only the lab and
  setups without a keyring use): an account with no entry of its own is given the 2.x credential kept under `""`
  (`keyring::load`), so a second account added there could send the first one's app password to its own server.
  Recommended: take `""` only for the account the 2.x file was for, once `keyring::load` is told which one that is.
  It waits because only the lab's file has such an entry; the keyring has no fallback (the 3.0 review's M6).
- (both) **Going back to 2.x and signing out there** removes every 3.0 account's state: 2.x's Sign Out deletes the
  whole cache and data folders, other accounts' unsent messages and drafts with them, and leaves `accounts.json`
  listing them, so 3.0 then starts with those accounts (their keyring items kept) and nothing of theirs cached.
  2.x is released as it is; recommended: a line in the 3.0 release notes, "to go back to 2.x, sign out of the other
  accounts first" (the 3.0 review's M9).
- (both) **Leaving a session an earlier run left in a call,** on the next start, would need the call's Nextcloud
  session cookie kept across runs, a secret where the credential is kept (recommended: not, while the driver's guard
  holds; ARCHITECTURE.md, "The account's driver").

### Accessibility

- (both) **The window with a screen reader heard,** not only its accessibility tree read: Linux with Orca throughout,
  the Mac's remaining parts under "To check", VoiceOver.
- (Mac) **What VoiceOver hears in a call:** the stage's changes ("Carol Weber is sharing her screen") and the mini
  window's line beyond mute (a share, the end) are not said or not checked.
- (Linux) **Orca on opening a conversation** says its name and the composer; the place's message is heard only after F6
  into the timeline, at a message in view rather than the top one.

### Translations

- (both) **Comments for translators:** 406 texts have none (`po/i18n.py check` counts them); Verso fails its check on a
  text without one, Vox Nubis does not yet.
- (Linux) **Dates** follow `LC_TIME`, not the texts' language, so a desktop in English with a Danish region writes
  Danish months in English sentences. Verso's way (`pure-rust-locales`, the texts' locale) would fix it.
- (Linux) **No language setting** in Preferences (Verso has one); `LANGUAGE` chooses. The Mac follows macOS's per-app
  language.
- (both) **The core's errors are English** inside translated sentences (`{error}`); Verso words its errors as kinds in
  each app. The metainfo is English, as Verso's is.
- (Mac) **Apple's ringtone names** come from their file names, in English, in every language; ToneLibrary keeps
  localized names in private tables, not read. The Ringtone menu (78 tones on macOS 27) scrolls; a sheet with a list,
  as iPhone's Sounds settings have, if it bothers.
- (both) **The other eight languages** hold only Verso's glossary terms (22 of 1477 texts); they wait for translators
  (a model's full translation only with the maintainer's say, then marked for review as Danish is). A translation
  platform (Weblate) is not set up.

### What the Mac adds (M3 step 13)

- (Mac) **The share extension, what is left:** a share of several files at once and of a video, not tried; an
  extension turned off by a new install of Vox Nubis Dev (each Dev build registers anew), to see whether a release's
  update keeps it on.
- (Mac) Later: App Intents for Shortcuts and Siri (the Focus filter is built), and widgets.
- (Mac) **No Apple Help Book:** Keyboard Shortcuts is a window. Recommended: keep the window until a help book is
  written, then make Keyboard Shortcuts its page (whether the Tips app shows a third-party help book is unchecked).

### Packaging, releases and the website

- (Mac) **A smoke test that signs the release in on the test VM,** as Verso's `vm.sh smoke`.
- (Mac) **`SHA256SUMS`** holds Linux's files alone (the disk image is signed and notarized, its digest on the release).
- (both) **Before Flathub or a package repository:** check Nextcloud's trademark guidelines for an app named "for
  Nextcloud Talk"; claim the crates' names (`talk-api` may be taken; `vox-nubis-*` names if so) and Flathub's
  `dev.hviid.VoxNubis`.

### Core, the API and the lab

- (both) **Talk's API not used yet:** federation invitations, calendar meetings. (Starting and stopping a recording is
  left to the web client on purpose; bots, Matterbridge, CSV imports and presets are parked.)
- (both) **Conversation summaries** (`chat-summary-api`, through Nextcloud's task processing): the lab has no AI
  provider, so the server does not offer them there.
- (both) **A message search's "more"** is counted from the hits read, so a hit left out as unreadable can end the paging
  one page early.
- (both) **Talk turned off for the account after sign-in:** connecting refuses a server whose capabilities have no
  Talk for the account, and tries again with the usual waits, but says nothing: no banner names why (the list stays
  as cached). A banner of its own ("Talk is off for this account on the server"), on both apps, is to design.
- (both) **The outbox kept from before is read in behind what the queue holds** (`restore_outboxes`): a message
  queued in the first moments of a start, before that read, goes before the older unsent ones of its conversation.
  Nothing is lost; putting them in front, where no message of the lane left yet, would keep their order.
- (both) **A conversation deleted elsewhere,** while another is open, waits for the full list (up to 5 minutes); only
  the open one's and the window's return are sooner.
- (lab) **vox-linux's tests crash on Ubuntu 24.04** (SIGSEGV inside GStreamer, after the camera tests, with
  `gstreamer1.0-plugins-base` and `-good`; CI run 51806010012). CI checks vox-linux in Fedora 44 with the window
  instead, where they pass. To look into before Debian or Ubuntu packages: run `cargo test -p vox-linux` in an Ubuntu
  24.04 container with `RUST_TEST_THREADS=1` and a backtrace to find the test and the element.
- (lab) **Client Push in CI's stack** (`lab/nextcloud-server/ci.sh`), so `push_contract` and `updates_contract` run
  there too; and the calls layer (coturn, the HPB, the browser peer) in CI's weekly run, if call tests are to run there.
- (lab) **An HTTPS account in the lab,** for the checks that need one (below).

### Vox Nubis for AI agents (MCP), both apps, after 2.0.0

- (both) **A new Act action is sorted into one of the three kinds before it is built** (ARCHITECTURE.md, "Vox Nubis
  for AI agents", Act): a file or a poll is the first kind (every time), muting or archiving the second (once per
  agent, `act::ALLOWABLE`).

Decided by the maintainer (2026-12-25): Vox Nubis gets MCP. The server, the `--mcp` bridge, the AI Agents page with its
activity list, the Interface group, Read, Act (its own switch, off by default, each message confirmed) and Add and
Remove per client are built on both apps
(ARCHITECTURE.md, "Vox Nubis for AI agents"; SPEC.md, the same). Left:
- **Read, what is left of it:**
  - *On the store:* Read asks Talk's API each time. Once the store keeps runs and threads (docs/store.md, stages 2
    and 3), its answers become the store's queries with an agent's audience (docs/store.md, 10), and search asks the
    offline index first.
  - *The limits are a first choice* (30 calls a minute, 1000 items in 10 minutes, for all agents together): to adjust
    once real agents use them.
  - *Two log lines in `driver.rs`* still go to the standard error with `eprintln!` (kept out of the store's stage 1,
    which works in that file): to the `log` facade once it is merged.
- **Act, what is left of it** (built on both apps, ARCHITECTURE.md, "Vox Nubis for AI agents", Act):
  - *The activity list on disk:* each act is in this run's list and the app's log; stage 2's database has an
    `agent_log` table that nothing writes yet (docs/store.md, 10), where a list kept across runs would go.
  - *An agent's Mark Read leaves the desktop notifications:* the intent's answer (`Acted::withdraw`) names them, as
    for the person's own Mark Read, but `mcp::act` drops it: the apps' tools should take them off the desktop.
  - *The limits are a first choice* (3 confirmations a minute and 20 an hour, 20 other acts a minute; 50 s to answer
    a confirmation): to adjust once real agents use them.
  - *`set_setting`'s allowed list* (`mcp::act::SETTABLE`) grows only with settings whose apply path both apps have;
    everything else is refused by default.
- **Add and Remove per client, later:** Zed, Windsurf and LM Studio; VS Code's other profiles, VS Code Insiders and
  VSCodium; Codex's `CODEX_HOME` (a desktop app does not see a shell's environment). Install links (Cursor's, VS
  Code's `vscode:mcp/install`) or a Claude Desktop `.mcpb`, if the Flatpak's commands and file chooser turn out to be
  too much for people (ARCHITECTURE.md, "Vox Nubis for AI agents", says why they wait).
- **Meetings, the maintainer's wish:** an agent can follow a call: its live transcript, where Talk's live
  transcription runs on the server (the conversation's `liveTranscriptionLanguageId`, through the HPB), or one Vox
  Nubis makes from the call's audio; and people ask the agent questions from the conversation (a mention, or a
  thread), which it answers there through Act. To settle: a transcript is a recording in all but name, so it follows
  the recording's consent and shows to everyone in the call (a chat line "Ann's Vox Nubis is transcribing", at least);
  a local transcript's model (Whisper-class, on the device) and its cost; how an agent waits for questions (a tool
  that waits for the next message, or MCP resources with subscriptions, which few clients support yet). **Decided
  (the maintainer, 2026-12-26): the first step uses Talk's own live transcription only**, which Talk already shows to
  everyone in the call, so its consent is Talk's; a transcript made on the device waits for a consent design of its
  own.
- **Learned from the first part:**
  - **The activity list fills with one-call agents** where a client starts a bridge for each call (the lab's
    `mcp.py` without `+`); real agents keep one. If a client turns out to do that, the page could fold an agent's
    runs under one name.
- **Size:** meetings large, after the rest.

## To check

Built, not yet seen where it matters.

### On real Mac hardware (the maintainer's Mac or the Mac mini)

- A voice message recorded with a real microphone (the test VM's input is silent): the level moving, the sound sent
  and played on Linux and in Talk's web client.
- Calls (the maintainer checks them when they have someone to call, and reports what goes wrong; a camera was seen
  in a call on their Mac): voice processing running and its echo cancellation, ducking of other apps, the muted-speech listener, ⌥Space
  to talk (held keys cannot be sent to the VM); a device change during a call (USB or Bluetooth headset, AirPods'
  microphone switching to its call profile); the microphone and speakers' menus with more than one device; a USB
  camera, Continuity Camera and switching cameras; background blur, Video Effects… and Mic Mode… (the system's panels);
  `docs/echo-test-plan.md`'s Mac part.
- A real two-finger swipe on a row and on a message (reply), and Reduce Motion's fades filmed.
- The player: picture in picture, full screen, media keys, AirPlay, the microphone prompt the VM shows on first play;
  a voice message's sound.
- Settings: Play Test Sound heard; the ring on speakers other than the default (the microphone's meter and the camera
  preview were seen working by the maintainer).
- The design's unverified points: CallKit's absence for native Mac apps in practice, a panel over full-screen apps, the
  screen picker without the Screen Recording permission, what `INFocusStatusCenter` reports and whether it asks, the
  Dock badge with System Settings' Badges switch, context menus' icons on macOS 27.
- Text copied in another app (TextEdit, Safari) pasted into the composer with a real ⌘V (the VM's was synthetic,
  through System Events and cliclick), and Edit's Copy and Cut with text selected there.
- "Describe an Emoji" in the Character Viewer (the VM, without Apple Intelligence, shows "Search").
- Handoff continued on another device: Safari on an iPhone or iPad opening the conversation's link, and Vox Nubis on a
  second Mac opening it (the test VM has no Bluetooth and no Apple account, so it makes the activity current and
  stops at advertising it).

### On the macOS test VM

- The Mac design round of 2026-12-25 (the favourites' whole-tile selection, the title's pill, New Conversation over
  the conversation, no sidebar button), not yet seen: dragging the divider to bring back a hidden sidebar; New
  Conversation while writing to a person (`PersonComposer`); the white unread mark on a chosen favourite; Increase
  Contrast. Seen there and not explained: the sidebar dragged to about 190 and 460 points, past its 220 to 400 limits
  (at 190 the 56-point pictures touch); after ⌃⌘S hides and shows the sidebar, the search field sits about 8 points
  higher; with the sidebar hidden, the filter joins New Conversation at the leading edge. Threads and Details hidden with
  no conversation open (built and checked by `mac/check.py`, not yet looked at on the VM).
- `brew upgrade --cask --greedy vox-nubis@beta` quitting a running Vox Nubis and opening it again (`uninstall quit:`),
  and leaving one that was not running closed: the test VM has no Homebrew, and the build Mac takes no installs.
- Built in the core before 1.2.0 and shipped, not seen on the Mac: a breakout room's unread messages counted in its main
  conversation's row, the menu bar item and the Dock (`sidebar::row_unread`, `background`); Forward to several
  (`forward::send_each`); one "You left the call" after a Quit during a call (`leave_through_call`); the sidebar's
  selection in a breakout room; the network coming back with Client Push on; a session left in a call not stopping the
  next ring; the Shared tab asked while the account connects.
- The problem bar cleared by `TimelineEvent::ProblemOver` once the server answers; a file waiting offline sent once the
  connection is back (its security-scoped bookmark opened again at each try); a cut that answers nothing (packets
  dropped: each try waits the 10 s connect timeout).
- A forward of a file its owner does not let be shared (withheld and said), against the lab.
- The call window's Reactions submenu in the Call menu, and its controls held while Tab moves the focus through them
  (built, not seen on the VM).
- Calls, the second part's leftovers: live transcription's switch and captions (the lab's Talk offers none,
  `config.call.live-transcription` false; Talk's transcription is an ExApp with the HPB); a pinch on a shared
  screen's window (the VM takes no synthetic magnify gesture); a share window on another display or in full screen;
  the tile menu's hover button and the tile's actions with VoiceOver; the share window, the tile menu and the More
  switches in Danish.
- Drops on a row: several files at once, a picture or a link from Safari, a drop while signed out.
- Background: the closed main window's view told it is not shown, so Talk notifies (`ConversationList.mainWindowShown`);
  the login item helper quitting when the app runs; the login item from a released build.
- Agents on This Mac (checked with a Dev build on 2026-12-25 against fixture files only): a real client (Claude Code)
  added with Add and started after; Add refused from a translocated copy (opened from Downloads, not moved); a
  release signed with Developer ID and notarized with the 24 temporary exceptions (`mac/release.sh` checks the list,
  not yet run for a release).
- Notifications: a ring silenced by a Focus (the VM shares no Focus status with apps without an Apple account, so
  this wants the maintainer's Mac), the Reply notice for a reply that could not go, a sensitive conversation's
  notification, a guest sender.
- The ring's panel answering a click: on the VM its Decline took no click sent by `cliclick` (three tries, with and
  without moving the pointer there first, the app in front or not), and `vm.sh press` does not reach the panel, so a
  decline from the panel is unseen there (the core's decline is the same as Linux's, checked there).
- The same account in both apps at once, a call ringing in both and declined in one (checked with curl as the second
  device: declining leaves the server ringing the others).
- Calls: Show Mini Window from More; the window hidden rather than closed; Answer with Video on the ring's notification
  and the ring in the background; the call commands from Go To; full screen, another Space and a window covered long
  enough for the mini window; resizing the mini window from its edges, Show When the Call Is Hidden off, its place
  across launches; Mark Unread and its Undo in the call's Chat inspector, seen in the main window (bridge tests only);
  whether the inspector lies over the stage or squeezes it in a narrow call window; the ring's banner without the panel
  on screen.
- Go To: ⇧⌘Y against the Stickies service's; the card over the pin bar's and the jump button's glass; the sidebar
  field's People and Commands rows with the keyboard alone; Full Keyboard Access's Tab between the focus sections;
  In: and From: from Search Messages Here and Messages from against the server's filter; Increase Contrast and Reduce Transparency over the
  card; message hits paged by keyboard.
- The composer and menus: the upload's progress bar, the Format menu's other marks, Option-Return, tokens copied out and
  back in; ⇧⌘J in a long conversation, Remind Me reaching the server (also Next Monday), Pin for Everyone as a
  moderator, Retry and Discard on a failed send, Use Selection for Find, Report an Issue… and Open Talk in Browser, a
  conversation window's menus, the hover bar below 520 points; the + menu without Photos and Files (`Here.attach`
  false) and without Poll…; the draft kept while the composer is away; a failure's sentence on screen (offline, a
  refusal).
- Sheets: the keys ⌘N, ⇧⌘N, ⇧⌘F and Escape (keys typed on the VM right after a focus move are lost); In an Hour and
  Tomorrow at 9:00 reaching the server; a scheduled message in a thread, silent or failed; a person who cannot be added
  to a group; phone numbers and email guests in the picker; a forward failing for one of its targets.
- The inspector: Links in Shared, Show All, a video from the grid, Message Expiration, Only Moderators Mention
  Everyone, Open Conversation, Permissions…, Guests and the password, Send Invitation Again (an email guest), Unban,
  Clear History confirmed, Edit… saved, a breakout room's offers, View > Show Details, narrow widths, a refused emoji.
- Polls, threads and breakout rooms: Free and Automatic modes, a room renamed, an anonymous poll, "Any number of
  choices" voted, ⇧⌘R, the hover bar's Reply in Thread, New Thread… from the popover and the Message menu, View >
  Threads, a reply in a read-only conversation's pane, the pane at narrow widths, the "In thread" line on screen; a
  rename by a click outside the field, a rename refused, Send Later and a file as a private reply, a private reply from
  a conversation window.
- From a conversation in a window of its own: a message hit, a HEIC, Go To's Reply Privately, a voice message; tabbing
  conversation windows; a conversation window in dark mode.
- Settings: a trusted certificate listed and removed (an HTTPS account), Send Pictures Smaller on a HEIC, the Later
  words on screen in the composer's menus, No Emoji in Set Status Message.
- The rest: a HEIC over 40 MB (a file card); the scheduled list's re-read while editing; the sidebar hiding below 760
  points; the main window growing after a first sign-in; a video's preview tile and a server without ranges (the lab
  answers 206); Open With… on WebM with an app that plays it; Increase Contrast's outline on the solid bubbles; the
  Dock and the App Icon tile in dark mode showing the dark rendition; Add People's dots, Go To's "@" and "99+", the
  account's invisible and do not disturb dots; Unarchive on New Messages set to Mentions Only; the narrowest sidebar with the filter button,
  the Threads pane at its narrowest; the Mac in Danish for the threads' marks; typing from another user, opening with
  unread messages, and the text menu with a selection.
- With an HTTPS account: the certificate changed while signed in, Client Push's own certificate, the certificate's
  browser half (Login Flow over TLS), the server revoking the app password while the app runs.
- The Mac in Danish with the VM's language set to Danish: macOS's own questions (camera, microphone, Focus, local
  network); and not yet opened in Danish: the threads pane, the breakout rooms sheet, the certificate sheet, Keyboard
  Shortcuts, the player, the mini window, Scheduled Messages, the menu bar item's menu, VoiceOver's words.

### With VoiceOver (Mac)

- VO-Command-Space on a message (the actions menu; the VM's synthetic keys open the Character Viewer instead).
- Recording a voice message: the button's label as it turns into Stop and Send, "Recording" and the notices said,
  the recorder's Delete and Play; and the preview of one's own share in the mini window.
- Drops (none has an accessible path but Forward…), the composer's tokens and the mention list, the sheets' tokens, the
  rename field and Reply Privately, Go To's message actions, the filter button and its badge, the Threads pill and
  counts, the favourites grid and the centred title, the player and a voice message (Space on a focused one), the
  emoji picture sheet, Set Status Message's sheet.
- In a call: reactions and others' raised hands said, the reactions popover's emoji and the grid's pager.

### In the GNOME VM

- An account signed out by its server signed in again from the account menu's Sign In to … Again… through Login
  Flow in a browser (the VM had none: the menu was seen opening Add an Account with the server filled in), and the
  first account signed out while a second is signed in.
- Go To's Conversations with someone with two accounts: a person or a one-to-one of the second account lists that
  account's conversations with them (the core and the window are built and tested; the lab row was the Mac's).
- AI agents: `vox-nubis --mcp` starting Vox Nubis when it is not running (checked on the Mac only; in the VM the
  bridge's `incus exec` would end the app it starts: run it from a detached `run-in-session.sh -d`), and a real
  client (Claude Code) added with Add, started after and reaching Vox Nubis (the lab checked fixture files, never a
  client itself).
- Threads: one renamed while open in place; going to a message on a server without `chat-get-context` (the place
  dropped, opening at the newest); a reply by someone else seen live in an open thread; a rename the server refuses
  (403, 406); Linux's thread page in the panel as an overlay in a narrow window.
- The cache: a cached run refreshed against edits, deletions and expired messages on a live server; a history cleared
  while the app was closed.
- A conversation's picture changed from the details panel; Camera Off and Open in Browser in Go To (the VM has neither
  camera nor browser); the sign-in page's Open Again; the list's filter with the sidebar collapsed.
- Calls: hanging up offline without the HPB (the toast should say so); how long Talk keeps a vanished session without
  the HPB, and how Talk's clients show it; hiding the call bar where this client's unconfirmed session is all the call
  holds; whether Talk says stop for a decline on another device with nothing in the chat; the call window's
  transcription state (the lab has no transcription service), and the controls with its button beside the chat panel
  in a window just over 880 points; the first page taking in a camera or a recent speaker; the strip at the side in a
  window just wide enough (the fallback) and right to left; a line in the floating controls' pill (transcription,
  status, what is shared), its fade and the slide (the VM runs with animations off); a tile's name over the grid's
  pages and a shared screen; a hand toast taken away by a hand lowered within its four seconds; the "You are muted"
  toast's hold-off and the hand order against another client's clock (unit tests only); Compact View's recording
  badge, "Reconnecting…", the controls while the keyboard is in them, the double click back to the full view; a call
  ended for everyone; Mark Unread and its Undo in the call's chat panel, seen in the main window (the contract test
  only).
- The UX pass's leftovers: calls, notifications, Join, the call window's items and the incoming call dialog (judged
  from the code); a video's play mark (the lab makes no video previews); the viewer's pinch and Ctrl+wheel zoom; the
  viewer, file cards and the mention popover at 360 px.
- Notifications: a message's notification for a message older than the window can load, and with the main window
  closed into the background; the open conversation at the next launch when a notification is clicked before the
  first list.
- The player: Install… for a missing codec (a PackageKit GStreamer helper), HEVC playing with a decoder, a server that
  ignores ranges, a sound-only missing codec's banner, the player's words and "no app on this computer opens it".
- The desktop's search: Ubuntu's and Arch's sessions, the app started by a search while signed out.
- The rest: the details panel's dropdowns showing "…" (the case not found again); Preferences' sidebar icons without
  `adwaita-icon-theme-legacy`; the App Icon choice over a system package's entry; the bell, Send Later's Danish words,
  "Fjern {name}?" and the sweeps' other new texts in Danish on screen; Linux's Danish of the ringtones' texts; the
  status message's emoji in colour (the VM has no colour emoji font); the pending clock on one's own newest message;
  touch (long press, hover actions) on a touch screen; the tooltip of a disabled call button (the lab's pointer
  brought none up); the person scrolling while a place's messages arrive; older messages loaded by scrolling up staying
  unsaid to Orca; the same refusal twice in a row and a choice refused by the app itself said once; a guest, a
  moderator deleting another's message, a 429, full storage, a file too large and a refused certificate (sentences
  unit-tested only); Paste from Clipboard after a copy in Files itself (`x-special/gnome-copied-files`), dragging a
  favourite tile and drops on it, the sidebar's foot right to left; drags from Firefox (they carry no data in the lab
  VM); a dead key or an input method typed on a message (forwarded to the composer by the code), and a filter's empty
  state as the sidebar's place for the keyboard areas.
- A server older than Talk 25.0.6 (Unarchive on New Messages hidden); on Nextcloud 34: the HPB (`hpb_contract`, a call
  through Janus), screen sharing, breakout rooms in the window, Talk Desktop, the Flatpak.

### With Orca

- The window heard throughout (the rows, messages, chips and badges have names); the call's recording changes, the
  call window's Chat panel (its header, the badge's description), the Compact View's line, the list's filter button
  (its name with the Archived badge, the radio items, the title's Show All), the Threads pill and counts, the App Icon choice and Preferences, a favourite tile, the bell, the status
  message dialog, the alert before removing a person, the words after the details panel closes, a poll's results after
  Vote and End Poll, the Up step in the sidebar.
- Orca started by hand rather than by GNOME's switch, with the controls over video (they should stay).
- Recording a voice message: the button's names (Record Voice Message, Stop Recording, Send Voice Message), "Recording"
  and the length said, the refusal in a call, the preview of one's own share in the Compact View.
- Low priority announcements through a real voice. In the lab VM Orca stops answering after a few events (the speech
  log ends inside an AT-SPI call to the app): whether the app or Orca waits, and whether it happens on a real desktop.
  Until then a passive AT-SPI listener logs what the app tells a screen reader.

### On KDE Plasma (`lab-kde-vm`)

- KRunner itself: its rows, Enter, the app started by KRunner (checked through `gdbus` on GNOME only); its Comment in
  Plasma's search settings.
- The tray: the menu's items raising the window (whether Plasma sends a token before a menu item's click), Answer's
  token; the launcher's count in the task manager.
- Notifications: the native build's missed call after ring-out (GLib's `org.freedesktop.Notifications` path); Mark as
  Read; a message's notification opening at the message; the open conversation at the next launch; quitting within
  moments of a ring (the id comes back too fast to quit in between).
- Calls: screen sharing with KWin rendering in software (`KWIN_RENDER_NODES=` empty: the stream links but a browser
  peer received no video); Back to Full View; the floating controls in Breeze; the global mute key; the controls hiding.
- Icons Breeze lacks: the Flatpak, the details panel's (pin, list), a tile's pin and muted microphone.
- A short conversation read when opened from Go To (from the sidebar it was).
- Orca and the Danish interface on Plasma (accessible names were read through AT-SPI instead).
- On Fedora KDE (the rpm edition): Start at Login, file choosers and drag and drop, the camera, App Icon and the clock.
- A stale sliver after a row's name going from bold to regular, seen in the headless VM's screenshots only: look on a
  real Plasma desktop before chasing it.

### In the Flatpak

- A Flatpak update leaves the running app as the old version: Flatpak restarts nothing (SPEC.md, "A new version
  installed"). The portal's update monitor (`org.freedesktop.portal.Flatpak`, `CreateUpdateMonitor`, its
  `UpdateAvailable` signal) would let it restart as the cask's does; not built.
- AI agents: `flatpak run dev.hviid.VoxNubis --mcp` reaching the app's socket in its runtime folder, and saying to
  open Vox Nubis first where it is not running (SPEC.md, "Vox Nubis for AI agents"). Agents on This Computer's menus:
  the commands copied, and Add and Remove through the file chooser, where the document portal lends the file (whether
  it lets the new text be renamed over it, or the file is written in place after its backup).
- Playing videos (whether the codecs extension arrives with the runtime and plays H.264 and VP9), an MJPEG camera, an
  imported ringtone (the file chooser portal), spell checking on a system installation whose languages leave Danish
  out (`flatpak config --set languages`).
- The desktop search's exported files and the `flatpak run` the export writes; the launcher's count.
- On GNOME: Start at Login through the Background portal at a real login, a left click on the top bar icon, the missed
  call after ring-out (low priority should hold), Mark as Read, Answer's token, the top bar menu's raise, the open
  conversation at the next launch, a message's notification opening at the message.
- The controls over video: whether the sandbox reaches `org.a11y.Bus` (without it they hide under a screen reader too);
  the floating pill; the global mute key.
- Its VA-API path on a GPU (checked without one); the bell; the favourites design pass.
- Recording a voice message (the microphone through PipeWire in the sandbox) and its preview of one's own share.

### Other desktops and setups

- A tray that starts after the app; an older AppIndicator extension without `ProvideXdgActivationToken`; two monitors
  for Back to Full View's size; a compact window dragged partly off screen; a desktop without the GlobalShortcuts
  portal (the log should say "no global mute key").
- The launcher's count on Ubuntu's dock; spell checking on Ubuntu and Arch; the emphasis keys on a non-Latin keyboard
  layout.
- The restart for an update on KDE Plasma and on Ubuntu (dbus-daemon, not dbus-broker), and from an app started at
  login (an XDG autostart service): checked in the GNOME VM alone, where a start by the bus and by `systemd-run` (both
  services) were the cases the systemd scope is for.

### On ARM

- No aarch64 Linux builds since 2.0.0's (above). Should they come back: aarch64's tarball and Flatpak never ran on an
  ARM machine with a desktop, nor a call, and `lab/packaging/aarch64.sh` with libvpx and the audio module is untried
  (its VM went down mid-run).

### With the HPB lab

- The HPB's `switchto` for breakout rooms, and breakout rooms moving people in a call (both apps); a ring's end over the HPB; the
  call bar after hanging up while another call stays; `browser-peer.sh users --hpb`; the "You left the call" line with
  the HPB's goodbye.
- Simulcast layers traced to Vox Nubis's own `selectStream` requests; pausing a tile's video (`update-sdp`) for another
  page of the grid and resuming it.
- A window shared through the HPB: its picture in Talk's web client (frames decoded, not looked at); and the web client
  in a mesh.
- Talk's own clients: a larger file from Talk to Vox Nubis, Vox's screen to the web client after the fixes, Talk's
  mobile apps (and Vox's voice messages played there), the hand toast and voice messages with Talk Desktop, who reacted with a guest
  among them; editing or cancelling a scheduled message from the web client; a guest's permissions; H.264 playback;
  Talk Desktop's rename and private quote against Vox Nubis; a one-to-one made by Reply Privately; a private reply
  with a file, through Send Later (Talk's schedule takes no `replyToToken`, so the quote is lost), and in a federated
  conversation (not told apart from a local one).

### By a person, or on real hardware

- **The real room** (`docs/echo-test-plan.md`, the maintainer): a laptop loud with someone speaking over the far end,
  headphones, a USB speakerphone, two sound cards, PipeWire's echo-cancel, a reverberant room; PulseAudio itself.
- **The camera on atlas** (the maintainer's desktop): the Insta360 Link 2 (MJPEG and H.264 only) through the fix in
  1.1.0, `vajpegdec` with it, H.264 from a real camera, a camera another program holds; libcamera's provider, an
  infrared camera beside a webcam, two identical webcams; a real webcam's pixels (taken as square); a real webcam on
  Plasma.
- **Network changes for real:** a Wi-Fi to cable switch, and the other side's network changing (ICE restarts were
  checked with a cut on our side only).
- **Live transcription against a real transcription service** (built from Talk's documentation).
- **Hardware video:** H.264 encoders (`vah264enc`, `vah264lpenc`, `nvh264enc`; Fedora's drivers leave H.264 out), AMD
  and NVIDIA (`va` through Mesa, `nvcodec`, whose tuning is a guess), the low-power `lp` encoders.
- **A touchpad's kinetic scrolling** over older pages, and a real touchscreen's pinch in the share window.
- **A federated user added end to end** in the people picker (the lab's servers do not federate).

## Watch for

Seen, not explained, not reproduced. Note the time when it shows and read the logs then.

- **A ring missed once on the Mac:** a call started again in the conversation just hung up (another call held, then
  resumed) did not ring, though Talk made its call notification. The same steps rang in five runs after, on one
  account and across two.

- **`driver_contract`'s `sending_does_not_take_the_server_away`** failed once against the lab (2026-12-25) and passed
  on the rerun.
- **"Cannot reach the server" for about 30 s on the macOS test VM,** after a send, a search, an unarchive or Finder
  coming forward, with the lab answering at once from Linux. Once a Talk setting too: the Unarchive note's All Messages,
  answered 40 s after a first sign-in, failed with "the server cannot be reached" (2026-12-25); Settings a minute later
  and a second account's note worked. The banner shows when the list's refresh fails with no answer at all and goes with
  the next refresh (every 30 s). The VM reaches the lab through `ssh -R` into this machine's tunnel, one `incus exec`
  per connection, and that tunnel's log has connections reset after `incus exec` timed out: read
  `$XDG_RUNTIME_DIR/vox-lab-tunnel/ind-vox-nc-1/8280.log` at the time it shows. Once more on 2026-12-25 during the Mac's
  Read check: `read_thread` answered "cannot reach the server" once, and at once again it worked.
- (Mac) The reading place, loaded around a message not in the cache, landing some rows off (eight rows once; 20 points
  once on a first round trip).
- (Mac) Two read markers not sent right after a start; Undo once named "Undo" rather than "Undo Mark Unread"; two
  notifications two minutes late right after a first sign-in; Go To once showing one person's picture on a group.
- (Linux) Small marks of a thread summary's text about 40 pixels from it, staying put while the messages move (GTK not
  painting a region again?).
- (Linux) The view going back to the foot a few seconds after a Threads pill click (twice, early in its round).
- (Linux) A row's name cut short ("fl-b…" for "fl-ben") once, in Mentions, when a new direct message brought the row
  into the filter; whole again after switching filters (2026-12-25, GNOME VM).
- (Linux) A crash in GTK 4.24's styles (`gtk_css_node_invalidate` on a frame tick), once, opening the call's pre-join
  right after closing New Conversation.
- (Linux) The window hung once as a ring rang out in the Kinoite VM with only PipeWire's `auto_null` sink.
- (lab) The lab's PipeWire camera stalls after the camera is turned off and on in a call (`pw-top` shows its node
  without a driver: likely the lab's provider).
- (both) Two names finding a named group work only with members the app has seen; whether that is enough is seen in
  use.
- (Mac) A call ringing while the app was hidden (⌘H) brought its main window back, behind the app in front (once, on
  the test VM; the panel is ordered front with `orderFrontRegardless`, which may unhide the app).

## Waiting for the maintainer

- **A row's account label at the sidebar's default width** (the Mac, with more than one account): the time and its
  dot are always whole, and the label takes the room the name leaves, cut at its end to as little as its first
  letter ("Acme…", "A…"; three accounts at 290 points show "Home" whole beside short names, "Ac…" beside long ones).
  Choices beyond that: (a) a larger minimum, four letters, which cuts the names to "L…" at 220 points; (b) the
  label whole or not at all (`ViewThatFits`), so a cut one never shows; (c) the label on the preview's line; (d)
  shorter labels, a person's to choose. Recommended: (b), since a label's first letters often do not tell accounts
  apart ("p3…" for two), and the header, the composer's placeholder and the favourites name the account whole.
- **File the libadwaita issue on its shortcut labels:** `AdwShortcutLabel` (Linux's shortcuts dialog) words a key
  by its keysym name (`gdk_keyval_name` through the "keyboard label" context), so English shows "BackSpace",
  "Page_Up" and "Page_Down" where GTK's own accelerator labels say "Backspace" and "Page Up". The app cannot change
  it short of translating gtk40's domain for English.

- **Go To's rules, matters of taste** (docs/palette.md, section 2), not built:
  - *Linux's New Group Without People* (New Conversation, before anything is typed) ends in GNOME's go-next, as a
    row that pushes a page does, though the page asks for a name, which rule 2 marks with "…" (the Mac's New Group…
    has "…" and no chevron). Recommended: keep GNOME's go-next on Linux's navigation rows, the platform's own mark
    for a page pushed in place, and say so beside rule 2 as Linux's reading of it.
  - *A command that waits* (New Thread behind the lobby): dim with why as its line on both, but Linux lets it be
    highlighted and chosen, and says why in a toast, while the Mac's arrows skip it. Recommended: Linux's way on the
    Mac too, so the arrows and VoiceOver reach the row that says why.

- **File the KDE bug on the notification portal.** Vox Nubis does not meet it for a ringing call, but its other
  notifications go through the portal, and every GTK app in a Flatpak meets it with an urgent one. The report, as
  drafted:

  > **Title:** Notification portal: an "urgent" notification from a sandboxed app shows as a normal popup and times
  > out
  >
  > **Product:** plasmashell, Notifications (the `plasmanotify` portal backend)
  >
  > **Versions:** Plasma 6.8.4 (plasma-workspace 6.8.4), xdg-desktop-portal 1.22.2, xdg-desktop-portal-kde 6.8.4,
  > KDE Frameworks 6.33.0, Flatpak 1.18.6, Fedora Kinoite 45, Wayland.
  >
  > **What happens:** a notification a Flatpak app sends through `org.freedesktop.portal.Notification` with
  > `priority` `urgent` shows as a normal popup: it has the timeout bar, no critical stripe, and hides after a few
  > seconds into the history. The same notification sent outside a sandbox to `org.freedesktop.Notifications` with
  > `urgency` 2 is critical and stays until it is answered. For an incoming call, the popup with Answer and Decline
  > goes while the call still rings.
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
  > **Expected:** the portal's `urgent` priority treated as `urgency` 2 (critical): the popup stays until it is acted
  > on or withdrawn, as GNOME Shell does with an urgent portal notification. GLib's `GNotification` sends `urgent` for
  > `G_NOTIFICATION_PRIORITY_URGENT`, so every GTK app in a Flatpak meets this.
- **The Flathub manifest,** which Flathub's rules want the maintainer to write (Flathub mirrors the screenshots
  itself).
- **Captions on files:** Vox Nubis sends text with a file as a message of its own; Talk sends a caption on the file
  (`media-caption`), which Vox shows. Whether to send them too; fine as is meanwhile.
- **Reply on a message's notification** on Linux: the portal takes buttons only; whether its newer button purposes, or
  Plasma's own field, could take text is unclear.
- **Conversation windows stay the Mac's,** proposed as a difference on purpose (GNOME's chat apps keep one window).
- **The emphasis keys only wrap** (Ctrl+B again adds a second pair), as the Mac's Format menu does; toggling is a small
  change for both apps.
- **Read rows' last message and the rows' time** are libadwaita's dimmed text, 3.1:1 on the sidebar in the light style
  (AA asks 4.5:1; the same in GNOME's own sidebars).
- **The Mac's light fill:** Grey is the default, Sky the alternative; the maintainer's to confirm.
- **WebM, MKV and Ogg on the Mac** open in another app (option 1 built; recommended: keep it, no second media stack).
- **The release notes are the commit subjects,** and some read as the developers' ("Every text of the app through
  tr()"). Recommend: subjects written for users where they reach the notes, or a scope that keeps them out.
- **FaceTime's default ringtone:** the Mac rings with Opening (ToneLibrary's default); iPhones have rung with
  Reflection since 2017.
- **The OBS virtual camera on atlas** (`v4l2loopback`) is not offered: PipeWire lists its device but no source.
  Offering V4L2 devices PipeWire does not list (`v4l2src` beside PipeWire's) would bring it back, and with it V4L2's
  view of every camera PipeWire leaves out.
- (both) **The Archived filter emptying** while its conversation stays open keeps the filter on Archived; Show All is
  the way back. Left as is.
- **Decisions taken in rounds, built as described, for the maintainer to confirm** (each recommended kept):
  - Polls, threads and breakout rooms on Linux: New Thread is a page of the Threads dialog (Add's Thread…, the
    dialog's plus, Go To); New Thread… is a core command for both apps; Most Choices is a combo row; the new poll dialog
    stays open on a refusal; who voted is the names joined with commas; a dialog opened from a menu takes its focus
    again so Orca says it; a participant's bar fetches the main conversation on each list while it has rooms.
  - Linux follow-ups: a breakout room counts in its main conversation once, and New Messages opens that; the
    launcher's count; one tooltip, "New Messages in N Conversations"; after End Poll the focus goes to the poll's
    heading; one toast for a forward's outcome and failures; "Forward to N", the note row, Enter ticking the first row;
    `send_each` in the core.
  - The second Linux sweep: a room counts in its main conversation's row only where its messages alert; Search Messages
    from Go To starts empty; Add People… opens the add page; Escape in a dialog's search field closes the dialog; the
    deploy script mirrors the tarball.
  - The third Linux sweep: Go To over the call window; a ring while typing waits for a 3 s pause; Escape in a people
    picker on a pushed page goes back; a loopback push server not tried from another machine; new connections when the
    network comes back and a 30 s retry while offline.
  - The Mac's sheets: the core takes the platform's UTC offset rather than a time zone library; Forward's note goes
    first as its own message; the hover bar has Forward; Scheduled Messages offered wherever one may write; the
    picture's menu a pencil on the picture (other image types become PNG in Swift; recommended into the bridge's
    `prepare_file`); a group may have one person; the bridge's `JoinableConversation`.
  - The Mac's polls, threads and breakout rooms: "End Poll…" with an alert; who voted once a public poll ends; the
    thread pane's field plain text; Reply in Thread opens the pane focused; the poll and breakout sheets read the server
    every 10 seconds while open; a vote fetches the poll first; the breakout sheet's summary lines are Swift's
    (recommended into the core when the rooms move there).
  - Threads never missed: the thread view does not move Talk's read marker; a thread set to Off still shows its marks;
    the Mac's count inside the toolbar button.
  - Go To, decided while building: colliding aliases changed ("mute conversation", Start Call's "phone, dial");
    alternatives share aliases; the shortcuts dialog drops a title's "…"; every place opened counts as use; the
    matching details (`docs/palette.md`, "Ranking"); Home and End stay the field's; 8 rows before typing and 10 users
    asked; Add People… opens the participants page; the window built once; message mode searches the open
    conversation's loaded messages only; Conversations with asks up to 30 groups for their members;
    Privacy always shows; message mode's keys.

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
  from emails or CSV, dial-out to a phone (`call/{token}/dialout/{attendeeId}`, which needs a SIP bridge), and policies
  set by an administrator. An "Open in Browser" item reaches them where it helps.
- **Ringtones made with Stable Audio Open** (approved, then dropped for now by the maintainer on 2026-12-24; not
  started unless the maintainer brings it back): Stable Audio Open Small (`stabilityai/stable-audio-open-small`, about
  340M parameters, on the CPU, clips up to 11 s, the Stability AI Community License), run locally. Its Hugging Face
  repository is gated (an account that agreed to its terms and a read token, the maintainer's). Then 30 to 50
  candidates across styles (marimba, bells, plucks, soft chimes, a classic double ring), several seeds each, into
  `~/developer/Private/Default/review/ringtone-candidates/`, trimmed and set to one loudness, with a manifest of each
  file's prompt, seed and model version; the maintainer listens and picks; the picked tones added, marked CC0, with
  their origin in the tones' README.
