# The Mac app's UX principles

What a native Mac client for Nextcloud Talk must get right, for the Mac design (ROADMAP.md, M3) to be reviewed
against. It applies PRINCIPLES.md 7, "platform conventions win over consistency between editions", to the hard parts
of a work chat: the Mac and Linux apps do the same things (SPEC.md), but where an action lives, what it is called and
how it is reached are each platform's.

The bar: Messages, FaceTime and Telegram's Swift app for what native feels like; Slack and Teams for what a work chat
needs; Teams for calls. Signal, Discord and Slack on the Mac are web apps in a frame: their features are references,
their look and behaviour are not.

## Principles

1. **The menu bar is the map.** Every command is in the menu bar with its key, in a fixed place, dimmed where it does
   not apply: Vox Nubis, File, Edit, Format, View, Conversation, Message, Call, Window, Help. The toolbar, hover
   buttons, a right click and a swipe are quicker ways to the same commands, never the only way. Why: a Mac person
   learns an app from its menus and finds commands with Help's search, and VoiceOver and Full Keyboard Access reach
   menus for free; Verso's Mac is built on this rule. Conflict: Linux keeps commands in the header's menu, the account
   menu and a Keyboard Shortcuts window. The Mac wins: Settings, About, Status and Quit go to the app menu, and the
   menus show every key, so there is no shortcuts window.

2. **Mac keys, not GNOME's with ⌘ for Ctrl.** Return sends, ⌥Return and ⇧Return break the line, ↑ edits one's last
   message. ⌘N New Conversation, ⌘K Go to Conversation (by name or person, as Slack and Telegram), ⌘F Find with ⌘G and
   ⇧⌘G, ⌥⌘F Search All Messages (Mail's), ⌃⌘S the sidebar, ⌥⌘I Conversation Details (Finder's inspector key), ⌃Tab
   and ⌃⇧Tab the next and previous conversation, ⌘R Reply and ⇧⌘A Attach (Mail's), ⌃⌘Space emoji, ⌘+ and ⌘− the
   timeline's text size (Messages'). In a call, Teams' keys in the Call menu, working from every window of the app:
   ⇧⌘M mute, ⇧⌘O camera, ⇧⌘K hand, ⇧⌘E share, ⇧⌘H leave, ⌥Space held to talk while muted. Conflict: F9, F11, Ctrl+K
   as a list filter and the call window's bare M, V and R do not come over: F-keys are media keys on a Mac, and a
   bare letter in a window beside the chat is one slip from the composer.

3. **The app lives like a Mac app.** Closing the window leaves it running, as Messages does; a click on the Dock icon
   brings the window back with its conversation; ⌘Q quits, asking only during a call or with unsent messages. No push
   reaches an app that is not running (verify whether Talk's push proxy can serve us), so Open at Login is offered once
   after the first sign-in, with that reason, through the system's login items. The window restores its size, sidebar,
   conversation and inspector; a conversation can open in a window of its own (Teams' pop-out chat). Conflict: Run in
   Background and the first-close notification exist because GNOME has no Dock; on the Mac they are the default and
   need neither a setting nor an explanation.

4. **The Dock carries presence; the menu bar icon is a choice.** The Dock badge counts what needs the person:
   conversations with a mention, an unread one-to-one or a call, as Talk's "needs attention" rule and Slack's badge do;
   plain group messages light no number. Settings offers Mentions and Direct Messages, All Unread, or None. A ringing
   call bounces the Dock; a message never does. The menu bar icon (Linux's top bar icon and its menu: the ringing call,
   the call one is in with Mute and Leave, status, Open, Settings, Quit) is off by default: Messages, Slack, Teams and
   Mail have none, and a notched MacBook's menu bar is full. Conflict: Linux shows its icon by default because a
   closed GNOME app is otherwise invisible; on the Mac the Dock does that job.

5. **A call reaches the person wherever they are.** A ring with no window open is a panel of the app's own: floating,
   non-activating (typing in another app never answers it), on every Space and over full-screen apps, at the top
   trailing corner. The caller's picture, "Bob is calling" or "Call in Design review" with who started it, the account
   when there are several, Decline, Video and Answer, and Teams' keys (⇧⌘A, ⇧⌘V, ⇧⌘D). It rings until answered here or
   elsewhere, declined, or 45 seconds pass, then leaves a missed call notification; a time-sensitive notification goes
   with it for Notification Center. Why: a banner goes after a few seconds unless the person chose alerts, and Teams,
   Zoom and WhatsApp all ring in a panel of their own. CallKit on a native Mac app is reported to hand calls to
   FaceTime: measure before anything rests on it. A Focus that silences Vox Nubis shows the panel without the ring;
   Talk's Important conversations ring through, as on Linux.

6. **Calls at Teams' level, in the Mac's clothes.** A pre-join screen (camera preview, microphone level, devices,
   joining muted) when starting or joining, skipped when answering a ring. "You are muted" when one speaks while
   muted. A compact floating window with the speaker, Mute and Leave when the person goes back to the chat or another
   app, so a call is never lost behind windows. Raised hands in the order raised; captions from live transcription.
   Screen sharing through the system's picker (ScreenCaptureKit), never a list of our own; while sharing, the call
   shrinks to the compact window with "Sharing Keynote" and Stop, and the app's own windows are left out of a shared
   display. The call window is dark, its stage edge to edge, the controls in one bar at its foot as FaceTime's, Leave
   in red. Audio first (PRINCIPLES.md 4): Apple's voice processing, so the Mic Mode chosen in Control Center (Voice
   Isolation) applies as it does to FaceTime and Teams, and the devices follow the system's default when AirPods
   connect, unless the person chose one. Conflict: Linux's RNNoise or WebRTC choice yields to Mic Modes unless it
   measures better; the pre-join screen is new to both apps (PRINCIPLES.md 12).

7. **Notifications are the system's, made rich.** Communication notifications: the sender's picture, grouped by
   conversation, people a Focus allows breaking through, Reply typed in the notification, and Mark as Read. One read
   elsewhere is withdrawn, as on Linux. Only calls and Important conversations are time sensitive, so the person's
   Work Focus stays theirs. With several accounts, the account is the subtitle. Conflict: Linux's Show Notifications
   switch and Sounds page duplicate System Settings, which owns banners, sounds and Focus on a Mac; Settings shows
   whether notifications are allowed and opens System Settings. Talk's levels (All, Mentions, Off) stay in the
   details: they are the server's.

8. **Message actions: hover for the pointer, words for the right click, swipes for the trackpad.** A hover toolbar on
   each message (React, Reply, More), as Slack, Teams and Telegram have, because a work chat reacts and replies all day
   and Messages' hidden Tapback is too slow. The right-click menu is words in groups by meaning, Delete… last, with
   React as a submenu rather than a row of icons (Verso's Mac rule). A two-finger swipe on a bubble replies, as in
   Messages and Telegram. Double-click selects a word, as in all Mac text, never reacts. Each action is also a
   VoiceOver custom action. What can be taken back (archive, mark unread, a reaction, favourite) is undone with ⌘Z;
   what cannot (Delete for everyone, Leave, Sign Out) asks in an alert. Conflict: the Mac has no toasts; the GNOME
   toast's Undo becomes Edit, Undo, and the row moving is the feedback.

9. **The composer is the Mac's text view.** Spelling, autocorrect and text replacements as set in System Settings,
   Writing Tools, Dictation, Services and the Character Viewer come with it and must not be lost to a custom field. A
   Format menu writes Talk's Markdown (⌘B, ⌘I, code); substitutions never touch code; rich text pastes as Markdown,
   ⌥⇧⌘V as plain. Files come by ⇧⌘A and by a drop on the window, a sidebar row or the Dock icon; a pasted picture
   waits for Send, as on Linux. A draft shows in its row, as Slack and Messages show it.

10. **Files through Quick Look and Finder.** A picture opens in Quick Look (Space or a click), the arrows going through
    the conversation's pictures; a file opens in its app; Save goes to Downloads, as Messages and Safari do, with Save
    As… in the menu; a drag to Finder is the file. Conflict: Linux's picture viewer and "Open With…" chooser are
    GNOME's ways.

11. **Work structure beside the chat.** A thread opens in the trailing column, where the details are, with its own
    composer, so the conversation goes on beside it (Slack, Teams); the summary row under the first message stays.
    ⌘K finds a conversation or a person, unread and recent first; Search All Messages filters by person and
    conversation where the server can, and opens a result at the message. Spotlight indexes conversation and people
    names, not message text: the server is the source of truth, and a work chat's text should not sit in a second
    index. App Intents (Open Conversation, Start Call, Set Status) let Shortcuts, Spotlight and Siri reach the app.
    Conflict: Linux unfolds a thread in place, right for a narrow GNOME window; a Mac window is wide.

12. **Several accounts merged as Mail merges mailboxes, never mixed silently.** One list, the maintainer's direction.
    With one account nothing names it. With several, each has a name (the server's by default, changeable) and a
    colour; rows carry a small mark in it; the sidebar shows one account or all; a Focus filter shows only the work
    account in the Work Focus. Wherever a wrong account would speak for the person it is named: the composer
    ("Message Design review as Jakob, Acme"), New Conversation, the call panel, the notification. Settings has
    Accounts with + and −, as Mail. Why: the costly mistake in a work chat is writing as the wrong identity, so the
    account shows at the moment of speaking, not in a switcher one must remember.

13. **Liquid Glass is the frame, never the content.** The system's split view, toolbar, inspector, sheets and menus,
    drawn by macOS (a floating sidebar on 26, edge to edge on 27, the person's glass setting); no glass by hand.
    Bubbles, the timeline and tiles are content, solid. One's own bubble is a tint of the accent with the text's own
    colour, Linux's measured answer (AA for every accent), not Messages' saturated blue under white, which tires in
    long Markdown and code. The toolbar holds few groups: Call (audio and video in one button with a menu), Details,
    Search. SF Symbols throughout; icons in menus only where Apple's apps keep them on 27. Reduce Transparency,
    Increase Contrast and Reduce Motion are honoured.

14. **Settings as Verso's.** A Settings window (⌘,) with toolbar tabs: General, Accounts, Notifications, Audio and
    Video, Appearance, Privacy. Grouped forms, a line under each switch saying what it changes, applied at once, the
    window as tall as its tab. Audio and Video has a live microphone meter, a camera preview and a speaker test. Sign
    Out… is in Accounts, asks first, and never has the focus. GNOME's own settings (Run in Background, the sound
    theme, the top bar icon's colour) are left out or become the Mac's (Open at Login, the menu bar icon).

15. **Accessible because native.** Each message is one VoiceOver element ("Carol, 08:56: Can you check the notes.
    Reactions: Thumbs up, 2") with its actions; days are rotor headings; a new message in the open conversation and an
    incoming call are announced. Full Keyboard Access reaches every control; the arrow keys move between messages.
    Nothing is told by colour alone. Checked with VoiceOver heard, not only the accessibility tree read.

## Traps

**A GNOME port that would feel wrong on a Mac:**
- A ⋮ menu in the toolbar, or an account menu holding Settings, About, Shortcuts and Quit.
- Toasts with Undo; full-width banners for every state.
- F9, F11, Ctrl+K as a filter, bare-letter call keys, a Keyboard Shortcuts window.
- A first-close notification, a Run in Background switch, the menu bar icon on by default.
- A home-made picture viewer, file chooser, emoji chooser or app chooser.
- Sound settings playing over the notification's own sound.
- Design time on a 360-point layout: the sidebar collapses, and that is all.
- A row of emoji at the top of the right-click menu; popovers dressed as menus.
- Hand-drawn glass, custom fonts, bubble colours that ignore the accent.

**Copying Messages where a work chat needs more:**
- Actions behind a double-click or a long press, with no hover toolbar.
- Reactions as Tapbacks: Talk has any emoji, counts and who reacted.
- Names and times hidden in groups; no status or "Back at 14:00".
- A swipe that deletes or leaves a conversation; it may only mark read or archive.
- No Mark as Read without opening, no notification level in sight.
- Search that finds names but not last Tuesday's message.
- Loose rows with large avatars where fifty conversations need scanning.
- One account at a time behind a switcher; a call left to a banner.

## Checklist for the review

- [ ] Every command is in the menu bar with its key; nothing lives only in a right-click, hover or swipe.
- [ ] Mac keys (principle 2); call keys work from every window; no F-keys or bare letters.
- [ ] Close, reopen and quit as Messages; ⌘Q asks only in a call or with unsent messages.
- [ ] Open at Login offered once, with the reason.
- [ ] The Dock badge counts what needs the person, as chosen in Settings; a ring bounces the Dock.
- [ ] The menu bar icon is optional and off by default.
- [ ] A ring with no window: a non-activating panel on every Space, with keys, 45 seconds, a missed call after, Focus
      respected.
- [ ] Calls: pre-join, compact floating window, "You are muted", the system's screen picker, Mic Modes.
- [ ] Communication notifications with Reply and Mark as Read; nothing duplicates System Settings.
- [ ] Hover actions, a right-click menu of words, a reply swipe, VoiceOver actions; double-click selects.
- [ ] ⌘Z undoes what can be undone; alerts guard the rest; no toasts.
- [ ] The system's text view, with a Format menu.
- [ ] Quick Look, Finder, Downloads; drags out give files.
- [ ] Threads in the trailing column; ⌘K; search opens at the message.
- [ ] Several accounts: one list, marked, named where one speaks, a Focus filter.
- [ ] Glass only from system components; bubbles solid and AA in both appearances and every accent.
- [ ] Settings as Verso's; no GNOME-only settings; Sign Out never focused.
- [ ] VoiceOver heard on the list, a busy timeline, a thread, the composer, the ring and a call.
- [ ] Every macOS claim the design rests on (CallKit, Focus, Mic Modes, the screen picker) is marked measured or
      unverified (PRINCIPLES.md 8).
