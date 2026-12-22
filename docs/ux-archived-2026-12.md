# Archived conversations, UX review, December 2026

The question: does the way Vox Nubis handles archived conversations make sense, or is it a Nextcloud quirk
implemented oddly? Checked against Talk's server and web client and against what Signal, WhatsApp, Telegram, Slack,
iMessage, Gmail, Superhuman and GNOME's apps do.

Run in the lab: a release build of develop at 3627f98 in the GNOME 50 VM (`ind-vox-gnome-6`), against
`ind-vox-nc-1` (Nextcloud 35.0.4, Talk 25.0.10), signed in as a lab user of its own (mira) with otto and frida
writing to her. Four of her conversations were archived (three groups through the API, the one-to-one with Otto from
the row menu), then each case below was tried and screenshotted where it happens. Screenshots are in
`lab/gnome-vm/screenshots/ux-archived/` (git-ignored, on the machine that ran the review). Code references are to
`linux/vox-nubis/src/window.rs` and `shared/vox-core/src/conversations.rs`.

## The verdict

Talk's model is sound and fits a work chat: archiving tidies the list and changes nothing else; muting is the
notification level, a separate choice; whether a conversation comes back on new messages is the person's own server
setting, the same on every device. The foot row is Talk's web pattern too, and a reasonable one.

What is odd is ours: Vox Nubis makes an archived conversation **silent**. No notification, no ring for a call, and no
sign anywhere in the main list, even for a mention or a one-to-one message, while the server still sends those
notifications to the person's phone and web browser. That is not a Nextcloud quirk; it falls out of the notification
loops walking only the visible list (`list.ordered()`), and no doc says it was meant. The rest are presentation gaps:
search skips archived conversations, the archive has no title or way back at the top, archiving gives no feedback,
and Talk's "unarchive on new messages" setting is not offered.

## What Vox Nubis does today

| | Today | Talk's server | Talk's web client |
|---|---|---|---|
| Where | "Archived Conversations (N)" row at the list's foot, a folder icon, N the number archived (`01-list.png`); shown only when there are some | Per person (`isArchived` on the attendee); the list is not filtered | "Archived conversations" button at the sidebar's foot, only when there are some |
| Getting there and back | The row swaps the list in place; "Back to Conversations" is a row at the foot of the archived list; the header still says "Vox Nubis" and keeps the sort button, which does nothing there (`02-archived-view.png`) | | A view titled "Archived conversations" with "Back to conversations"; "You have no archived conversations." when empty |
| Archiving | Row menu only (`03-row-menu.png`); the row vanishes at once, the count goes up, no toast and no Undo (`04-after-archive-0s.png`). Not in the header menu (`11-header-menu.png`) or details | `POST /room/{token}/archive` | "Archive conversation" in the conversation's menu and settings; the Leave dialog offers "You can archive this conversation instead." |
| Unarchiving | Row menu in the archive; the row vanishes, the person stays in the archive, no feedback; the highlight jumped to another row (`13-after-unarchive-0s.png`) | `DELETE /room/{token}/archive` | "Unarchive conversation" |
| Notifications | None, at any level, mentions and one-to-ones included (`notify_unread` walks `list.ordered()`); checked on D-Bus: only the non-archived control message notified | Unchanged by archiving: sent as the notification level allows. The lab server queued "Otto mentioned you in conversation Hiring panel" and "Otto sent you a private message" for the archived ones | Bell notifications as usual |
| Calls | No ring, no notification, no dialog (`notify_calls` walks `list.ordered()`); a one-to-one call from Otto in an archived conversation was visible only because it happened to be open (`15-call-in-archived.png`); the server queued its call notification | Unchanged by archiving (since `archived-conversations-v2`) | Rings; the archive button gets a dot |
| Sign in the main list | None; a mention shows only inside the archive, as an accent badge (`06-mention-and-dm-into-archived.png`, `08-archived-with-mention.png`) | | A dot on the archive button for an unread mention, an unread one-to-one or a call; plain unread messages do not light it |
| Unread counts | Left out of the tray's unread and the total | | Left out of the counters; the tab title's mark counts them only for a mention or a call |
| Search | Filters only the list shown: "Hiring" found nothing while "Hiring panel" was archived, and the archive row kept its stale "(4)" (`09-search-misses-archived.png`) | | Search includes archived conversations, marked "Archived" |
| New message | Stays archived (server default); the row moves up inside the archive only | Stays archived unless the person's `conversations_unarchive` says otherwise | Setting under Talk settings, "Conversations" |
| Server unarchive | Followed: with `conversations_unarchive` set to `mention`, a mention brought Hiring panel back with an accent badge on the next refresh (`16-server-unarchived-on-mention.png`). The setting itself is neither read nor offered | `never` (default), `mention` (a mention, `@all`, a reply to one's message, any one-to-one message), `always`; others' messages only, never a call (Talk 25.0.6) | "Unarchive conversation when new messages are received": Off, @-mentions only, All messages |
| Sort, favourites, drag | The archive is always by latest activity, favourites first without a heading; an archived favourite leaves Favorites; dragging is off there | Favourites are separate from archive | |
| Open conversation | An archived conversation opened stays open with no row selected once one goes back; nothing in it says it is archived | | |

## What Talk means by archiving

- `archived-conversations-v2` (Talk 20.1) replaced a v1 that held back `@all` and call notifications for archived
  conversations; v2 dropped both exceptions (spreed PRs 13814 and 13829). Archiving does not change notifications
  (spreed issue 13521). `lib/Chat/Notifier.php` and `lib/Notification/` never look at it, confirmed in the lab.
- Talk's own hint: "Archived conversations are hidden from the conversation list by default. However, they will still
  appear when you search for the conversation name or access a list of archived conversations." Talk for Android
  adds: "Direct mentions will still be received."
- Since Talk 25.0.6 (spreed PR 19521), the person's `conversations_unarchive` setting (`config => conversations =>
  unarchive` in the capabilities, set through `POST /settings/user`) brings an archived conversation back on others'
  messages: `mention` as Talk would mark it (a mention, `@all`, a reply to one's own message, any one-to-one
  message), `always` on any. Own and system messages and calls never unarchive. It is a server setting, so it holds
  on every device and in every client.
- The Dashboard widget hides archived conversations unless they have an unread mention, an unread one-to-one or
  important message, or a call.

So the server's model is: **hidden, not muted, back only if the person asked for it.** Everything else is the
client's presentation.

## What other apps do

Two models, and what each needs from the presentation:

- **Done, back on activity.** Gmail and Superhuman's archive (Done), Microsoft Teams' Hide, Slack closing a direct
  message, Signal's and Telegram's archive for chats that are not muted: archiving says "nothing to do here now",
  and the next message brings it back. Nothing can be missed, so the archive itself can be plain.
- **Shelf, stays put.** WhatsApp with "Keep chats archived" (its default since 2021), Telegram and Signal for muted
  chats: archived chats stay archived and are quiet, and the archive row shows an unread count so nothing is lost.
  Here archiving and muting are one act.
- **Talk sits between them:** a shelf that still notifies, with the "back on activity" model one setting away. That
  is a good fit for work chat, where a missed mention or call costs more than a ping: tidying the list and silencing
  people are different choices, and Talk keeps them apart (the notification level is the mute).
- **No archive:** iMessage (delete, Hide Alerts, pins); Fractal and Element instead have list sections (Favourites,
  Low Priority, Historical). Slack's "archive" means something else: a channel made read-only for everyone.

Presentation: Signal Desktop and Talk's web client put the archive at the list's foot; WhatsApp and Telegram at the
top, where a phone's thumb and pull-down reach it. The foot suits a desktop sidebar whose top is the active work.
What every app with an archive shows is a sign on its entry when something in it needs the person; none hides a
mention or a call there without trace.

## Recommendations, ranked

Each says what the person would see and whether it follows or fights Talk. None changes what is archived on the
server except through Talk's own endpoints and setting, so other clients stay in step.

1. **Archived conversations still reach the person** (must fix; follows Talk). Notify and ring for archived
   conversations as their notification level and Calls switch allow, exactly as for the rest: walk every
   conversation in `notify_unread` and `notify_calls`, not `list.ordered()`. Clicking the notification opens the
   conversation and shows the archive page with it selected (5). Today the phone buzzes and the desktop, the device
   the person is at, stays silent. Someone who wants quiet sets Notifications to Off or Mentions Only; see "Needs
   Jakob", A.

2. **The archive row says when something in it needs you** (must fix; follows Talk's web client). An accent badge on
   the row counting archived conversations with an unread mention, an unread one-to-one message or a call on; plain
   unread messages in groups do not count, so the archive stays calm. Drop the total "(4)", which says nothing
   useful. The same things count for the tray's attention state. A screen reader reads "Archived, 2 need attention".

   ```
   │ PA  Project Atlas              14:48 │
   │     Frida: Draft roadmap is up… (1)  │
   ├──────────────────────────────────────┤
   │ [▣] Archived                    (2)  │  ← accent badge, only when a mention, one-to-one or call waits
   ```

3. **Offer Talk's own "Unarchive on New Messages"** (should fix; follows Talk, server setting). In Preferences, a
   combo row with Talk's three choices, Off, Mentions Only, All Messages, read from `config => conversations =>
   unarchive` and set through `TalkSetting` as read privacy is (put back with a toast if refused), shown only where
   the capability has it (Talk 25.0.6 and later). Subtitle: "The same on every device." This gives people who prefer
   Signal's or Gmail's "back on activity" model what they expect, through the server, so the web and phone agree.
   The list already follows the server's unarchiving.

   ```
   Conversations
     Unarchive on New Messages        [ Off           ▾ ]
     The same on every device           Off · Mentions Only · All Messages
   ```

4. **Search finds archived conversations** (should fix; follows Talk's web and Android clients and Talk's own hint).
   While a search is typed, filter archived and other conversations together; an archived row carries a small
   archive icon after its name (and "archived" in its accessible label); hide the archive row while searching.

   ```
   │ [ Hiring                        ⌫ ] │
   │ HP  Hiring panel  [▣]          14:54 │
   │     Otto: @Mira second ping…    (3)  │
   │ [⌕] Search messages for "Hiring"     │
   ```

5. **The archive is a page of its own** (should fix; presentation only; was polish in the earlier review). Push it
   as an `AdwNavigationPage` in the sidebar's own navigation view: header "Archived" with libadwaita's back button at
   the start (Escape and Alt+Left go back, as in any GNOME navigation), no sort button (the archive has one order),
   and an `AdwStatusPage` "No Archived Conversations" when the last one leaves. The foot row stays the way in. This
   is the HIG's pattern for a sub-list, puts "back" where people look for it rather than below a list of any length,
   and works the same in the narrow layout.

   ```
   ┌──────────────────────────────────────┐
   │ ‹        Archived                    │
   ├──────────────────────────────────────┤
   │ HP  Hiring panel               14:54 │
   │     Otto: @Mira second ping…    (3)  │  accent: a mention
   │ O   Otto                       14:54 │
   │     Ping, 3pm review?           (2)  │
   │ O2  Offsite 2025               14:52 │
   │     Otto: One more: the invoice (2)  │
   └──────────────────────────────────────┘
   ```

6. **Say what happened, and let it be undone** (should fix; follows Talk). Archiving shows a toast "Otto archived"
   with Undo (the `DELETE` endpoint); unarchiving from the archive shows "Otto moved to Conversations". A row that
   vanishes with only a count changing at the foot reads as lost, and archive sits next to Leave in the menu.

7. **Archive from the conversation, not only its row** (should fix; follows Talk's web client; the earlier review
   asked for it too). Archive Conversation (or Unarchive) in the header menu and in the details panel's settings,
   with Talk's hint in plain words under it ("Hidden from the list. Notifications are unchanged; find it in
   Archived or by search."). The Leave dialog offers Archive as the gentler choice, as Talk's does.

8. **The open conversation stays findable** (polish). Opening an archived conversation (from a notification, a
   search or New Conversation finding an existing one-to-one) shows the archive page with its row selected; after
   unarchiving the open one, its row is selected in the main list. Fix the highlight that jumped to another row
   after Unarchive (`13-after-unarchive-0s.png`).

9. **Small consistencies** (polish). In the archive, an unread one-to-one gets the accent badge as a mention does,
   as Talk marks it; "next unread" works inside the archive page; an archived favourite keeps its star there.

## What Talk forces, and what is ours

- **Forced by Talk:** archive is per person and the same on every device; the server never filters the list; it
  notifies and rings for archived conversations as for any other; it brings one back only by the person's
  `conversations_unarchive` setting, on others' messages, never on calls. A client must show `isArchived` as the
  server has it (PRINCIPLES.md 5).
- **Talk's web client's choices, which are worth following:** the foot entry, a dot for mentions, one-to-ones and
  calls, search across both, archived conversations out of the unread counters.
- **Ours:** silence for archived conversations, no sign in the main list, search that skips them, the in-place swap
  with "back" at the foot, the total count, no feedback, archive only in the row menu, and the setting not offered.
  All can change without touching what other clients see.

## Needs Jakob

- **A. Plain messages in archived groups.** Talk notifies them as the level allows (a group at All Messages keeps
  notifying while archived). Recommended: follow Talk (1), since the level is the mute and other devices do the
  same. The alternative is a local rule, "archived groups notify only for mentions", which matches WhatsApp's shelf
  but makes this desktop differ from the phone and web. Mentions, one-to-ones and calls should notify either way.
- **B. The badge's count** (2): count only what needs attention (recommended) or every unread archived
  conversation, as WhatsApp does.
- **C. The setting's home** (3): Preferences, as recommended, or also a hint the first time something is archived
  ("Archived conversations come back on: Off. Change in Preferences"). The first is quieter.
