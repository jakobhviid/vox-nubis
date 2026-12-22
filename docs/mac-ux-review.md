# Review of the Mac design's first draft

A review of `docs/mac-design.md` and its mockups (`feat/mac-design` at 55a4e43) against `docs/mac-ux-principles.md`.
The draft is strong: it puts every command in the menu bar, has no toasts, uses Quick Look and the Character Viewer,
puts threads beside the chat, rings in a panel of its own and builds Settings as Verso's. What follows is what should
move before it is built. Numbers such as "P5" point to the principles.

## Must change

1. **The call window's bare M, V and R keys.** The draft keeps Linux's single keys because "the call window has no
   text field", and then gives the call window a Chat inspector with a composer. With the chat open, an "m" typed
   after the focus slips mutes the call, and the person may type into the call without knowing. Change: no bare
   letters. Mute, camera and hand are ⇧⌘M, ⇧⌘O and ⇧⌘K everywhere, the tooltips naming those keys ("Mute (⇧⌘M)").
   Add Teams' push to talk: ⌥Space held unmutes while the call window is frontmost and no text field has the focus
   (P2).

2. **Keys for the ringing panel cannot work as written.** The panel is non-activating, and the case it exists for is
   another app being in front. The Call menu's ⇧⌘↩ and ⇧⌘D then go to that app, not to Vox Nubis, and VoiceOver's
   "Answer with Shift-Command-Return" announces a key that does nothing. Change: say that the panel is answered by a
   click, or by VoiceOver moving to it (its buttons are announced and actionable). The panel may become key when it
   is clicked, without activating the app (`becomesKeyOnlyIfNeeded`), so that Return and Escape act after that click.
   The Call menu's keys apply only while Vox Nubis is the active app. Do not register global hot keys for the ring:
   taking ⇧⌘↩ from every app for 45 seconds surprises more than it helps. Fix the announcement to name what works
   ("Bob Smith is calling. Answer, Answer with Video, Decline").

3. **⌘Q during a call asks first** (question 2). The rest of the time ⌘Q quits without a word, as the draft says. In a
   call, quitting hangs up on the others, and ⌘Q sits beside ⌘W: a slip should not end a meeting. This is the Mac's
   own rule, that a quit asks when it would destroy something in progress (Terminal with a running process, Safari
   with several tabs), and Zoom does the same in a meeting. Change: an alert, "Leave the call and quit?", with Quit
   as the default button, Cancel, and "Don't ask again". The menu bar item's Quit Vox Nubis asks in the same way.
   Unsent messages need no question: the outbox survives a quit (PRINCIPLES.md 1).

4. **One's own bubble is a tint of the accent, not solid accent with white** (question 3; P13). Messages' solid bubble is one
   app's choice, not the Mac's: WhatsApp and Teams tint, because their bubbles hold more than a line of text, and so
   do ours. A solid bubble needs a second palette for everything inside it: mentions
   (the mockup's accent on accent), links, code panels, quotes, the selection's highlight, and link and file cards (in
   `main-window-light.png` the link card's blue picture runs into the blue bubble). It also changes what "mine" looks
   like with the accent: dark text on yellow and graphite, white elsewhere. In long Markdown it tires the eye. Change:
   own bubbles use the accent at about 18% over the window's background in light mode and about 30% in dark mode,
   with the label colour for the text, as Linux measured. Mentions and links keep the accent colour everywhere.
   Increase Contrast adds an outline. Check AA in both appearances for each of the Mac's accent colours, and redraw the
   two main-window mockups.

## Should change

1. **The menu bar icon is off by default** (P4). The mockup turns Show in Menu Bar on. Messages, Slack, Teams and Mail
   have no menu bar icon; the Dock badge does that job, and a notched MacBook's menu bar has no room to spare. Change:
   off by default. While it is off, Stay in the Dock without a Window is on and cannot be turned off, so the app can
   always be found; its line says so.

2. **⌘K is a Go to Conversation palette, not the sidebar's field** (P11). The draft points ⌘K and ⌥⌘F at the same
   sidebar field. The sidebar is hidden in a conversation window, in full screen and below 760 points, which is
   exactly where a quick switch is wanted. Typing into the sidebar's field also refilters the list the person was
   reading. Change: ⌘K opens a small field over the current window (Slack, Telegram). It matches conversations and
   people, unread and recent first, and choosing a person with no one-to-one starts one. It works from every window.
   ⌥⌘F stays the sidebar's search with its Messages section, which takes Mail-style tokens for a person ("From: Leon")
   and a conversation where the server's search can filter by them.

3. **Arrow keys that open conversations as they pass.** Opening one in Talk joins its room and sets the session
   active. In the lab, opening a conversation on Linux cleared a stale call session of the same account and posted
   "You left the call" in it. Moving down twenty rows would make twenty joins. Change: the selection moves at once,
   and the conversation opens when the selection has rested for about 300 ms, as Mail does with a long mailbox.
   Measure on the lab server what a join does to the same account's other devices before this is settled.

4. **No ⋯ More menu in the toolbar** (P1; a GNOME habit). The menu bar's Conversation menu and the row's context menu
   already hold its items, and the toolbar is customizable (the draft offers Find, Mark as Read and Archive). The Mac
   folds what does not fit into the toolbar's own » overflow. Change: drop More and keep Threads, the call group and
   Details.

5. **One Join, not two.** In `main-window-light.png` a green Join sits in the toolbar and another 50 points below it in
   the call bar. Change: while the call bar shows, the toolbar keeps its ordinary call buttons, and they join. The call
   bar holds the one green Join, with Join with Video in its menu.

6. **Closing the call window does not end the call.** ⌘W is how a Mac person puts a window away to reach the chat
   behind it, and the draft has a mini window for exactly that state. Change: ⌘W and the close button shrink the call
   to the mini window, and the first time they do, the mini window says "Still in the call". Leaving is the red Leave
   button or ⇧⌘H, always explicit.

7. **Teams' call basics** (P6; question 6 is fine). Add, for both apps (PRINCIPLES.md 12, a line in M4):
   - **A pre-join sheet** when starting or joining a call (not when answering a ring): camera preview, microphone
     level, the devices, Join Muted and Camera On or Off, then Join. The recording consent alert merges into it.
   - **"You are muted"** in a small bubble above the microphone button when the person speaks while muted, with the
     key to unmute.
   - **Raised hands in the order raised,** numbered on the tiles and in the People inspector.
   - **While sharing:** the call shrinks to the mini window, which says "Sharing Keynote" with a red Stop. People
     usually share the very window the call covers; the speaker stays in sight in the mini window.

8. **Message sounds belong to the notification** (P7). The Notifications tab keeps Sounds for New Messages, which
   duplicates System Settings' "Play sound for notifications" for the app. With both, a person who turned the
   system's switch off still hears ours. Change: a message's sound is its notification's sound
   (`UNNotificationSound`), governed by System Settings. Settings keeps only the ring, which is ours: Ring (Always,
   Unless a Focus or Do Not Disturb, Never), and later a choice of ringtone.

9. **Open at Login is offered once,** after the first sign-in, in a sheet: "Open Vox Nubis at login? Messages and calls
   reach this Mac only while Vox Nubis runs." The two buttons are Open at Login and Not Now. Settings keeps the switch.
   The General mockup shows it on, while the text says off by default; draw it off.

10. **Icons in context menus follow macOS 27,** where Apple's apps use them sparingly (P13). The message menu mockup puts
    an icon beside every item, macOS 26's habit, which 27 walked back. Change: icons only on the standard items the
    system draws them for (Copy, Share, Open With), the rest as words. With 26 as the floor, let the system choose:
    custom items without an icon.

11. **Help, Keyboard Shortcuts** is a page of the app's help, not a window of its own: the menus show every key, and
    Help's search finds the commands (P1).

12. **Messages on the trackpad and the mouse** (P8): a two-finger swipe to the right on a message replies, as in
    Messages and Telegram. A double-click on a message's text selects a word, as all Mac text does, and never reacts
    or opens anything; only a picture or a file card opens on a click.

13. **Audio and Video in Settings** (the Calls tab): a live level meter under the microphone, a camera preview, and
    Play Test Sound by the speakers. These are what a person checks before a meeting, as in Teams, FaceTime and Zoom.

14. **Mark `INFocusStatusCenter` unverified.** What it reports (whether any Focus is on, or whether one silences this
    app) and what it needs from the person (it asks for permission) decide whether "a Focus rings silently" can be
    built. List it with the other claims in M3.

## Agree

- The menu bar as the map, its full key table, and the mapping of Linux's keys: Mail's where Mail has the act,
  Messages' for moving, Teams' in a call, no key to start a call.
- No toasts: ⌘Z named for the act, outcomes in place, a short banner for a failure.
- Quick Look for pictures and files, the Character Viewer, file promises for drags out, the share extension, a drop
  on the Dock icon.
- The composer on `NSTextView`, mentions as tokens, the paste shelf, Send Later in Mail's words, and Genmoji off.
- Threads in the trailing pane with their own composer; the inspector's Info, People and Shared tabs.
- Archived as a folded sidebar section with its badge; row swipes that mark read or unread and archive, never leave.
- Rows that hold still under the pointer; unread badges in the accent only for a mention or a one-to-one.
- Communication notifications with Reply and Mark as Read, grouped by conversation; withdrawal; missed calls with
  Call Back; asking for permission once signed in.
- The Dock badge counting conversations whose unread messages alert. This follows the person's Talk levels, a better
  rule than the fixed one in P4, and needs no setting of its own. A ring bounces the Dock.
- The ring as a non-activating `NSPanel` on every Space, silent under a Focus unless the conversation is important,
  with no notification beside it and a missed call after.
- The call window: dark, one glass bar of controls, devices on the chevrons, End Call for Everyone kept behind
  Leave's chevron, controls that hide, the mini window, a shared screen in its own window, layouts after M4.
- The system's screen picker, video effects, Continuity Camera and Presenter Overlay, with the camera kept honest.
- Settings as Verso's: tabs, a line under each switch, the height following the tab, App Icon as Verso's.
- Sign-in in the default browser; the certificate sheet; trust kept per host.
- Spotlight with conversation names only; App Intents and widgets later; no AppleScript.
- The core work before the Mac starts, `window.rs`'s logic moved into `vox-core` above all.
- The accessibility section, its rotors and announcements, and View, Bigger and Smaller.

## The 12 questions

1. **Oldest macOS: 26.** Agree. The design is 26's, and a second path for 15 costs every view. I had suggested
   matching Verso's floor; the designer's reason is better for a new app.
2. **⌘Q quits.** Agree, except during a call, where it asks (Must change 3).
3. **Solid accent bubbles.** Differ: a tint (Must change 4). Solid is Messages' choice, not a Mac convention, and
   our bubbles carry cards, code and mentions that a solid fill fights.
4. **Add Reaction… (⌘T) and the hover bar, no emoji row in the context menu.** Agree. It is Verso's Mac rule and mine.
   Check that nothing else claims ⌘T (no Show Fonts in the Format menu, no New Tab for conversation windows).
5. **The panel at the top centre.** Agree, which changes my principle 5. The top right is where banners stack and
   where Teams' panel gets lost. Keep it below the menu bar and clear of the notch.
6. **System voice processing by default.** Agree, as P6 says, with RNNoise and WebRTC's as choices until M5 measures
   them. Turn our own processing off while the system's is on, as the draft lists.
7. **Gesture reactions not sent to Talk.** Agree. Add one thing: keep the system's Video Effects one click away in
   the call (More, Video Effects…), as macOS turns gesture reactions on by default and a thumbs-up that sets off
   balloons in a work call should be easy to switch off.
8. **No third icon drawing yet.** Agree.
9. **Sandboxed from the start.** Agree. Measure Sparkle in the sandbox (it needs its installer services) and the
   login item helper before step 1 is called done.
10. **Conversation windows.** Agree, as P3 asks. They need ⌘K (Should change 2), because they have no sidebar.
11. **The timeline on `NSTableView`.** Agree, after the spike the draft proposes.
12. **Several accounts follow Linux.** Differ: the decision is shared, but the Mac has parts of its own that the design
    must leave room for from the start (P12). Settings' tab is **Accounts**, a list with + and −, as Mail and
    Internet Accounts have it. With more than one account:
    - The places where the person speaks name the account: the composer's placeholder ("Message Design review as
      Jakob, Acme"), New Conversation, the ring panel's second line ("Acme · Video call"), and a notification's
      subtitle.
    - Rows carry a small mark in the account's colour.
    - A Focus filter shows one account's conversations in a chosen Focus.

    With one account nothing shows of this. The merged list's design should take these places as given.

## What the draft misses against the checklist

- ⌘Q's question in a call; Open at Login offered once (Must change 3, Should change 9).
- ⌘K from every window (Should change 2).
- The pre-join sheet, "You are muted", push to talk, the order of raised hands, and the sharing state (Must change 1,
  Should change 7).
- The reply swipe, and double-click selecting text (Should change 12).
- Who reacted: a reaction chip's tooltip and VoiceOver label name the people ("Thumbs up: Carol, Leon and you"), from
  Talk's reactions endpoint.
- A draft shown in its sidebar row ("Draft: ..."), as Slack and Messages show one.
- Save to Downloads, without asking, as the first file action beside Save As…, as Messages and Safari save.
- Sign Out never has the focus when Settings opens on Accounts, as Linux learned (UX review, top ten, 10).
- The accounts' places (question 12).
- VoiceOver heard on the ringing panel and in a call, not only on the chat, in M3's step 14.
