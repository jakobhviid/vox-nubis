# UX review, December 2026: what is done

The items of `docs/ux-review-2026-12.md` that are done, moved here when the review was gone through again on Linux
on 24 December 2026 (that file says how; it keeps what is open). Each says how it was judged: **seen** in the GNOME 50
VM against the lab's Nextcloud, with the screenshot's name (in `~/developer/Private/Default/shots/linux-ux-pass/` on
the machine that ran the pass), or **from the code** where the lab cannot show it or it was not run. DESIGN.md
describes each as built.

## Done in the pass of 24 December 2026 (12)

Before and after screenshots for each.

- **Sign-in errors** (should fix): the error stays under the field in red with the field marked, in a sentence, and
  when no scheme was typed a line says https:// was tried and that a server without a certificate needs http://.
  Seen: `31-signin-error-before.png`, `33-signin-error-after.png`.
- **Waiting for the browser** (should fix): Cancel, Open Again and Copy Link under the spinner, with a hint for when no
  browser opened, in the button's place so the page does not jump. Seen: `30-signin-before.png`,
  `34-signin-waiting-after.png`, `35-signin-copied.png`.
- **Sign In with an empty address, the notice's width** (polish): Sign In is insensitive until there is text; the
  notice keeps to the page's clamp. Seen: `30-signin-before.png`, `32-signin-after-empty.png`,
  `63-signin-empty-light.png`, `64-signin-typed-light-crop.png`.
- **The app icon on the welcome page** (polish): shown where installed (`63-signin-empty-light.png`), and where the
  icon theme lacks it the symbolic cloud stands in (`32-signin-after-empty.png`, a session without the app's icons).
  The icon's drawing itself waits for the maintainer.
- **Mentions** (should fix): the suggestions open at the caret, with avatars, the first row selected. Seen:
  `11-mention-popover-before.png`, `44-mention-after.png`.
- **A failed message's state** (should fix): "Not sent" in red in the bubble's foot, the reason in its tooltip, beside
  Retry and Discard. Seen: `29-failed-before.png`, `55-not-sent-after.png`, `56-not-sent-discarded.png` (Discard).
- **File cards** (should fix): a click opens the file in its app (fetched first, through the desktop portal; GNOME's
  Open With chooser where no app is set), or plays it; a Save As button on the card; no grey panel inside the bubble.
  Seen: `03-pictures-files.png`, `44-mention-after.png`, `47-file-open-toast.png`, `49-file-open-with.png`,
  `50-file-save-as.png`.
- **The picture viewer** (should fix): zoom with Ctrl and the wheel, a pinch, a double click, Ctrl+plus, minus and 0;
  the sender and time in the subtitle ("Ben Hart, 06:47 · 1 of 3"). Seen: `23-viewer.png`, `51-viewer-after.png`,
  `52-viewer-zoomed.png`. The legacy `web-browser-symbolic` was replaced before this pass. The dark backdrop no longer
  applies: GNOME's image viewer (Loupe) follows the style today, as the viewer does.
- **Unread badges** (part of "Every row is bold", should fix): the accent for a plain unread count (a tint, readable
  at AA in both styles), filled for a mention, grey while notifications are off and for the archive's count of the
  rest. Bold while unread was done before. Seen: `00-start.png`, `37-list-badges-dark-after.png`,
  `57-light-after-40s.png`.
- **Search with no match** (polish): "No Conversations Found" above "Search messages for …". Seen:
  `16-search-no-match.png`, `53-goto-nomatch-after.png`.
- **Deleted messages** (polish): a quiet italic "Message deleted" without a bubble. Seen:
  `01-design-review-wide-light.png`, `44-mention-after.png`.
- **Editing** (polish): a pencil in the bar, and Send becomes a check ("Save Edit"); Escape brings the arrow back.
  Seen: `12-edit-up.png`, `45-editing-after-crop.png`, `46-editing-cancelled.png`. The bubble being edited is not
  marked yet (open, in the review).

## Done after the pass (1, and part of one)

- **Closing the details panel** (polish) gives the focus back to the details button where the focus was in the
  panel (Escape, or the window narrowing). Seen in the fifth Linux sweep: the panel over a 420-pixel-wide window,
  Tab into it, Escape, the focus ring on the details button (`07-details-closed-focus.png` in
  `~/developer/Private/Default/shots/linux-sweep-5/`).
- **Mark as Read on a message's notification** (part of a polish item), as the Mac's: it reads the conversation up to
  its last message, the window left as it is. Seen in the sixth Linux sweep (46428f9): the button in GNOME's message
  list, the conversation read on the server, still read after 40 s, and with the window closed into the background.
  Reply stays open (in the review).

## Done before the pass (46)

### The top ten

1. **The narrow layout:** fits at 360 px, the header holds back, call, details, menu and close. Seen:
   `07-narrow-360-light.png`, `10-narrow-conv-dark.png`, `61-narrow-light-conversation-crop.png`.
2. **The send button:** the app's own arrow, flat while empty, the accent with text. Seen:
   `01-design-review-wide-light.png`, `11-mention-popover-before.png`.
3. **One's own bubble, mentions, avatars after a style change:** an accent tint, mentions in the accent, avatars
   reloaded in dark. Seen: `01-design-review-wide-light.png`, `09-narrow-list-dark.png`.
4. **Message actions:** hover toolbar, the app's menu on right click, Delete last and asking. Seen:
   `02-markdown-reply.png`, `47-file-open-toast.png`.
5. **An incoming call while focused:** the in-app call dialog, the call bar and Join with its length. From the code
   (`incoming_call.rs`, `call_bar.rs`); calls were not run in this pass.
6. **Code fences and Up's placeholders:** headings, code and quotes drawn; Up edits plain text. Seen:
   `02-markdown-reply.png`, `12-edit-up.png`.
7. **Read state:** one tick when sent, own messages never unread. Seen: `24-offline-send-0s.png`,
   `27-online-again.png`.
8. **Keyboard and screen reader in the main view:** rows and timeline updated in place, F6 between panes, names on
   rows, messages, chips and badges. From the code and the earlier rounds' checks; Orca not heard (ROADMAP).
9. **The call window's basics:** the camera always available, device menus on the microphone and camera, End Call for
   Everyone, display names. From the code (`call_window.rs`).
10. **Destructive actions:** Preferences does not focus Sign Out, Sign Out… and Leave… ask. Seen:
    `13-preferences.png`, `17-row-menu.png`.

### Context menus

- Menus as `GMenu` popovers with sections and radio items, at the pointer, from the keyboard; the row menu's order
  with Leave… last; Schedule Message… in the Add menu. Seen: `17-row-menu.png`; the rest from the code.

### The sidebar

- **Status dots on one-to-ones** and in Participants. Seen: `00-start.png`, `59-participants-words.png`.
- **The row menu** (see Context menus). Seen: `17-row-menu.png`.
- **Rows hold still under the pointer.** From the code (`window.rs`, `pointer_in_list`).
- **No selection in the collapsed layout.** Seen: `08-narrow-list-light.png`.
- **The archived page** with its title and back button, its empty page, Undo after archiving. Seen:
  `18-after-archive.png` to `22-after-unarchive-40s.png`.

### The conversation header

- **The subtitle** "4 people · 2 online". Seen: `01-design-review-wide-light.png`.
- **The header at narrow widths.** Seen: `10-narrow-conv-dark.png`.
- **Join** as a labelled button with the length. From the code.

### The timeline

- **The jump button** inside the column, faded in, with a count. Seen: `01-design-review-wide-light.png`.
- **Alignment** to one inset. Seen: `02-markdown-reply.png`.
- **The picture group** of three across. Seen: `03-pictures-files.png`.
- **Reply quotes** go to the quoted message. From the code (`message.rs`).
- **Reactions:** who reacted in the tooltip, a trailing add button, one's own outlined. From the code.
- **Markdown** headings, quotes, code. Seen: `02-markdown-reply.png`.
- **The "N more" toggle** at 24 px. From the code (`style.css`).
- **The selection highlight** cleared after a menu. From the code.
- **The desktop's clock format.** From the code (`util.rs`).

### The composer

- **The Add menu** with File…, Poll…, Schedule Message…. From the code.

### The details panel

- **The description** left-aligned with Show More. Seen: `05-details.png`.
- **Participants and Shared Items** above Notifications. Seen: `05-details.png`.

### Dialogs

- **Preferences:** the focus not on Sign Out, the Privacy group. Seen: `13-preferences.png`,
  `14-preferences-privacy.png`.

### Sign-in and connection

- **Losing the server:** a banner, "Cannot reach the server", with Retry, and a message written meanwhile sent on
  reconnecting. Seen: `26-offline-30s.png`, `27-online-again.png`.

### Calls

All from the code (`call_window.rs`); calls were not run in this pass.

- Names, mute and hand in an `.osd` pill on the tile.
- Tiles sized from the window.
- Reactions floating over the stage.
- Raise Hand as a symbolic icon, Lower Hand and Unmute as the tooltips flip.
- Full screen (F11 and a button).
- Call notifications name who started the call.

### Notifications

- Message notifications carry the sender's or the conversation's picture. From the code (`window.rs`).
- The missed call's notification has a body with the time. From the code.

### Keyboard navigation and focus

- F6 between the sidebar, the timeline and the composer. From the code (`areas.rs`).

### Accessibility

- Accessible names on icon-only controls. From the code and the earlier rounds' checks.
- Message rows read as one label with author, time and text. From the code.
- Unread badges read as "4 unread messages, mentioned". From the code.

### Motion and feedback

- Server errors as sentences in toasts (`vox_core::failure`). From the code.
