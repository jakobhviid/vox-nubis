# UX review, December 2026

A review of Vox Nubis on GNOME (develop at 07a3588) against the GNOME HIG, libadwaita 1.8 and what people expect
from Signal, Telegram, Fractal, Element, Slack and GNOME's own apps. It was run in the lab: a release build in the
GNOME 50 VM against the lab's Nextcloud, signed in as alice, in light and dark style, at 1100 and 1280 pixels wide
and at 360 to 400 pixels (the collapsed, phone-sized layout), with a group conversation seeded as bob and carol
(long Markdown, a reply, a link with a preview, three pictures, a file, a poll, reactions, an edit, a deletion,
system messages and a call), a one-to-one call from bob, and the seeded 60-message "Lab group" for scrolling.

Screenshots are in `lab/gnome-vm/screenshots/ux-review-2026-12/` (git-ignored, on the machine that ran the review);
they are named below by file. Code references are to `linux/vox-nubis/src/`.

Severity: **must fix** (broken, inaccessible, or loses trust), **should fix** (clearly below the platform's
convention), **polish** (finish).

Already being fixed elsewhere, and so left out unless something was missed: reacting and replying from the
right-click menu, link cards as wide as their text, the quoted reply's layout and raw Markdown, the find bar's close
button, pasting files and images, HEIC pictures, and call buttons that fall out of step.

## The ten that would most improve the app

1. **The narrow layout overflows its window** (must fix). At 360 and 400 pixels the conversation is wider than the
   window and is cut off at the right: the menu and close buttons, the send button and the bubbles' ends are off
   screen (`28-narrow-360-dark.png`, `27-narrow-dark.png`). Fixed sizes in the timeline are wider than a phone: the
   link card asks for 300 px (`message.rs`, `fill_preview`), picture tiles 178 px each, two across (`picture_group_row`),
   the picture card up to 360 px, and `AdwBreakpointBin` (`details.rs`, `width_request(360)`) clips a child that
   needs more than it has rather than shrinking it. The HIG asks apps to work at 360 px. Let cards and pictures
   shrink (`AdwClamp` with a maximum instead of `width_request`, `GtkPicture` with `can-shrink`, tiles sized from
   the available width), and at the narrow breakpoint move Video Call into the menu so the header holds back, title,
   call, details and menu.

2. **The send button has no icon, and its resting state is a muddy disc** (must fix). `paper-plane-symbolic` is not
   in GNOME 50's Adwaita theme, so the button draws `image-missing` (`05z-composer.png`); while the composer is
   empty it is an insensitive `suggested-action`, which libadwaita draws as the accent at half strength: pale blue in
   light, dark blue in dark, and the "brown circle" of the maintainer's orange accent. Three more names are in
   Adwaita's `legacy` folder, due to go: `web-browser-symbolic`, `emblem-system-symbolic`, `system-users-symbolic`.
   Ship the icons the app needs in a GResource (GNOME's Icon Library has a send arrow, and its icons are CC0), and
   while there is nothing to send show a plain flat circular button (drop `suggested-action` instead of making it
   insensitive), adding the accent once there is text, as Fractal and Telegram do.

3. **One's own bubble fails contrast and shouts in a strong accent** (must fix). `.bubble.own` is
   `--accent-bg-color` with `--accent-fg-color` (`style.css`): white on GNOME's blue is 3.8:1 and on its orange 3.5:1,
   below WCAG AA's 4.5:1 for body text, and the time and read mark at 70 % opacity are about 2.6:1
   (`26-dark-mentions.png`). Mentions are hard-coded `#3584e4` (`message.rs`, `markup`): 3.2:1 on the dark neutral
   bubble, ignoring the person's accent, and one's own mention is a square-cornered blue block that reads as a text
   selection (`08-conv-light-mid2.png`). DESIGN.md asks for AA wherever the app chooses colours. Make one's own
   bubble a tint of the accent over the window's background (for example
   `color-mix(in srgb, var(--accent-bg-color) 18%, var(--window-bg-color))` with the normal text colour, or the
   neutral bubble with an accent edge), so every accent (orange, yellow, pink) stays readable and calm; draw mentions
   in `--accent-color` (read it from `AdwStyleManager:accent-color` for Pango, and follow its changes); keep the time
   at the dim label's contrast. Avatars are fetched for the style at load and not again, so after switching to dark
   they stay white discs (`25-dark.png`, `49-narrow-light.png`): reload them on `AdwStyleManager:dark`.

4. **Message actions are hard to find and hard to reach** (must fix). There are no hover actions, although DESIGN.md
   promises them (`12z.png`). A right click on the text, where people click, opens GTK's own label menu (Cut, Copy,
   Paste, Delete, Select All, mostly greyed out: `09-message-menu.png`) because the label is selectable
   (`message.rs`, `message_row`); only a click on the bubble's padding opens the app's menu. Nothing opens it from the
   keyboard, and Delete sits in the middle of the menu and deletes at once, for everyone (`11-message-menu-own.png`).
   See "Context menus" below for the pattern, the contents and the order; in short: a small toolbar that appears on
   hover and on keyboard focus (React, Reply, More), the menu on right click, long press and the Menu key or
   Shift+F10, the secondary click claimed before the label sees it, and Delete last, asking first.

5. **An incoming call is nearly invisible while the window has the focus** (must fix). GNOME shows no banner for the
   focused app, so with Vox Nubis in front a call from bob was a small phone icon in his row and a sound
   (`43-incoming.png`). Show an in-app incoming call: an `AdwDialog` or a full-width bar over the window with the
   caller's avatar, "Bob is calling", Decline and a suggested Answer (audio) and Answer with Video, also for a group's
   call starting. While in a call, the conversation should say so (an `AdwBanner`, "In a call, 12:34", Return to
   Call), and its row a call icon in the accent; the header's Join should be a labelled button, as DESIGN.md says
   ("Join" with the length), not an icon that only changes colour (`conversation.rs`, `update_call_button`).

6. **Messages render wrongly in two everyday cases** (must fix). A fenced code block shows its backticks and gets no
   block (`06-conv-light-up1.png`): `inline_markdown` turns the fence's backticks into `<tt>` pairs before
   `block_markdown` looks for them (`message.rs`); handle fences before inline marks, and give code a monospace block
   with a background (a `GtkLabel` with a `.code` class, or a `GtkTextView`), headings a larger weight than body.
   Editing one's last message with Up puts the raw placeholder in the composer, "Hello {mention-user1} is the build
   ok" (`20-editing.png`): `on_key` passes `message.message` where the menu's Edit uses `editable_text`
   (`conversation.rs`). Sending an edit as it stands would replace the mention with that text.

7. **Read state is not honest** (must fix, PRINCIPLES.md 2). After sending in the open conversation, its row showed
   an unread badge "1" for one's own message and kept it (`21-poll.png`, `32-wide-dark.png`). Messages that arrive
   while the person has scrolled up are marked read although nobody has seen them (`47-scrolled-new.png`;
   `conversation.rs`, `render`, marks read whenever the newest grew and the window is active). Only the "read by
   everyone" tick exists, so a delivered message looks the same as one still in flight once the clock goes. Mark read
   only while the timeline is at its foot (and on reaching it); never count one's own messages as unread; show a
   single tick for sent and the double or filled one for read, as Signal and WhatsApp do.

8. **Keyboard and screen reader use breaks down in the main view** (must fix). The conversation list is torn down and
   rebuilt on every refresh, every 30 seconds and on each push (`window.rs`, `render_list`), and every timeline
   snapshot replaces the whole list model (`conversation.rs`, `rows_model.splice(0, n_items, ...)`), so keyboard
   focus and Orca's place are lost and announced again. Tab from the composer goes to the sidebar; no message, link,
   picture or reaction can be reached without a pointer (`45-tab3.png`, `46-tab8.png`). The composer has no
   accessible name (its placeholder is a separate label drawn over it); the reply bar's close button has neither
   tooltip nor name; reaction chips read as "👍 2"; unread badges as a bare number. Update rows in place (a
   `GListStore` of conversation objects with `GtkListView`, or diff the `GtkListBox`); splice only what changed; make
   the timeline a focus target with arrow keys between messages and F6 between sidebar, timeline and composer; give
   rows an accessible label ("Carol, 08:56: can you check the notes...", "Design review, 4 unread"); set
   `GtkAccessible` labels on the composer, every icon-only button and the chips ("Thumbs up, 2, including you").

9. **The call window misses basics** (must fix). In an audio call the camera button is insensitive for the whole
   call (`call_window.rs`, `.sensitive(video)`), so video can never be turned on; every other client allows it.
   Waiting alone, one's own tile fills the window (`39-call-audio.png`); with bob in, his tile fills it and one's own
   corner tile did not show (`40-call-two.png`, lab: bob joined through the API without media), and he is named by
   his login "bob" rather than "Bob". The subtitle stays "Joining" while the line below says "Waiting for others to
   join". There is no way to change the microphone, speakers or camera during a call, no End for Everyone (DESIGN.md
   names it), and Leave is libadwaita's tinted destructive style, weak for a hang-up. Make the camera always
   available (asking the portal when first turned on), show the conversation's avatar and "Waiting for others" with
   one's own preview small, use participants' display names, keep one status in one place, add a device menu on the
   microphone and camera buttons (a split button or a popover with radio items), a moderator's End Call for Everyone
   in Leave's menu, and a solid red hang-up as GNOME Calls draws it.

10. **Destructive actions do not ask, and one is the default focus** (must fix). Opening Preferences puts the focus on
    Sign Out (`35-preferences.png`), so Space or Enter signs out, revokes the app password and deletes local data
    without a question (`preferences.rs`; `window.rs`, `sign_out`). Leave Conversation from a row's menu leaves at once
    (`window.rs`, `conversation_menu`), while the same action in the details panel asks; Delete for a message is
    immediate; End Poll sits beside Vote (`21-poll.png`). Ask with `AdwAlertDialog` (destructive response, Cancel as
    default) for Sign Out, Leave and Delete, or offer Undo in a toast where the server allows it; start Preferences
    with nothing destructive focused (`grab_focus` on the first group, or move Sign Out into the account row's
    detail page); put End Poll in the poll dialog's header menu and confirm it.

## What already works well

- The frame is right: `AdwNavigationSplitView` that collapses with libadwaita's back button, `AdwToolbarView`s,
  `AdwOverlaySplitView` details with navigation pages, `AdwStatusPage` empty and error states in the details panel,
  `AdwPreferencesDialog`, `AdwShortcutsDialog` with sections, `AdwAboutDialog` with troubleshooting info.
- The account foot and its menu: radio items for status, the signed-in card, Preferences and shortcuts with
  accelerators shown (`33-account-menu.png`). The conversation menu is a real `GMenu` with sections and a check item.
- New Conversation is a good flow: keyboard first, chips, "Talk" versus "Next", other ways to start above the
  suggestions (`37-new-conversation.png`). The status message dialog is clear (`34-status-dialog.png`).
- The timeline's bones: grouping under one avatar and name, date separators, quiet centred system lines, runs of
  system messages folded with "N more", the "New Messages" line, cached messages shown at once, drafts per
  conversation, pending and failed states with Retry and Discard, upload progress.
- Details: notifications as combo and switch rows, Participants with counts and a per-person menu, Shared Items by
  kind, settings with consequences spelled out, confirmations for clearing, leaving and deleting
  (`13-details.png`, `16-participants.png`, `17-shared.png`).
- The picture viewer's keys and "1 of 3", the find bar's "1 of 25" with Enter and Shift+Enter (`48-find.png`).
- Calls: recording consent asked first, single-key shortcuts named in tooltips, 48 px controls, the speaking outline.
- Words: short, plain, Title Case where GNOME uses it, Talk's own names.

## Context menus

The timeline agent is moving every context menu to `GMenu` in `GtkPopoverMenu`: left-aligned items, sections, radio
items for stateful choices, opened at the pointer without an arrow, from the keyboard and by long press, with the
quick reactions as a custom row at the top of the message menu. That is the right direction and fixes what the
maintainer's screenshot shows (`10-row-menu.png`: centred bold labels that read as buttons, three notification
levels with no sign of the current one, no sections, an arrow hanging off the row, Leave in red). Comments, place by
place.

**Is a context menu the right pattern?**

- *Conversation rows:* yes, as a secondary path. Fractal, Signal Desktop and Telegram Desktop all have one, and a
  sidebar row has no room for a visible button. It must not be the only path: Mark as Read or Unread, Favorite,
  Notifications and Leave are in the conversation's header menu or details already; add Archive to the header menu
  too. Swipe actions on rows are a phone convention libadwaita does not provide; do not build one.
- *Messages:* a context menu alone is not enough on the desktop. The primary pattern there is a small toolbar that
  appears on hover and on keyboard focus at the bubble's upper corner, as Slack, Element, Telegram Desktop and
  Fractal show it: React (a smiley opening the quick reactions), Reply, and More (the full menu). The menu stays for
  right click, long press (touch only, `GtkGestureLongPress:touch-only`) and the Menu key or Shift+F10 on a focused
  message. Swipe to reply is a phone nicety for later.
- *The send button:* Send Later only by right click or long press on Send cannot be discovered. Keep that as the
  shortcut, and add Schedule Message… to the attach menu (renamed "Add", with File…, Poll…, Schedule Message…), or
  make Send an `AdwSplitButton` only when the composer has text.

**What belongs in each, in order**

- *Conversation row:* Mark as Read (or Unread) · Favorite (check item) | Notifications ▸ All Messages, Mentions Only,
  Off (radio items, the same words as the details panel, which today says "Messages: All Messages" while the row
  says "Notify About All Messages") | Archive (or Unarchive) | Leave Conversation… (opens the alert). One section per
  kind of consequence, the destructive one last; GNOME's menus do not colour items red, so the ellipsis and the alert
  carry the weight.
- *Message:* the quick reactions row, with a final "+" that opens `GtkEmojiChooser`, one's own reactions shown
  pressed | Reply · Reply in Thread (where the server has threads) | Copy Text (the selection if there is one, else
  the whole message) · Copy Link to Message | Save As… / Open With… (files, one per file) | Edit (own) · Pin or Unpin
  (moderators) · Remind Me ▸ In an Hour, Tomorrow at 9:00, Next Week (a submenu, not two top-level items) · Mark as
  Unread from Here | Delete… (own, last, asking). Items that open a dialog end in an ellipsis.
- *Pending and failed bubbles:* Retry, Copy Text, Discard, rather than only flat buttons beside the bubble.

**On the redesign itself**

- Claim the secondary click on the row in the capture phase, so the selectable label never shows GTK's own menu;
  that is the cause of `09-message-menu.png`.
- Opened by right click: at the pointer, no arrow. Opened from the keyboard or the hover toolbar's More: pointing at
  the bubble or the button, so the menu is near what it acts on.
- The notification radios need a stateful action per row (a parameterised action with the token, its state set from
  the conversation each time the menu opens), or the check marks will lie after a change made elsewhere.
- The custom reactions row must be keyboard reachable inside the popover (each emoji a focusable button with an
  accessible label: "React with thumbs up") and must not steal the first Down key from the menu's items.
- Keep long press touch-only: on a mouse a slow press is a drag (DESIGN.md's drag and drop) or a text selection.

## The sidebar

- **Every row is bold**, read or not (`04-main-light.png`), so unread conversations differ only by a grey badge.
  Show names in normal weight once read and bold while unread, as Signal, Telegram and Fractal do; consider the
  accent for the badge while unread and keep the accent-filled one for mentions. Should fix.
- **No status dot on one-to-one avatars**, though DESIGN.md has it. Should fix (`adw::Avatar` in a `GtkOverlay` with a
  small dot at its lower end; also in Participants).
- **The row menu** is covered in "Context menus". Leave from it does not ask (top ten, 10).
- **Rows move under the pointer**: an incoming message reorders the list, and a click aimed at one row opened another
  (`45-tab3.png` shows Bob moved to the top between two clicks). Delay reordering while the pointer is over the list,
  or animate the move. Polish.
- **Selection stays highlighted in the collapsed layout** (`29-narrow-list-dark.png`); in a collapsed split view the
  list should not show a selected row (HIG, "Sidebars"). Polish.
- **Emoji in previews** (the telephone before call events) and the poll's 📊 rely on an emoji font; the lab VM has
  none and shows boxes (`04-main-light.png`). Use a symbolic icon for app chrome; keep emoji for content. Polish.
- **Search with no match** shows only "Search messages for …" (`30-search-empty.png`); add a quiet "No Conversations
  Found" above it. Polish.
- **The archived row** uses `folder-symbolic`; the archive is a list of its own, so give its view a title ("Archived")
  in the header while shown. Polish.

## The conversation header

- **The subtitle is the description's first line**, which for most groups is a long sentence ellipsized
  (`05-conv-light.png`). Topics in other apps are short; Talk's descriptions are not. Show the participant count
  and who is online ("4 people · 1 online"), the other person's status in a one-to-one, and "In a call" while one is
  on; leave the description to the details panel. Should fix (`conversation.rs`, `subtitle`).
- **Too many buttons at narrow widths:** back, audio, video, details, menu and close do not fit at 360 px (top ten,
  1). At the narrow breakpoint, one Call button with a menu (Audio, Video), or Video in the conversation menu.
- **Join** should be a labelled pill with the call's length (top ten, 5).

## The timeline

- **The jump button** floats at the window's right edge, outside the 900 px column the messages sit in
  (`06-conv-light-up1.png`), and at narrow widths covers the last bubble (`49-narrow-light.png`). It has no count of
  new messages and appears and vanishes without a transition. Put it inside the clamped column, above the composer's
  end, in a `GtkRevealer` (crossfade), with a small accent badge for messages that arrived while scrolled up, as
  Signal and Telegram do; use `go-down-symbolic`. Should fix (`conversation.rs`, `jump_down`).
- **Alignment:** others' bubbles start 52 px in (12 margin, 32 avatar, 8 spacing), one's own end 12 px from the edge,
  system lines and date separators are centred, pending rows have their icons on the left, and the "New Messages"
  line runs 16 px from both edges. Within a clamped 900 px column the result is three different left edges and two
  right ones. Use one inset for both sides (avatar column width on the left, the same margin on the right) and align
  separators to the column, not the window. Should fix.
- **Bubble corners do not reflect grouping**: consecutive bubbles keep 18 px on every corner. Tightening the corners
  on the grouped side (Signal, iMessage, Telegram) makes a run read as one turn. Polish.
- **Date separators** are plain bold dim text; when scrolling there is no floating date. A pill
  (`.osd`-like, or a neutral background) that sticks to the top while scrolling helps in long histories. Polish.
- **Deleted messages** keep a full bubble with author and time (`05-conv-light.png`). Show them as a quiet italic
  line ("Message deleted") without a bubble. Polish.
- **The picture group** of three leaves an empty grey cell (`08-conv-light-mid2.png`). Lay out 3 as one large and two
  small, or three across, and size tiles from the available width (top ten, 1). Should fix.
- **Videos** have no play badge or duration on their thumbnail, so they look like pictures, then open in the
  browser. Overlay a play icon (osd circle) and the length. Should fix.
- **Pictures** show nothing until their preview arrives; give them the bubble's neutral fill (or a blurhash where the
  server has one) at their final size. Polish.
- **File cards** open in the browser on click and offer nothing else on the card (`08-conv-light-mid2.png`). People
  expect to open a file in its app (download, then `GtkFileLauncher`) and a visible download button; keep Open in
  Browser in the menu. The card inside the bubble is grey on grey; drop the card's own fill inside a neutral bubble.
  Should fix.
- **Reply quotes** cannot be clicked to go to the message they quote, which every messenger does. Make the quote a
  button that scrolls to and highlights the original (loading it if needed). Should fix.
- **Reactions:** chips have no tooltip with who reacted (Talk's reactions endpoint has the names), no "+" to add
  another, and the own-reaction state is a slightly darker chip that is hard to see in dark (`06-conv-light-up1.png`).
  Add tooltips, a trailing add button, and an accent outline for one's own. Polish.
- **Markdown:** headings are body-sized bold, quotes are a ▎ character, code has no background (top ten, 6).
- **Loading older messages** shows no spinner at the top; a row with `AdwSpinner` while `loading_older` is set tells
  the person something is coming. Polish.
- **The "3 more" toggle** is 22 px tall, below WCAG 2.2's 24 px target. Polish.
- **Selection highlight sticks**: a focused selectable label shows its whole text selected
  (`13-details.png`, own bubble). Avoid giving labels focus on click, or clear the selection on focus out. Polish.
- **Times are always 24-hour** (`util.rs`, `clock` and `short_time` use `%H:%M`). Follow
  `org.gnome.desktop.interface clock-format`, as GNOME's apps do. Should fix.

## The composer

- **Send:** top ten, 2.
- **Mentions:** the suggestions open centred over the composer rather than at the caret, with no row preselected,
  and avatars as initials only (`18-mention.png`). Point the popover at the caret
  (`GtkTextView::get_iter_location`), select the first row so Enter's choice is visible, load avatars. Should fix.
- **Editing:** the bar says "Editing message" with the reply arrow icon, the message being edited is not marked, and
  Send keeps its icon (`20-editing.png`). Use a pencil, highlight the bubble being edited, and show a check mark on
  Send while editing. Polish. Up and raw placeholders: top ten, 6.
- **Replying:** the bar is one ellipsized line "Replying to Bob: ..."; a small quote (author in bold, text dim) with
  the same look as in the bubble reads faster. Polish.
- **The attach menu** (File…, Poll…) is fine; name the button "Add" if Schedule Message… joins it.
- **Sending state:** after Enter the message appears with no transition and, until the server confirms, a clock
  icon to its left; that is fine. Failed shows the reason only in a tooltip; show "Not sent" in the bubble's foot so
  it is visible without a pointer. Should fix.
- **Read-only conversations** replace the composer with a dim line; an `AdwBanner`-like bar in the composer's place
  ("Only moderators can write here") is clearer. Polish.
- **Scheduled Messages:** the empty and error states are rows in a list ("Nothing scheduled"); use `AdwStatusPage`.
  The cancel button is a bin with the tooltip "Cancel"; call it "Cancel Scheduled Message". Polish.

## The details panel

- **The long description is centred**, nine lines of centred text (`13-details.png`); centred paragraphs are hard to
  read. Left-align it past two lines, or clamp it to three lines with "Show More". Should fix.
- **Participants and Shared Items are below the fold**, under Notifications (`15-details-lower.png`); they are what
  people open the panel for (Fractal and Signal put members and media first). Put the three navigation rows directly
  under the header, Notifications after them. Should fix.
- **The panel changes width between pages** (300 px on the first, wider on Shared Items: `17-shared.png`), so the
  timeline jumps. Fix one width. Polish.
- **Shared Items' thumbnails** are tall rectangles that crop landscape pictures; use square tiles in a `GtkFlowBox`
  or a grid. Polish.

## Dialogs

- **Picture viewer** (`24-viewer.png`): a light background around the picture, no zoom, and no sender or time.
  Image viewers (Loupe) use a dark backdrop; add pinch, Ctrl+scroll and double-click zoom, and "Bob, 08:56" as the
  subtitle. Replace `web-browser-symbolic` (legacy). Should fix.
- **Poll** (`21-poll.png`): End Poll beside Vote (top ten, 10); results or the number of votes are not shown to a
  voter before voting where the poll is public. Polish.
- **Preferences** (`35-preferences.png`, `36-preferences-lower.png`): the focus lands on Sign Out (top ten, 10).
  DESIGN.md lists a Privacy group (read status, typing) that is not there, though `send_typing` is a setting. The
  device rows have no level meter or test sound; a microphone level bar under Microphone is what people look for.
  Should fix for Privacy, polish for the meter.
- **Status message, New Conversation, Shortcuts:** good (`34-status-dialog.png`, `37-new-conversation.png`,
  `38-shortcuts.png`).

## Sign-in and connection

- **Errors are raw and fleeting.** A wrong address shows a toast "cannot reach the server: error sending request for
  url (https://.../status.php)" (`02-signin-error.png`), lower case, technical, gone after a few seconds, and the
  field shows nothing. `https://` is assumed without a hint, so an `http` server fails the same way
  (`03-signin-waiting.png`). Show the error under the field (the entry row with the `error` style and a caption),
  in a sentence ("Vox Nubis cannot find a Nextcloud at this address. Check it, or try http:// if your server has no
  certificate."). Should fix.
- **Waiting for the browser** gives no way on if the browser did not open (the lab has none, and nothing visible
  happened: `03c-signin-waiting.png`). Add Copy Link and Open Again under the spinner. The page also jumps up as the
  waiting block appears; reserve its space or animate it. Should fix.
- **Sign In is active with an empty address**; make it insensitive until there is text. The notice runs the
  window's full width in one long line; put it in the clamp. Polish.
- **Losing the server** while signed in shows the main view with a toast "Cannot reach the server" repeated every 10
  seconds (`window.rs`, `connect`), and nothing anywhere says the connection is down afterwards. PRINCIPLES.md 2
  asks the app to show whether the connection is up. Use an `AdwBanner` at the top of the window ("Offline.
  Reconnecting…", with Retry), shown while the network or server is unreachable, and no repeated toasts. Should fix.
- **The app icon** did not show on the welcome page or the empty view in the lab, where the binary runs from `/opt`
  without its icons; make sure every package installs them, and fall back to the symbolic cloud. Polish.

## Calls

Top ten, 5 and 9, and:

- **Name labels on video tiles** sit straight on the picture with no scrim; on a bright camera they disappear. Put
  the name, mute and hand in an `.osd` pill, or a bottom gradient. Should fix.
- **Tiles have a fixed minimum of 320 by 200**, so four across needs 1300 px and the grid scrolls sideways in the
  default 900 px window. Size tiles from the window, and on narrow windows stack them. Should fix.
- **One's own corner tile** is 240 by 150 at any window size and cannot be moved; at small sizes it covers most of
  the other person. Scale it with the window and let it be dragged to another corner. Polish.
- **Reactions** in a call are a line of status text ("Bob 👍"); a short floating emoji over the sender's tile is the
  convention (Talk's web client, Meet). Polish.
- **Raise Hand** is an emoji label (✋); use a symbolic icon, and the tooltip should flip to "Lower Hand"; likewise
  Mute's tooltip should say "Unmute" while muted. Polish.
- **No fullscreen**: F11 and a fullscreen button in the header for screen shares. Polish.
- **Notifications for calls** say "A call has started." without who started it; name the caller, and give the
  notification the conversation's avatar (`GBytesIcon`). In the lab no notification reached the shell's list at all
  (`44-notifications.png`), most likely because the binary runs without its desktop file; check it with a package.

## Notifications

- Message notifications carry no avatar; set the sender's or the conversation's picture as the icon. Polish.
- A Mark as Read button (and, where the portal supports it, Reply) is what people expect from a messenger's
  notification. Polish.
- The missed call notification has no body; "Bob called at 09:11" helps. Polish.

## Keyboard navigation and focus

Top ten, 8, and:

- **Panes:** F6 to move between the sidebar, the timeline and the composer is GNOME's convention for windows with
  panes; nothing moves focus into the timeline today.
- **Composer shortcuts** people expect: Escape in an empty composer to scroll to the newest and mark read (Slack,
  Element), Page Up and Page Down from the composer to scroll the timeline, Ctrl+Up to jump to the "New Messages" line.
- **Closing the details panel** moves the window's close button back into the conversation's header, under where
  the panel's own close button was; a second click there closes the window. Return the focus to the details button
  when the panel closes, and consider keeping the panel's close button out of the window controls' spot.

## Accessibility

Top ten, 3 and 8, and:

- **Names for icon-only controls** rely on tooltips. GTK 4 uses a tooltip as the accessible description, not
  always the name; check with Accerciser and set `GtkAccessible` labels explicitly for header buttons, the composer's
  buttons, call controls and the jump button.
- **Message rows** have no structure for Orca: each label is read alone. Give each row an accessible label with
  author, time and text, and its role.
- **Unread badges and the mention badge** should say "4 unread messages" and "mentioned".
- **Emoji as icons** (✋, 📊, 💬 as the status dialog's default) read by name, which is acceptable, but render as
  boxes without an emoji font; symbolic icons fix both.

## Motion and feedback

- Loading the conversation list and a conversation is fast from the cache; good. Older pages need a spinner
  (Timeline).
- Toasts carry server errors verbatim in many places (`Update::Problem`, `window.rs`, `toast(&error.to_string())`);
  write each as a sentence with what to do, and keep technical detail for the About window's troubleshooting.
- The jump button and the mention popover appear without transitions; use `GtkRevealer` or libadwaita's own
  animations.

## Responsiveness

Top ten, 1, and:

- The split view collapses at 640 sp and the details panel overlays at 720 sp; both are sensible.
- At 380 px with simple messages the timeline fits (`49-narrow-light.png`); cards, pictures and polls are what
  overflow.
- The header at narrow widths: see "The conversation header".

## DESIGN.md and the build disagree

These are where the build does not do what DESIGN.md says; either the code or the doc should change.

- Hover actions on messages (none).
- The other person's status dot on one-to-one rows (none).
- "Join" with the call's length as the call button (an icon that turns accent).
- End for Everyone in the call window (none).
- Preferences' Privacy group (none).
- Mentions "accented" (hard-coded blue, not the accent).

## Lab notes

- The lab VM has no colour emoji font, so every emoji shows as a box; installing `google-noto-color-emoji-fonts`
  in the VM makes screenshots match a real Fedora Workstation.
- Notifications and the app icon need a desktop file and icons in the session to be judged.
- A call peer joined through the API has no media, so a two-person call's connected state (and the length in the
  header) could not be seen; the browser peer would show it.
