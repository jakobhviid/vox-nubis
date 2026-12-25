# Design review: threads, the right sidebar, archived conversations, the Mac search field

2026-12-25. Read-only review (nothing changed). Confidence per suggestion: high / medium / low. Size: small / medium / large.

## 1. Unread threads

**Today: nothing says a thread has new replies, on either app.**
- Talk has no per-thread read state; the read marker is per conversation. It notifies thread replies only to followers at "always", plus mentions and replies to one's own message.
- Mac: the toolbar Threads button has no badge; popover rows and the timeline summary ("N replies") have no unread mark.
- Linux: no threads button (Threads is a conversation-menu item); the dialog rows show "N replies · time".
- Worse: a reply folds into its summary, maybe far up. Linux marks it read the moment it arrives (seen = newest held, folded replies included), so it is never seen. The Mac keeps the conversation unread with nothing new at the foot (seen = newest row on screen). Different, both wrong.
- The sidebar preview shows the reply with no sign it is in a thread.
- Following a thread is in SPEC but built in neither app; talk-api already wraps it.

| # | Suggestion | Apps | Confidence | Size |
|---|---|---|---|---|
| 1.1 | A thread reply is read only when its summary is on screen or the thread is open (rule in the core) | both | high | small-medium |
| 1.2 | Unread mark on the summary: accent dot and "2 new replies" | both | high | small |
| 1.3 | Pill at the foot while an unread summary is off screen: "New reply in Release date" | both | medium | small-medium |
| 1.4 | Mark on the entry point: Mac toolbar Threads button badge (or the call window's pill), bold rows with a dot; Linux via 2.1 | both | medium | small |
| 1.5 | Follow a thread: bell menu with Talk's levels (Default, All, Mentions, Off) | both | high | small-medium |
| 1.6 | Row preview names the thread: "Carol in Release date: Friday works" | both | medium | small |

## 2. Threads design

**Verdict: not wrong.** Fold, summary and side pane are the Slack / Teams / Mattermost / Talk-web model and fit Talk's data (a titled root whose replies live in the conversation). Discord's sub-channels would fight Talk's list, and Talk web does not do that either. What lags: attention (section 1), no list across conversations, the thread view's rendering (Linux plain text, no pictures, reactions or menu, max 100), and Linux's modal dialog hiding its conversation.

| # | Suggestion | Apps | Confidence | Size |
|---|---|---|---|---|
| 2.1 | Linux: threads in the details side panel (AdwNavigationView), not a dialog; a Threads row with the unread count | Linux | medium-high | medium |
| 2.2 | Thread view draws messages like the timeline (bubbles, pictures, reactions, menu, older pages) | both, Linux first | high | medium-large |
| 2.3 | Thread title on the summary and on "In thread" replies (a recorded parity gap) | both | high | small |
| 2.4 | A "Threads" view across conversations (followed threads, API wrapped) | both | medium | large |
| 2.5 | Keep the fold with 10 in place, the Mac popover, Linux's Reply into the main composer | both | high | none |
| 2.6 | No Threads button in Linux's header bar (2.1 gives it a home) | Linux | low-medium | none |

## 3. The right sidebar (details)

**Verdict: structurally right on both** (Linux: utility pane with pages and boxed lists; Mac: inspector tabs like Keynote and Xcode). Common weakness: my settings (notifications, archive) mixed with everyone's (moderation). The Mac Info tab is a wall of switches for moderators. Talk web keeps settings in a dialog (Personal / Moderation / Permissions / Danger zone).

| # | Suggestion | Apps | Confidence | Size |
|---|---|---|---|---|
| 3.1 | Mac: a fourth "Settings" tab for moderators; Info keeps notifications, archive, Leave | Mac | medium | medium |
| 3.2 | Linux: no Settings row for members (a page for one row is a dead end); Leave on the first page | Linux | high | small |
| 3.3 | Archive as a button beside Leave (replaces Linux's switch; adds the Mac's missing one) | both | medium | small |
| 3.4 | A one-to-one shows the person (status, status message, profile), not "Participants · 2" | both | medium | medium |
| 3.5 | Newest shared pictures strip and first avatars on the first page | Linux mainly | low-medium | medium |
| 3.6 | Keep pages vs tabs, F9 / Option-Cmd-I, destructive actions at the foot, centred header | both | high | none |

## 4. Archived conversations

**Today.** Linux: an "Archived" row at the very end of the list pushes a page; first archive toasts with Change... and Undo, later ones "Archived" with Undo; also a switch in details. Mac: a folded grey "Archived" section at the list's foot (chevron only on hover); the first archive puts a cramped note under the search field; later archives give no feedback (Undo only via Cmd-Z). Both: the first archive silently changes the server setting; an open archived conversation shows no sign; one's own message never unarchives.

**Why it reads badly:** it sits at the end of the list looking like nothing (HIG: avoid critical items at the bottom of a sidebar); a hidden side effect explained in a cramped note; feedback differs first vs later; nothing inside says "archived".

**Patterns:** "done, back on activity" (Gmail, Teams Hide, Signal, Telegram), which the new default now makes ours; a view replacing the list (Messages for Mac filter, Talk web, Signal); a top row with a count (WhatsApp, Telegram); a collapsible section (Fractal, our Mac).

| # | Suggestion | Apps | Confidence | Size |
|---|---|---|---|---|
| 4.1 | Mac: Archived as a sidebar filter as in Messages (filter control at the top, View > Show: All / Unread / Archived); drop the folded section | Mac | medium | medium |
| 4.2 | Linux: keep the pushed page (GNOME's sub-list pattern) but pin its entry above the account at the foot, outside the scrolled list | Linux | medium | small |
| 4.3 | Retire the first-archive mechanic: with the default on, set the server setting at sign-in; same feedback every time (Linux toast with Undo; Mac Cmd-Z as Mail) | both | high | small |
| 4.4 | An open archived conversation says so (quiet "Archived" or a bar with Unarchive); sending there unarchives | both | medium | small |
| 4.5 | Keep search finding archived ones, the attention-only badge, Leave's Archive Instead, Ctrl-Cmd-A | both | high | none |

## 5. The Mac sidebar's search field

**Today:** standard `.searchable(placement: .sidebar)`, a fixed field at the sidebar's top.

**Verdict: keep it fixed on the Mac.** Pull-to-reveal is iOS (`hidesSearchBarWhenScrolling` is iOS-only). The HIG (Search fields, iPadOS and macOS): "Include search at the top of the sidebar when filtering content or navigation there." Apple's Messages for Mac guide: "Click in the search field at the top of the sidebar." GNOME hides search until activated, which Linux already does.

| # | Suggestion | Apps | Confidence | Size |
|---|---|---|---|---|
| 5.1 | Keep the Mac field fixed at the sidebar's top | Mac | high | none |
| 5.2 | Only to cut chrome: toolbar trailing search as in Mail and Notes (but results show in the sidebar, which the HIG ties to sidebar placement) | Mac | low | small |
| 5.3 | Keep notes and banners from crowding under the field (follows from 4.3) | Mac | medium | small |
| 5.4 | Linux: keep as is | Linux | high | none |

## Top five, in order

1. Thread replies are never lost: read only when seen, unread dot and count on the summary, a pill at the foot (1.1, 1.2, 1.3). Both, high, small-medium.
2. Retire the first-archive side effect and note; same Undo feedback every time (4.3). Both, high, small.
3. Follow a thread (1.5). Both, high, small-medium.
4. Where the archive lives: Mac sidebar filter, Linux pinned entry, archived conversations say so when open (4.1, 4.2, 4.4). Medium, small-medium.
5. Linux threads in the side panel, drawn like the timeline (2.1, 2.2). Medium-high, medium.

Next after these: the Mac inspector's moderation tab (3.1) and the thread title in the timeline (2.3).

## Sources

- Apple HIG, Search fields: https://developer.apple.com/design/human-interface-guidelines/search-fields
- Apple HIG, Sidebars: https://developer.apple.com/design/human-interface-guidelines/sidebars
- Messages for Mac, search: https://support.apple.com/guide/messages/icht6d66aae3/mac
- Messages for Mac, filter: https://support.apple.com/guide/messages/icht1019/mac
- GNOME HIG, Utility panes: https://developer.gnome.org/hig/patterns/containers/utility-panes.html
- GNOME HIG, Search: https://developer.gnome.org/hig/patterns/nav/search.html
- Slack threads: https://slack.com/help/articles/115000769927
- Mattermost threads: https://docs.mattermost.com/end-user-guide/collaborate/organize-conversations.html
- Teams follow threads: https://support.microsoft.com/topic/99e0d295-ea4a-4570-a547-97c694ad522e
- Signal archiving: https://support.signal.org/hc/en-us/articles/360007321231
- Nextcloud spreed (read, not copied): lib/ResponseDefinitions.php, lib/Chat/Notifier.php, src/components/RightSidebar, ConversationSettingsDialog.vue
