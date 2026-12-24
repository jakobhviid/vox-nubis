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
## Where it stands (24 December 2026)

Gone through again on Linux on 24 December 2026: a release build of `fix/linux-ux-pass` (on develop at aa15fad) in
the GNOME 50 VM (`ind-vox-gnome-6`, GNOME 50.6) against the lab's Nextcloud, signed in as a lab user of its own with
three others writing to her, in light and dark style, at 1180 and 360 pixels wide. Each item was judged in the VM where
the lab can show it, else from the code (said so below). Screenshots of that pass are in
`~/developer/Private/Default/shots/linux-ux-pass/` on the machine that ran it, named below by file.

Of the review's 78 items (Preferences counted as two, its Privacy group and its level meter; the cross-references,
the praise and "DESIGN.md and the build disagree", whose six rows are items of their own above, not counted), 46 were
done before this pass, 12 were done in it, 19 are open (all polish but the videos' length, part of a should-fix) and
one was left to another round (the poll dialog). One part of one item no longer applies: the picture viewer's dark
backdrop. What is done, with how it was judged, is in `docs/ux-review-2026-12-done.md`; what follows is what is open,
each with its state. The top ten are all done.

## The sidebar

- **Emoji in previews** (polish). A call's events have a symbolic icon; the poll card's 📊 still needs an emoji font,
  and shows a box in the lab VM. State: open for the poll card.

## The timeline

- **Bubble corners do not reflect grouping** (polish): consecutive bubbles keep 18 px on every corner. State: open.
- **Date separators** (polish) are plain bold dim text, with no floating date while scrolling. State: open.
- **Videos** (should fix): a video with the server's preview has a round play mark (from the code; the lab's server
  makes no preview of a WebM, so a video there is a file card with "Play"). Its length is not shown: Talk's message
  carries none, so showing it means fetching the start of each file. State: open for the length.
- **Pictures** show nothing until their preview arrives (polish); a neutral fill at their final size is suggested.
  State: open (not seen in the lab, where previews come at once).
- **Loading older messages** (polish): a gap between two runs has a spinner and "Loading Messages"; whether the top
  of the timeline shows one while an older page loads was not checked. State: partly open.

## The composer

- **Editing** (polish): the pencil and the check on Send are done; the bubble being edited is still not marked.
  State: open for the bubble.
- **Replying** (polish): the bar is one ellipsized line "Replying to Bob: ..."; a small quote as in the bubble reads
  faster. State: open.
- **Read-only conversations** (polish) replace the composer with a dim line ("This conversation is read-only.",
  `55-not-sent-after.png`); a bar in the composer's place is clearer. State: open.
- **Scheduled Messages** (polish): the empty state is still a row, "Nothing scheduled", and the cancel button's
  tooltip is "Cancel Message". State: open.

## The details panel

- **The panel changes width between pages** (polish): Shared Items is 14 px wider than the first page
  (`06-shared-items.png`). State: open.
- **Shared Items' thumbnails** are tall rectangles that crop landscape pictures (polish) (`06-shared-items.png`).
  State: open.

## Dialogs

- **Poll** (polish): left to the poll dialog's round (develop at aa15fad), not judged here.
- **Preferences' devices** have no level meter or test sound (polish) (`15-preferences-calls.png`). State: open.

## Calls

- **One's own corner tile** (polish) can be dragged to another corner, but stays 240 by 135 at any window size.
  State: open for the size (from the code; calls were not run in this pass).

## Notifications

- **No Mark as Read (or Reply) button** on a message's notification (polish); the avatar and the missed call's body
  are done. State: open (from the code; notifications were not judged in the lab).

## Keyboard navigation and focus

- **Composer shortcuts** (polish): Escape in an empty composer to scroll to the newest and mark read, Page Up and
  Page Down from the composer, Ctrl+Up to the "New Messages" line. State: open (not found in the code; not tried).
- **Closing the details panel** (polish) does not give the focus back to the details button. State: open (from the
  code).

## Accessibility

- **Emoji as icons** (polish): the poll card's 📊 and the status dialog's default 💬 render as boxes without an emoji
  font. State: open. The window was not heard with Orca in this pass either (ROADMAP, "Left open from the December
  2026 UX rounds").

## Motion and feedback

- **The mention popover** appears without a transition (polish); the jump button's is done. State: open.

## Lab notes

- The lab VM has no colour emoji font, so every emoji shows as a box; installing `google-noto-color-emoji-fonts`
  in the VM makes screenshots match a real Fedora Workstation.
- Notifications and the app icon need a desktop file and icons in the session to be judged.
- A call peer joined through the API has no media, so a two-person call's connected state (and the length in the
  header) could not be seen; the browser peer would show it.
