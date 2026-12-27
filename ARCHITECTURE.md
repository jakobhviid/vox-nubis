# ARCHITECTURE

How Vox Nubis is built and why. [SPEC.md](SPEC.md) is the contract (what it does), and [PRINCIPLES.md](PRINCIPLES.md)
holds the invariants. This file is the model and the reasoning: every design choice is stated with its reason, and
where a question tends to come back, the alternative that lost is named with the reason it lost.

It goes by layer: what Vox Nubis is; the shared core (`talk-api`, `vox-core`); calls; Linux; the Mac; and what runs
across the platforms (translations, releases, testing).

A claim marked *verified* was observed on a real system, in the lab AGENTS.md describes ("Testing on Erebus").

## What Vox Nubis is

Vox Nubis ("Vox Nubis for Nextcloud Talk", Latin for "the voice of the cloud") is a native client for Nextcloud
Talk: conversations, chat, and audio and video calls, against a person's own Nextcloud server.

**Why it exists:** Talk's official desktop client is the web app bundled in Electron, on Linux and the Mac alike,
and no native client exists for GNOME or the Mac. The community clients that exist are Qt or Kirigami (Kommunicator,
TalQ), Flutter (Tala), or alphas that cover chat only (Nextcloud Native). Prior art, below, has the list.

Order of platforms:
1. **Linux, on GNOME** (GTK 4 and libadwaita) first.
2. **The Mac** next (SwiftUI and AppKit), on the same core through a bridge, as Verso's Mac app is.
3. **The iPhone and the iPad** are not planned: Talk's own iOS app is native already (ROADMAP.md, "Parked on
   purpose").

**On KDE Plasma** the GTK window runs as on GNOME. There is no Plasma interface, as there is no maintainer who uses
Plasma every day; a Kirigami frontend over the same core is possible later. There is no Windows edition.

## The shared core

What more than one platform uses lives in `shared/`, and what one platform alone uses lives in its own folder
(`linux/`, later `mac/`), named by where it runs. This is Verso's layout, for Verso's reason: the Mac's Swift calls
the same Rust the Linux window does, so the two behave alike and a fix lands once.

### Crates

| Crate | Runs on | Kind | Holds |
|---|---|---|---|
| `talk-api` | every platform | lib | The Nextcloud client: sign-in, Talk's OCS endpoints (conversations, chat, participants and the rest, "Chat"), files over WebDAV, Client Push's WebSocket ("Chat"), call signaling (internal) and the High Performance Backend's WebSocket ("Calls") |
| `vox-core` | every platform | lib | The model the apps share: the account and sign-in flow, the account while it runs (`driver`, "The account's driver"), the store (`store`, "The store"), the conversation list and its order, the message timeline, drafts and the send queue (PRINCIPLES.md, 1), participants, breakout rooms, pins, threads, polls, notifications, when to fetch them (`updates`), statuses, the product's names and notice (`product`) |
| `vox-disk` | Linux and the Mac | lib | The store's disk on SQLite: each account's two database files, their versions and the offline search's index ("The store") |
| `quickpick` | every platform | lib | The palette's engine, generic and with no Vox in it: folding, matching and ranking entries, and learning what is picked ("The palette's engine") |
| `vox-call` | every platform | lib | Calls: the controller, the WebRTC engine (webrtc-rs), the audio pipeline (the AEC3 echo canceller of Google's audio processing module, RNNoise, Opus) and VP8 video ("Calls") |
| `vox-linux` | Linux | lib | What Linux needs without a toolkit: the keyring, the files kept, media through GStreamer (calls, voice messages, and videos streamed from the server), the video probe, video's encoders and decoders on the GPU and in software, and the top bar icon on D-Bus ("Linux", "Video efficiency") |
| `vox-nubis` | Linux (GNOME) | bin | The window, GTK 4 and libadwaita over `vox-core` |
| `vox-bridge` | the Mac | lib | The bridge the Mac's Swift calls, through uniffi: the core's answers as plain records ("The Mac") |

To come, as Verso has it: on Linux, if the window and a background part need splitting, a toolkit-free crate between
them (Verso's `verso-desktop`).

**What keeps the boundary honest:**
- The core is compiled for `aarch64-apple-darwin` without a Mac (the green gate's portability check, AGENTS.md).
  It runs with `--no-default-features`, which leaves out TLS: ring's C code does not cross-compile for macOS on
  Linux. `vox-call` is not in it: webrtc-rs's DTLS needs ring, and its codecs are C libraries; it is built on the Mac
  itself, with the Mac's build. Nor is `vox-disk`, whose SQLite is C; the core reaches it only through the `Disk`
  trait.
- OS services (the keyring, notifications, directories, the clock, audio and video devices) come in through traits,
  and the core's tests run with in-memory ones.

**Key dependencies:**

| Area | Crates |
|---|---|
| Core | `reqwest` (rustls with the system's root certificates, no OpenSSL; `multipart` for a conversation's picture), `serde`, `thiserror`, `url`, `tokio` (timers, channels, and the I/O traits streamed files go through), `tokio-tungstenite` (Client Push's WebSocket), `getrandom` (reference ids), `rustls`, `rustls-native-certs`, `tokio-rustls`, `x509-parser` and `sha2` (trusted certificates: "Certificates") |
| Calls | `webrtc` and `rtc` (webrtc-rs 0.21), `tokio-tungstenite` (the HPB), `opus` (libopus), `nnnoiseless`, `libvpx-native-sys` (libvpx), and with `apm` `webrtc-audio-processing` |
| Window | `gtk4`, `libadwaita`; libspelling and GtkSourceView 5 (LGPL-2.1-or-later) loaded at run time where the system has them ("Spell checking"); for media `gstreamer` with its `app`, `video` and `allocators` crates, and `yuvutils-rs` (I420 to RGB with SIMD) |
| Disk | `rusqlite` with `bundled` (SQLite compiled in, the same version with FTS5 on every platform) |
| Mac bridge | `uniffi`, `oslog` (its log lines in the unified log) |

**Error types:** the core uses typed errors (`thiserror`), so each app can tell offline from signed out from a
refused request from a server that answers strangely. `anyhow` with context is for the edges, if a command line comes.

### The palette's engine

Go To (Ctrl+K, ⌘K) and every picker that finds conversations or people match and rank through one crate,
`quickpick` (`shared/quickpick/`; the design is `docs/palette.md`), so the same text never gives different results in
two places. It is generic on purpose, with no dependency on `talk-api`, `vox-core`, a toolkit or uniffi and no catalog
of its own, so Verso can take it up unchanged; the app translates its titles before they come in.

- **Folding** (`fold`): NFKD (`unicode-normalization`) with the marks dropped, lowercased, a small table for the
  letters that do not decompose (`æ`, `ø`, `ß`, `ł`), and the second spellings inside a word (`ae`, `oe`, `ue`, `aa`)
  folded to their first letter, on both sides. So "Aarhus" and "Århus" are both "arhus", and "Mueller", "Muller" and
  "Müller" are all "muller", with no list of variants to try per keystroke. Each folded letter keeps the range of
  original letters it stands for, so the highlight lands on "Mü" for "mue".
- **Matching** (`matcher`): coarse tiers (the whole title; its start or initials; word starts for every word, in any
  order; anywhere in a word; the letters in order from a word start, three letters at least), aliases and keywords as
  word starts only and a step below the title's same match, and a conversation's members matched only for two words
  or more that do not all fall on one member ("anna bo"). Coarse, so learning can order within a tier and the order
  stays easy to predict. No typo tolerance: it would make everything match.
- **Our own matcher, not a crate:** `nucleo` is MPL-2.0 and built for hundreds of thousands of items with threads;
  `fuzzy-matcher` is unmaintained; `frizbee` tolerates typos by design. The behaviour wanted (tiers, initials, aliases
  as word starts, Danish letters both ways) has to be explainable row by row, and the lists are a few thousand
  entries, which one thread matches well within a frame.
- **Entries** (`entry`): an `Entry` is a place, command or setting with its translated title, its other title (the
  English one, matched and never shown), aliases, keywords, members, detail, shortcut, whether it is destructive and
  how many tiers lower it ranks (archived: one). A `Candidate` is an entry folded once and matched on every keystroke.
- **Ranking** (`rank`): an entry picked at least twice for the same folded text, and more than any other, goes
  first for it; then the tier (an entry one tier lower takes the next coarse tier's place, after the entries there);
  then frecency; then the finer score (earlier, shorter, letters together); then places, commands, settings, the
  title and the id, so the same text over the same data always gives the same list. Destructive commands learn and
  rank like any other (the maintainer's decision: a rule that kept them low would sink Delete under anything else
  matching "trash"); their safety is the confirmation, and they never show before anything is typed. The ranker
  takes the clock once, when the palette opens, so the order holds still while it is open. Late results are
  appended below (`Results::append`), each id once, so nothing above moves.
- **Speed:** 2,000 conversations with five members each and 300 commands and settings rank in under a millisecond
  per keystroke (worst 0.95 ms, mean 0.43 ms, on the maintainer's workstation; `shared/quickpick/tests/speed.rs`
  fails above 8 ms). Folding the 2,300 entries once takes about 8 ms, so the app folds them when its lists change,
  not per keystroke. The crate is built optimized in debug builds too (`profile.dev.package.quickpick`).
- **The store** (`store`): per entry a score that grows by one with each use and halves every 14 days (computed when
  read, so no timer runs) and the last use; per folded text (64 characters at most), the entries picked for it with
  counts. At most 500 entries and 1,000 texts, the least recently used dropped first; a few tens of kilobytes. One
  JSON file with a version, written through a temporary file, `sync_all` and a rename, so a crash leaves the old file
  or the new one; a file that cannot be read (or a later version's) is set aside as `.unreadable` and the store starts
  empty. Kept per device, not per account: it is one person, with the same habits (the maintainer's decision).
- **Vox's sources** (`vox_core::palette`): ids that carry the account (`conv:<account>:<token>`,
  `person:<account>:<user id>`, escaped where a server's port puts a colon in the key), so a Sign Out drops the
  account's places and keeps the rest (Linux keeps `quickpick.json` in `$XDG_DATA_HOME/vox-nubis` through
  `Store::forget_account`). `palette::sources` makes the places: each listed conversation (breakout rooms have no
  row; archived one tier lower), a one-to-one as its person's one row, and each member seen in a conversation this
  session (`Members`, from the participants the conversation's view fetches anyway) without a one-to-one as a person
  row of their own; rows with the same name show the user id. A group's members are its extra terms, matched only for
  two words or more. The server's people are appended later, users only, without those shown.
- **The commands** (`vox_core::palette::commands`): one table both apps read, each command's id, English title
  (the Mac's where it differs), aliases as one translated text of comma-separated words, Linux's accelerator and the
  Mac's key, whether it asks first, and "applies when" as a function of `Context` (signed in, the open
  conversation's state and permissions, the call, the status), so what applies is decided in the core for both.
  `quickpick::Registry` holds them and checks the alias rules (three at most, three letters or more, none equal to
  another entry's title or alias, except between alternatives such as Mute and Unmute, which never show together);
  a test runs the check for both platforms. Linux's accelerators and its shortcuts dialog take their keys and names
  from the table (`shortcuts::accelerators`), so the dialog, Go To's rows and the keys cannot disagree.
- **The settings** (`palette::sources::settings`, over `vox_core::settings_rows`): one entry per row the app says
  shows now (Linux's `preferences::shows`), `set:<key>`, its title as on this desktop (Plasma's where it differs), the
  English title, its keywords and its page as the detail, after the group's title where the catalog names one
  (`SettingRow::group`, for titles that say little alone; Preferences titles those groups from the same `Group`). Commands and the catalog share one `Platform` and one
  "keywords" context for their words, and a test runs the registry's alias check over both, so no command's alias is
  a setting's title or keyword. Picking one runs `preferences::show_row`.
- **Every picker on it:** the Mac sidebar's filter (`sidebar::matches`), the Mac's Go To (the bridge's `Palette`, "Go
  To on the Mac"), Forward (`forward::targets`, with what Go To learned) and the people picker (the
  autocompleter's answer ranked by name, the server's order kept within a tier, a typed phone number last).
- **Linux's Go To** (`linux/vox-nubis/src/palette.rs`): `Palette` lives as long as the window and holds the store,
  the members seen and the dialog, built on first use and kept. As it opens it gathers the places (folded again only
  when the driver's list `Arc` or the members changed, so most openings fold nothing), the commands
  `registry(Platform::Linux)` says apply for the `Context` read from the window, the open view and the call window,
  and the clock. Each keystroke ranks on the main thread (well under a millisecond for 2,300 entries, `tests/speed.rs`)
  and replaces the `gio::ListStore` of `BoxedAnyObject` rows; the server's people come from a `tasks::run` after a
  250 ms `glib` timeout, carry the text's generation and are spliced in above the tail rows, the selection index
  shifted with them. The row widget is the entry's `ActiveDescendant` and `announce` says it, so Orca follows the
  selection while the focus stays in the entry. A picked command runs through the same app actions, conversation
  actions, `Details` and `CallWindow` methods as its menu item (`palette::run`; a test checks each Linux command has a
  case).
- **Message mode** (`vox_core::palette::messages`, and `Mode::Messages` in the same dialog): the core matches the
  messages the open view holds (`ConversationView::held_messages`, taken once per opening) with
  `Pattern::find` (every word at a word's start, each place found, mapped back for the bold), cuts an excerpt of about
  140 characters around the first, and makes the server's `SearchHit`s results too (the author from the hit's title,
  the excerpt marked where the words are anywhere), each `(token, message id)` once. The server is asked after the
  same 250 ms pause with the text's generation, 25 a page; the cursor is kept, and the next page is asked for when the
  selection comes within 4 rows of the last. Rows that are only words ("Type two letters to search", "No messages
  found", not connected) cannot be selected; with nothing to select the selection is empty and the words are
  announced. The window's shortcuts do not reach the dialog's entry, so its key handler reads Ctrl+K's and
  Ctrl+Shift+K's accelerators from the application and acts on them itself. The old dialog (`search.rs`) is gone.
- **Enter is the only key on a row** (docs/palette.md, rule 1; the maintainer's decisions 10 and 11). A row's
  other acts are rows or commands, decided in the core for both apps: the best match's calls
  (`palette::calls::with_call_rows`, over the ranked hits, the store's learned pick for the text and whether the
  account is in a call; ids `call:` and `video:` with the account and token, so Sign Out drops them with the
  account's places), and the open conversation's Search Messages Here, Conversations with and Messages from, table
  commands whose `opens_list` marks them "›" and keeps Go To open (`stays_in_go_to`); their `{name}` is the open
  conversation's, filled in by `commands::offered`. The call rows are put in as the text is ranked, so
  `Results::append` adds the server's people below them. Conversations with Anna swaps the dialog's model for a
  heading and her conversations, keeping the results' objects, selection and text (`Aside`) to put back on Escape or
  Backspace in the empty field; typing narrows the conversations found so far (`With`), matched as names are. It
  shows what the members seen give at once (`sources::conversations_with`, `members_unseen`), then asks for the
  participants of up to 30 groups not seen, each its own `tasks::run`, remembers each answer for Go To's two-name
  matching too, and appends each conversation holding her as its answer comes: appended, not sorted in, so no row
  shown moves under the selection or the pointer (the groups are asked most recently active first, so the answers
  come mostly in that order). Message mode opened from the main list keeps its text (`from_main`), so Escape goes
  back to it. A message found has no actions of its own in Go To: Enter opens it, and its menu there has the rest.
- **Rows changed in place:** a row is changed by putting a new item in its place and selecting it again quietly (the
  list view keeps a row's widget as bound while its item is the same). The server's people tell a same-named row
  apart this way (`sources::told_apart`, over `Places::owners`), and the list's changes while Go To shows give the
  rows their unread counts (`Palette::list_changed`, from `Window::render_list`). Before all rows are replaced, the
  entry's active descendant is let go, so a screen reader does not hear the recycled row's new name besides Go To's
  own announcement.
  Message mode's filters (`Filter`) narrow both the local match (one conversation's messages, or one author's) and
  `MessageSearch`'s `conversation` and `person`.
- **Forgetting:** Preferences' Forget (`settings_rows`' `ForgetGoTo`, so Go To finds it too) calls
  `Store::forget_all` and writes at once. No key forgets one row: it would be a key not on the screen (rule 1).

### Signing in

Sign-in is Nextcloud's **Login Flow v2**: the app asks the server to start a flow, opens the address it gets in the
system browser, and polls until the person has signed in there, when the server hands back an **app password**.

- **Why the browser:** the person signs in on Nextcloud's own page, with whatever it asks for (two factors, single
  sign-on, a passkey), and the app never sees their password. It is what Talk's own clients and Nextcloud's desktop
  client do.
- **Why an app password:** it can be revoked alone, from Settings, Security, Devices and sessions, where it is named
  after the app's user agent (`Vox Nubis (Linux)`; `product::user_agent`).
- **The poll** answers 404 until the flow is done, then the app password once; a flow is forgotten after 20 minutes
  (per Nextcloud's documentation; not yet verified).
- **Where it is kept:** the keyring on Linux (the Secret Service, through the portal in a Flatpak), the Keychain on
  the Mac (SECURITY.md).

### Certificates

A server whose certificate the system does not trust (self-signed, or from an authority of its owner's) can be used
once the person has checked the certificate's fingerprint and trusts it, as in Talk's desktop app, which keeps one
trusted fingerprint per host. What is accepted, and why, is SECURITY.md's "Certificates"; this is how.

- **One verifier for every connection.** `talk_api::tls` has a rustls `ServerCertVerifier` that asks webpki over the
  system's roots first and, only when it refuses, accepts the certificate whose SHA-256 matches the one trusted for
  the exact host the connection is for. reqwest gets it as a whole rustls configuration (`use_preconfigured_tls`,
  with ALPN `h2` and `http/1.1`), and the WebSockets (Client Push, the HPB) through tokio-tungstenite's rustls
  connector, without ALPN. Both use ring, as reqwest's own TLS does.
- **The trust is shared, and live.** A `Trust` belongs to a `Client` and every clone and session made from it, so a
  certificate trusted or removed applies to the next connection of every part of the app, a call's included,
  without making the clients again. An open connection keeps going: it was checked when it opened.
- **The refusal carries the certificate.** rustls's error carries it (`CertificateError::Other`), and it is found in
  reqwest's and tungstenite's error chains (inside `std::io::Error`, whose `source` skips what it wraps), so every
  request's error is `Error::UntrustedCertificate` with the details (`PresentedCertificate`: subject, issuer,
  validity, names, fingerprint, why the system refused it, the certificate itself for a platform's viewer (the Mac's
  `SFCertificatePanel`), and what was trusted for the host before, when it
  changed). Nothing is sent on a refused connection, so a message refused this way is failed, not unconfirmed.
  `tls::presented_certificate` reads a server's certificate without trusting it: the handshake stops once the
  certificate is read.
- **Kept with the account.** `Account::trusted_certificates` (in `account.json` on Linux) is what the account's
  client trusts. With more than one account, a certificate refused on one account's connection (its server, Client
  Push, the HPB of a call on it) is asked about and trusted for that account alone (Linux's `certificates::refused`
  takes the refusing account's session). Sign-in takes the certificates trusted so far (`begin_sign_in`), stops with the refused one, and
  starts again once it is trusted; the account it makes keeps them.
- **Where the HPB or Client Push runs on another host** with a certificate the system does not trust, the window
  asks about it too, with what the host is used for (`certificates::refused_elsewhere`). Client Push: the update
  loop keeps polling, and hands the refused certificate over once (`Updates::untrusted_certificate`, a watch that
  changes when another certificate is refused and clears when the push server connects); trusted, the push listener
  tries again at once (`Network::connect_again`) rather than after its backoff. The HPB: joining a call fails with the
  certificate in its error (`CallError::Api`); trusted, the call is joined again. Cancelled, it is not asked again
  until Vox Nubis starts again, as for the server's own.
- **In a Flatpak** nothing more is needed than the network. The system's roots are then the runtime's, so an
  authority of one's own installed on the host is not among them; trusting the server's certificate by its
  fingerprint works the same inside and out.

### The account's driver

Everything the account does while it runs, apart from how it looks, is the core's `driver::AccountDriver`, so the
GNOME app and the Mac app run the same logic rather than two copies that drift: connecting and connecting again, the
conversation list with its refreshes on Client Push's events and timers (`updates`), the notifications to post,
withdraw and dismiss once read (`store::notifications`), the calls that ring and when a ring becomes a missed call
(`store::calls`, on `ringing`'s gate), the status heartbeat (`presence`), this client's call and its leaves the server has not confirmed
(`calls`), and the changes made here that a list asked for before them must not undo, with every conversation's
read state and the open timeline's newest message (`store::account_list`, `store::read`, "The store"). Each rule lives in one of those pure modules, with its tests; the
driver only runs them.

- **Inputs and events.** The platform gives the driver what only it knows, as calls: the network came or went (GIO's
  network monitor on Linux, `NWPathMonitor` on the Mac), whether the window is in use (the heartbeat's "online" or
  "away", and no alert for the conversation open in a window in use), which conversation is open, and which shows
  beside a call (no alert for it either: "One conversation in two places"), what the person
  did (Retry, Mark as Read, a status, answering a ring), and the person's choices about alerts, read as each alert
  comes (`AccountPlatform::alerting`). The driver does the requests on a tokio runtime the platform gives it, and
  tells the platform what changed as `AccountEvent`s (connected, the banner, a new list, notifications to post or
  withdraw, a ring and its end, the account's status), from the runtime's threads; the platform takes each to its
  own thread and renders from the driver's state. The list is handed out as a snapshot (`Arc`, copied only when it
  changes while someone holds it), so rendering never holds the driver's lock.
- **One lock, never held across a request nor while an event is told,** so a platform may call back into the driver
  from an event, as Swift will through uniffi's foreign traits.
- **A call is checked before it rings** (`ringing::ring_decision`, `driver::check_ring`), so it rings where Talk
  would make a call notification and nowhere else: never for a call the account started (on any device, also after
  leaving it), is in on another device, started silent, or in a file's conversation. The list says the starter at
  once where its last message is the call's start; otherwise the driver reads the chat's newest messages for it
  (`ringing::call_start`, no older than the call), and asks `notification-state` at once, both at the same time and
  3 s at most each, before it tells the ring. That also names the caller however the list came (Talk's "started a
  call" is the last message only until someone joins or writes), and the missed call keeps the name. A call held
  back is known to the store's rings, so its end is never a missed call: an own call hung up unanswered gives `call_tried`
  and `notification-state` 201, which would otherwise read as missed. The starter decides from the chat and not from
  `notification-state`, which says ring (200) to a starter who left their own call, and ring to a silent call.
  Reading the participants in the call instead would name who is in it, not who started it.
- **Calls ring from the server's call notification** where its notifications app answers (the capabilities'
  `notifications => ocs-endpoints`, and its list read), as Talk's own clients ring (docs/store.md, D12): a new `call`
  notification after the first list is a ring, checked as above (`notification-state` at once, which answers 201 for
  a call already over, so a missed call's notification never rings), and the list's calls only end rings there. So
  Talk's own rules come with it: `silentFor`, the lobby, the call's starter, a federated call, and a moderator's Ring
  Again (`POST call/{token}/ring/{attendeeId}`), which is only a new call notification and rings a call that rang
  before, declined, rung out or not. A call notification that goes from the server (Talk processes it as the account
  joins the call on any device), with none other of the conversation's left, stops its ring at once as answered
  elsewhere, without waiting on the chat or the next check; Client Push announces that. A ring is the conversation's,
  for one call at a time: the list seeing an earlier call end does not stop a ring whose call started later
  (`store::calls`, a few seconds apart by the server's clock). Where the notifications app is missing, or its list
  cannot be read, calls ring from the list, through the gate. A call notification for a conversation not
  in the list is fetched alone first (`GET /room/{token}`, 3 s at most). A conversation the planner fetches alone
  runs the list's rules for it alone (`Rings::fetched_alone`): a call's start is checked before it rings, and its
  end stops the ring and tells a missed call without waiting for the next list.
- **A session left in a call does not answer the next one.** An app killed in a call leaves its session there, and
  when that call ends without it, Talk keeps the session flagged in a call for minutes, so `notification-state`
  says stop (404) for the next call at once. Before a stop ends a ring as answered elsewhere, the driver reads the
  chat's newest messages (`ringing::stopped_by_the_account`, 3 s at most): where the account started, joined or
  left this call, the stop stands; where it did neither, the ring goes on, to ring out or end as any other. A chat
  that cannot be read, or whose newest messages do not reach back to the call's start, believes the stop. Joining
  here then works as ever. The participants in the call cannot tell the two apart: a device that answered and hung
  up is gone from them too, and Talk says stop for it as well.
  - **Not chosen: leaving the old session on the next start.** Talk ties a session to the Nextcloud session cookie
    of the client that joined, so leaving it later needs that cookie kept across runs: a secret as good as a
    sign-in for its lifetime, which would have to go where the credential is kept, a bridge change for the Mac.
- **What stays the platform's:** how a notification, a ring, the banner and a status look and sound; the sounds
  themselves; the network's state; where the credential is kept; the windows. A ring's sound and the notification
  that shows it are Linux's (`sounds`, `gio::Notification`); when it starts and stops is the store's.
- **The apps draw the rings from the store** (`store::calls::CallsFeed`, docs/store.md, D7): a ring's start or end,
  however it comes (the server, a Decline, a call started here, ringing out, a sign-out), wakes the app once with
  `AccountEvent::Calls`, and the app takes what changed since its last take (`AccountDriver::take_calls`, the
  bridge's `Account::take_calls`): the rings that stopped, whose panel, dialog, notification and sound go; the missed
  calls to post, to post again without Join as their call ends (Linux, not on KDE Plasma) or to take away as their
  call is joined here; and the rings that started, each with whether it sounds and whether it waits behind this
  client's call. A ring stopped and started again between two takes is both. So no app stops a ring itself:
  Decline is `decline_call`, and starting or answering a call is `start_call`, which also ends its ring and its
  missed call; what shows them goes at the take. Linux's `sounds` keeps the rings it drew, for the dialog to close
  with them.
- **One driver per account,** made once and kept: signing in connects it, signing out stops its loops (each sign-in
  has a number, and every loop and late answer of an earlier one ends). A sign-in the server ended (a 401) takes the
  list with it, as Sign Out does, so the next sign-in, perhaps another account's, never shows the old rows before
  its own session is there.
- **What is asked while connecting waits for it** (`AccountDriver::ready_session`): right after a launch or a sign-in
  the session is not there for the moment of a request (the credential read, the capabilities asked), and a request
  refused then as "not connected" read as "the server cannot be reached". So a request made then (the bridge's, a
  conversation opened from a notification or a desktop search that started the app) waits for the connecting under
  way and the session's first list, `READY_WAIT` (30 s) at most, and fails at once only where nothing is connecting:
  signed out, or waiting to try again after a failure, which the banner says. Waiting costs no timer: the driver
  tells its waiters when connecting ends, the first list comes or the account signs out.
- **Tested** by the pure modules' unit tests, the driver's own without a server (the banner, connecting to nothing),
  and `vox-core`'s `driver_contract` against the lab's Nextcloud (connect, the list, the heartbeat, a mention posted
  through Client Push, opening and reading it).

What only a platform can do well, the core asks for through a trait, and each app gives its own:

| Trait | What it is for | Linux | Mac |
|---|---|---|---|
| `account::CredentialStore` | Keeps, loads and forgets the app password; the driver loads it on start, keeps it on sign-in, forgets it on sign-out | `vox_linux::keyring::Keyring`: Secret Service (oo7), a private file where there is none | Keychain |
| `files::Paths`, `files::AccountFiles` | Where the account's files are (config, data, cache); the core keeps the account and settings file (`vox_core::settings`, defaults per platform) under them, and the account's state in its database ("The store") | XDG folders (`vox_linux::store`) | The app's container |
| `store::disk::Disk` | The account's database, behind `AccountFiles` | `vox_disk::SqliteDisk` | `vox_disk::SqliteDisk`, through the bridge |
| `pictures::PictureDecoder` | Decodes what the core cannot (HEIF) for Send Pictures Smaller | `heif::Decoder` (GdkPixbuf) | ImageIO, through the bridge's `PictureReader` |
| `session::FileReferences` | An outbox file is kept as an opaque reference, opened when it is sent and released after | `PathReferences`: the path | A security-scoped bookmark |

The network's reachability is an input (`AccountDriver::network_changed`), not a trait: the platform watches it and
tells the driver.

### The store

One state for each account in the core, which both apps draw from, with every change the person makes as a typed
intent: 3.0.0's first part, designed in `docs/store.md` (its decisions D1 to D14 taken as it recommends) and built in
the stages its section 11 lists. Stages 0 to 3 are in: groundwork that changes nothing a person sees, the
conversation list and archive state, one persistence layer, then read state and threads; stage 4a as far as
`docs/store.md` says (the open conversation's view, the summary, offline intents, the timeline's wake and take); and
stage 4b (rings, missed calls and notifications in the store, rings from the call notification, the call manager),
stage 5 (targeted refresh) and the threads stage (the Threads list and a thread's messages, renames and levels as
intents). It lives in `vox_core::store`, pure, like the rest
of the core's rules; the account's driver runs it.

- **Keys carry the account** (`store::keys`): `AccountKey` (`Account::key`), `ConversationKey { account, token }`,
  and the message, thread and ring keys on it. Every new type takes a key, never a bare token, with one account as
  with several: a token is unique on its server, not across servers.
- **The request clock** (`store::clock::Clock`) is how two answers about one thing are told apart, as Talk gives a
  conversation no version and the list no ETag. It ticks as each request leaves, and each answer is taken with the
  reading its request left at. The list's request counter is this clock (`AccountList`'s `Request::sent`), and a
  conversation fetched alone and an intent's request tick it too (`AccountList::tick`). A conversation fetched alone
  is older than a list that left after it and carried the conversation (or, full, left it out): its answer changes
  nothing.
- **Pending fields** (`store::pending`): a field an intent changed shows the intent's value over the server's. A
  server value replaces it only when the fetch that brought it left after the intent finished (its answer applied,
  a reading of the clock, not a tick); one fetched earlier, or while the intent waited or was on its way, is kept
  underneath and shows once the pending value goes. The intent's own answer, where it carries the field, is the
  server's word as of then. The list holds them per conversation and field (`pending::Attendee`, by
  `intents::AttendeeField`): what was done here over a row stays while every other field follows the server, so no
  conversation is held whole, with an old unread count or last message (docs/store.md, F1 and F2).
- **Intents** (`store::intents`): an `Intent` is an `Action` on a key with an `Origin`, in an `IntentState`
  (awaiting the person's confirmation, waiting, on its way, done, failed). Every attendee-level change on a
  conversation is one: favourite, archive, important, sensitive, the notifications, call notifications, tags, Mark
  Read (from a row, a notification, or what the timeline shows, `Gesture::Seen`), Mark Unread, Mark Unread from
  Here, moving the read marker, hiding the pinned message, Leave, Delete, and a new one-to-one. Each has its lane (the
  conversation's state; the account's for a new one-to-one), how a newer one coalesces with an older one not yet sent,
  and the action that undoes each, a new intent of the person's (`Gesture::Undo`) rather than a rollback. An AI
  agent's writes (MCP's Act, "Vox Nubis for AI agents") are intents too, of `Origin::Agent`: a message and a reaction
  in the conversation's messages lane, the status and the status message in the account's lane, and Mark Read and Mark
  Unread as the person's. An agent's message or status message is queued `AwaitingConfirmation` and blocks its lane
  until the person confirms it in the app (`AccountDriver::confirm`) or it is declined (`AccountDriver::decline`),
  which drops it unsent; nothing else releases it (`Queue::confirm`). The release is a call, not an intent of its own,
  as it writes nothing itself; the person's gesture is the dialog's Send.
- **The driver runs them** (`AccountDriver::act`, `act_and_wait`; the outcome of one asked through `act`, of the
  person or an agent, in the intents' feed, `AccountDriver::take_outcomes` after `AccountEvent::Intents`): an intent is queued (`intents::Queue`), what it
  changes shows at once, and it is sent in its lane's turn with its ticket (`Intent::ticket`). A newer one replaces
  one still waiting in its lane (two archives before the first left send only the last); Mark Read merges with Mark
  Read but never across moving the marker, a barrier. Leave, Delete, a new one-to-one and Mark Unread wait for the
  server's answer to show (D6). The answer ends the pending fields, the server's word as of then; a refusal drops
  them, so the server's value shows again, fetches that conversation alone, never the list (F5), and gives its error
  to the caller, which says it in the core's words (`failure::say`) as before. A 401 signs out. **Offline** (D5), an
  intent whose fields show at once and whose request found the server out of reach (`failure::Kind::Unreachable` or
  `Timeout`) goes back to wait first in its lane (`Queue::wait_for_server`), its fields still shown and held against
  lists; its lane holds, other lanes are tried, and every lane that waits goes again once a list is answered
  (`AccountDriver::resume_intents`). One still waiting `intents::OFFLINE_LIMIT` (10 minutes) after its first such
  failure is dropped unsent (`Queue::expired`), its fields put back and its caller given the error that held it, so
  the app says why as for a refusal. While one waits, its conversation's row (and favourite's tile) shows a clock
  before its time, "Waiting for the server" (`AccountDriver::waiting_for_server`, the bridge's `ConversationRow.waiting`),
  as the pending message's clock does. Kept in memory for the run, never on disk: an archive replayed hours later
  would fight what was done elsewhere meanwhile. What waits for the answer (Leave, Delete, a new one-to-one, Mark
  Unread, Mark Unread from Here) fails at once. Unarchiving after the person wrote is an intent too, of `Origin::Consequence` (its `of` none: the client's
  watcher that asks for it does not know the send's intent); reading after writing names the send it follows.
- **Worked out, never patched** (`AccountList::worked_out`): a row shows the last server snapshot of its
  conversation, the open timeline's newest message over it, the pending fields, and the read state's count (a read
  marker the server has not taken, and the threads' replies the marker passed unseen, `store::read`), worked out
  again as any of them changes. A write outside the intents that answers with the
  conversation (a setting of the conversation's own, a conversation made or found by a link, a breakout room, a
  notification's reply read) goes in as a server snapshot as of now (`AccountDriver::answer`), held against lists
  that left before it, never over a pending field.
- **Read state** (`store::read`, stage 3): one read marker (`timeline::ReadMarker`: what was seen, what was told,
  the hold of Mark Unread from Here) and one `threads::Seen` per conversation, whichever view shows it. The views
  report what they have on screen (`AccountDriver::saw`, `saw_thread`) and draw what the store gives
  (`AccountDriver::reading`, after `ConversationEvent::ReadChanged`): the summaries' new replies, the jump button's
  count, the threads with new replies, the Threads count. The store needs the open timeline's facts for it
  (`read::Held`, taken in `timeline_held`, with the newest message the server gave, `Snapshot::read_to`, so nothing
  is sent from the cache). The marker for what was seen goes as a `MarkRead` intent of `Gesture::Seen`; one refused
  goes again with the next list, one sent offline waits for the server as any intent shown at once (above). A reply the marker passed unseen is kept on disk while it is unseen
  (`thread_seen`), and the row counts it beside the server's count. A marker rising in any snapshot (a list, a
  conversation fetched alone, an answer) withdraws the notifications about messages at or before it, never a
  reaction's or a call's (Fix 4), and fetches them again; a rise this device did not tell, while the conversation
  is not open, reads its threads too.
- **Threads** (`store::threads`, the threads stage): the Threads list and the pages of the threads a pane shows, held
  per conversation while a view wants them, one state for the main window and a call's chat. The list is fetched as a
  view wants it (`recent_threads`, 50) and followed between fetches by the open timeline (a reply moves its thread
  up, a rename retitles it); it is kept in the cache's `threads` table with the list's batch, so a view shows it as
  last fetched until the server answers, or while it cannot be reached. A page shows what the timeline holds of its thread
  (its cached runs too) until the newest page and the thread answer. Renaming a thread and its notification level
  are intents (`RenameThread`, `SetThreadLevel`), shown at once as pending fields and ended by the thread the server
  answers; a refusal shows the server's value again. The level waits offline (D5); a rename fails at once. Views
  draw `AccountDriver::threads` and `thread_page` and hear `ConversationEvent::Threads`. A reply in a thread is a
  `Send` of the messages lane, and the page takes it with the thread's newest page once the server has it.
- **Targeted refresh** (`store::refresh`, docs/store.md, 4): a conversation is marked stale, and the planner fetches
  it alone (`GET /room/{token}`), one fetch per conversation at a time and another after it if marked again
  meanwhile; a 404 takes it out of the list, a 401 signs out, and the fetch never moves the list's cursor. Marks
  gather for a quarter second from the first (`refresh::GATHER`), so a burst is one plan; a mark of the open
  conversation is due at once. More than four due together (`ROOMS_AT_MOST`) fetch one incremental list instead,
  which carries every conversation with activity or an attendee change. What marks a conversation: a refusal, an
  answer that does not carry the conversation where it changed it, the conversation's driver saying it changed
  (`AccountDriver::stale`); the notifications' diff (`InboxChanges::stale`: one added about it after the first list,
  or one gone, unless dismissed here or settled by a read marker a snapshot already had); messages new in the open
  timeline or the ring's chat (`timeline_held`, `chat_arrived`, looked at once each): a system message newer than the
  list's last message that changes the conversation (a call's start and end among them), or, while the list has it
  archived, a message from someone else newer than the list's (Talk may have unarchived it); and a ring the server
  stopped. One's own messages never do. The apps mark a conversation where they changed it outside the intents (its
  scheduled messages, someone added, its history cleared, a message forwarded to it) rather than fetch the list.
  The timed polls keep their intervals (`updates`): Client Push names nothing, a group message without a mention
  notifies nobody and a conversation gone is in no incremental list, so the 30 s list and the 5 min full list stay.
  **Not chosen: the HPB's `roomlist` events** through a signaling session per account (D8): a second connection open
  all day where the HPB runs, for events that leave out attendee changes and messages, and the same planner would
  fetch what they name; measured on the HPB lab before it is reconsidered (ROADMAP.md).
- **The list's view and its feed** (`store::views`, `store::feed`): the filters (All Conversations, Unread,
  Mentions, Favorites, Archived, and a tag), the orders, the search and the selected row Unread and Mentions keep once
  read, as a `ListView` over the list (`views::rows`, on `sidebar` and `list_filter`). A `ListFeed` diffs what the
  view gives against what it delivered last: rows removed, inserted, moved (the fewest, by the longest run kept in
  order) and changed, per section, with the badge. It wakes its listener once and waits for a take; many changes
  between make one diff. The Mac takes the diffs through the bridge's `ListFeed`; Linux reads `views::rows` on each
  `ListUpdated` and keeps its widgets per row, as before.
- **The account's summary** (`store::summary`, stage 4a): the Dock's and the top bar's count of conversations whose
  messages alert, the newest of them and the menu bar item's badge, from the list as it shows
  (`AccountDriver::summary`), which both apps' background reads; the Archived filter's badge is the list view's, as
  it follows the view's filter (none while Archived shows) and Count Every Unread.
- **The open conversation's view** (`store::open`, stage 4a): what every view of an open conversation draws, the
  conversation as the list works it out, what the person may do there and the pinned message for the bar
  (`AccountDriver::open_view`). The account's driver remembers what it last told each open conversation's views and
  tells them `ConversationEvent::Changed` when that changes (with each change of the list, a pin's notice in the
  timeline, the pins answered), so the main window's view and the call's chat follow a moderator's change made on
  another device alike, and keep no copy of their own. The pins are the store's while a view shows the conversation
  (`OpenPins`): the server's list, asked for once the conversation names a pin the store does not know
  (`lastPinnedId`), and the chat's pin and unpin notices followed after it; hiding the bar is an intent
  (`Action::HidePin`, the attendee field `hiddenPinnedId` pending over the server's), so a pin hidden here goes at
  once from every view and one hidden on another device goes with the next list that says so. The participants are
  the store's too, while a view wants them (`store::participants`, `AccountDriver::want_participants`: a group's
  header for its count, the details' People page with the bans where the account may ban): fetched where none are
  known or what is known is older than five minutes, then again after a membership notice (someone added, removed,
  promoted or demoted, from any device, seen in the open timeline or as the list's last message) or a change made
  here (`participants_changed`). Only the answer to the fetch last asked for shows; a failure is kept, worded, for
  the People page to say. They are drawn from the open view (`people`) and forgotten as the last view closes.
- **The app's store above the accounts** (`store::app::AppStore`, one per app run; docs/store.md, 11, the accounts
  stage): every signed-in account's driver by its `AccountKey`, held weakly (the platform owns each driver, and the
  driver holds the app store), each with its own database pair, request clock and refresh. It merges the list
  (`AppStore::rows`, each row carrying its `ConversationKey`, the account filter `list_filter::Accounts` as a
  parameter) and the summary (`AppStore::summary`), sends an intent to its own account's lane (`AppStore::act`), asks
  `Here` by key, and fans the status and Talk's settings for all out to each account's lane with one outcome naming
  those that failed (`AppStore::set_status`, `set_talk_setting`; an account's lasting status override is skipped).
  Whose messages are one's own is `store::identities`: `Own::is_mine` holds one's user and one's other accounts as
  `federated_users`, `Own::is_account` this account's user alone (what it may edit or delete); no view compares an
  actor with the session's user. Both apps hold every account through it. The Mac's Focus filter (`VoxFocusFilter`,
  App Intents) gives it the accounts a Focus keeps (`AppStore::set_focus`): the accounts shown are the filter chosen
  by hand under them (`list_filter::Accounts::under_focus`), and the others post no banner and ring for nothing
  (`AppStore::hidden_by_focus`; docs/store.md, D51 to D53).
- **Federated pairs** (`store::pairs`; docs/store.md, 9, D44 to D49): one conversation two of one's accounts take
  part in, each from its own server, is one row. Each copy has an origin, its host's server and its token there
  (`remoteServer` and `remoteToken` on a proxy's copy, its own account's server and token on the host's); copies of
  one origin on two or more accounts are a pair, whichever account hosts it. The copy shown is the one the person
  chose in the conversation's menu (Read and Write As, kept in `settings.json`, `pairs`), else the host's, else the
  first account's; under a filter or a Focus that leaves it out, the first copy kept. The others are quiet: left out of
  the merged list, the summary, Go To's places, the desktop's search and Spotlight (`AppStore::shown_list`), and
  their notifications and rings are not told (`AccountDriver::tell`, `ringing`, `take_calls`). They stay in their
  account's store, fetched as any conversation, so choosing one shows it at once. A read of one copy reads the others
  as far (`AccountDriver::read_other_copies`, the consequence `ReadPairedCopy`): message ids are the host's on every
  copy, so the marker is the same id. A pair is sensitive where any copy is, and marking one copy marks the others
  (`AccountDriver::mark_other_copies`, the consequence `SensitivePairedCopy`; each list shows a copy sensitive by its
  pair's rule too, `AppStore::sync_paired_sensitive`), so a quiet copy never tells an agent, a banner or the search
  what the shown copy hides. Messages from one's other identity are one's own (`Own::other_account`, cloud
  ids compared without their scheme, as an invitation over HTTP keeps one), drawn on the trailing side with the
  label of the account they were sent as. **Not chosen:** keeping both rows with a link between them, which counts
  and notifies each message twice; and telling a pair's alerts once by the message's id across copies, which would
  post a copy whose row is not shown, and open it.
- **In a call on every account** (`store::in_call`, the setting In a Call on Every Account, on by default): as this
  client's call is up (`AccountDriver::call_joined`) the other accounts the status for all reaches, each showing online
  or away, are set busy with Talk's own predefined message `call` ("In a call"), what Talk sets on the call's own
  account, which is left to Talk; each one's earlier status (its kind, whether the person chose it, and its message,
  predefined or the person's words with their emoji and clearing time) is kept in memory. Nextcloud's status API
  (`PUT user_status/status`) can only set a status as the person's choice (`statusIsUserDefined`), and Nextcloud keeps
  a chosen away, busy, do not disturb or invisible against later activity (`StatusService::PERSISTENT_STATUSES`, which
  its live-status listener skips), so an away the heartbeat had set is put back as online, which activity then moves
  (`Earlier::put_back_as`); a chosen one as it was. As the call is left (`AccountDriver::leaving`, and on
  quitting) each gets it back, but only while it still shows busy with `call`: anything else was set meanwhile, here
  or elsewhere, and is not fought. A status chosen to say more (busy, do not disturb, invisible), a lasting status of
  the account's own and a server without statuses take no part. The writes are intents (`Action::SetWholeStatus`) of
  the consequence `InCallForAll`, started by the person's call, never by watching state. **Not chosen:** a custom
  message of Vox Nubis's own ("In a call on Work"), which would tell work contacts which account the call is on, and
  which Talk's own clients would not render as theirs; and keeping the earlier statuses on disk, as a restart in a
  call is rare and the status set elsewhere afterwards wins anyway.
- **Settings unified** (`vox_core::unified`): Talk's settings for all (read status, typing, Unarchive on New
  Messages) have one value in the app, kept as the person last set it here (`Settings::talk`, `TalkPreferences`) and
  else taken from the first account; Preferences and Settings show it (`AppStore::talk_values`, `unified::app_values`)
  and each account whose own value differs (`unified::differs`). A change here is remembered and fanned out
  (`AppStore::set_talk_setting`). An account the person added is given the app's values where its own differ
  (`AppStore::give_app_values`, intents of the consequence `AppValuesForAddedAccount`) once it connects, and the apps
  show what changed with Undo (`unified::notice`, `AppStore::undo_given`, the person's `Gesture::Undo`). Nothing is
  written on seeing another value: a value changed elsewhere stays until the next change made here. **Not chosen:**
  making the first account's server the source of truth, which would turn a setting changed in Talk Web on one
  account into a change of all; and giving the app's values at each connection, which would fight changes made
  elsewhere.
- **The rings and the call manager** (`store::calls`, stage 4b): each conversation's ring as one state the apps draw
  ("The apps draw the rings from the store"), and in the app's store the `CallManager`, keyed by `ConversationKey`:
  this client's call (`CallControls`, which the apps reach by token through `calls::AccountCalls`) and its
  unconfirmed leaves with the sessions to tell them over, the call on hold, and how a ring shows during a call (`ring_look`: a ring, or call
  waiting offering End & Answer, Hold & Answer while a call is up and none is held, and Decline). Hold & Answer holds
  the current call and starts the other beside it, replacing nothing; Resume swaps them, each keeping its
  generation. The apps reach them through the account's driver (`AccountDriver::ring_look`, `answer_holding`,
  `resume_held`, `held_call`, `held_over`), whichever account each call is on; the take tells each ring whether it
  waits and whether it offers Hold & Answer (`RingShown::waiting`, `holdable`). **The held call's media** is
  `vox_call::call::Call::set_held`: told to the others as muted with the camera off, nothing pushed from the microphone,
  the camera or the screen goes out, the speakers get silence, what arrives is dropped before decoding, and through
  the HPB each receiving connection is paused (`selectStream` with `video` false, where the HPB has `update-sdp`),
  not unsubscribed (docs/store.md, D54), so Resume asks again what the app last asked, in one message per connection.
  The apps let go of the held call's microphone, speakers and camera (D57) and hide its window; the held call stays
  held when the current one ends (D56). The held call's conversation is a call state of its own,
  `calls::Buttons::OnHold` (`CallManager::buttons`, and `AccountCalls::buttons` for an account's views; the bridge's
  `CallButtons::OnHold`), and its row's mark `calls::CallMark::OnHold` (`CallManager::call_mark`; the Mac's row
  `call_on_hold`), so neither app works out from its own call windows whether a conversation's call is the held one
  (D63). A change of the held call wakes the list's watchers (`AccountDriver::hold_changed`), so the Mac's rows follow;
  Linux draws the rows it changed (`Window::show_held_rows`). The call's end by the list reads the account's request clock: a list that left after the join
  (`AccountDriver::call_joined`) and shows no call ends it. Lock order: a driver's state, then the app store's.
- **What may be done, per conversation** (`allowed::ConversationCapabilities`): `Here` and the palette's context
  take the capabilities that apply in that conversation (`Session::capabilities`, `AppStore::here` and
  `AccountDriver::here` by its key, from the store's conversation on its own account), the account's narrowed for a
  federated conversation.
- **The disk is a trait** (`store::disk::Disk`), so the portable core never touches a file format: per account a
  shelf that must survive and one that may go (D3), written in batches (`disk::Write`), whole or not at all.
  `vox_disk::SqliteDisk` implements it on both apps (D1, D2); `MemoryDisk` serves the tests.
- **Two database files per account:** `data/<account>/state.sqlite3` (the outbox, drafts, call layouts, the manual
  order, the messages scheduled here, the thread replies seen past the read marker) and `cache/<account>/cache.sqlite3` (the cached list, the conversations' runs
  of messages, threads and participants, the places they were left at, the offline search's index; beside it the
  account's own picture as last fetched, for the sidebar's foot before the first connection), on one connection with the cache attached,
  in WAL mode, private to their owner (0600 in folders 0700), the cache with `secure_delete`. Each table is rows of
  the store's JSON by conversation and number, so a field Talk adds needs no step. Versions are each file's
  `user_version`: the state file goes forward by numbered steps and one of a later version is refused; a cache of
  another version is deleted and made again. Signing out deletes both, with their `-wal` and `-shm`.
- **One door:** every read and write of an account's state goes through `files::AccountFiles`. The first in a run
  opens the account's database and moves 2.0's files into it (`vox_core::migration`): read, written in one batch
  merged with what is there (the outbox by each message's reference, so it is never added twice), read back, and
  only then each file renamed to `<name>.migrated`, so 2.0 finds none of them and sends nothing twice. Any failure
  leaves the files, puts back every table it changed but the cached runs (a cache, written again at the next try),
  logs it and keeps the run to 2.0's files; the next start tries again.
  The renamed files stay through 3.x (ROADMAP.md).
- **Loaded at start, kept as it changes:** the driver's `start` reads the cached list (`AccountList::restore`, as
  old as any request, so the first list fetched is a full one and replaces it) and the messages scheduled here
  (`ScheduledHere::restore`) before it signs in, so the list draws at once without the server and a message posted
  while the app was closed unarchives its conversation once it is. The list is kept at most once a second while it
  changes (`KEEP_LIST_EVERY`), only the conversations that changed or went, off the driver's thread; an intent on
  the outbox is on disk before it is sent, drafts, places and layouts as they change, the timeline's runs as before.
- **Offline search:** each cached message's words, folded as Go To folds them (`palette::messages::indexed_words`),
  are in an FTS5 index, which triggers keep without a sensitive conversation's; an answer leaves out conversations
  sensitive or not in the cached list. Go To's message mode shows what it finds with the open conversation's and the
  server's (`palette::messages::cached`), connected or not.
- **Pruned:** a conversation not open for 90 days loses its cached messages at the first use in a run (D14); a
  cache folder the system emptied starts like a first sign-in, the state file and its outbox untouched.

**Writes only from the person's actions.** The app writes to the server because the person did something, never because it saw something (the review's B1:
a timeline snapshot unarchived on the server). A server answer, a list, a timeline, a notification or a signaling
event never causes a write.

- **Every write takes a ticket.** Each `talk_api` method that changes something on the server takes an
  `&IntentTicket` (`talk_api::ticket`) saying why it is sent, so a write cannot be made in passing: the ticket is
  made where the decision to write is made, in a gesture's handler (`IntentTicket::person`), by a rule below, or by
  a protocol step, and from stage 1 by the store's intent runner from the intent it sends (`Intent::ticket`). The
  store's `Origin` maps onto the ticket's `Why`. A ticket can be made anywhere: the type makes each write say why,
  in code a reviewer greps (`IntentTicket::`), rather than proving who may write. Snapshot handlers get no client.
  Requests that read with a `POST` (which notifications exist, link previews, starting a login) take none, nor do
  the HPB's WebSocket messages, which are signaling.
- **The writes that are not a gesture's,** the whole list (D11); anything not on it is a bug:

| Write | Ticket | Why it is allowed |
|---|---|---|
| The read marker following what the person has seen while the window is in use | `seen` | Seeing on screen is the person's act (SPEC.md, "The read marker") |
| Unarchive after the person wrote in an archived conversation, also once a message scheduled here is posted | `consequence(UnarchiveAfterWriting)` | Writing says it is in use again (SPEC.md, "Archived conversations") |
| The read marker moved to the newest message after the person sent one, from the conversation or a notification's reply | `consequence(ReadAfterWriting)` | Sending a message reads the whole conversation ("Chat") |
| A conversation's notifications dismissed once the person read it | `consequence(DismissReadNotifications)` | History and waiting never mark them read |
| Session state (active, inactive) | `protocol(SessionState)` | Presence: Talk notifies the account as away while its only sessions are inactive |
| Joining and leaving the open conversation's session for the chat's signaling, and its typing messages | `protocol(ChatSignaling)` | Typing needs a session of its own |
| A call's own session: joining the conversation for it, its signaling messages, joining again after its connection came back, letting it go | `protocol(CallSession)` | The protocol of a call the person joined (its join and leave carry the person's ticket) |
| The status heartbeat | `protocol(StatusHeartbeat)` | Presence |
| Leaving a call as the app quits | `protocol(LeaveCallOnQuit)` | Not left in a call nobody hears |
| The other accounts shown in a call while this client is in one, and each one's earlier status put back after where nothing changed it | `consequence(InCallForAll)` | The person's call, with the setting In a Call on Every Account on (SPEC.md, "More than one account") |
| An account the person added given the app's values of Talk's settings where its own differ, once it connects | `consequence(AppValuesForAddedAccount)` | Part of the person's adding it, said in a notice with Undo (SPEC.md, "More than one account") |
| A federated conversation's other copies read as far as the copy the person read (two of one's accounts in it) | `consequence(ReadPairedCopy)` | One conversation is read once (SPEC.md, "More than one account") |
| A federated conversation's other copies marked sensitive, or not, as the person marked one copy | `consequence(SensitivePairedCopy)` | One conversation is sensitive once (SPEC.md, "More than one account"; docs/store.md, 9) |
| A leave the server has not confirmed, told again | `protocol(LeaveAgain)` | The same leave, until Talk confirms it |
| Unarchive on New Messages given at connect | `protocol(UnarchiveDefault)` | Decided with the maintainer (the review's B2); told once, with the way to the setting |
| An AI agent's message, reaction, read marker, status and status message | `Agent(n)`, with its intent's number | Allowed by the person's switch, Allow Acting for You; each message (but to Note to self) and status message confirmed by the person in the app first, Do Not Disturb confirmed first or allowed the agent for good ("Vox Nubis for AI agents", Act) |

- **Tested** by the replay harness (`driver::replay`): `observing_never_writes` feeds the account's driver what it
  observes (lists, conversations fetched again and marked stale, notifications, Client Push's events, the open
  conversation's newest messages and changing system messages, a conversation archived or made read-only on another
  device, the list's feed taking its diffs, the window, the network, the heartbeat's timer) with no intent, in a fixed trace and seeded random ones,
  while the server's state moves as other devices would move it, against a server that notes every request and a
  client that notes every ticket: nothing writes but the protocol's (the heartbeat, the Unarchive default), which the
  test names, each with its ticket. It runs again in every stage, with every new kind of event.
- **Reviewed:** the adversarial review before each release checks the list above against the tickets made, and that
  the apps make `IntentTicket::person` only in a gesture's handler, never in `onChange`, `didSet`, `.task`, an
  observer or a GTK `notify` signal.

### The conversation's driver

The open conversation's running logic is the core's `conversation::ConversationDriver`, beside the account's driver
and shaped like it, so both apps' timelines run the same loops: the conversation's `ChatSession` driven by one task,
one command at a time (load, pin, previews, a message gone to, a thread opened, a page into a gap); a send, an edit,
a deletion and a reaction handed to the store's messages lane ("The outbox, and honest sending"), and Retry,
Discard and Take Back asked of it; the outbox and the changes not answered yet drawn as the store gives them
(`Timeline::show_outbox`, `show_changes`); waiting for new messages (shorter
while the window shows, given up when it shows again, `updates::ChatWait`); the person's own changes kept against a page that crossed them (`apply_new_keeping`);
previews asked before their message was loaded, asked again after the next change; the runs cached for the next
opening ("A cache, not a store"), and the cache shown first; and the chat's signaling session (internal or the HPB) for typing and for the
session's state, looking or not.

- **Inputs and events.** The platform calls `send(Command)`, `typed(has_text)` (the composer changed), `set_shown`
  (the window shows or not) and `close`; `left()` is done once the signaling session has left, for Quit to wait on.
  The driver tells `ConversationEvent`s from its runtime: a `Snapshot` of the timeline after each change (its entries
  owned, `rows::Item`, with the newest message the server gave, `read_to`), the typing line, a preview, that the
  store's read state changed (`ReadChanged`) or its conversation did (`Changed`: its fields, what may be done there,
  its pin), a message taken back into the composer, an upload's progress, a revealed message, an edit refused, what
  failed (in words, `failure`) and that a failure of the connection is over.
- **It writes into the store** (`conversation::ConversationStore`, given by the account's driver through
  `OpenConversations::attach` when the platform hands it the open conversations, `AccountDriver::watch_views`):
  each snapshot before any view hears it (the read state, the row's newest message, the pins, what marks the
  conversation stale, the echoes of messages in its outbox: `AccountDriver::timeline_held`), its sends and changes to
  messages (`ConversationStore::send`, `change`), and that the conversation is
  stale after a refusal for what the person may do there, a 404 from its chat, or the server answering again after a
  failure of the connection. The store fetches it on its clock and tells every view `Changed`; no platform passes
  any of it on, and no view applies a conversation of its own (docs/store.md, F6).
- **Rows in the core.** `rows::layout` makes a snapshot's items the list's rows, each with a key that names it across
  layouts and a fingerprint of what it shows: days apart, "New Messages" before the first unread message from someone
  else, one person's messages within five minutes grouped, three or more system messages folded, pictures sent alone
  a moment apart in one bubble, threads' summaries, gaps, pending messages, and the typing line at the foot. The
  platform gives the day a timestamp falls on and which messages it shows as a lone picture. `rows::changes` turns one
  layout into the next as removals, insertions and changes in place, a dropped row taking over the new row in its
  place (`timeline::replacements`), for a list that applies diffs.
- **Labels.** `labels` says a row for a screen reader (who and when, pinned, the reply, the text, its files, edited,
  reactions), a reaction with its count, and a system message in words, the same on both apps.
  Sentences are joined so a text's own closing mark is not doubled ("Can you check them? Edited").
- **Typing** is `typing::Typing`: one's own told once when the composer gets text, stopped when it is emptied or
  after 4 s without a key; others' shown until they stop or 15 s pass without a word; the driver wakes only for the
  next of those deadlines, not on a timer. It tells only where the server's typing privacy and the person's setting
  allow (`ConversationPlatform::sends_typing`).
- **The session's state** follows whether the person looks (`vox_core::attention`, fed by `set_shown` and
  `set_focused`) and the signaling session joining, and waits for either, or for the one minute a window without the
  focus has, rather than looking every second. The rule is Talk web's: inactive at once while the conversation does
  not show, and a minute after its window lost the focus. It matters beyond this device: Talk makes no notification of
  a message (a mention excepted) for an account with an active session in the conversation on any device, so a
  window left open behind others, counted as looking, silenced the person's phone too. The rule is the core's so both
  apps count looking the same way; each says what shows and what has the focus in its own terms (GTK's visible,
  suspended and active; AppKit's occlusion and the control active state).
- **More than one view** of the same conversation share the driver ("One conversation in two places").
- **What stays the platform's:** what is on screen (the view tells the store, `AccountDriver::saw`, which keeps what
  has been seen and sends `MarkRead`, "The store"), where the view scrolls, and the "New Messages" line's place; a file
  as the platform's reference (`session::FileReferences`) and what it does with a picture before sending
  (`ConversationPlatform::prepare_file`: Send Pictures Smaller on Linux) and after (`FileReferences::sent`).
- **Tested** by the rows', typing's and timeline's unit tests, and `conversation_contract` against the lab's
  Nextcloud (open, a message arriving, sending with its pending state and read marker, an edit, a reaction, another
  session's typing heard and named, closing with the signaling session left and the cache written).

### One conversation in two places

A call lives in a window of its own with the conversation's chat in a side panel (ROADMAP.md, M4, "Where a call
lives"), so the call's conversation can show in two places at once: the main window's timeline and the call window's
chat (Linux's panel, the Mac's Chat inspector). Both are views of **one** `ConversationDriver`, not two drivers: two
would each wait for new messages, keep a signaling session, and send the same outbox from disk, twice. The account's
`conversation::OpenConversations` hands out the drivers by token: opening a conversation open already in another view
joins its driver (`ConversationDriver::join`), and each view holds a handle of its own; closing a view stops what it
hears, and the conversation closes with its last view. The rules are the core's (`views`), so the Mac's inspector
follows them as Linux's panel does:

- **One timeline, one outbox, one wait, one signaling session:** a message sent from either view goes once and shows
  in both; a view joining hears the timeline and the typing line as they are at once.
- **Who hears what:** the timeline, typing, previews, an upload's progress, the store's read state or conversation
  changing (`ReadChanged`, `Changed`), a failure being over and the conversation gone go to every view; the answer to
  a view's own command (a problem, a toast's text, a message taken back, a message gone to, an edit refused, the page
  into a gap it scrolled to) to that view, or to the first view left when it closed, so a message taken back is never
  lost; what the app does once (signed out, a problem nobody asked about, as the outbox's retries) to the first view.
  The store hears the timeline before any view, and a refusal alone; the store's messages lane tells every view
  its outbox as it changes, and a failure of it to the views of its conversation.
- **Shown and typing:** the conversation shows while any view shows (the shorter wait), the person looks while any
  view shows with its window's focus (the session active, `vox_core::attention`), and one's own typing is told while
  any view's composer has text.
- **New messages said (the Mac):** each of the bridge's views gathers its own arrivals (`vox_core::arrivals`) from
  the timeline it hears and says them only while told to (`Conversation::set_saying`, while that view's window is
  key and the app active), so a message shown in both views is said once, by the view in front.
- **Read marks** are the store's (`store::read`): one marker and one `threads::Seen` per conversation, whichever
  view sees. Each view tells the account's driver what it has on screen (`saw`, `saw_thread`), the driver sends one
  `MarkRead`, and every view draws the change (`ReadChanged`), so a reply seen in the call's chat is seen in the main
  window. Mark Unread from Here holds the marker for every view until the person writes or comes back.
- **The draft and the reply being written** are the conversation's: a view tells the driver its composer's draft as
  it changes (`set_draft`, the same `drafts::Draft` the platform keeps), the other views' composers follow
  (`ConversationEvent::Draft`), and a view opening beside another takes the driver's (`draft`) before the platform's
  kept one. An edit stays in the view it was started in, as it is no draft (`composer::Context::draft`).
- **The "New Messages" line** is the conversation's as its first view placed it (`line`), so the panel opened during
  a call shows the same line as the main window; a view moving it (Mark Unread from Here, its Undo) moves it in the
  others (`move_line`, `ConversationEvent::Line`).
- **Notifications:** the account's driver has the conversation shown beside a call as an input of its own
  (`AccountDriver::set_beside`): no notification alerts about it while it shows, whether its window is in use or not,
  and showing it takes its notifications off the desktop, as opening one does. Its read state is the store's, as
  the open conversation's is (`set_beside` opens it there).

On the Mac the bridge's `Account` keeps the account's `OpenConversations`, so the main window's `Conversation` and
the Chat inspector's are two views of one driver. `Account.openConversationBesideCall` opens the inspector's at the
newest messages, keeping no reading place; `Account.setBeside` tells the account's driver what shows beside the call
and withdraws the notifications it returns; `TimelineEvent.draft` carries the other view's composer (not into an edit
being written), and a moved line lays the rows out again. The inspector's content is made only while it shows, and
made again each time it stops showing, as a timeline opened twice on one model would keep its old rows.

Tested by `views`' unit tests (who hears what, a view joining, the draft, the line, shown and typing) and
`conversation_contract`'s two views against the lab's Nextcloud (one send in both, the draft and the line followed, one
view closing while the other goes on, the last closing the conversation).

### What may be done, and failures in words

Two small, pure parts of the core decide what the person is offered and what they are told when something fails, so
both apps offer and say the same (SPEC.md, "What may be done" and "Errors in words"; DESIGN.md, "What cannot be done"
and "Errors").

- **`allowed`:** `Here::of(conversation, capabilities)` is the answer for a conversation (writing, reacting, the call,
  moderating, pinning, files, polls, the lobby, and why there is no composer, `Silence`), as an `Offer`: `Yes`,
  `NotNow(why)` (shown disabled) or `No` (hidden). `Here::message(message, own, now)` is the answer for one message
  (`MessageActions`). The rules are what the lab's Talk answered, written down in the module's docs; the existing
  `participants::actions` keeps the rules for acting on a participant. Linux keeps the conversation's `Here` in its
  view, takes it again with each update of the conversation, and draws the rows again when it changed. The Mac has it
  on each conversation's row (the bridge's `ConversationRow.here`, made from `Here::of` with the session's
  capabilities, or none known before there is a session), so the open conversation's composer, call buttons, menus and
  rows follow each list update; the bridge answers `Conversation::actions(id)` when a Mac menu or the hover bar asks,
  with Mark Unread from Here added (`timeline::offers_unread_from_here` where the server keeps a read marker, as
  Linux's menu decides it). A system message that changes the conversation's settings or its call
  (`conversations::changes_conversation`: read-only, the lobby, a moderator's role, a call started) fetches the
  conversation at once on both, Linux's view and the bridge's timeline, rather than wait for the list's refresh.
- **`failure`:** `say(action, error)` makes an `Action` (what the person tried) and a `talk_api::Error` into the
  person's sentence; `why` gives the reason alone, for a line that names what failed ("Not sent: …"); `briefly` gives
  the reason as sentences of their own, for the bridge's errors and a status page. Each logs the technical reason
  (`eprintln!`) with addresses cut to their hosts (`redact`). `Kind::of(error)` is what the drivers act on: a refusal
  (403, 412) fetches the conversation again (`ConversationEvent::Changed`), a failure of the connection is told once
  and taken back when the server answers (`ConversationEvent::ProblemOver`; while one is told, the driver asks for the
  conversation every ten seconds when it has nothing to send, so the answer comes without waiting for the messages'
  wait to give up, and Linux then asks the account's driver to retry, so its banner goes too), a refused credential
  signs out. The lobby holding the history back is told once too, and the history is asked for again every ten
  seconds until the lobby opens; Linux shows no toast for it, as the composer's line already says it.
  `edit_refusal` and the drivers' `error.to_string()` are gone into it; `calls::LeaveFailure` keeps its own notices.
- **Where it is used:** the conversation's driver for every command and the outbox's reasons (`session`), the
  account's sign-in (`SignInError::words`), each Linux toast, status page and dialog line that showed an error's text,
  and the bridge's `BridgeError` (a status is `Failed` with the core's words and its `FailureKind`; `Unreachable`
  keeps the system's words for the log only). Swift names what was tried (the bridge's `Attempt`) and hands the error
  back: `failure_words` and `failure_words_on` make the same sentence Linux's toast says (`failure::said`, `said_on`),
  from the kind alone, as the error crossed without the server's answer; a failure Swift found itself (a file that
  cannot be written) is a kind of its own (`FailureKind.of`); `failure_because` puts a reason the core gave in words
  after what failed (`failure::because`); `error_words` words an error alone (signing in), the sign-in's failures in
  `SignInError::words`. So the Mac words no failure the core has a sentence for; what is left of its own has none
  there (an edit's text kept on the clipboard, signing out without the server, the Keychain's). Talk's own words in a
  refusal (a password policy's) do not cross: the Mac says "the server did not accept it" there, until a Mac view
  needs them.

### Chat

Two layers, as everywhere in the core: `talk-api` speaks the protocol and types what Nextcloud sends; `vox-core`
turns it into what the apps show, as state machines with no network in them, so every rule is a unit test.

| Module | Holds |
|---|---|
| `talk_api::capabilities` | Talk's features by name and the settings the chat needs (`chat.max-length`, read privacy, `attachments`), and whether the server resolves links (`core => reference-api`) |
| `talk_api::conversations` | The list (v4 `room`), with `X-Nextcloud-Talk-Hash` and `X-Nextcloud-Talk-Modified-Before`; one conversation, note to self, making one, open conversations to join, favourites, avatars, a conversation's own capabilities, a file's conversation; types, roles, notification levels, who may join, permission bits |
| `talk_api::settings` | A conversation's settings (name, description, guests and password, read-only, who may join, lobby, default permissions, message expiration, `@all`, picture), the account's own in it (notification levels, archive, important, sensitive, tags) and its Talk settings (read and typing privacy, attachment folder) |
| `talk_api::participants` | The participants with statuses, finding whom to add (Nextcloud's autocomplete), adding users, groups, teams, email guests and federated users, removing, leaving, promoting and demoting, per-attendee permissions, invitations sent again, bans |
| `talk_api::breakout` | Breakout rooms (v1, `breakout-rooms-v1`): configuring with a mode and an attendee map, removing, starting, stopping, broadcasting, applying assignments, asking for help and withdrawing it, switching rooms freely, listing the rooms and everyone in them; the modes and statuses on the conversation |
| `talk_api::chat` | History, waiting, sending (into a thread too), editing, deleting, read and unread, the context around a message, mention suggestions, shared items, pins, clearing the history, sharing a location; the message model with its thread and pin |
| `talk_api::threads`, `polls`, `reminders`, `scheduled` | Threads (recent, followed, one, its history, renaming, notifications); polls and drafts; reminders and the upcoming ones; messages scheduled for later |
| `talk_api::reactions` | Adding, taking back and listing reactions |
| `talk_api::rich` | A message's `{placeholders}` and parameters made into segments: text, mentions, files, other objects |
| `talk_api::files` | Attaching (upload, then share into the conversation), from memory or a stream, chunked above 10 MiB; voice messages; uploading and downloading streamed with progress; previews, avatars, the account's user id |
| `talk_api::references` | Link previews, resolved by the server |
| `talk_api::search` | Messages found through Nextcloud's unified search (`talk-message`) |
| `talk_api::notifications`, `user_status` | Nextcloud's notifications (with their ETag), dismissing one or all; one's own status and message, the predefined ones, others' statuses, the heartbeat |
| `talk_api::push` | Client Push (`notify_push`): its endpoints from the capabilities, the WebSocket and its handshake, its events, and a listener that connects again with a backoff |
| `vox_core::conversations` | The list kept by token, its order, full and incremental refreshes, what a refresh removed, unread totals |
| `vox_core::timeline` | One conversation's messages, and the outbox and changes not answered yet as the store gives them, merged: the rules below; the runs it holds and the gaps between, threads folded under their first message, its pinned messages and a thread's messages among those loaded |
| `vox_core::session` | A timeline driven against the server: loading, waiting, pins, clearing, previews; the outbox's files as the platform's references |
| `vox_core::sending` | What the messages lane sends and what each answer means: a text, a file's upload and post (a voice message too), the echoes looked for, reactions' counts |
| `vox_core::voice_recording` | Recording a voice message: the file's type and name, the limits, the recorder's states and its words ("Voice messages"); the format is each platform's |
| `vox_core::conversation`, `rows`, `typing`, `labels` | The open conversation while it shows ("The conversation's driver"), its timeline as a list's keyed rows and the changes between two layouts, who is typing, and what a screen reader says for a message or a system line |
| `vox_core::participants` | The participants in the apps' order, and what the account may do to each |
| `vox_core::shared_items` | A conversation's shared items in sections by kind, in the apps' order, each item read off its message (a file, a link, a poll, a named object) |
| `vox_core::people` | The people picker's state (searches numbered, answers cut down, what is chosen), what a choice makes, and starting it: a one-to-one, a group with everyone added, an open conversation joined |
| `vox_core::breakout` | A parent's rooms and who is where (fetched with `fetch`), the moderator's draft and what applying it takes (`apply` runs it), the modes offered, what the account's place offers (the banner's words and buttons), and the calls that move when the rooms open and close |
| `vox_core::pins`, `threads`, `polls` | The pinned list and the banner; a conversation's threads kept current, their reply counts in words, and what starting one or replying in one sends; a poll's results, its byline and result lines, who voted, whether a choice is valid, and what a new poll needs |
| `vox_core::reactions` | Who reacted, in the words a reaction chip's tooltip uses, and Talk's list kept per message until its reactions change |
| `vox_core::forward` | What forwarding a message posts (its files shared again, its text quoted under its author) and the conversations it can go to |
| `vox_core::notifications` | Which notifications alert, which are withdrawn, and which to dismiss when a conversation is read |
| `vox_core::updates` | When to fetch the conversation list and the notifications: on Client Push's events, on timers, slower while the network is down |
| `vox_core::user_status` | Statuses as shown: cleared messages dropped, predefined messages filled in, when a predefined message clears |
| `vox_core::drafts`, `vox_core::links` | Drafts per conversation behind a store trait; finding links and caching their previews |
| `vox_core::composer` | The composer's rules both apps follow: its text as parts (text and mentions), the word a mention list looks up, the reply or edit it is in and the line that names it, what a draft keeps and gives back, what Return sends and in which order (the shelf's files, then the text; the reply with the first), what Escape ends, which of one's messages it can edit (not a file's; Up takes the last of them), and the Markdown marks of the emphasis keys (`Emphasis`) |
| `vox_core::send_later` | Send Later's times (in an hour; 9:00 for tomorrow and for where a custom time starts) and which chosen time may be scheduled (one still to come), with the words that refuse one already gone; the confirmation's words (today, tomorrow, or the date); how often an open list of scheduled messages is read again, and whether a reading changed what it shows; the calendar and the clock are each app's |
| `vox_core::account` | The sign-in flow and the key store trait |

**Starting a conversation with people** (`vox_core::people`) makes it, then adds each person, group, team or address
with the participant API, as two documented steps. Talk's newer way, everyone at once in the request that makes the
conversation (`conversation-creation-all`), is not in its API documentation; one by one also lets the rest be added
when one fails, and says who. Finding them is Nextcloud's autocomplete, as Talk's web client asks it
(`itemType=call`, the conversation's token or `new`), since Talk's own `mentions` endpoint searches only a
conversation's participants. An open conversation is joined by joining its session once (Talk then keeps the account
as a participant) and leaving it, so the conversation's view joins its own as for any other.

**The current Nextcloud major, and the latest release of the one before** (the maintainer's choice, 2026-12; SPEC.md,
"Servers"): every release of the newest major and the newest release of the previous major, each with the Talk that
comes with it. The code is written for the newest release (the lab's `ind-vox-nc-1`) and checked against the previous
major's (`ind-vox-nc-old-1`, `docs/talk-compat.md`, "Server versions"). Where the older Talk lacks a feature, its
capabilities leave it out and the app does not offer it. Where it answers differently, the fix is the smallest that
reads both, with the older answer in a unit test. Nothing older gets fallbacks. The rule moves with Nextcloud's
releases: when 36 comes out, every 36.x and the newest 35.x.

**Capabilities first.** A server's capabilities decide which features the app offers, never the version number.
Talk's change while it runs; the conversation list's `X-Nextcloud-Talk-Hash` changes with them, and
`vox_core::conversations` says when to fetch them again.

**Waiting, not polling on a timer.** New messages come by a request the server holds open until something arrives
(`lookIntoFuture=1`, up to 60 s), as Talk's own clients do. The request's own deadline is the wait plus a margin, so a
dropped connection is noticed rather than waited on (PRINCIPLES.md, 3). Each wait lasts 10 s while the window shows
and 30 s while it is minimised or hidden (`vox_core::updates::ChatWait`); when the window shows again, the wait in
flight is given up for one that answers at once. Talk ends a wait at once for a new message, an edit, a deletion or
a reaction taken back, but not when the others read further: the new common read comes only with the wait's end
(*verified*, Talk 25). Talk's web client waits 30 s and learns of reads from its conversation list, which it fetches
whole every 30 s; this app fetches only what changed, which leaves reads out. So the read marks on one's own
messages follow within one wait. The cost is a request every 10 s while a conversation is open and the window shows
(an empty answer when nothing changed), and none more while the window is hidden. A reaction
added ends no wait either, and an answer does not bring it until Talk forgets, after about 30 s, that the
conversation had nothing newer (*verified*, Talk 25): it reaches every client then, however long they wait. History and waiting never move the read
marker (`setReadMarker=0`) nor mark notifications read: the app moves it as far as the person has seen the
messages on screen (SPEC.md, "The read marker"), so an open but unseen window, or a timeline scrolled up while
messages arrive, does not swallow them (PRINCIPLES.md, 2). Talk puts the marker on the newest shown message at or before the
one given: hidden system messages do not count (*verified*, Talk 25).

**Mark Unread from Here holds the marker until the person leaves.** Talk takes a marker behind where it was and
counts the messages after it (*verified*, Talk 25), so Mark Unread from Here is one `POST /chat/{token}/read`. The
hard part is the timeline, which reads what is on screen: right after the request, the chosen message is still on
screen and would be read again at once. So the store's hold (`ReadMarker::hold` in `store::read`, one for every view
of the conversation) keeps the marker where the person put it until they leave the conversation and come back, or
write in it, as Slack does; Signal and Telegram mark only a whole
conversation unread, and Slack is where people learnt marking from a message. Alternatives that lost: releasing it
when new messages arrive and are seen, or on a jump to the newest, would read the conversation again while the person
is still in it, which is what they asked not to happen; holding it until the next time the app starts would leave a
conversation the person came back to and read counted unread. Writing releases it because writing reads a
conversation anyway ("Sending a message reads the whole conversation"). It is offered on others' messages only: the
timeline never counts one's own messages unread, so a line on one would sit at the next message from someone else,
and the menu would say something the timeline does not show. The row's count is then the server's answer rather
than the timeline's, as only the server knows what lies beyond the loaded messages; it counts one's own messages
after the marker too.

**Changes arrive as messages.** An edit, a deletion or a reaction is a system message (`message_edited`,
`message_deleted`, `reaction`, `reaction_revoked`) whose `parent` is the changed message as it is now; the timeline
replaces the message with it and does not show the system message. `history_cleared` drops everything before it and
is shown. History pages need none of this: they carry messages as they are.

**Runs of messages, with gaps between.** A timeline knows which stretches of ids it holds completely
(`Timeline::spans`: from the first message or an id, to an id or the newest), so it can hold the newest messages
and, apart from them, the run around an older one, with a gap (`Entry::Gap`) between. Going to a message that is
not held asks for the context around it (`GET /chat/{token}/{id}/context`, `chat-get-context`, at most 100 a side):
Talk gives up to `limit` messages before it counting the message itself, then up to `limit` after, oldest first, and
fewer on a side means that side reached the first or the newest message (*verified*, Talk 25). A gap fills from
either edge: from below with a history page before its upper end, from above with the messages after its lower end
(`lookIntoFuture=1` with `timeout=0`, which answers at once, 304 when there is none; *verified*); a page that reaches
the next run closes the gap. The newest page (`Timeline::apply_latest`) is the newest run, whatever is held already,
with a gap below it where it does not reach the run held before; an older page goes above the oldest run. New
messages and a cleared history (arriving, or in any page) extend or cut the newest run, so the rules above hold
across runs. Alternatives that lost: dropping the newest messages on a jump (Signal's way) would make the jump
back a reload and lose the newest run's place; loading everything between would be hundreds of requests for one
click on an old quote.

**Where a conversation was left** (`vox_core::reading_place`; DESIGN.md, "The timeline"). A conversation's view
keeps, as it closes, the message at its top and where that message was (nothing where it was at the newest), by
token, in memory and in the account's cache database beside the conversation's cached runs
(`ReadingPlaces::keep_in`), so it outlives the app; opening takes it, and leaving keeps it again. Opened again, the
view goes back to it, through the same context request as going
to a message when the server's newest run does not reach it, and places it at the same height rather than centring
and highlighting it. Found only among the cached messages the view opens with, the place waits for the server's run,
which replaces them; the person scrolling first keeps their own place. Unread messages win over it (the "New Messages" line), known from the
list's count as the view opens and again from the server's first run of messages (`reading_place::settle`), as a
message that came after the conversation was left is in the list only after its next refresh, up to 30 s later; a
message gone to wins over both. The view keeps bringing the place's row into view until it is laid out, as a view
just opened has no size yet and the list loses a scroll asked of it then; only the newest placing runs, so the
cached run's and the server's do not pull against each other. The
order is the core's, so the Mac's timeline takes the same, its places kept with the account's cache too
(`vox_bridge::reading`). The cache keeps the run around the place before the others ("A cache, not a store"), so after a new
start the place shows at once, offline too, and the server's answers replace its messages. Signing out forgets the
places: the cache folder goes with the account, and nothing is written there for an account that is not kept.
Alternatives that lost: keeping places in memory only, which lost every place at each start; the place inside the
timeline's cache file, which would have two writers (the view as it closes, on the platform's thread, and the
driver's task) for one file; keeping the closed view's whole timeline in memory would hold every conversation visited
for the session, its pictures too, for one place in each.

**The outbox, and honest sending** (PRINCIPLES.md, 1 and 2). Every outgoing message gets a random reference id
(64 hex characters, `vox_core::new_reference_id`), which comes back on its message. Messages go in the order they were
written, one at a time. A send that fails at the server (too long, read-only, no permission) is marked failed with the
reason and kept for the person to edit, retry or discard. A send refused at the connection, before anything reached
the server (`talk_api::Error::nothing_sent`: reqwest's connect errors, which are the name, the TCP connection and the
TLS handshake), goes back in the queue as it was, "Waiting to send", and goes by itself once the connection is back.
A send whose outcome is unknown (the connection dropped after the request left) is **unconfirmed**: nothing overtakes
it, and before it is sent again the newest 100 messages are checked for its reference id. If it is there, it was
delivered; only if it is not does a text go back in the queue. A **file** is told by the step it failed at
(`talk_api::files::AttachFailure`): refused at the connection, it waits its turn as a text does; lost while it went
up (no message posted), it goes again by itself, three times at most; lost while its message was posted, it is
unconfirmed and never uploaded again by itself: it waits for its echo, as uploading twice is worse than waiting. The outbox is kept in the account's database before each send ("The store"), so it outlives a restart; a message that was sending when the
app stopped comes back unconfirmed.

**The outbox is the store's messages lane** (docs/store.md, 3.6, "As built"; `driver::messages`, `sending`). Every
message written here is an `Action::Send` intent in its conversation's messages lane: the person's from a composer
(text, a reply, a file, a voice message), a reply typed in a notification (`Gesture::NotificationAction`), and an AI
agent's once the person confirmed it (`Origin::Agent`), whose answer names the message's id. The account's driver
runs every conversation's lane, open or not, so a message goes whether its conversation shows, after a restart too;
the open timeline draws the lane (`OpenConversations::from_store`), the server's answer replacing the pending row in
one step. One queue: there is no outbox of the conversation's own. Edits, deletions and reactions are intents in the
same lane (`EditMessage`, `DeleteMessage`, `React`), shown at once over the server's message (`MessageChange`,
`rows::items_of`), sent in order with the messages, a file's upload going beside them; two reactions of the same
emoji before either left cancel out, and a newer edit of the same message carries the older. **Offline** a send waits
for the server and never expires (PRINCIPLES.md, 1); an edit, a deletion or a reaction waits up to
`intents::OFFLINE_LIMIT` in memory (D5) and is then dropped with its words. The lane is tried again every
`TRY_AGAIN_EVERY` (10 s) while a message in it waits so or is unconfirmed, and with every list answered. **A failure
is said once:** to the open views of its conversation (`ConversationEvent::Problem`, `EditFailed`), otherwise in the
intents' feed (`AccountDriver::take_outcomes`, after `AccountEvent::Intents`), which Linux shows as a toast and the
Mac at the sidebar's top; Retry, Discard or Take Back on the failed message takes its words back out of the view's
problem bar (`ConversationEvent::ProblemOver`). Before the account connects (a start offline), a conversation with a
message kept from the last run has its row's waiting look (`AccountDriver::waiting_for_server`). The outbox's files are read with the platform's references the app gives as it starts
(`AccountDriver::read_files_with`: Linux's paths, `platform::SentCopies`; the Mac's `Account::keep_files`).

**Attachments** are Talk's two-step: upload over WebDAV into the account's files, then share into the conversation,
which posts the message. Two paths, by capability:
- **Classic** (`/Talk` folder): uploaded with `If-None-Match: *`, so an existing file is never overwritten; a taken
  name becomes `name (1).ext`, as Nextcloud names copies. Then a room share (type 10) with `talkMetaData` (caption,
  reply, silent) and the reference id.
- **Conversation subfolders** (`config => attachments => conversation-subfolders`): Talk's attachment endpoints. The
  file goes into the conversation's Draft folder under a temporary name (the reference id), and the attachment call
  moves it into the shared folder, settles its name and posts the message, so nobody sees a half-uploaded file.
  Talk 25 has it; its sharing API still takes the classic path too, and both are contract-tested (*verified*).

WebDAV paths use the account's **user id**, which may differ from its login name, so the account keeps both. Bytes
come from the app (the core never reads files itself), in memory or as a stream (`tokio::io::AsyncRead`).

**Large files go in chunks, through streams.** A file larger than 10 MiB goes up with Nextcloud's chunked upload v2:
chunks into an upload folder (`remote.php/dav/uploads/<user>/<id>`, `MKCOL` and each `PUT` with the destination in
`Destination` and the size in `OC-Total-Length`), then one `MOVE` of its `.file`. Only one chunk is in memory at a
time, and progress is reported per chunk. 10 MiB is above the 5 MiB every chunk but the last must be, and under the
100 MiB a server allows by default (`files => chunked_upload => max_size`); `Client::upload_file` takes another
size, fitted to a server's limit by `UploadOptions::within`. A taken name on the classic path costs another `MOVE` with `Overwrite: F`, not another
upload: the chunks wait in the upload folder until a `MOVE` succeeds (*verified*: a refused `MOVE` answers 412 and
leaves them; a second `MOVE` to another name succeeds). An upload that fails midway deletes its folder rather than
leave it to the server's clean-up job. Downloads stream into the app's writer a chunk at a time; a download fails
after 60 s without bytes, never for its total length, so a large file on a slow line is not cut off.

**Voice messages** are attachments with `messageType` `voice-message` in `talkMetaData`. Talk takes the type only for
`audio/mpeg` and `audio/wav` files, which Nextcloud decides by the name (`.mp3`, `.wav`); anything else is posted as an
ordinary file without a word (*verified*, on both attachment paths), so the apps name their recordings `.mp3`
(`vox_core::voice_recording::FileType`). What is inside is each platform's own:

- **Talk's own clients:** its Android app records AAC in an MPEG-4 container and names the file `.mp3`
  (talk-android's `MediaRecorderManager.kt`: `OutputFormat.MPEG_4`, `AudioEncoder.AAC`, the suffix ".mp3"), and so
  does its iOS app (`BaseChatViewController.swift`: `kAudioFormatMPEG4AAC` at 44.1 kHz, the name ending ".mp3"). So
  every Talk client plays AAC in a file named `.mp3`. Its web client and Talk Desktop record WAV (through
  `extendable-media-recorder-wav-encoder`).
- **The Mac records as Talk's iOS app does: AAC-LC, mono, 44.1 kHz, 64 kbit/s, in MPEG-4, posted as `.mp3`**, with
  `AVAudioRecorder` and macOS's own encoder. macOS has no MP3 encoder, and none is bundled (LAME is LGPL; Vox Nubis
  is MIT). The file in the app's container keeps `.m4a`, by which `AVAudioRecorder` chooses its container and
  AVFoundation reads it back; only the name it is posted under is `.mp3`. 44.1 kHz is the iOS app's rate.
  AVFoundation goes by the extension and refuses AAC named `.mp3` as an MP3 (`AVAudioFile` fails on it), so the Mac
  reads and plays a voice message holding MPEG-4 (its `ftyp` box) through a link named `.m4a` beside it in the
  cache (`VoiceMessagePlayer.readable`), for its own and for Talk's mobile apps' alike. `AVAudioRecorder` reserves
  about 54 KB at the file's start (a `free` box), so a Mac recording is that much larger than its sound.
- **Linux records MP3: mono, 44.1 kHz, 64 kbit/s constant** (`vox_linux::recording`), with GStreamer's
  `lamemp3enc` and a Xing header from `xingmux` (both in the good plugins, on every distribution checked, below).
  GStreamer reads a bare MP3's length only while it plays, so without the header Linux's own players would show no
  length; with it they know it at once and seek by its table. Constant rather than variable: the size is known
  ahead, and a player that ignores the header still reckons the length right from the bitrate; a voice at 64 kbit/s
  gains little from a variable rate. AAC is not an option there: its encoders (`fdkaacenc`, `avenc_aac`) are not on
  every distribution's default install.
- **Where GStreamer lacks `lamemp3enc` or `xingmux`,** Linux records WAV (16-bit PCM, mono, 24 kHz, `wavenc`) and
  names it `.wav`, and logs why once (`recording::file_type` asks GStreamer at the first recording). The person is not
  told: a WAV is a voice message in every Talk client, and only the upload is larger.
- **The size:** both are about 480 KB a minute (15 seconds: Linux's 121 KB, the Mac's 177 KB with its reserved
  box), and the longest recording, ten minutes, about 4.8 MB, one upload below the outbox's 10 MiB chunks.
  Linux's WAV is 2.9 MB a minute (15 seconds: 737 KB), 29 MB at ten minutes, which goes up in chunks.
- **Not chosen:** WAV on both, six times the size; Opus, or an `.m4a` name, which Talk posts as plain files; LAME
  bundled into the Mac app.

The recorder's rules are the core's, the same on both apps:
held, the button records until let go; a press shorter than 400 ms is a click, and recording goes on until Stop;
then review (played back from the file), Send or Delete. A recording under a second is deleted with words on how to
record, and one reaching ten minutes stops into review. The states (idle, recording held or hands-free, finishing
while the file closes, review, sending, failed) and each event's step are `Recorder`'s, tested there; the apps do the
step and show the state. **Not during a call:** the call has the microphone, so the core refuses to start while this
client is in a call or joining one, and a call joined meanwhile stops the recording into review, keeping what was
said. The file is named by the local time, "Voice message 2026-12-26 14-05-09.mp3" (translated, without a slash or a
colon), and written into the app's outgoing folder, a folder of its own each, where the outbox finds it
(`Command::SendVoiceMessage`, queued as it is, never made smaller) and from where it is deleted once posted, as a
pasted picture is; one deleted or never sent goes at once. Linux records with GStreamer from the microphone chosen
for calls (the sound server, `autoaudiosrc` for the default; `vox_linux::recording`), with `level` for the meter, and
closes the file by ending its stream on a thread of its own, as `xingmux` (or `wavenc`) writes its header at the end;
the Mac records with `AVAudioRecorder` from the system's input, which has no choice of device, after asking for the
microphone the first time (the same permission and Info.plist text as calls). Nothing new is asked in a Flatpak: the sound server's
socket, as for calls. Nothing ticks while nothing records or plays: the time and the meter are drawn ten times a
second while recording, and the review's progress while it plays.
Linux plays them with GStreamer's `playbin` (`vox_linux::playback`), from the file fetched into the cache: the same
framework as the call's devices, so no player of its own. MP3 and WAV take GStreamer's good plugins
(`mpg123audiodec`, `wavparse`); AAC in MPEG-4 named `.mp3` (the Mac's, and Talk's mobile apps') takes `qtdemux`, also
good, and an AAC decoder (`avdec_aac` from libav, or `fdkaacdec` or `faad` from the bad plugins), which `playbin`
finds by the content, whatever the name. A recording it cannot play says so in a toast ("Cannot play the voice
message."). What each desktop has, as installed (the packages a GNOME desktop pulls in):

| | `lamemp3enc`, `xingmux`, `qtdemux` | An AAC decoder |
|---|---|---|
| Fedora 44 Workstation | yes (`gstreamer1-plugins-good`) | yes: `avdec_aac` (`gstreamer1-plugin-libav`), `fdkaacdec` and `faad` (`gstreamer1-plugins-bad-free`) |
| Ubuntu 26.04 (`ubuntu-desktop-minimal`, `ubuntu-desktop`) | yes (`gstreamer1.0-plugins-good`) | none: `gstreamer1.0-libav` (`avdec_aac`) or `gstreamer1.0-plugins-bad` (`faad`), both in universe, which README.md says to install |
| Arch (the `gnome` group) | yes (`gst-plugins-good`) | yes: `fdkaacdec` and `faad` (`gst-plugins-bad`) |
| The Flatpak (GNOME 51's runtime) | yes | yes: `avdec_aac` |

The length is read from the file (`playbin` paused, its duration asked), since Talk gives none; a bare MP3 tells
GStreamer none until it plays, which is why Linux's own carry a Xing header. In a Flatpak nothing new is asked: the
sound goes out as the call's does.
The message sound and the ring play the same way (`vox_linux::playback::Sound`). Every pipeline's state changes and
seeks run on a thread of its own, which the app only sends commands to: a sink waiting on a sound server that does not
answer blocks them, and the window must never wait on that. Not chosen: GTK's media files for the sounds, as the last
reference to one, dropped on the main thread, joins its player's thread there.
Nobody waits for a pipeline being stopped where it is dropped (a player closed, a sound, a camera that failed, an
encoder that would not end), but the program does as it ends (`vox_linux::teardown`): each stop is counted until its
pipeline is at `Null` and its last reference gone, and `main` waits up to 2 seconds for them after the main loop. A
stop still running when `exit` ran the libraries' destructors under it (a VA driver unloaded as its last decoder went)
aborted the process ("double free or corruption", seen in the tests). One still stopping after the wait (a camera that
went away) is left behind by `_exit`, which runs no destructors. The tests that stop pipelines wait for them at their
end in the same way.

**Link previews are resolved by the server** (Nextcloud's reference API), never fetched by the app: the person's
address is not handed to every site a message links to, Nextcloud's own links (a file, a Deck card, a conversation)
resolve with what the account may see, and the result matches what Talk's web app shows. The first link of a
person's message gets a card; each link is asked for once per session, and a link the server cannot resolve is
remembered as such. A preview's picture is usually on the server and fetched with the account's credentials
(`Client::fetch_own`), which refuses any URL on another host, so the app password never leaves the server.

**Rich text, segmented in the core.** Talk's messages are rich object strings: text with `{placeholders}` and a
parameter for each (a mention, a file, a poll, the actor of a system message). The core makes them into segments, so
every app lays out mentions and files natively without parsing text of its own, and an unknown kind still shows its
name. Markdown (`markdown: true`) is left to each platform's renderer.

**Pins and threads are messages too.** `message_pinned`, `message_unpinned`, `thread_created` and `thread_renamed`
carry their message as it is now in `parent`, like an edit, but are shown as well as applied: they are notices a
person reads. A message's pin is in its `metaData` (who, when, until when); the conversation names the newest pin
(`lastPinnedId`) and the one the account hid (`hiddenPinnedId`), and the pinned messages are a shared-items kind of
their own (`pinned`). A pin with an end stops showing at that time in `vox_core::pins`, whether or not the server has
noticed. The GNOME view fetches the pinned list once a conversation opens (and again when `lastPinnedId` names one
it does not hold) and then follows the notices as they arrive, its own pin or unpin showing as soon as the server
answers. Every message has a `threadId`, its own id when it is in no thread, so `isThread` decides; a message in a
thread has the thread's first message as `parent` in history even when it was not sent as a reply (*verified*), so
the apps tell a quote from a thread by `isThread`. Thread messages stay in the conversation's history; a thread's
own history is the same endpoint with `threadId`. The timeline folds a thread's replies under its first message
where it holds that (`Entry::Thread`, a summary with the count, the last reply and, while open, the newest
`INLINE_REPLIES` held); a reply whose first message it does not hold is an entry of its own, as nothing above it
would show it. A thread opened whose newest replies are not all held fetches them with the thread's history,
which adds messages to the timeline without changing its runs, as a thread's page says nothing about the messages
between. A thread's notification level is set on its first message: another
of its messages is refused (404), though Talk's API description says otherwise (*verified*, Talk 25). Talk 25's
notifier skips a thread set to Off or Mentions Only in its first round (members whose conversation level is All
Messages) but not in its second (members at Default where the server's group default is all messages), so a thread's
level only quiets those who set their conversation's level themselves (*verified*, Talk 25.0.10 in the lab).

**What is new in a thread is the app's, not the server's.** Talk has one read marker per conversation and none per
thread, so a reply folded into a summary off screen would read as soon as anything newer at the foot was seen. The
store keeps one `vox_core::threads::Seen` per conversation beside its marker (`store::read`): where each thread was
seen up to (its summary's row on screen in any view, its replies open under it, or the thread view open in the window
in front), from the marker the conversation opened at. `rows::Layout` takes it and fills `ThreadItem.unread`; the
store's `Reading` gives the summaries, the pill (`attention_line`), the threads' list and the Threads count the same
numbers, from the facts of the open timeline (`store::read::Held`). At the foot the marker moves only as far as
`Held::newest_at_foot` allows, the newest message shown on its own or folded but seen, so it never passes a reply not
seen; the thread view does not move it at all (`saw_thread`), as the marker says what the timeline has shown. A
reply the marker passed unseen stays new after the conversation closes and after a restart (`thread_seen` keeps it,
docs/store.md, stage 3): the row counts it beside the server's count, and it goes once seen, or once the marker rose
on another device (a read there reads its threads too).

**Polls are fetched, not followed.** Creating a poll posts a `talk-poll` object; a vote posts `poll_voted` with no
parent and closing posts `poll_closed`, so a timeline cannot apply them and the app fetches the poll again to show
it. What a poll shows depends on who asks: votes appear in a public poll once the account has voted, in a hidden one
once it is closed, and until then `votes` is `[]` (*verified*). `vox_core::polls` shows results only when they are
there, as shares of the voters (a poll that takes several choices adds up to more than the whole), and checks a
choice before sending it as the server would.

**Search is Nextcloud's unified search,** as Talk has no endpoint of its own: the `talk-message` provider, filtered by
conversation (`conversation`) and author (`person`), with an opaque cursor for paging. Each hit names its
conversation and message in `attributes` (strings, numbers included), so the app opens the message with its
context.

**Client Push says when to fetch; timers cover the rest.** Where the server has Nextcloud's Client Push app
(`notify_push`, named in the capabilities), the app keeps its WebSocket open and fetches the notifications when a
`notify_notification` event comes, and the conversation list on `notify_activity`; without it the notifications are
polled every 30 seconds. A notification event names nothing, so it fetches the notifications alone: their diff names
the conversations that changed, and the store fetches those alone ("The store", targeted refresh), rather than the
whole list at each event (in the lab's fixed scenario, 34 requests and 140 KB in four minutes became 31 and 118 KB,
docs/store.md, stage 5). This is what Talk's desktop app does with its notifications (15 minutes
between polls with Client Push, 30 seconds without, ten times slower offline). The conversation list keeps its own
30-second timer even with Client Push, as Talk's clients do: a group message without a mention creates no
notification and no activity, so no event would bring its unread count. `vox_core::updates` holds these rules as a
pure `Schedule` (two timers, one per list, and the source), driven by `Updates` with the listener, the clock and the
platform's word on the network; a test pauses tokio's clock to check the timers. Push is best effort (the push server
debounces, and may drop or send an event for nothing), so connecting and losing the connection both fetch at once.
- **Authentication:** the push server takes a user name and a password as two text frames. The app sends an empty
  name and a token from `pre_auth` (single use, 15 seconds), fetched from the server with the app password, so the app
  password never reaches the push server, which may be another host. Without a `pre_auth` endpoint on the server's
  own address the login name and app password go to a push server on the server's own host only, and a push server
  elsewhere is not used (the app polls). A refused credential (a `401` for the token, or the push server's `err:`
  where the credentials went to it) stops the listener: retrying would feed Nextcloud's brute-force throttle, and the
  app's next fetch signs it out if the app password is gone.
- **Reconnecting:** after a second, doubling to five minutes, made a quarter random either way so clients that lost
  the push server together do not return together; a connection that lasted a minute starts the backoff over, and
  the network coming back skips the wait. The push server pings after 30 silent seconds, so 90 without anything
  means the connection is dead.
- **A WebSocket on a loopback address** (`ws://127.0.0.1:...`, `localhost`) named by a server that is not on one is
  not tried (`PushEndpoints::refusal`): it is where the push server is as the server sees it (Client Push set up for
  clients on its own machine), and from anywhere else it is the client's own machine, where nothing answers, or
  something else does. The app says so once in its log ("the server offers Client Push at ..., but its WebSocket is
  on a loopback address") and polls. Nextcloud makes the `pre_auth` address from the request's host but names the
  WebSocket as set up (`notify_push`'s `base_endpoint`), so such a server looks usable until the connection fails;
  the lab's is one for its VMs (`lab/nextcloud-server/docker-compose.push.yml`).
- **The network coming back** (the platform's monitor) moves the account's requests to new connections
  (`Client::reconnect`, the cookies kept, as they carry Talk's session): a connection kept open from before may be
  gone without a word, its peer or a router having forgotten it, and a request sent on it waits out its whole
  deadline (the open conversation's wait for new messages, 25 seconds while the window shows, was seen to). The open
  conversation's wait is then asked again at once (`driver::NetworkWatch`); while the network is down a failed wait
  is tried again every 30 seconds rather than every 3.
- **A conversation added to** comes with Client Push: adding the account makes a notification and an activity, so
  the incremental list that follows has it (2 to 12 seconds in the lab, Talk 25.0.10 with `notify_push` 1.5.1).
- **A conversation that went** (deleted elsewhere, or the account removed from it) is not in an incremental list
  (`modifiedSince` lists what changed, not what is gone), so the full list every 5 minutes is what drops it. Cheaper
  signs bring that sooner: the open conversation's chat answers `404` for a conversation that is not there, so the
  long poll or a load has the store fetch it alone at once, whose `404` takes it out (and the view says why it
  closes); a notification about it that goes from the server (Talk deletes a conversation's notifications with it)
  has the store fetch it alone, with the same `404`; and the window coming
  back into use fetches it whole when the last full list is a minute old or more (`AccountList::coming_back`,
  `ConversationList::due_on_return`), so a conversation gone while the person was away leaves as they look.
- **A setting changed elsewhere** in the open conversation (read-only, the lobby, the name and the rest Talk leaves a
  notice for) is read from that notice, which the chat's long poll brings within a second: the store fetches the
  conversation once then ("The store", targeted refresh), rather than waiting for the list's next timer. So does
  someone else's message in an archived conversation that is open, which Talk may have unarchived.
- **A ring's end** is heard three ways. Client Push tells it as a `notify_notification` when the account's call
  notification is processed (it joined on any device), which fetches the notifications, and the notification gone
  stops the ring ("The account's driver"); and as a `notify_activity` at the call's end, which names no conversation.
  So the driver also asks `notification-state` every 2 seconds while a call rings, as Talk's own clients do, and keeps
  one wait on the conversation's chat (`driver::follow_ring_chat`, 30 s at a time), where Talk writes the end and a
  join at once (`call_left` and `call_missed` or `call_ended`, `call_joined`): a message about the call
  (`ringing::about_the_call`) has it ask at once, and the conversation is fetched alone so the row's call goes too. In the lab (Talk
  25.0.10) a ring stopped 0.2 to 0.6 seconds after the caller hung up and within 0.1 seconds of a join elsewhere.
- **Not chosen: a full list at each push event,** which would fetch every conversation for each message, nor the
  HPB's room-list events for the conversation list: only servers with the HPB have them, and they need a signaling
  session per account outside calls. Client Push needs only Redis and the app.
- **Flatpak:** nothing more than the network the app already has; the network's state comes from GLib's network
  monitor, which has a portal.

**Notifications are fetched with their ETag.** An unchanged list is a `304` with no body, so a fetch costs the server
little. Push through a push proxy (a device registered for alerts while the app is closed) is left out: a desktop app
listens while it runs, and that push needs a proxy and keys for nothing more. `vox_core::notifications` decides what alerts: nothing
from the first list after start (that is the backlog, shown in the list), each new notification once, two about one
message as one, nothing for the conversation in view, only Talk's and never a call's, which rings instead ("The
account's driver"); what disappears from the server is withdrawn from the desktop.
The window's alerts come from this list rather than from the conversation list's unread counts: the server already
applies each conversation's notification level and does not notify a conversation the person has open on another
device, and a notification read or dismissed there goes from the list, so its alert goes too, which a count that grew
cannot tell. As history and waiting never mark notifications read, the app dismisses a conversation's notifications
about what it marked read when it marks the conversation read. What a notification is about
(`talk_api::notifications::Notification::kind`: a message, a mention, a reaction, a reminder, a call) is read from
its object type and rich parameters, never from the subject's words, which the server translates into the account's
language; a reply reads as a message, as Talk gives nothing else to tell it by. A reaction's notification carries the
account's own text as its message, so it is worded as a reaction and alerts by its own id.
Reading a conversation to its newest message on another device processes its chat notifications, reactions' too,
and Client Push announces that. A read marker moved there short of the newest drops the
notifications at or before it from the server's list the next time it is read, with no Client Push event, so they
would stay on the desktop until the next timed fetch, 15 minutes on. The conversation list does show the marker
(`ListChanges::read_further`), so a list whose marker moved further fetches the notifications at once where it
settles one this device holds (`store::notifications::Inbox::settled_by_read`, a pure rule of the store's).

**Settings answer the conversation.** Every conversation setting answers the conversation as it is after the change,
so an app replaces what it holds rather than fetching again. Talk's reasons for a refusal are the error's message
(`Error::server_message`): its own words where it gives some (`data.message`: a password policy's, "Avatar image is
not square"), else the name of what was wrong (`data.error`: `type`, `value`). A conversation's picture must be
square, so the app crops it before uploading. Call permissions get no setter: Talk ignores them since Talk 20.

**Participants are attendees.** Every moderation call takes an `attendeeId`. A group or team added to a
conversation is an attendee of its own beside its members; an email guest's `actorId` is a hash, its address in
`invitedActorId` (*verified*). Banning removes the person too. Leaving a conversation for good is
`Client::remove_self` (`participants/self`); leaving its session, which calls do, is `participants/active`.
`vox_core::participants` offers only what Talk would accept, so the apps never show an action the server refuses.

**Breakout rooms are conversations.** A breakout room is a group conversation whose `objectType` is `room` and
whose `objectId` is the parent's token; the parent carries the mode and whether the rooms are open, and a room's own
status says whether it asks for help. A participant's room is in their conversation list from the moment the rooms
are configured, so the list alone says who is where for the account (*verified*, Talk 25). The attendee map takes
the parent's attendee ids and room numbers counted in the order the rooms were made (their `id`), and applying one
moves only the attendees it names, so taking someone out of a room is removing them from that room's attendees
(`vox_core::breakout::BreakoutRooms::changes` works out both). The number of rooms is set when they are configured:
Talk's documentation describes adding a room as a conversation made with the parent as its object, but Talk 25
refuses that object type from clients (400 `object-type`, *verified*), so changing it means removing the rooms and
configuring them again.

**Statuses as Nextcloud keeps them.** An account that never set a status has none (404, read as `None`). A
predefined message is set by id and answered without its text, and with no clearing time unless one is sent:
`vox_core::user_status` fills the text in from the predefined list and turns "clear after an hour" or "at the end of
the day" into a time on the person's own clock. The heartbeat (online or away at this device) gives way to do not
disturb, busy and invisible set by hand, and then answers `204` (*verified*).

**PHP's JSON** sends an empty map as `[]`, some ids as numbers, a file's size and dimensions as strings, and the
account's display name twice (`displayname`, `display-name`); `talk-api` reads both
(`serde_lenient`), so a conversation without a last message or a message without reactions does not fail to parse.
Every answer whose reading fails is read again with its `null` values left out, so a key Talk sends as `null` in one
answer and leaves out in another takes its default either way; and a list (conversations, participants,
notifications, messages, a call's participants, bans, threads, scheduled messages, reminders) is read item by item,
an item that still cannot be read left out (`EachOrSkip`), so one conversation or message of a shape not foreseen
does not lose the whole list. The chat's offsets come from its headers, not from the messages, so a message left out
leaves no gap behind it.

**Opening a conversation in passing.** Opening a conversation joins its room for the chat's typing session, and
closing it leaves; measured on the lab (Talk 25 through the tunnel, `talk-api`'s `join_contract`), a join takes
about 50 ms and a leave about 45 ms. A join from one Nextcloud session touches nothing on the account's other
devices: their Client Push hears nothing, a waiting notification stays, the unread count, the read marker and the
conversation's last activity stay, their own Talk sessions keep signalling, and a call one of them is in stays, even
with `force`. A mention sent while a session of the account is joined still notifies the other devices. Only the
same Nextcloud session joining again while its own Talk session is in a call conflicts: 409 without `force`, and
with it that call session ends (`call_left`, then `call_ended` when it was the last one in it). That is what Linux
once showed, opening a conversation whose stale call session was its own. So the gate on opening in passing is about
the requests, not the other devices: a selection moved by the keyboard opens its conversation once it has rested
300 ms, and a click opens at once (`vox_core::conversations::Passing`); and an open in passing never joins with
`force`.

**A cache, not a store** (PRINCIPLES.md, 5): a conversation's runs of messages are kept in the user's cache folder as
the timeline holds them, with their gaps (`Timeline::cached_runs`: each run's ends and its messages as `talk-api`'s
own JSON, in a file with a version), and put back into the timeline the moment it opens (`Timeline::restore`), so it
opens at once, reads offline and can open at the place it was left at. Nothing is decided from them, and the server's
answers replace them: the cached runs are stale until a page from the server reaches them. The server's newest page
replaces the cached newest run (what it does not reach of that run goes, as there is no telling what changed in it);
each older run is asked for again once, as the newest page comes, by one history page before the id after its newest
(as many as it holds and 20 more, for the server's events among them); and a page drops what it should have brought
in a stale stretch and did not (expired, or before a cleared history). A cache from before it kept several runs (a
list of the newest messages) is read as the newest run; one of another version, or that cannot be read, is dropped.
**The bound,** kind to the disk and the battery: at most three runs, 100 messages each (the newest run's newest; the
messages around the place the conversation was left at, in whichever run holds it, the newest too; then the newest of
the others, at their newest end; a place just above the newest run's newest joins them, up to 200), a few hundred
kilobytes at most (about 560 bytes a message) and usually a tenth of that, as most conversations hold one run. A run cut short ends
where its messages do, so a gap shows what it lost. The cache is written compact, at most every 10 s while the
timeline changes, only when what it would write changed, and as the view closes (which Quit waits for), rather than
at every change. Alternatives that lost: showing the cache beside the timeline and replacing it whole with the
server's first page, which left nothing to keep runs or gaps in and dropped the run around an older message at each
opening; refreshing every run, the newest too, as it opens, a second request at almost every opening for messages
the newest page mostly brings; keeping the stale runs as they were, which would show edits and deletions made while
the app was closed as they were before.

## Calls

Talk calls are WebRTC. `talk_api::signaling` and `talk_api::hpb` speak Talk's side; the `vox-call` crate runs a call.

| Module | Holds |
|---|---|
| `talk_api::signaling` | Joining the conversation (the Talk session a call needs), the call API (join with flags, update, leave, participants, ring), the signaling settings, the internal signaling (send, long poll), and the messages participants exchange, typed both ways |
| `talk_api::hpb` | The High Performance Backend's WebSocket: `hello` 2.0 with the token from the settings, `room` with the Talk session, resuming a dropped session, participant messages and the HPB's own events (participants, the end for everyone, chat refresh, room list, `switchto`, recording, transcripts) |
| `vox_call::controller` | Who connects to whom, as a pure state machine: mesh, or the HPB's media server |
| `vox_call::engine` | One WebRTC peer connection per participant and kind (camera and microphone, or screen), on webrtc-rs |
| `vox_call::audio` | The audio pipeline: processing, Opus, playback |
| `vox_call::codecs` | The video codecs (AV1, VP9, H.264, VP8): which a call offers and sends, their SDP, RTP payloading and depacketizing |
| `vox_call::video` | Encoding and decoding: libvpx's VP8 and VP9, the platform's encoders and decoders behind factories, a sender per stream (feature `video`, on by default) |
| `vox_call::call` | The runtime: one task per call driving signaling, controller and engine; the app's microphone, speaker and camera calls go around it |

**A call's order:** join the conversation (Talk answers a session id; on `409` the old session is taken over), fetch
the signaling settings, connect the signaling, join the call with the media flags, then exchange offers, answers
and candidates. Leaving goes backwards. **Talk keeps the conversation session in Nextcloud's session cookie,** so
`talk-api` keeps cookies, one jar per signed-in client (*verified*: without them, joining the call is `404`).

**Two kinds of signaling,** chosen by the server's settings:
- **Internal:** messages are posted to Talk and fetched by a long poll (about 30 s); every poll ends with the
  sessions in the conversation and their call flags. Calls are a **mesh**: a connection to every other participant
  where either side sends media; the larger session id offers, the other offers itself after 10 s without one, as
  Talk's web client does.
- **The HPB:** a WebSocket, and with its media server (Janus, the `mcu` feature) every connection goes to the media
  server: one publisher connection for this client's media (an offer to its own session), and one per other
  publisher, whose offer is requested (again every 10 s until it comes). Who is in the call comes from Talk's
  participant updates, and a session the HPB says left the room (`leave`) is out of the call too: a session that
  vanished without leaving (its app killed) is expired by the HPB after about 30 seconds, and Talk's updates do not
  say so.

The same participant messages travel both ways (Talk's `signaling-messages.md`): offer, answer, candidate, end of
candidates, connectivity error, mute and unmute, nick, raise hand, reactions, typing, force mute, unshare screen.
Unknown ones are ignored, as Talk asks. `endOfCandidates` is not sent: it is optional, and Talk's web client fails on
it (*verified*, Talk 25). Calls with Talk's web client work both ways, audio and video, over the internal signaling,
through the HPB's Janus, and relayed through TURN (*verified*, Talk 25, nextcloud-spreed-signaling 2.2.1, Janus 1.4.1).

**What each participant is doing travels twice, as Talk's web client sends it.** The microphone and camera on and
off and the name go as signaling (`mute`, `unmute`, `nickChanged`) and on the `status` data channel (`audioOn`,
`audioOff`, `videoOn`, `videoOff`, `nickChanged`); speaking (`speaking`, `stoppedSpeaking`) goes only on the channel.
Every camera and microphone connection carries one, opened by both sides: the offerer opens it before its offer, so
the offer has a data section, and the answerer opens its own too, because Janus sends nothing on a subscriber
connection until the subscriber has opened a channel (*verified*, Janus 1.4.1; Talk's web client does the same). A
link speaks on the first channel it has and reads every channel. In a mesh the channels of every connection carry
it; with the media server only the publisher's, which Janus hands to every subscriber. When to tell the current
state follows Talk's web client too: in a mesh, once to each participant when the connection to them comes up (the
name at once, which is all one who connects to nobody gets); with the media server, whose subscribers cannot be
seen, at 0, 1, 2, 4, 8 and 16 seconds after each participant joins, as signaling to them and on the publisher's
channel to all. What others tell is kept per participant (`ParticipantState`): until they tell, their call flags say
whether they have a microphone and a camera. A participant who never tells their speaking (a phone, say) has it read
from the level of their audio, so the ring still lights. A raised hand goes as signaling only (`raiseHand`, with
when it was raised), at once to everyone and with the microphone and camera to each participant when the state is
told to them, so a hand raised while joining, before anyone was known, still reaches everyone; a lowered hand is
everyone's default, and is told only as a change.
- **Not chosen: signaling alone,** as the state's only path: speaking has no signaling message, and Talk's web
  client in a mesh ignores a `mute` that arrives before the connection exists.

**Recording is Talk's and the HPB's; the call only shows it and asks consent.** Talk records only with the HPB and a
recording server, so the call reads the state from the conversation when it joins (`callRecording`) and from the
HPB's `recording` room messages after, and shows it; starting and stopping stays in Talk's web client. Where the
server asks for consent (`config => call => recording-consent` 1, or 2 and the conversation's `recordingConsent`
1), the app asks the person before joining (a line in its sheet before joining, whose button is Agree and Join) and
the join says so (`recordingConsent`); Talk refuses a join without
it (400 `consent`, *verified*). Both apps show the state alike, from `vox_core::call_basics::Recording` (the bridge
passes it to Swift as `CallRecording`, not a bool): a mark in the call window's header or title bar for each of
Recording Soon, Recording and Recording Failed, a dot on the Compact View or the mini window while it records or
starts, and an announcement for screen readers at each change, joining a recorded call included. No toast says that a
recording started: the mark stays in view for as long as the state holds, where a toast passes, and the Mac has no
toasts (docs/mac-design.md, "Where the Mac differs"). **Live transcription is per participant:** each turns it on for themselves
(`/live-transcription/{token}`), and Talk's transcription service then sends that session `transcript` messages
over the HPB, so there is no call-wide state to show. The app offers the switch where the server has it
(`config => call => live-transcription`) and shows the lines it gets.

**A dropped HPB connection is taken up again, with the media left alone.** The HPB keeps a session 30 seconds after
its connection ends (nextcloud-spreed-signaling's `sessionExpireDuration`), and a new connection's `hello` with the
session's `resumeid` takes it back, room, call and the messages sent to it meanwhile included. So the call tries
again after about a second, then doubling up to 16 seconds between tries, each a little random, until it works or
Talk says the conversation is gone (Talk's web client does the same), and sends nothing meanwhile but keeps what it
would have sent, to send once resumed. The peer connections do not depend on the signaling and keep flowing. Refused
(`no_such_session`: too late, or the HPB restarted), the call starts again as Talk's web client does: a new
session's `hello`, the room with the Talk session (the conversation joined again for a new one if the HPB told Talk
the old one left), the call joined again, and every connection made anew, since everyone knows this client by its
new session id. A dead connection is noticed sooner than the HPB's own pings (every 45 seconds) would: the client
pings every 10 seconds, the HPB answers each, and 30 seconds without anything at all, or a message that cannot go out
in 10, counts as dropped (*verified*: a resumed session within about a second of a closed connection, and of a
frozen one noticed after about 30 seconds; a restarted signaling server is a new session within about 2 seconds,
with audio both ways again).
- **Not chosen: ending the call** when the signaling drops: the media usually still flows, and a moment's outage
  should not cut anyone off.

**A lost connection is restarted on itself, and made anew only when that fails.** A network change (Wi-Fi to cable,
a VPN coming up, a NAT forgetting its mapping) takes a connection's ICE to disconnected, and the side that offered it
restarts ICE on the same connection, as Talk's web client does: a new offer with the connection's sid and new ICE
credentials, which the other side answers on its connection, so DTLS, the tracks, the data channels and what is
playing stay. For the restart webrtc-rs binds new sockets and gathers its candidates anew
(`discard_local_candidates_during_ice_restart`), since the old ones may name an address that is gone. Who restarts:
- **In a mesh, the offerer.** The answerer keeps its connection for the other side's restart, a `connectivityError`
  from them included (Talk's web client sends one when a connection it offered fails, and restarts it; a restart
  needs the connection's DTLS).
- **With the media server, the publisher.** The signaling server hands its new offer to Janus as a renegotiation,
  and Janus restarts its side. A subscriber cannot have a restart: the signaling server's renegotiation (a
  `requestoffer` with the connection's sid) asks Janus for an update offer with the same ICE credentials. So a lost
  subscriber asks for a new offer, as Talk's web client does on a failure, and gets a new connection.

The timings: webrtc-rs reports a connection disconnected 5 seconds after its last packet; 2.5 seconds later it is
restarted (a failed one at once), a restart not back in 8 seconds is made again, and after two the connection is made
anew by the rules above, the answerer's too once the offerer's restarts have had their time. A publisher is only ever
restarted, every 8 seconds until it is back: the signaling server keeps it by its sid, and an offer from a new
connection to it fails (*verified*: the signaling server answers `processing_failed`). Talk's web client restarts
after 5 seconds disconnected, which Chromium reports 6 to 7.5 seconds after the last packet. So media is back 8 to 11
seconds after the network changed where Vox Nubis restarts (8 to 9.5 through the HPB, mesh or Janus; 9 to 11 over the
internal signaling, which carries an offer and its answer more slowly), and after 11 to 14.5 seconds where Talk's web
client does (*verified*, Talk 25, Janus 1.4.1, the lab's `call-interop.sh --drop ice`).
- **Not chosen: the answerer restarting too,** with an offer on the connection the other side made (JSEP allows it,
  and Talk's web client would answer it): Talk's rule is that the offerer restarts, and two restarts at once collide.
- **Not chosen: making the connection anew at once:** a new connection needs a new DTLS handshake and the other side's
  new connection, and cannot take over a publisher.

**Breakout rooms move calls, and the app follows.** With the HPB, Talk sends `switchto` to the sessions that should
move when breakout rooms open (the non-moderators in the parent, to their room) and close (everyone in a room, back
to the parent); a client that does not follow may be disconnected. `vox_call` reports it (`CallEvent::SwitchTo`) and
the app leaves the call and joins the other conversation's, as Talk's web client does: a call is one conversation's,
from its session to its signaling, so moving is leaving and joining, not changing a call in place. The internal
signaling has no `switchto` (Talk's server sends it only to the HPB, *verified* in its source and in the lab), so
`vox_core::breakout::Follower` reads the same moves off the conversation list the app refreshes anyway: the rooms
opening or closing, and the account's one room in the list. Open or closed is read from the rooms' lobby (on exactly
while they are closed; Talk refuses to set it by hand), because opening and closing post a message in every room, so
an incremental list brings them, while the parent's status changes without any activity there and an incremental
list leaves it out (*verified*, Talk 25). The follower acts on changes only, as `switchto` does, and runs on the HPB
too, where it finds the move already made. A call follows within one refresh (10 seconds on GNOME) rather than at
once. Closing turns each room's lobby on, and the lobby takes everyone but moderators out of the room's call: the
call ends for the client (the list says it is over, `call_over`) before or with the list that shows the rooms
closed (*verified* on the Mac's test VM, Talk 25). So a call that ended without the client leaving is told to the
follower (`Follower::ended`), which still moves it back to the parent when a list within a minute shows the close,
and only while no other call has begun; the app joins the parent's call with the camera as the ended call had it,
which each app keeps (Linux's breakout code, the Mac's `CallModel`). Both apps' call stacks report the end: Linux's
call window as it shows it, the bridge as the call ends by the signaling or by the list.
- **Not chosen: polling the parent from the call** (`vox_call` fetching the conversation every few seconds while in
  a call): more requests for what the list already brings, and the breakout rules would live in the call stack.
- **Not chosen: not following without the HPB,** as Talk's web client does (it only offers a button): calls would
  then behave differently by the server's signaling, which the person cannot see.

**The controller is pure:** participants and messages in, actions out (make an offer, accept one, apply an answer,
add a candidate, close, send, restart ICE), with the time given in milliseconds, so the offering rules, the 10-second
fallbacks, stale candidates, unanswered offers (made again after 20 seconds), ICE restarts and reconnection are unit
tests.

**Media never waits on signaling** (PRINCIPLES.md, 4): the app pushes 10 ms microphone frames and camera frames
into the call, which encodes them and writes them to the connections directly; decoded audio waits in each
participant's playback stream for the app to pull, mixed, every 10 ms. Only negotiation goes through the call's task.

**The engine is webrtc-rs 0.21** (pure Rust: ICE, DTLS-SRTP, RTP and RTCP on a sans-I/O core; the maintainer's choice,
2026-12). Codecs are not part of it:
- **Opus** from libopus (the reference implementation, built from source by the `opus` crate). There is no
  pure-Rust Opus encoder of comparable quality, and Talk's calls are Opus. 48 kHz mono, 20 ms packets, 32 kbit/s,
  in-band error correction; a lost packet is rebuilt from the next one's correction data, or concealed.
- **VP8** from libvpx (the reference implementation, BSD, through `libvpx-native-sys`, whose bindings follow libvpx's
  versions: the system's library in a build of one's own and in the Flatpak, built in for the tarball), the baseline
  every Talk client has. VP8 is royalty-free and what Talk's web client and Janus use. Real time, constant bit rate
  (at most 800 kbit/s, less when the other side says so), error resilient, a keyframe at least every two seconds; a
  receiver asks for a keyframe (a picture loss indication) while it has none, at most once a second. **AV1, VP9 and
  H.264** are used where both sides have them and this machine encodes them in hardware, through the platform ("Video
  efficiency", "Codec choice"). H.264 is never built in: OpenH264 built from source is not covered by Cisco's patent
  licence, so it is only the system's (Fedora's comes from Cisco's own build).
- **Screen sharing** is a stream of its own (`roomType` `screen`), at 1500 kbit/s for text: in a mesh, a screen
  connection offered to each participant (and to each who joins while it lasts); with the HPB, a screen publisher to
  the media server and a `sendoffer` asking it to offer the screen to each participant. Every message of this
  client's own screen carries it as the `broadcaster`: without it, Talk's web client takes a screen offer for a
  request to share its own screen and shows nothing. Stopping sends `unshareScreen` as Talk's web client does. Received screens arrive on their own connections and as their own
  pictures. This client's own screen connections have keys of their own (`screen-out`), so two people sharing at
  once in a mesh keep both (*verified* each way between two Vox Nubis clients, mesh and HPB, and to Talk Desktop
  in a mesh). GNOME's screencast says its pixels are 1/2147483647 wide; the capture sets them square before
  scaling, which otherwise overflows and stops the stream.
- **One's own share, previewed** (`vox_core::mini_call::own_share_size`): the frames sent are the ones shown, copied
  from the share's own thread every 200 ms (`OWN_SHARE_EVERY_MS`). Linux copies them only while the Compact View
  shows, and draws them as an I420 texture; the Mac hands an NV12 copy to its video tiles as `own-screen` while it
  shares, as the call window's stage shows it too. The last picture goes when the share stops.

### Audio

48 kHz, mono, 10 ms frames, the native rate and frame of Opus and of both noise suppressors.

**Echo cancellation and noise suppression are on by default, and each can be turned off**
(`vox_call::audio::Processing`). What the microphone gives goes through the echo canceller, fed every frame the
speakers play (`Call::pull_speaker`), then RNNoise, then Opus:
- **Echo cancellation** (`EchoCancellation`): `Aec3`, the AEC3 echo canceller and high-pass filter of Google's audio
  processing module; `Platform`, where the system cancels the echo below the app; or `Off`. On Linux the window takes
  `Aec3` in every build and release, behind PipeWire's echo-cancel too (below), unless the person turns off
  Preferences' Echo Cancellation switch (on by default, `echoCancellation` in the settings). It is an escape hatch,
  not a tuning knob: an echo is heard by everyone else in the call, never by the person who causes it, so it stays on
  unless they have a reason (a speakerphone that cancels its own echo, a studio, a room where it misbehaves). A
  settings file from before the switch has no key and reads as on, whatever its noise suppression says. **On the Mac
  `Platform` is the default:** macOS's voice processing cancels the echo below the app ("Audio on the Mac").
- **Noise suppression** (Preferences' Noise Suppression switch, on by default): RNNoise, in pure Rust
  (`nnnoiseless`). Off sends what the canceller leaves. The setting's older values read as before: `webrtc` as on,
  `platform` as off.
- **The four choices:** both on, AEC3 then RNNoise; echo cancellation alone, AEC3; noise suppression alone, RNNoise;
  both off, the microphone as it comes. Both are read as a call starts, so a change applies to the next call
  (Preferences says so), and the journal says what was chosen and what the call built (`audio: the microphone goes
  through webrtc-apm then rnnoise`; `none` with both off), which shows a module that failed to start.

Google's audio processing module (feature `apm`) is the parts of libwebrtc a call needs, without the rest of it:
AEC3, noise suppression, the high-pass filter and the second gain controller (`ApmSettings` picks which run). The
window always builds it. A build of one's own and the Flatpak link the system's `webrtc-audio-processing` 2
(Fedora's, Debian's and GNOME's runtime's, which PipeWire's echo-cancel module uses); the release tarball builds it
from source into the window (`apm-bundled`, "Packaging"), as Fedora's Atomic desktops, for one, lack the library.
This is the "parts of libwebrtc" path the maintainer chose for later, taken through the module packaged on its own
rather than LiveKit's whole `libwebrtc`: much smaller, and enough. A `vox-call` without `apm` has no canceller, and
`Aec3` gives RNNoise alone.

**PipeWire's echo-cancel is found by its group** (`vox_linux::media::system_cancels_echo`): the module's source and
sink (`echo-cancel-source`, `echo-cancel-sink`) share a `node.group` that starts with `echo-cancel`, through
PipeWire's device provider and PulseAudio's alike. Where the microphone and the speakers in use (by name, or the
defaults) are both in one such group, the journal says AEC3 runs after it (domain `vox-nubis`, info, again on each
device switch); AEC3 runs either way (below, "AEC3 behind PipeWire's echo-cancel"). Every half minute the journal
also has what AEC3 finds: the echo's delay, the echo return loss and ERLE.

**How the default was chosen** (`shared/vox-call/tests/audio_measure`, WORKFLOWS.md, "Measure the audio
processing"): three voices read for LibriVox (median pitch 210, 181 and 119 Hz) and four recorded noises (a fan,
typing, a café, a street), all public domain or CC0 (`tests/fixtures/sources.tsv`), the voice at -26 dBFS and the
noise mixed at 0, 5, 10 and 20 dB SNR after two seconds of noise alone. Each chain's output is scored against the
clean voice: STOI (intelligibility, 0 to 1), the log-spectral distance (how much the voice's spectrum changed) and
how much quieter the pauses became relative to the speech. All are written in Rust from their papers; PESQ and
POLQA are licensed by the ITU and their patent holders, so they are not used. Means over the twelve pairs, on an
Intel Core Ultra 5 235:

| Chain | STOI, 0 / 5 / 10 / 20 dB SNR / clean | Pauses, at 5 dB | Spectral distance, 5 dB / clean | CPU per 10 ms frame | Delay |
|---|---|---:|---:|---:|---:|
| None | 0.747 / 0.825 / 0.888 / 0.965 / 1.000 | 0 dB | 18.4 / 0.0 dB | 0 | 0 |
| RNNoise | 0.777 / 0.853 / 0.907 / 0.967 / 0.998 | 23.2 dB | 13.5 / 1.3 dB | 32 µs | 10 ms |
| Module NS low | 0.751 / 0.827 / 0.889 / 0.963 / 0.994 | 4.7 dB | 16.8 / 4.2 dB | 14 µs | 11 ms |
| Module NS moderate | 0.746 / 0.822 / 0.882 / 0.958 / 0.984 | 7.7 dB | 15.3 / 5.6 dB | 14 µs | 11 ms |
| Module NS high | 0.730 / 0.808 / 0.871 / 0.952 / 0.974 | 9.7 dB | 14.7 / 6.8 dB | 14 µs | 11 ms |
| Module NS very high | 0.719 / 0.798 / 0.863 / 0.948 / 0.968 | 10.9 dB | 14.7 / 7.5 dB | 14 µs | 11 ms |
| Module NS moderate, then RNNoise | 0.766 / 0.838 / 0.893 / 0.958 / 0.983 | 26.1 dB | 13.7 / 6.1 dB | 46 µs | 21 ms |
| **Module AEC, then RNNoise** | 0.780 / 0.852 / 0.906 / 0.966 / 0.994 | 22.3 dB | 13.7 / 3.8 dB | 40 µs | 15 ms |

The module's rows run its echo canceller too, as in a call; alone, with nothing to cancel, it changes little (STOI
as none's, 8 µs).

**Echo cancellation was measured over a simulated echo:** the far end's voice played into a room (a direct path and
a decaying tail, RT60 0.25 s, or 0.6 s for a reverberant room) and into the microphone a set delay after it reached
the processor, alone for ten seconds, then with the person speaking over it; each path in four rooms, with two
voices for the person, averaged. ERLE is how much the echo dropped: while the canceller converges (0 to 2 s), once
converged (3 to 10 s), and in the worst second of those. Speaking over the echo (double talk, 10 to 20 s): the
person's STOI, the level of their voice in what is sent (by its spectrum, 200 Hz to 4 kHz, where they speak, so the
module's filters, which move the phase without changing what is heard, do not count), and how far the echo was
taken down meanwhile (60 dB: all of it). The default chain, AEC3 then RNNoise:

| Echo path | ERLE: 0-2 s / 3-10 s / worst second | Double talk, STOI: none / default | Their voice | Echo down in double talk |
|---|---:|---:|---:|---:|
| Loud (-30 dBFS at the microphone), 40 ms | 31 / 46 / 38 dB | 0.77 / 0.64 | -3.8 dB | 60 dB |
| Moderate (-40 dBFS), 40 ms | 26 / 49 / 42 dB | 0.92 / 0.82 | -1.9 dB | 54 dB |
| Loud, 150 ms | 27 / 46 / 38 dB | 0.78 / 0.66 | -3.5 dB | 60 dB |
| Loud, 300 ms | 34 / 49 / 38 dB | 0.79 / 0.63 | -4.0 dB | 60 dB |
| Loud, 500 ms | 11 / 41 / 35 dB | 0.78 / 0.66 | -3.6 dB | 55 dB |
| Loud, reverberant room | 19 / 23 / 18 dB | 0.77 / 0.61 | -4.4 dB | 60 dB |
| Loud, distorting speakers | 32 / 48 / 42 dB | 0.76 / 0.61 | -4.5 dB | 60 dB |
| Loud, the delay steps 40 to 50 ms at 6 s | 31 / 42 / 36 dB | 0.77 / 0.63 | -4.4 dB | 60 dB |
| Loud, the delay steps 40 to 80 ms at 6 s | 31 / 45 / 35 dB | 0.77 / 0.64 | -4.0 dB | 45 dB |
| Loud, two sound cards 100 ppm apart | 29 / 49 / 42 dB | 0.77 / 0.62 | -3.9 dB | 32 dB |
| Loud, two sound cards 300 ppm apart | 25 / 43 / 35 dB | 0.77 / 0.60 | -3.8 dB | 17 dB |
| Loud, two sound cards 1000 ppm apart | 27 / 16 / 11 dB | 0.77 / 0.63 | -2.8 dB | 10 dB |
| Headphones (no echo) | - | 1.00 / 0.97 | -0.6 dB | - |

The module's canceller alone takes a loud echo down 36 dB once converged; RNNoise after it takes the rest further.
RNNoise alone takes none of an echo out (it is speech), nor does any chain without the canceller. With the far end
and an echo to follow, the default chain takes 71 µs per 10 ms frame (0.7 % of one core), the canceller alone 40 µs.
The system's library and the one built from source (2.1) measure the same.

Through PipeWire, in the GNOME VM, with `vox-linux`'s own speakers and microphone (virtual, joined by a filter chain
with the same office, a gain and a 40 ms delay: `lab/gnome-vm/exp/echo-check.sh`), the canceller does as simulated:
108 ms from the frame handed to the speakers to its echo (the filter chain's 40 ms among them), steady for the whole
run; ERLE 45 dB with the far end alone (25 dB in its worst second, the first); speaking over it, STOI 0.63 (0.85 as
heard), with the echo taken down 13 to 26 dB meanwhile. In a call from the window (the release tarball's, in the
same VM, against Talk's web client playing a voice, the speakers fed back into the microphone with no room), the
`recording` measurement (WORKFLOWS.md) of the call's three tracks read the echo's delay at 173 ms for all of its
84 s, the echo taken off by 53 dB and more with the far end alone and by 29 to 57 dB while the person spoke, and
AEC3's own report gave ERLE 39 to 48 dB. What follows:
- **RNNoise suppresses noise best,** on every noise and SNR: the pauses 22 dB quieter and the voice more
  intelligible than with no processing (STOI +0.03 at 0 dB). The module's noise suppression takes 5 to 11 dB, and at
  its high and very high levels the voice is less intelligible than with none. So the module's noise suppression is
  not used.
- **The echo canceller is a must.** It takes a loud echo down 46 dB, 31 dB within its first two seconds, at every
  delay up to half a second (slower to start at 500 ms), and finds a stepped delay again within a second. Its price is
  in double talk: speaking over a loud echo, the person is 2 to 4.5 dB quieter and less intelligible (STOI 0.10 to
  0.15 lower), from AEC3's suppressor. An echo heard by everyone else is the worse fault.
- **AEC3 behind PipeWire's echo-cancel too.** In the GNOME VM, with the far end's voice played back into the
  microphone (two loopbacks, about 200 ms), PipeWire's echo-cancel (`aec_method=webrtc`, its defaults) left the echo
  only 6 to 18 dB down, much of what was left not following the far end; the app's AEC3 after it took 2 to
  18 dB more. The app's AEC3 alone, on the same devices without the module, took 45 dB and more off from the second
  second on, and 29 to 57 dB while the person spoke. Simulated, a second canceller after a good first costs another
  0.7 dB of the voice (two AEC3 in a row: in double talk STOI 0.62 against 0.64, with headphones -1.3 dB against
  -0.6) and takes the rest of the echo below the microphone's own noise. A weak canceller below the app is the
  worse risk, so the app never leaves the echo to it.
- **Not chosen: no canceller with headphones.** With nothing to cancel AEC3 costs 0.6 dB and STOI 0.03. A guess that
  the output is headphones (a jack's port, a Bluetooth headset's profile) can be wrong, with headphones that leak or
  speakers on a headset's port, and a wrong guess sends the echo to everyone; so AEC3 runs with headphones too.
- **Not chosen: AEC3's own configuration** (`webrtc-audio-processing`'s `experimental-aec3-config`, built for the
  measurement alone with the feature `aec3-config`). Longer filters (20, 26 and 40 blocks, against 13) keep the voice
  0.4 to 1.5 dB louder in double talk (STOI +0.03 to 0.12), and 40 blocks takes 1.6 dB more of a reverberant room's
  echo. But after a delay step they keep far more echo (40 to 50 ms: ERLE 23 to 35 dB, against 42), and with two
  clocks 300 ppm apart too (ERLE 24 to 33 dB, against 43; in double talk 7 to 10 dB, against 17). Easier detection of
  the person speaking (`dominant_nearend_detection`) changed nothing consistently. A configuration would also tie the
  Flatpak to the module built from source, as the runtime's library takes none.
- **Two clocks drifting apart** are the canceller's weak spot: at 300 ppm (two sound cards' quartz) it holds 43 dB
  with the far end alone but only 17 dB while the person speaks, and at 1000 ppm it falls to 16 dB. On one sound card
  PipeWire runs the microphone and speakers on one clock ("Linux"). Resampling the far end to the microphone's clock
  would close it (ROADMAP.md, M5).
- **No gain control.** The second gain controller's adaptive gain brings a quiet microphone (-40 dBFS) to -21 dBFS,
  but it also raises what is left of the echo (ERLE 55 to 40 dB with the module's noise suppression) and of the
  noise. Its limiter alone runs.
- **CPU is no reason to choose:** 0.4 % of one core without an echo, 0.7 % with one.
- **SI-SDR** (scale-invariant signal-to-distortion ratio) was measured too and left out of the choice: the module's
  band splitting and high-pass filter change the voice's waveform without changing how it sounds, so even a clean
  voice through it scores 9 dB, and the measure cannot compare it with RNNoise. The voice's level is measured by its
  spectrum for the same reason.
- **Not chosen: the module's noise suppression before RNNoise:** 4 dB quieter pauses, but a voice changed more (a
  spectral distance of 6.1 dB rather than 3.8 on a clean voice) and less intelligible at high SNR.

**A call records itself for analysis** where `VOX_NUBIS_AUDIO_DUMP` names a folder (`Call::record_audio`): three WAV
files on one timeline, 48 kHz mono, `far.wav` (what the speakers were given), `microphone.wav` (before processing)
and `sent.wav` (after, before muting). A write error loses the recording, never the call. The real room's check
(`docs/echo-test-plan.md`) uses them.

**Speaking is read from the level of what is sent,** after processing, with hysteresis: on after 100 ms at or above
-45 dBFS, off after a second below -55 dBFS (Talk's web client waits a second too), and off at once when the
microphone is muted. Others are told each change. It works alike whichever processor runs, the platform's included.
- **Not chosen: RNNoise's voice probability:** it exists only with RNNoise, and a tone (the lab's stand-in for a
  voice) never counts as speech.

### Video efficiency

A call's video costs the CPU four times over: decoding what arrives, turning it to RGB to draw it, converting and
scaling the camera, and encoding what is sent. Each of the first three is a ladder: the best path this machine
really offers is decided at run time, each rung falls back to the next without the person noticing, and the rung
taken is logged once per call (at info level, domain `vox-nubis`: `G_MESSAGES_DEBUG=vox-nubis`). The last rung of
every ladder needs nothing but the CPU (libvpx, the CPU's conversion), so every machine has a working call. The
codec itself is chosen per call from the same table: a codec the GPU encodes costs the CPU almost nothing to send,
and a newer one carries the same picture in fewer bits.

**The capability probe** (`vox_linux::probe`, Linux) finds, per codec (VP8, VP9, AV1, H.264) and direction (decode,
encode), the best path that works here. The candidates, best first:
- GStreamer's `va` plugin: Intel through its iHD driver, AMD through Mesa. For encoding, the low-power variant first
  where the plugin offers it (`vah264lpenc`, `vavp9lpenc`, `vaav1lpenc`: Intel's VDEnc, the fixed-function encoder).
- GStreamer's `nvcodec`: NVIDIA (`nvh264dec`, `nvh264enc`, `nvav1enc` and the rest).
- Software: GStreamer's libvpx elements for VP9, dav1d or libaom for AV1, OpenH264 for H.264 (and for decoding,
  FFmpeg's `avdec_h264` where OpenH264 is missing, as in the Flatpak, whose runtime has FFmpeg through its
  codecs-extra extension and no OpenH264, so it decodes H.264 and does not send it); for VP8, libvpx linked into Vox
  Nubis, which is always there and always the last rung.

An element can be installed and still fail (no render node, a driver without that profile, a context the driver
refuses), so each candidate is tried on one frame: a decoder decodes a tiny keyframe of its codec kept in the code
(128x96, black); an encoder encodes twenty test pictures as a call would (`vox_linux::encoder::GstEncoder`) and must
make a keyframe first and another when asked, with frames enough after it to show an encoder that goes wrong
there. An H.264 encoder must also offer the constrained baseline profile. Nothing is chosen by CPU model or vendor: the same chip offers
different codecs on different distributions. The probe runs once per process, on a thread of its own as the window
starts (well under a second); its table is logged and shown in the About window's debugging information. A decoder
that works also says what it hands over: dmabufs in a DRM format (`NV12:0x0100000000000009`, Intel's tile 4), or
system memory. An encoder that works also says what it takes (its pad templates: `VAMemory`, `DMABuf`, system
memory), the largest picture, its profiles, and whether its bit rate changes while it runs. Each row also keeps the
best software path beside a hardware one, the rung a failing GPU falls back to. `VOX_NUBIS_VIDEO=software` leaves
the hardware out of the probe, to check the software rungs on a machine that has hardware; `VOX_NUBIS_VIDEO=cpu`
also leaves out GTK's YUV textures, so every picture takes the last drawing rung.
- **Not a candidate: `svtav1enc`.** In its low-delay constant bit rate mode (`pred-struct=1:rc=2`, what a call
  needs) it stops after the first frame and hangs the pipeline's stop (SVT-AV1 3.x, GStreamer 1.28); its other modes
  hold frames back. libaom's `av1enc` in its real-time mode takes its place.

**Codec choice** (`vox_call::codecs::CodecPlan`, once per call, from the platform's factories): the order is AV1,
VP9, H.264, VP8.
- **Sent:** a codec is offered for sending only where this machine encodes it in hardware (and decodes it), and VP8,
  in libvpx, always, last. **Never AV1 or VP9 in software for sending:** libvpx's VP9 costs about one and a half to
  two times VP8's CPU for the same picture, and AV1 in software more, so on a machine without the hardware the
  better codec would cost the battery what it saves the network (PRINCIPLES.md, 14). H.264 in software (OpenH264) is
  not offered either. The codecs offered on a connection that sends are this list, so what such a connection
  receives is one of them too.
- **Received:** every codec this machine decodes: those it decodes in hardware first, then VP8, then those it
  decodes in software (libvpx's VP9, dav1d's or libaom's AV1, OpenH264), so a sender that follows the order sends what is
  cheapest to receive. A connection that only receives (from someone in a mesh while the camera is off; each
  subscriber connection of the HPB) offers this list.
- **Published to the HPB:** VP8 alone by default (Talk's own default, below), the sent list with the override.
- **`VOX_NUBIS_CODECS`** (`vp9,vp8`; `av1`, `h264`) forces the list for sending and publishing, software included,
  for checks: each codec in turn, against the browser and against another Vox Nubis. VP8 stays last whatever it
  says. The call's codecs show in the About window's debugging information ("The latest call's video").

**How each side picks the codec it sends:** both sides list codecs best first, and each sends one the other listed.
webrtc-rs keeps, after the first description, the codecs both sides listed, in the other side's order; Vox Nubis
then sends the first of its own list that the other side listed (`codecs::send_codec`), the one this machine
encodes best, since the other side decodes anything it listed. An offer from Vox Nubis lists its codecs with
`set_codec_preferences` before `create_offer` (webrtc-rs narrows a transceiver to its track's codec otherwise).
Chromium sends the first codec of the other side's description that it supports, so where Vox Nubis offers,
Chromium sends Vox Nubis's best (AV1 on the Arrow Lake), and where Chromium offers, an answer keeps Chromium's order
(VP8 first) and Chromium sends VP8 while Vox Nubis sends its best: each direction may differ, and each side decodes
what it gets (*verified* with Talk's web client in Chromium 156: AV1 both ways in a mesh by default; with one codec
forced, that codec from Vox Nubis and VP8 or the same codec back).
Every exactly matching codec is negotiated on the first description, VP8 included, so moving a connection to VP8
needs no new negotiation.

**Through the HPB:** Janus forwards and never transcodes, so a publisher's one codec is what every subscriber gets.
nextcloud-spreed-signaling has no codec setting of its own; a client asks for its stream's codecs in the publisher
offer's message (`videocodec`, `audiocodec`, `vp9profile`, `h264profile`, `bitrate` beside `type: offer`, with the
server's `offer-codecs` feature), and the server creates the stream's Janus room with them. Without them Janus uses
its default, **VP8 alone** (Opus for audio): what a real server does, since Talk's web client asks for none. So by
default Vox Nubis publishes VP8, as everyone else does, and every subscriber, Talk's web and mobile clients
included, can receive it; a subscriber connection offers everything Vox Nubis decodes, and takes what the publisher
sent. With `VOX_NUBIS_CODECS` it asks for its sent list (`videocodec=av1,vp8`), and Janus answers with the first it
allows. The lab's browser peer can ask the same (`--codecs`), so the lab tests more than VP8; a real server stays at
VP8.

**Encoder ladder** (`vox_call::video::sender::VideoSource`, one for the camera and one for the screen): an encoder
per codec in use, on the best rung, shared by every connection sending that codec; one no connection takes any more
is dropped. A new encoder, a new size, a picture loss indication or a full intra request (`ccm fir`) from any
connection on it, or a connection new to it, makes a keyframe.
- **The platform's encoders** through `vox_call::video::EncoderFactory` (Linux: `vox_linux::encoder::GstEncoder`,
  I420 into an `appsrc`, through `videoconvert`, the encoder and `av1parse` or `h264parse`, out of an `appsink`):
  constant bit rate, no B-frames, one reference frame, a keyframe at least every two seconds, the fastest preset,
  each frame handed over as it is done (zero frames of delay on `vaav1enc`, `vavp9enc`, `av1enc` and `openh264enc`).
  A keyframe is asked for with GStreamer's force-key-unit event. RTP payloading is webrtc-rs's (AV1, H.264
  packetization mode 1, VP8), and VP9 is our own non-flexible payloader (picture ids, the inter-picture bit, the
  scalability structure on keyframes, RFC 9628), as webrtc-rs's marks every frame as independent and a receiver
  could not tell a lost reference.
- **`vavp9enc`'s two faults** (GStreamer 1.28, Intel's iHD driver): with golden frame groups of one it fails every
  frame after a few seconds on a live stream, and after a keyframe forced mid-stream it fails from the eighth frame
  on. It runs with its default groups, and is made anew for a keyframe (in a few milliseconds).
- **Bit rate** (`sender::BitrateControl`, pure): the least of the ceiling (800 kbit/s for the camera, 1500 for a
  screen), the lowest REMB of the connections on the encoder, and an estimate from their receiver reports' loss
  (above 10 %: lowered by half the loss; below 2 %: raised by 8 %), never under 150 kbit/s. It changes the encoder
  at most once a second and by 10 % or more, live where the encoder allows. An interceptor reads PLI, FIR, REMB and
  report blocks for the call's video from the RTCP each connection receives.
- **Falling back:** an encoder that fails (an error, nothing for 30 frames in a row, a GPU gone) is replaced at once.
  In a mesh its connections move to the next codec they negotiated, VP8 at the latest, which needs no new
  negotiation; a codec given up stays given up for the call. A publisher to the HPB cannot move (its one codec is
  what the subscribers get), so it takes the software encoder of the same codec (libvpx's VP9, `av1enc`, OpenH264)
  instead. Each failure is a warning in the call's log. `VOX_NUBIS_FAIL_HARDWARE_ENCODER=<seconds>` makes every
  hardware encoder fail that long after the first hardware frame, to check it (*verified*: AV1 in a mesh moved to VP8,
  through the HPB to `av1enc`, the picture going on each time).

**Decoding received video** (`vox_linux::video::GstDecoder`, through `vox_call::video::DecoderFactory`), per codec:
1. **The GPU to dmabufs,** through the probe's decoder (`vavp8dec`, `vavp9dec`, `vaav1dec`), when it hands over
   dmabufs in a format GTK imports (`gdk::Display::dmabuf_formats`). webrtc-rs still depacketizes RTP; each frame
   goes into an `appsrc` (through `vp9parse`, `av1parse` or `h264parse`) and its picture comes out of an `appsink`
   as a dmabuf. Its pictures cross the core as `Picture::Native`, opaque to it, so `vox-call` stays free of
   GStreamer. A VP8 keyframe's size (in its first ten bytes) sets the decoder's caps, as GStreamer's VP8 decoders
   want them.
2. **The GPU to memory,** for AV1 and H.264 where the dmabufs are not importable: their software decoders cost more
   than the copy.
3. **Software:** libvpx for VP8 and VP9, to I420 in memory; for AV1 dav1d (one frame of delay at most), else
   libaom's `av1dec`; OpenH264 for H.264. NVIDIA's decoders hand over CUDA or system memory rather than dmabufs, so there VP8 and VP9 stay in
   libvpx: decoding them is cheap, and copying the picture back would cost what it saves.

Decoding is synchronous (the frame in, its picture waited for), so a failure is known at once: the stream waits for
a keyframe and asks for one, and after three failures on the GPU the software rung takes the stream over. A frame
after a lost one is never decoded (it would come out garbled): the stream waits for the next keyframe and asks for
it. webrtc-rs's NACK interceptors retransmit lost packets first, so at 20 % loss every picture between two Vox Nubis
still arrives with its colours (*verified* in the lab, each codec in software).

**Logged:** the probe's table as the window starts; per call, the codecs offered ("offered: sending AV1, VP9, VP8;
receiving ..."); per stream, once and on every change, its codec and its encoder or decoder and rung ("sending AV1
to ... encoded by vaav1enc (hardware)").

**Drawing a picture** (`vox-nubis`, `video.rs`), per picture:
1. **A dmabuf texture** (`gdk::DmabufTexture`, GTK 4.14): a hardware-decoded picture goes to GTK as it is and never
   comes back to the CPU (zero copy). GStreamer's buffer is kept until GTK releases the texture.
2. **A YUV texture** (GTK 4.20 and newer): an I420 picture (libvpx's, or the camera's) goes to GTK in the planar
   `GDK_MEMORY_G8_B8_R8_420` format, and GTK converts it to RGB on the GPU. GTK 4.20 added the YUV memory formats
   and the per-plane layout calls (`gdk_memory_texture_builder_set_stride_for_plane`, `_set_offset`); 4.18, the
   tarball's floor, has neither, so the window checks the running GTK's version and looks the two calls up at run
   time rather than linking them (a Rust program binds every symbol as it loads, "Packaging").
3. **RGB from the CPU:** I420 to RGBX with SIMD (`yuvutils-rs`, which picks AVX2, SSE4.1 or NEON at run time), four
   bytes a pixel, which every renderer uploads without a second conversion (three-byte RGB is rarely a format Vulkan
   drivers sample, and GTK would convert it again).

All three draw BT.601 limited range, VP8's colours (RFC 6386), with the colour state given to GTK (CICP: BT.709
primaries, sRGB transfer, BT.601 matrix, narrow range), so the rungs look alike; a test draws colour bars through
each rung GTK and the machine have with GTK's GL renderer and compares them. Tiles take at most 20 pictures a
second: each drawn picture costs a frame of the window's.
- **Not chosen: GStreamer's `gtk4paintablesink`** (gst-plugins-rs), which does the dmabuf import itself: the decoded
  pictures would have to stay inside a GStreamer pipeline per tile, around the core's decoding and keyframe
  requests, and it is not packaged everywhere the tarball runs.
- **Not chosen: libyuv,** Google's C++ library, as a system library the tarball would need or carry; `yuvutils-rs`
  is pure Rust with the same runtime SIMD choice.

**The camera:** what it sends decides how it is asked (`media::plans`). Its device's caps list its modes, each a
format, a size and rates, MJPEG and H.264 beside raw: many USB cameras send raw only at small sizes or a few frames a
second (USB 2's bandwidth), and some nothing raw at all (the maintainer's Insta360 Link 2: MJPEG and H.264 alone, from
720p to 4K). One mode is chosen to send 640x360, by in turn: a smooth rate (24 a second or more, then 15); a height of
360 or more, scaled down, never up; raw over MJPEG over H.264 (nothing to decode); 640x360 itself; the 16:9 shape;
the smallest such size (720p MJPEG, never 4K decoded to send 360 lines); I420 and NV12 (nothing to convert), and a
grey picture last. Its rate is the fastest up to 30 (29.97 too), so a camera that offers 60 is not decoded at 60 to
drop half, and a variable rate is left to the camera. That mode alone is asked for; should it be refused, each kind
the camera sends is asked loosely, and where nothing says what it sends (the portal's default camera, a device with no
caps), raw, then MJPEG, then H.264, loosely (the size sent, then 720p, then up to 1080 lines). MJPEG is decoded by
`jpegdec`, which drops a broken picture (a USB camera sends one now and then) rather than stopping, or by `vajpegdec`
where the probe decoded a 4:2:2 JPEG with it; H.264 by the probe's decoder, the software one on the CPU's path. The
picture is scaled to 360 pixels high with square pixels, so its width follows its own shape (480 for 4:3), and its
planes are packed without GStreamer's row padding, a size made even.
- **Not chosen: raw alone:** a camera with no raw format does not start ("no more input formats", not
  negotiated).
- **Not chosen: `decodebin`** to decode whatever comes: it plugs decoders by their rank, not by what the probe found
  working here, and hides which path runs.
- **Not chosen: a fixed 640x360,** which squashed a camera of another shape, and showed it squashed or cut in one's
  own preview.

**A camera that does not start says so.** `media::camera_from` returns once the first picture came, or with what
kept it: nothing it sends can be read (every plan refused), the camera in use by another program (its error says
busy), or no picture in 8 seconds. A running camera reports its pipeline's error or the end of its stream
(`Running::trouble`: unplugged, taken), and the window's thread takes 6 seconds without a picture as stopped too. The
call's status line and the sheet before joining say it in plain words the person can act on ("The camera is in use by
another app", "The camera stopped: it may have been unplugged"), the camera's button turns off in the call, and the
log has GStreamer's error. A failed pipeline is stopped on a thread of its own: PipeWire's source that lost its camera
takes half a minute to stop.

What is left to convert goes
to `vapostproc`, VA-API's scaler and converter, where the probe found it working, else to `videoconvert` and
`videoscale` on the CPU, and to them too when `vapostproc` refuses the camera (no picture or an error in its first
three seconds). One's own tile draws the camera's I420 through the same drawing ladder, so where GTK takes YUV the
preview costs no second conversion. A shared screen is scaled the same way, without the size preference (a
compositor asked for another size could crop it).

**The observed case: Intel Core Ultra 5 235 (Arrow Lake), Fedora 45's iHD driver 26.3.5** (`libva-intel-media-driver`;
the same driver in the Fedora 44 toolbox), GStreamer 1.28. VA-API offers VP8 decode; VP9 and AV1 decode and encode;
no H.264 or HEVC, which Fedora's build of the driver leaves out (and Fedora's Mesa leaves H.264 out for AMD). The
probe there: VP8, VP9 and AV1 decode on the GPU to dmabufs in `NV12:0x0100000000000009`, which GTK imports; VP9 and
AV1 encode on the GPU (`vavp9enc`, `vaav1enc`; the plugin has no low-power VP9 or AV1 encoder for it); H.264 in
OpenH264 where installed; `vapostproc` fails to open (`vaCreateContext` refused), so the camera converts on the CPU.
So the Arrow Lake sends AV1 (`vaav1enc`), then VP9 (`vavp9enc`), then VP8 (libvpx), receives VP8, VP9 and AV1 on
the GPU as dmabuf textures and H.264 in OpenH264. The GNOME lab VM, with no GPU, is the no-hardware case: it sends
VP8 alone (libvpx), decodes VP9 and AV1 in software (libaom's `av1dec`, as it has no dav1d) and no H.264 (no
OpenH264), YUV textures (its GTK is 4.22), the CPU's camera conversion (*verified*: VP8 sent to Talk's web client,
its AV1 received).

**Expected elsewhere** (expected from what the drivers advertise, not checked here): Intel Core Ultra Series 3
(Panther Lake, Xe3), Series 2 (Lunar Lake's Xe2, Arrow Lake) and Series 1 (Meteor Lake): AV1, VP9 and H.264 decode
and encode in hardware where the driver allows, VP8 decode. Intel's 11th to 14th generations (Tiger Lake to Raptor
Lake): AV1 decode only, VP9 and H.264 both ways. AMD RDNA3 and newer: AV1 encode too. NVIDIA: through `nvcodec`.
Anything else: software.

**What it needs, and the Flatpak:** the hardware rungs need GStreamer's `va` plugin (Fedora's
`gstreamer1-plugins-bad-free`, Debian's and Ubuntu's `gstreamer1.0-plugins-bad`) and a VA-API driver (Intel's
`libva-intel-media-driver`, Mesa's for AMD), GTK 4.14 for dmabuf textures and 4.20 for YUV ones. None is linked: the
tarball and the casks depend on none, and a system without them takes the lower rungs. The window links
`gstreamer-video` and `gstreamer-allocators` (GStreamer 1.24 for DMA_DRM caps; GStreamer's base plugins, already
needed for the camera). The software encoders and decoders beyond libvpx (libaom's `av1enc`, dav1d, OpenH264,
GStreamer's libvpx elements) are optional too: a codec without them is neither offered for receiving nor used as
a fallback. **Flatpak impact:** none to the manifest. The GNOME runtime's GStreamer has the `va` plugin and the
parsers, `--device=dri` is already granted, and the drivers come from the runtime's extensions (Intel's in
`org.freedesktop.Platform.VAAPI.Intel`, Mesa's in the GL extension), as does OpenH264
(`org.freedesktop.Platform.openh264`); not yet checked in a Flatpak.

## Linux

Two crates, as Verso splits its own: `vox-linux` holds what Linux needs without a toolkit, and `vox-nubis` is the GTK
4 and libadwaita window over it and the shared core (DESIGN.md, "The GNOME interface").

- **The keyring** through `oo7` (the Secret Service; the Secret portal in a Flatpak), as Verso does. A file at mode
  0600 stands in where no keyring answers (`VOX_NUBIS_CREDENTIAL_FILE`): a headless lab session, a bare window
  manager.
- **Files** under the XDG folders: the account and settings, written whole and renamed into place, and each
  account's two database files ("The store"), which hold drafts and the outbox (PRINCIPLES.md, 1). The drafts are also kept in memory per account
  (`vox_linux::store::Store::draft`, read from the folder the first time a row asks), so the list's rows show them
  without reading a file per row.
- **Media through GStreamer** (`vox_linux::media`): the microphone and speakers through GStreamer's `auto` elements,
  so PipeWire or PulseAudio, the system's default devices and its own echo cancellation where set up (the call then skips AEC3, "Audio"); devices by
  name from GStreamer's device monitor, a chosen microphone or speakers opened through the sound server by the
  node's name (`pulsesrc`, `pulsesink`); the camera as I420 360 pixels high in its own shape, asked for one of the
  modes it lists, raw, MJPEG or H.264, and decoded and converted on the GPU where that works ("Video efficiency"), its
  pixels taken as square (a camera through PipeWire says 1/2147483647, as a screen does, which the scaler cannot work
  with). A thread per call moves 10 ms frames between GStreamer and the call, paced by the microphone; GTK never
  carries audio. GStreamer is GNOME's own media stack, in every desktop install, and what a Flatpak's runtime has.
  - **The cameras offered** (`media::cameras`) are PipeWire's alone where its device provider lists any, asked by
    itself: PipeWire owns the cameras (programs share one through it), names them, and its provider already hides
    V4L2's view of them. Without PipeWire's, every provider's (V4L2's, libcamera's), a USB camera both list offered
    once, as V4L2's (by its vendor and product). An infrared camera (grey pictures alone, for face sign-in), whose
    picture nobody means to send, is offered only where there is no other. A name that is a path or an id gives way
    to one from the device's properties, and cameras of one name are numbered "(2)" on, in the order of where they
    are plugged in, so a choice kept by name (the setting) finds the same camera again. The system's default is
    PipeWire's default camera (`default.video.source`) among them, else the first; with none, "No camera found".
    `examples/cameras.rs` prints what is offered and how each would be asked.
  - **Not chosen: GStreamer's libcamera provider beside PipeWire's:** it listed a USB camera PipeWire already
    offered a second time, named by libcamera's id (`\_SB_.PCI0...-2e1a:4c04`), and started libcamera's camera
    manager each time the menus were filled. A laptop's MIPI camera, which needs libcamera, comes through PipeWire's
    own libcamera support where the system uses it.
  - **Not chosen: `autovideosrc`** with no camera listed: it takes PipeWire's source with no camera behind it, which
    fails only when its connection gives up, half a minute later; and with no camera at all its fallback is a test
    picture, which would go to everyone as the person's camera.
  - **Virtual cameras** (v4l2loopback, OBS's) are offered where PipeWire lists them, as V4L2 nodes; PipeWire lists a
    loopback device only once something feeds it (one with nothing behind it has no capture format).
  - **The sound server's devices keep their own timing:** a live pipeline takes the system's clock (an audio sink or
    source offers its own only once its device is open), and `pulsesink` and `pulsesrc` follow a clock not their own
    by moving their stream 20 ms at a time when the two drift apart. Each such move stepped the echo's delay by 20 to
    40 ms in the lab, and AEC3 then let the echo through for three to four seconds while it found the new delay. So
    every element with a `slave-method` (those inside `autoaudiosink` and `autoaudiosrc` too) is set to `none`: the
    device plays and records at its own pace, and PipeWire runs a call's speakers and microphone in one graph on one
    clock, so the delay between them holds.
  - **The speakers play each frame as it comes,** not at the time its stamp names: `sync` off on the audio sink, its
    buffer at the sound server 60 ms, and at most 40 ms waiting in its `appsrc`, the oldest dropped past that. The
    frames are stamped from the microphone's samples, and a synced sink holds each until the system's clock reaches
    its stamp; every sound card's clock is some parts per million off the system's. A microphone slower than the
    system's clock fell behind for good: in the lab, at 2000 ppm, every frame came too late after 25 s and the
    speakers stayed silent for the rest of the call (at 50 ppm it would be half an hour in). One faster made the
    delay grow without end (112 to 142 ms in 40 s at 1000 ppm, 368 ms at 3000). Unsynced, at 2000 ppm slower the
    delay from a frame to its sound swings between 31 and 41 ms, at 3000 ppm faster it stays within 61 to 81 ms, and
    the echo's delay moves 10 ms at a time, which AEC3 follows ("Audio": after a 10 ms step it keeps 35 dB in its worst second).
    `linux/vox-linux/examples/speaker-drift.rs` plays clicks with a set drift and measures each one's delay.
  - **Not chosen: a chosen microphone through `pipewiresrc`,** the element the device monitor hands out: two
    `pipewiresrc` in one process share one PipeWire connection, and the camera's starting while the microphone's
    negotiates deadlocked GStreamer's PipeWire plugin in the lab (PipeWire 1.6, GStreamer 1.28), so the camera keeps
    `pipewiresrc` to itself. The system's default already went through the sound server (`autoaudiosrc` ranks
    `pulsesrc` first).
  - **Not chosen: cpal** (no camera, and an ALSA path below PipeWire), **PipeWire directly** (`pipewire-rs`: bindings
    to build and its own loop, for what GStreamer already gives over PipeWire).
- **The window's work runs on a tokio runtime** and GTK awaits the results on its loop (`tasks::run`, Verso's
  pattern). An open conversation has one task that owns its `ChatSession` and runs the view's commands one at a time
  (its sends, edits and reactions go to the store's messages lane, which uploads a file beside the lane's other
  work, `sending::Upload`); a second that waits for new messages, and a third that holds the chat's signaling session for typing; the view
  draws snapshots and reuses a row while it is unchanged. The timeline is a `GtkListView` whose model holds rows
  (`message::RowObject`, a `glib::BoxedAnyObject` with what the row shows, its plan); a row's widget is built the
  first time a list item binds it and kept with the row, the list item moving it into a box of its own, so only the
  rows that come into view are built, measured and drawn, and a picture's or a link's preview is fetched only for a
  row built (PRINCIPLES.md, 14). Rows are looked up by a key and a fingerprint of what they show, so an unchanged row
  keeps its object, its widget and its item across snapshots; a row whose message changed (a reaction, an edit)
  keeps its object and its item too, its widget made again inside the item, so the list keeps its place (a new item
  there made the view move by about the row's height). A row that changes its key in place (a pending message
  once sent, a run of pictures with one gone) keeps its object as well: each row dropped is paired with the row that
  takes its place (`vox_core::timeline::replacements`). A row with a menu open on it is made again once the menu
  closes, as removing its widget closes the menu; a row that had the keyboard's focus gives it to its item. While a
  menu is open in the timeline, the view does not follow the foot. The scroll to the "New Messages" line and to an
  anchor finds the row in the list when it runs, as the server's snapshot can replace the cached one between the two.
  The command task notes when each of the person's own changes (edit, delete, reaction, pin) was answered; a page
  of new messages received before that answer does not change those messages (`Timeline::apply_new_keeping`), so
  an older answer cannot undo a newer change. A gap's row asks for its page when it comes within
  half a view: a gap in the view's upper half fills from the run below it, one in the lower half from the run above,
  and the view keeps the distance from the scroll range's other end (its foot or its top) through the page, so the
  messages being read stay still. A snapshot changes the model only where rows differ (`vox_core::timeline::splices`:
  the longest run of rows both have in order stays, the rest is removed and inserted), so the items of the rows that
  stay are never rebuilt and keep the keyboard's focus, a screen reader's place and an open menu; replacing the whole
  model would rebuild every item on each new message. A row's state mark (sent, read) changes in place,
  outside the row's fingerprint, so a read receipt rebuilds nothing. Each row is as tall as its natural height at
  the list's width (`vscroll-policy` natural), and nothing in a row whose height depends on its width (a bubble, a
  wrapping line) is aligned to a side directly: it sits in a `ShrinkBin`, aligned in its place, whose width never
  depends on a height. GTK gives a widget that is not `Fill` its natural width for the height it is allocated, and a
  box's minimum height for a width counts on its children taking all that width, while a list view's rows get their
  minimum height by default; either way a bubble was laid out narrower than it was measured, its text wrapped into
  more lines, and it drew over the next row. The view follows the foot while it is there (within 40 pixels): the
  list settling its rows' heights can lower the scroll value, so only a move up within moments of the person's own
  scrolling, click or key on the timeline lets go. Sending a message or a file brings it to the foot.
- **A conversation's details live in a panel beside it** (`details.rs`, DESIGN.md, "The conversation details"):
  its participants, shared items and settings, in one `AdwNavigationView` inside an `AdwOverlaySplitView` that the
  conversation's view owns, so the view's actions (the picture viewer, a poll) and the conversation list's refresh
  reach it the way they reach the timeline. One's own settings in the conversation (notifications, calls,
  important, sensitive) and Delete are intents (`Window::act`, "The store"), shown at once; the conversation's own
  settings are sent as they change, and the conversation the server answers with goes into the window's list at once
  (`Window::apply_conversation`, `AccountDriver::answer`), or the store fetches it alone where the answer is not one,
  as the list is where every other part of the window learns of a change. A list asked for before that change is
  applied with the change kept, so a refresh already on its way does not undo it; a refresh asked for while one runs
  follows it. The same holds for every change made in the
  window: a conversation made here stays in the list (and open), one left or deleted here stays out of it, and one
  marked read or unread keeps that count. Within the panel, the participants and the call bar's count show only
  the answer last asked for, and so do the account's status and the capabilities, so an answer that left before a
  change and arrives after it does not put the old state back. The panel's breakpoint
  is its own (an `AdwBreakpointBin` around the split view), as its width depends on the conversation's, not the
  window's. No Flatpak impact.
  - **Not chosen: dialogs** for participants and for settings: the same list lived in both, shared
    items had no place, and a modal settings dialog opened with the name's field focused and its text selected, so
    a stray key renamed the conversation.
- **Updates:** while an account is signed in, the account's driver runs its `vox_core::updates::Updates` ("The
  account's driver"): a notification event fetches the notifications, whose diff has the store fetch the
  conversations it names ("The store", targeted refresh), and an activity event and the timer fetch the list. A list
  asked for while one is on its way follows it. `GNetworkMonitor` says when the network is down or back. Signing
  out, or the server refusing the sign-in, ends the task at its next fetch.
- **The call controls follow this client's own call** (`vox_core::calls::CallControls`, pure and unit-tested, in the
  app's call manager, "The store"), not the
  conversation list: the list's `hasCall` comes every 10 seconds and says whether anyone is in a call, not whether this
  client is, nor how far its joining has come. The header's buttons, the call window and an incoming call's Join all go
  through one state, with one call at a time (starting another conversation's call hangs this one up, as two calls would
  fight over the microphone and the speakers). Every call has a generation, and what arrives later (the join's answer,
  its failure, its end, its window closing) names its generation, so an answer that comes after the person hung up or
  started again is stale: a join that comes through then is left at once. Hanging up is local first (the media stops and
  the window closes at once), then the server is told with a deadline over the call's own Nextcloud session, kept until
  the server confirms. One leave goes, the call's own (`Call::leave_answered`: `DELETE call`, then the HPB's goodbye and
  the conversation's session), whose answer the app waits for (`AccountDriver::leave_through_call`), on Quit too: Talk
  posts "left the call" for every leave that finds the session still in the call (it does not check that the change is
  one), so a second leave sent beside it would show the line twice (*verified* in the lab, Talk 25). A call that had
  ended already answers nothing, and the server is then told directly, after its session went. An unconfirmed leave is
  told again at each refresh of the list while that conversation still has a call, and forgotten once it has none.
  Meanwhile the leave keeps the session's id (`Call::nextcloud_session`, the HPB's newest), and the call bar's count
  leaves that session out (`CallControls::sessions_left_behind`, `vox_core::calls::people_in_call_but`). The person
  hears of it once, in plain words by what failed (unreachable, no answer, refused; `vox_core::calls::LeaveFailure`),
  the request's error going to the log, and not at all when the call was over the HPB and the server could not be
  reached or did not answer: the HPB takes the session out of the call itself once its connection ends, by the call's
  goodbye or 30 seconds after it is lost (nextcloud-spreed-signaling tells Talk the session left), so the next try finds
  it gone. Talk's internal signaling sends no message when a moderator ends the call for everyone, but the long poll
  waiting then answers within about two seconds, its `usersInRoom` with every session's call flags cleared (*verified*
  in the lab, Talk 25): `vox-call` ends the call there once this session, seen in the call before, is listed out of it
  with nobody else in it (`Controller::ended_for_everyone`); the HPB says it in an event of its own. The list also ends
  a call the signaling did not: one asked for after the call came up that shows no call in its conversation. No Flatpak
  impact.
  - **Not chosen: the buttons from the list alone,** as they were: they showed a snapshot (Start while in the call,
    a failed join counted as in it until its window closed) and offered no way to leave from the conversation.
  - **Not chosen: waiting for the server before closing,** which would leave the person in a call they asked to
    leave for as long as the network takes (PRINCIPLES.md, 3).
- **A device changes during a call by starting only its own pipeline again** (`call_window`): the microphone's
  capture or the speakers' playback is dropped and opened on the chosen device by the media thread between two 10 ms
  frames, and the camera's capture the same way by the camera's thread, while the call, its connections and its
  encoders go on. The camera is scaled to the height sent in its own shape, so another camera of the same shape gives
  the encoder the same size; one of another shape gives it a new size, which the sender takes by making its encoder
  again (with a keyframe), and nothing is negotiated again. The lists come from GStreamer's device monitor (the
  cameras as "Media through GStreamer" says), read off the window's thread each time a menu opens, and the choice is Preferences' setting, so the next call
  starts with it. Flatpak impact: the microphone and speakers are listed and opened through the sound server the
  sandbox already reaches (`--socket=pulseaudio`), nothing new; the camera, as before, needs the Camera portal, which
  is not used yet ("Vox Nubis as a Flatpak").
  - **Not chosen: restarting the call's media** (or the call) on a change: the others would see this client leave
    and join, for what one pipeline's restart does.
- **End Call for Everyone goes out on the call's own session** (`DELETE call/{token}` with `all`, from the
  `vox-call` client that joined): Talk ends a call for everyone only for a moderator with a session in the
  conversation. In the lab (Talk 25) the request from a client with no session in the conversation answered 404 and
  the call went on; from a session in the conversation it ended the call (200), in the call or not. The window's End
  Call for Everyone ended the call with a browser peer in it, with and without the HPB.
  The main client's session is the open conversation's, which may be closed or another, so the call's own is the one
  sure to be there. The window closes first, as for Leave; when ending fails, the call is left the usual way and a
  toast says it goes on for the others. No Flatpak impact.
  - **Not chosen: ending it after leaving,** which would need a session the call no longer has.
- **The call window's layout is decided in the core** (`vox_core::call_layout`, pure and unit-tested), so the Mac's
  window lays its tiles out by the same rules: what is on the stage, the order of the grid and the strip, the grid's
  pages, what is hidden, where the strip goes, and the video layer each tile asks for. The apps keep a
  `LayoutState` per call, tell it what the person does (a click, a pin, the next share, a page, a share in a window
  of its own), feed it the tiles (their kind, camera, speaking, and when each last started speaking) and draw the
  `Arrangement` it gives. Microsoft Teams' meeting views are the bar (the maintainer's choice, 2026-12):
  - **The chosen layout holds** (Grid or Speaker View), whatever the number of people, and is kept per conversation
    with the participants hidden (`Remembered`, a small file per conversation beside the drafts). A shared screen
    takes the stage while it is shared without touching the choice, so the grid comes back when the share ends. A
    tile clicked goes over everything, a share too, until clicked again.
  - **Pages of sixteen,** four by four, past which a face cannot be read on a laptop. The grid's order is the one last
    shown, and the first page changes only to take in someone more relevant than one on it (speaking, then spoke in
    the last 30 seconds, then a camera on, over none of these), one swap at a time, so a call of twenty does not
    reshuffle with every word.
  - **The strip's side** is whichever leaves a 16:9 picture on the stage the larger, from the stage's size (a drawing
    area over the stage reports it on GNOME), so a wide window puts it beside and a narrow one below, unless the
    setting fixes it.
  - **Several shares:** the newest on the stage, the others first in the strip, and a key to go through them.
  - **Who speaks** comes from the speaking the call reports anyway (the status channel, or the level the audio
    pipeline reads for those who do not tell it), so the layout adds no audio work, and a tile moves only when its
    place changes, so its picture never blinks.
  No Flatpak impact.
  - **Not chosen: switching to the speaker view by itself** from a number of tiles or on a share (the layout before):
    the person's choice was taken from under them, and coming back from a share left them in another layout than
    they chose.
  - **Not chosen: a "+N" tile** for those past the page: pages let everyone be reached, as a "+N" with a list would
    not show their video.
  - **Not chosen: shares side by side:** each half is too small to read on a laptop's screen; one on the stage and
    the others a click or a key away reads better.
  - **Not chosen: a spotlight for everyone:** Talk has no such state, so a pin is for oneself.
- **The call basics from Teams are decided in the core** (`vox_core::call_basics`, pure and unit-tested), so the Mac
  follows the same rules; the apps draw them and feed them the time.
  - **The sheet before joining** (`shows_sheet`, `JoinChoices`): when starting or joining, not when answering a ring
    (the caller waits, and the ring already asked) nor when breakout rooms move the call; always where consent is
    asked. `vox_core::calls` has its phase (`Phase::BeforeJoining`), so a second Start brings the open window
    forward rather than a second sheet. The devices are the app's settings (shared with Preferences and the call's
    menus); muted and the camera are for one call. The preview's microphone and camera run in the app (GStreamer on
    Linux) only while the sheet is open, and stop as it closes. In a Flatpak the preview asks the
    Camera portal, as the call would; no new permission.
  - **"You are muted"** (`MutedNotice`): the capture pipeline still reads the level while muted (nothing is encoded
    or sent from it) and runs a second `SpeakingDetector` on it; the call reports `CallEvent::SpeakingWhileMuted`.
    The notice shows after 2 s of speech, not within 3 s of muting, hides 4 s after the speech, comes back at most
    once a minute and not for five minutes after it is dismissed: a cough or a word to someone in the room does not
    bring it.
  - **Raised hands in order** (`RaisedHands`): Talk's `raiseHand` signaling carries `timestamp` (the raiser's
    `Date.now()`); `vox-call` keeps the first one while the hand stays up (Talk's clients send it again to latecomers)
    and the order is by it, else by when this client saw the hand. Clocks that differ between machines can swap two
    hands raised within the same second; the order seen would be no better.
  - **A toast for a raised hand** (`HandToast`): it compares each update of the others' raised hands with the
    last, so a hand already up when the call's first participants arrive, or one Talk sends again to latecomers, is
    not said; one whose `timestamp` is before this client joined is not said either. Hands within 5 s of the last one
    said grow the toast showing (its title changed) rather than stack toasts, as a room raising hands together would.
  - **Push to talk** (`PushToTalk`): Space held unmutes only what was muted, and lets go mutes again; a key up lost
    to another window is covered by letting go when the window loses the focus. Space, as Talk's web client has it:
    not one of the call's other keys, and no text field in the call window takes it. Its key controller runs in the
    capture phase, so a focused button does not take Space while it is on; a preference turns it off.
  - **While sharing, the call shrinks** (`Shared`, and `LayoutState::compact`, which shows one tile: the one on the
    stage, else a share, the pinned or whoever speaks): GNOME keeps no window above others for an app, so the call
    window itself gets small (400 by 400) and comes back to its size, maximized or full screen as it was. The
    ScreenCast portal's stream says whether a monitor or a window is shared, not which window; the session's
    `Closed` signal tells when GNOME's own stop in the top bar ended it. No new portal or permission.
  - **The portal names the app** (`vox_linux::portal`): outside a sandbox the portal knows a program's app ID only
    from a systemd scope named for it, which GNOME's launcher makes and a terminal does not, so its dialog said "An
    app wants to share your screen", even with the desktop file installed. The app registers its ID with
    `org.freedesktop.host.portal.Registry` (xdg-desktop-portal 1.19 and later, through `ashpd`) before its first
    portal call, which must come first on the connection; GNOME then names it from the desktop file. In a Flatpak,
    and where the portal is older, it does nothing.
  - **Not chosen: a window kept on top while sharing** (the Mac's mini window): Wayland gives an app no such window
    on GNOME.
  - **Not chosen: remembering Join Muted:** a call that starts muted because the last one did is a surprise, and
    GNOME keeps such choices in Preferences rather than as hidden state.
- **Each tile asks the HPB's media server for the video its size needs** (`Call::receive`, Talk's `selectStream`
  to the publisher's session with the receiving connection's sid): a simulcast layer where the HPB has `simulcast`
  (the stage and a grid of up to four the largest, up to nine the middle one, the rest and the strip the smallest at
  a lower picture rate), and no video at all for a tile not shown where it has `update-sdp` (another page of the grid,
  a participant hidden). Talk's web client publishes three layers through the HPB, so a grid of sixteen decodes
  sixteen small pictures rather than sixteen large ones (PRINCIPLES.md, 14). The
  call remembers what each connection should bring and asks again when a connection is made anew; in a mesh there is
  nothing to choose. Vox Nubis's own publisher sends one layer (ROADMAP.md, "SVC and simulcast"). No Flatpak impact.
- **Reactions float as libadwaita animations** (`adw::TimedAnimation` on a `GtkFixed` over the stage, which lets
  clicks through): each runs four seconds and is gone, at most twelve at once, so nothing is drawn while no
  reaction floats, and an animation is skipped where animations are off (the reaction then shows still) or the window
  is not shown. No Flatpak impact.
- **An incoming call while Vox Nubis has the focus is a dialog of the window's own** (`incoming_call`), as GNOME shows
  no banner for the app in front, so the notification alone is a sound and a small icon in a row. It lives as long as
  the call rings (`sounds`, which rings silently when the sound is off so the end is the same), so whatever stops the
  ring (joined here, Talk's ring state answered elsewhere, the list showing the call over, 45 seconds)
  closes it. No Flatpak impact.
  - **Not chosen: a bar across the window** instead: a call is the one event that should interrupt, and a dialog
    holds the keyboard where a bar would leave Enter to the composer; with Dismiss focused, a stray Enter dismisses
    rather than joins.
- **The call bar's count is the call's participants** (`GET call/{token}`, people by actor), fetched when it shows and
  with the list's refreshes while it shows, at most every 10 seconds; the list's `hasCall` says only that a call is
  on. A call's tiles are named from the conversation's participants (`GET room/{token}/participants`, by session and
  by user), asked when someone in the call is not named yet, at most every 5 seconds: the call's own messages carry
  only the name a client tells, which a client that has not told yet, or tells its login, leaves wrong. No Flatpak
  impact.
- **Running in the background** (DESIGN.md, "Running in the background"): closing the window hides it, and the app
  holds itself running (GApplication's hold), so its updates keep notifying and ringing. **On by default** (Run in
  Background): a chat and call app that a window's close button quits loses the calls of everyone who closed it by
  habit. Quitting stays explicit and easy (Ctrl+Q,
  the account menu's Quit, the top bar icon's). The setting's key is `keepRunning`: the earlier `runInBackground` was
  written `false` into every settings file as the default, whether or not anyone chose it, so it is not read.
  - **Nothing runs for a window nobody sees** (PRINCIPLES.md, 14): the open conversation's view closes with the
    window (its waiting for messages and its typing session end), and opens again when the window shows; what stays is
    what notifications need, the list's updates (Client Push, or its timers) and the status heartbeat every 5 minutes.
  - **Answering with the window closed:** the incoming call's notification is urgent, so GNOME shows it as a banner
    even on Do Not Disturb, with the ring as before (`sounds`, silent where the person's choice and status say);
    Answer opens the call's window alone (`Window::join_call`), and Decline stops that ring. Answer with Video is a
    button of the notification too, between them: GNOME Shell shows up to three buttons on a notification and drops
    the rest (`MAX_NOTIFICATION_BUTTONS`, *verified* in GNOME Shell 50), so all three fit, and answering with the
    camera on does not need the window.
    - **Not chosen: Answer with Video in the top bar icon's menu or the dialog alone,** which a person answering from
      the banner would not see.
    - **On KDE Plasma** (*verified* in Plasma 6.8, Fedora Kinoite 45), outside a sandbox, GLib sends notifications
      to Plasma's own server (`org.freedesktop.Notifications`), as no `org.gtk.Notifications` runs there: the
      urgent one is critical, with all three buttons, and each button's action reaches the app with the window open
      or closed. GLib's backend for it heads the popup with the application name (`glib::set_application_name`,
      else the binary's) and passes on a picture only as a file or an icon name, so the conversation's picture is
      written to the cache folder and given as that file (`util::notification_icon`); GNOME and the portal take it
      as bytes. Plasma shows its popup also while the app has the focus, so the window's dialog withdraws it, as on
      GNOME.
      - **In the Flatpak on Plasma** (*verified* in Plasma 6.8.4, Kinoite 45), GLib goes through the notification
        portal, and Plasma's portal shows an urgent notification as a normal popup that hides after about 10 s while
        the call rings on (ROADMAP.md has the bug report). So there a ringing call's notification goes straight to
        `org.freedesktop.Notifications` (`ring_notification`; the sandbox may talk to it, "Vox Nubis as a Flatpak"),
        as GLib sends it outside a sandbox: urgency 2, the three buttons and a click as actions, the conversation's
        picture as `image-data` (no file for Plasma to read), and the app's desktop entry. Withdrawing it is
        `CloseNotification` with the id the server gave; one withdrawn before that id comes back is closed as it
        comes. The server's `ActionInvoked` runs the app's own action with the conversation's token; with the
        `ActivationToken` before it, through the app's own `org.freedesktop.Application.ActivateAction` on the bus,
        so GTK hands the token to the window it opens and KWin brings it to the front, as the portal's activation
        does. Quitting closes the ones still shown, as their buttons would reach nothing. Should Plasma's server not
        answer, the ring goes through GLib as before. GNOME stays on the portal, which shows an urgent banner that
        stays.
        - **Messages stay on the portal** in the Flatpak on Plasma: they are not urgent, so Plasma's portal shows them
          as it should, and the portal keeps each app's notification settings and can start the app for a click
          after it quit. Only the ring needed the critical popup.
        - **Not chosen: GLib's own freedesktop.org backend** (`GNOTIFICATION_BACKEND=freedesktop`) for the whole app
          in the Flatpak on Plasma: GLib picks one backend per process, so every notification would leave the portal,
          and that backend passes a picture only as a file.
  - **The top bar icon** (`vox_linux::tray`, `tray.rs`), as Verso's tray: a StatusNotifierItem with a
    `com.canonical.dbusmenu` menu, D-Bus alone, served from the app's own process on a zbus connection of its own on
    the runtime, registered with the desktop's tray and again whenever a tray starts. The window hands it a view
    (who is signed in, the status, unread messages that alert, the call ringing, the call this client is in, the
    icon's settings) through a watch channel, so views are coalesced and nothing goes over the bus while nothing
    changes; its menu's commands come back to the window on GTK's loop. Each menu item keeps its id whatever else the
    menu holds, and says all its properties each time: GNOME's AppIndicator extension merges what it is told into what
    it knew of an id, and a reused id showed the old item's look. Its icons come from the app's own folder as files
    (`IconThemePath`; the extension does not read a folder as an icon theme), and in a Flatpak from the exported
    hicolor ones. They carry KDE's `current-color-scheme` stylesheet (`.ColorScheme-Text`, the fill
    `currentColor`): Plasma's icon loader writes the panel's text colour into it each time its colours change, so
    the icon follows a switch to Breeze Dark at once (*verified* in Plasma 6.8). An icon with a fixed fill, as
    GNOME's are drawn, is drawn in that fill on Plasma, dark on a dark panel. Plasma prefers an icon theme's copy of
    a name over `IconThemePath`'s, so an installed Flatpak's exported icons stand in for a tarball's of the same
    name. **GNOME** shows it only with the AppIndicator extension; stock GNOME has no tray and its
    guidelines want none, so there the app grid and the dash, and in a Flatpak the background apps in the quick
    settings, are the way back. KDE Plasma shows it in its system tray.
  - **Not chosen: a separate service** as Verso's tray has: Verso's tray belongs to its drive, which outlives the
    window; Vox Nubis's background work is the window's own (its session, its call), and one process that hides its
    window keeps it.
  - **Not chosen: the window's own process with no hold** (quitting on close, as GNOME's guidelines lean): calls
    would be lost again.
  - **Flatpak:** `--talk-name=org.kde.StatusNotifierWatcher` for the top bar icon (the watcher calls back the item on
    the app's own connection, which needs no name of its own); the Background portal's leave to run with no window
    open, asked at start and at each close while Run in Background is on, before the window hides: xdg-desktop-portal
    stops a sandboxed app that has no window and no leave at once, so hiding first would end it. GNOME 50 gives the
    leave without asking, and Settings, Apps (Run in Background) takes it away; a refusal turns the setting off,
    keeps the window and says closing quits. Its `SetStatus` sets the quick settings' line.

**The desktop entry and AppStream metadata** are in `linux/packaging/` (`dev.hviid.VoxNubis.desktop`,
`dev.hviid.VoxNubis.metainfo.xml`, both validated): GNOME shows an app's notifications under its desktop entry, and
software centres read the metadata, which carries the non-affiliation notice. The icon is to draw (DESIGN.md).

**The desktop's search** (`search_provider.rs`; `docs/palette.md`, section 8): GNOME Shell's search provider is an
object on the app's own connection, `org.gnome.Shell.SearchProvider2` at `/dev/hviid/VoxNubis/SearchProvider`, and
KRunner's runner another beside it, `org.kde.krunner1` at `/dev/hviid/VoxNubis/KRunner`, both answering from Go
To's folded places and what it learned (`vox_core::palette::system`, so the Mac's Spotlight could rank the same way).
- **Put on the bus before the name is taken:** the app is an `AdwApplication` subclass (`application.rs`) whose
  `dbus_register` exports the objects, as GApplication calls it before it asks for its name. A search that starts the
  app is delivered the moment the name is taken, so an object exported at `startup` would not yet be there for it.
- **Started for a search:** the D-Bus service file (`dev.hviid.VoxNubis.service`) runs `vox-nubis --search-provider`,
  which starts as `--background` does, the window made and hidden so the session signs in and fetches the list. A
  search asked before the first list waits for it, ten seconds at most, its reply held (`DBusMethodInvocation`).
  With Run in Background off the app quits after three minutes without a search while none of its windows shows, so
  a search does not leave it running against the setting; one timer, moved by each search.
  - **Not chosen: `--gapplication-service`,** GApplication's own service mode: it emits no `activate`, so the window
    and the session would not start, and the window, once made, holds the app as long as it lives anyway.
  - **Not chosen: `AutoStart=false`** in the provider's file (answering only while it runs): the provider's file is the
    same for everyone, and a search that finds nothing until the app was opened looks broken.
- **Raising the window:** `ActivateResult` carries a timestamp and no activation token, so on Wayland a window already
  shown behind another app's is not raised (GNOME says "'Vox Nubis' is ready"); a hidden one, shown, takes the focus.
  Unmapping a shown window to map it again would raise it, at the cost of its place on screen: not done.
- **Packaging:** the provider's file goes in `share/gnome-shell/search-providers`, KRunner's in
  `share/krunner/dbusplugins` and the service file in `share/dbus-1/services`, the same files in the tarball and the Flatpak (whose export writes the service's `Exec` as a
  `flatpak run`). GNOME reads providers from the system's data folders only, never `~/.local/share`, so the casks
  cannot install it. **Flatpak impact:** none asked: the app owns its own name, and calls to it come in through the
  bus proxy without a permission.

### Settings found by name

Go To finds a setting by name and opens Preferences at its row (`docs/palette.md`, "Settings rows"). The rows are
data in the core, `vox_core::settings_rows::ROWS`, a slice of `SettingRow`: a stable id (`SettingId`, whose key such
as `start-at-login` never changes once released), the page, the title in English (and KDE Plasma's where it names the
place otherwise), a few keywords as one translated text, the platforms, and when it shows (`Shown`: always, signed
in, where the server has a Talk feature, and so on). The Mac's Settings takes the same ids, with its own rows and titles
(`SettingRow::mac_title`), and `mac/check.py`'s `settings` check holds its views to the catalog. Each app decides what
`Shown` means with what it knows (Linux: `preferences::shows`).

- **Rows and catalog cannot drift:** Linux's Preferences takes each row's title from the catalog and names the row's
  widget by its id in one call (`preferences::searchable`), and a test counts the ids written in the files that
  build the rows against the catalog's Linux rows, both ways. The compiler holds every id written to one the catalog
  has.
- **Opening at a row** is the app action `preferences-row` with the id's key (`gapplication action
  dev.hviid.VoxNubis preferences-row "'push-to-talk'"`): Preferences open or come to the front, on the row's page,
  the row scrolled into view and focused (a switch or a choice itself, so Space or Enter works it; the account's row
  its Sign Out… button, which asks first; a group its checked choice or first row, never a Remove button), and lit in
  the accent colour for two seconds by a style class (`setting-found`), then faded. GTK runs no CSS transition where
  animations are off (GNOME's Reduce Animation), so the colour then comes and goes at once. The row is found by its
  widget name once its page is laid out, on a tick of the frame clock, so it works the same for a window just opened
  and one already open on another page. A row that does not show now opens its page only.

### The app icon's choice

Preferences, Appearance offers one of the app icon's four drawings for the desktop's light style (`appIcon`, `tile`
by default) and one for its dark style (`appIconDark`, `tile-night`), freely: on its tile or without it (`cloud`), by
day or by night (`-night`) (DESIGN.md, "The icon"), as Verso's App Icon offers a look for each style (Verso's
ARCHITECTURE.md, "The app icon's choice", where the alternatives below were weighed). GNOME Shell shows an
app's icon from its launcher entry, in the dash, the window switcher, the overview and the app grid, and knows the
window by its app ID, `dev.hviid.VoxNubis`, as that entry's; on Wayland a window has no icon of its own. So the choice
is made in the entry's `Icon` line (`vox_linux::app_icon`), which names the drawing of the desktop's current style: a
desktop entry has one `Icon` and no icon per style. KDE Plasma's application launcher and task manager take the
same line and show a change at once, while the app runs (*verified* in Plasma 6.8), so Preferences words the choice for
them there.
- **Two keys, a drawing each,** as Verso's `app.icon` and `app.icon_dark`: `appIcon` keeps the name and the values
  it had when one choice served both styles, and settings written then, without `appIconDark`, read it as the light
  style's drawing by night (`Store::settings`), so a person who chose the cloud keeps the cloud, deep navy in the dark
  style, and the tile stays the tile. Verso's new key started at its own default instead (Mist Night whatever look was
  chosen); here the choice was the shape, on a tile or not, which the night drawing of it keeps.
- **Following the style:** the window follows libadwaita's style (`adw::StyleManager`'s `dark`, which follows the
  desktop's colour scheme through the portal), and names that style's drawing in the entry as it starts and at each
  change, reading the choice again each time; its default icon, About and the sign-in page turn with it while open.
  With Run in Background (on by default) it runs on hidden once the window is closed, so the entry follows the style
  all day. While Vox Nubis is not running
  the entry keeps the drawing of the style it last saw: Vox Nubis has no service of its own to watch the style, as
  Verso's does. GNOME Shell takes a running app's icon from the entry as it starts, before the window
  names the other style's drawing, so after a change of style while it was closed the dash and the window switcher
  show the other style's drawing until it starts again.
- **Not chosen: keeping the entry right while Vox Nubis is closed** (PRINCIPLES.md, 14). Weighed, and each costs
  more than a drawing for one run is worth:
  - *A one-shot at login* (an XDG autostart entry naming the style's drawing, then exiting) covers only a change of
    style between sessions, while a change during one is the usual case; Start at Login covers the login already;
    and it is one more entry among the person's startup apps, left behind when the tarball's folder is deleted.
  - *A systemd path unit on dconf's database* (`~/.config/dconf/user`) wakes at every setting any app writes, not
    only the style, so it runs far more often than the style changes; it too stays behind a deleted tarball, failing
    at each write.
  - *A resident watcher,* as Verso's service, is one more process all day for a drawing.
- **The install's entry in the user's folder** (the casks' `~/.local/share/applications/dev.hviid.VoxNubis.desktop`,
  or one's own) has its `Icon` line changed and nothing else, through a file beside it renamed into place, so it is
  never missing: Homebrew fails an upgrade whose entry is gone. The tile by day is named by the name every install
  puts in the icon theme, `dev.hviid.VoxNubis`, so with it the entry is byte for byte as installed. Another drawing
  is named by the path of a copy of it in the app's data folder (`~/.local/share/vox-nubis/icons/`), made from the one
  the install carries in `share/vox-nubis/icons`, as the Caskroom's folder is one version's and goes at the next
  upgrade. The folder keeps the copies of both drawings chosen, so a change of style needs only the `Icon` line.
  Signing out leaves that folder, as the entry may name it; the casks' `zap` removes it with the rest.
- **An upgrade puts the cask's entry back,** with the tile. The window names the choice again each time it starts, so
  the choice outlives upgrades.
- **Over a system package's entry** (in `$XDG_DATA_DIRS`: Vox Nubis has no packages of its own, but a distribution
  may), it writes an entry of its own under the same name in the user's folder, which comes first: the package's with
  the `Icon` line changed, marked as Vox Nubis's by its first line, removed while it names the tile by day or once the
  package's is gone.
- **GNOME Shell keeps the icon of a running app,** and its app grid the icons it has drawn: a new choice, or a change
  of style, shows at once in a search, in the dash, the window switcher and the overview once Vox Nubis starts again,
  and in the app grid from the next login (seen in GNOME 50), as Preferences says under App Icon.
- **The window** shows the drawing of its style as its default icon (for X11), and in About and the sign-in page, by
  its name among the app's own icons, turned at once.

**Not chosen:** the drawings in the icon theme under the app icon's name, or names of their own (the casks' files,
put back at an upgrade, and the icon cache the casks make hides a file changed or added further in); an app ID per
icon (the app ID is the D-Bus name that keeps one instance and brings the sign-in back).

**Flatpak impact:** no choice. A sandboxed app cannot change the entry its Flatpak exports, so the Flatpak hides App
Icon (Appearance shows Top Bar Icon alone there), reads both choices as their defaults, and
`app_icon::apply` does nothing there. Its window, About and sign-in page show the tile, and the tile by night in the
dark style, as Verso's Flatpak shows its default look of each style: the Flatpak carries the night drawing among the
app's own icons (`/app/share/vox-nubis/icons`), and exports the tile as its icon.

### Pictures in HEIF

A phone's camera writes HEIC (HEVC pictures in a HEIF container), which Nextcloud previews only with an Imagick that
reads HEIF, and which many clients cannot show. Vox Nubis decodes it **through the system's image loading**,
GdkPixbuf on Linux (`vox-nubis`, `heif.rs`) and ImageIO on the Mac, and never with a library of its own:
- **Shown:** a HEIF picture the server has no preview of, 40 MB at most (`vox_core::pictures::heif_without_preview`),
  is fetched once into the cache, where a drag out finds it too, and decoded off the main loop at the size it is
  shown (SPEC.md, "The window"). On Linux one whose preview fails is too. On the Mac the bridge marks it
  (`FileView::decoded_here`) and its `file_picture` hands the fetched file to the app, whose ImageIO draws its
  thumbnail as it draws a server's preview.
- **Sent:** with Send Pictures Smaller on, a HEIF still picture becomes a JPEG (SPEC.md, "Attachments"). The core
  does the scaling and encoding as for every picture (`vox_core::pictures::smaller`), and takes the decoding from the
  platform's `pictures::PictureDecoder`, which returns `pictures::Decoded`, pixels already turned, so `shared/` stays
  free of HEVC and of GTK; the Mac's decoder is ImageIO (the bridge's `PictureReader`).
- **Whether the system decodes HEIC** is learned on Linux once per run, off the main loop as a conversation opens, by
  decoding a 64-pixel HEIC made for it (`probe.heic`); every Mac does. Where it cannot, a HEIC stays a file card that opens in the
  browser, and is sent as it is.

GdkPixbuf hands HEIF to glycin's `glycin-heif` (GNOME 49 and newer) or to libheif's own GdkPixbuf loader (older
systems), both over libheif, which decodes HEVC only with a plugin for it:
- **Fedora 44 and 45** ship libheif with its AV1 decoders and an FFmpeg plugin, and an FFmpeg (`libavcodec-free`)
  without HEVC, so HEIC decodes there only with RPM Fusion's `libheif-freeworld` (libde265) or
  `libavcodec-freeworld`. AVIF in HEIF decodes without them.
- **The Flatpak's runtime** (GNOME 51) has glycin's loaders and libheif, whose plugin folder is the
  `org.freedesktop.Platform.codecs-extra` extension's, with libheif's libde265 plugin, so HEIC decodes there.
- **Debian and Ubuntu** package the plugin as `libheif-plugin-libde265`.

Why GdkPixbuf: GTK links it already, so nothing is added to the tarball's floor or the casks, and the codecs are the
system's, chosen at run time. **Flatpak impact:** none; glycin runs its loaders in a sandbox of their own through
the Flatpak portal, which every sandbox may reach.
- **Not chosen: `libheif-rs` linked at build time:** the window would not start without `libheif.so.1`, and HEVC
  would still need the system's plugin. **Built in (`embedded-libheif`, with libde265):** a codec under LGPL-3.0
  and HEVC's patents inside the program, for what the system's plugin does. **libheif by `dlopen`:** the same
  codecs as GdkPixbuf's route, through unsafe bindings of our own. **glycin's own crate:** it links libglycin, which
  older systems lack. **A pure Rust HEVC decoder:** none is mature.

### Playing videos

A video or sound file in a message plays in a player window of the app's own (DESIGN.md, "The video player"), never
in the browser. What both apps share is the core's (`vox_core::playing`): which files play, how one is fetched, the
cache's limits and the words for why one does not play; GStreamer and GTK are Linux's (`vox_linux::player`,
`vox-nubis`'s `player.rs`), AVFoundation the Mac's (below).

**Streamed in ranges, through the core's client.** The bytes come from `talk_api::Client::read_file_from`: a WebDAV
`GET` with `Range: bytes=<offset>-`, the credentials in its `Authorization` header and the connection checked by the
client's own certificate trust ("Certificates"), each chunk within the stall timeout. GStreamer gets the bytes, never
an address: `playbin` plays `appsrc://`, an `appsrc` in its seekable mode (`AppStreamType::Seekable`, the file's size
given) fed by a thread of the player's own (`RangeSource`, `DavSource`). The demuxer asks for what it needs (an MP4's
index at its end, as phones write it, then the pictures from where it plays), each seek a new range request from
where it lands, so a video starts after its first megabytes and seeks without fetching what lies between, whatever
its size. What is held is the `appsrc`'s queue (8 MiB, asked for more at half full) and the decoders' own buffers,
never the file: a 2.4 GB MP4 (1080p, 40 Mbit/s) shows its first picture within two seconds in the lab, seeks to near
its end in under two, and plays with the app's memory steady (about 120 MB above the app without it) and nothing
written to disk.
The feeding thread drops bytes read before a seek (a counter, checked under a lock held around each push, as the
`appsrc` calls back from inside a push), and a read that fails is tried once more from where it was, as a server
closes a connection held open through a long pause.
- **Not chosen: `souphttpsrc` with the credentials as its properties** (`user-id`, `user-pw`, or an `Authorization`
  in `extra-headers`): the app password would be handed to another HTTP stack, whose logger (at GStreamer's debug
  level) prints Basic credentials decoded, and which knows nothing of the certificates the person trusted by their
  fingerprint, so a server with its own certificate would play nothing.
- **Not chosen: a local HTTP proxy** on `127.0.0.1`, which every process of the machine could reach, so it would need
  a token in its address and a server of its own, for what an `appsrc` does inside the process.
- **Not chosen: GTK's `GtkMediaFile`,** which plays a `GFile` or a stream through GTK's own GStreamer backend, with
  no way to feed it ranges or see why a file does not play.

**Fetched whole only when small.** A server that ignores the range (answers 200 rather than 206) gets no stream: a
file up to 50 MiB (`playing::FETCH_LIMIT`, a phone's minute of video) is fetched into the cache's `playing` folder
and played from there, one at a time, the folder emptied as the player closes and before the next opens; a larger
one says so, with Save As and Open With… (`Way::TooLarge`), rather than fetch gigabytes before the first picture.
Nextcloud answers ranges for files in its own storage. A small Ogg file is fetched whole even so: GStreamer's Ogg reader,
fed in parts, finds the length by a jump to the end and gets its times wrong after; a larger one streams, its sound
right and its times perhaps not.

**Pictures through the call's drawing** ("Video efficiency"): an `appsink` takes the pictures as they come due (its
clock is the pipeline's, so they keep time with the sound), each handed to GTK as it is, mapped, without a copy: NV12
or I420 as a YUV texture with the file's colours (its colorimetry as CICP; unspecified is BT.709 from 720 lines up,
else BT.601) where GTK has YUV textures (4.20), else RGB converted by GStreamer (`videoconvert`). `videoflip
video-direction=auto` turns a picture as its rotation tag says, as phones record portrait video as turned landscape.
The window takes the newest picture when GTK wakes for it, so a late one is skipped, not queued.
- **Not chosen: `gtk4paintablesink`** (gst-plugins-rs), as for calls: not packaged everywhere the tarball runs (not in
  Fedora 44's default install).
- **Pixels that are not square** (an anamorphic DVD's) are shown at their aspect: the picture sits in a
  `GtkAspectFrame` set from the caps' pixel aspect, rather than scaled square on the CPU.
- **Not yet: zero copy for the GPU's decoders.** A VA-API decoder's pictures come back to memory for the `appsink`;
  the call's dmabuf path would need the caps for DMABuf memory and no converter in between (ROADMAP.md).

**Codecs are the system's,** found when a file plays: `playbin` posts a missing-plugin message for each part it has
no element for, and the player names it in words (GStreamer's own description, "H.264 (High Profile) decoder", in the
person's language where GStreamer's translations have it), with Install… where the system has GStreamer's installer
(PackageKit's helper) and Open With… and Save As always; a file whose sound alone lacks its codec plays with a banner
saying so. The About window's debugging information lists whether a decoder is found for H.264, HEVC, VP9, AV1, AAC,
Opus, MP3 and Vorbis. Where they come from:
- **Fedora:** VP9, AV1 (libaom's `av1dec`), Opus, Vorbis, MP3, and AAC (`faad`, `fdkaacdec`) in GStreamer's
  packages; H.264 in `gstreamer1-plugin-openh264` from Fedora's Cisco OpenH264 repository, enabled by default; HEVC
  only with RPM Fusion's `gstreamer1-plugin-libav` (Fedora's FFmpeg has no HEVC) or a VA-API driver that decodes it.
- **Ubuntu and Debian:** H.264 and HEVC in `gstreamer1.0-libav`; **Arch:** in `gst-libav`.
- **The Flatpak:** the GNOME runtime's GStreamer, with FFmpeg's decoders from the runtime's codecs extension
  (`org.freedesktop.Platform.codecs-extra`), which the runtime asks Flatpak to download with it, so the manifest adds
  no extension (see "Vox Nubis as a Flatpak"). Playing in the Flatpak is not checked yet (ROADMAP.md).
- **None is required:** the tarball and the casks depend on no codec, and a release's checks do not ask for one, as a
  missing codec is said plainly in the player.

**Files fetched for other apps are kept to a limit:** Open With… and a drag out fetch the whole file into the cache's
`dragged` folder (the other app needs a file), so at each start the folder is trimmed to 1 GiB, the oldest first, and
anything older than three days goes (`playing::trim_fetched`); an app that has one open keeps reading it.

**On the Mac** (`docs/mac-design.md`, "Videos"): AVKit's `AVPlayerView` plays an `AVURLAsset` on a custom scheme
(`vox-file://<file id>`) whose `AVAssetResourceLoaderDelegate` (`FileLoader`) answers each data request (offset and
length) from the bridge's ranged reads, so the credentials and the certificate trust stay in the core as on Linux,
and AVFoundation seeks by asking for the bytes where it lands. The bridge's `playing` is the core's rules for the Mac:
`Conversation::open_playing` asks for the file's start and answers `Playing` (streamed from a `FileSource`, with the
length and type of the first answer; fetched whole into the cache's `playing` folder by `playing::way`; or not here,
with `CannotPlay`'s words), and `FileView` carries what a file is to the player and whether the Mac opens its kind.
- **AVFoundation's reads, as they are:** each request asks for the rest of the file and is cancelled once its buffer
  is full; at the start it opens several ahead of where it plays, one after another, and one at each place a drag of
  the timeline passes; it keeps some 40 seconds buffered ahead; and it reads a file's sound in pages of 64 to 384 KiB,
  between pictures it read 40 seconds before, as it plays them. Answered as asked, to the end, a 1.45 GB MP4 read
  245 MB in 125 requests for 40 seconds played.
- **So the loader answers at most 2 MiB a request** (`FileLoader.window`, in pieces of 512 KiB, off the main
  thread) and finishes it; AVFoundation asks again from there when it wants more. A cancelled request stops after
  its piece in flight, so its reader stays open for the next; closing the player stops every read at once (the
  bridge's `Cancel` and `FileSource::close`).
- **And the bridge reads each byte about once** (`vox_bridge::playing`): a read is answered from the last 32 MiB read
  (`RECENT_BYTES`, kept as they come, so a read stopped halfway is not lost), then from an open reader at its byte or
  at most 1 MiB before it (read on, `SKIP_BYTES`; four kept, `OPEN_READERS`), else a new range request to the end; a
  small read (under 256 KiB, `SMALL_READ`) with no reader at its byte is asked for alone
  (`talk_api::Client::read_file_part`), so the sound's pages never drag a reader through the pictures again. The same
  file then starts in under half a second after 4 MB, seeks from its first minute to its 18th within two seconds
  reading from where it lands, and reads about what plays plus AVFoundation's look-ahead (and some megabytes at
  each place a drag passes).
- **Not chosen: `AVPlayerItem.preferredForwardBufferDuration`** to shorten the look-ahead: with a resource loader it
  changed nothing (40 seconds ahead with 6 set). **Nor a larger cache alone:** the look-ahead is in time, so the
  bytes between the sound's pages and the newest pictures grow with the bitrate; the pages asked for alone cost
  their own bytes at any bitrate.
- **AVFoundation opens no WebM or Matroska** (nor Ogg; `playing::Container::plays_on_apple`), and those are said
  plainly, on the card before the click and in the player, with Open With… (`CannotPlay::UnsupportedContainer`);
  QuickTime Player, which claims WebM and opens it no more than AVFoundation, is left out of Open With for them.
  VLCKit (LGPL-2.1 and its GPL modules) or libmpv (GPL by default, LGPL only built without its GPL parts, with
  FFmpeg's LGPL build) would play them, at the cost of a second media stack of tens of megabytes, its own codecs'
  patents and the LGPL's relinking terms in a signed app; Nextcloud does not transcode. Built and recommended:
  AVFoundation alone, with Open With… for WebM and MKV (IINA and VLC play them), until people ask for more; the
  maintainer has not decided, and which kinds play is one function (`vox_bridge::playing::plays_here`).
- **Files fetched for other apps** (Quick Look, Open With, Save, a drag out: the cache's `files` folder) are trimmed
  to the core's limits as the app starts (`trim_fetched_files`), as Linux trims its `dragged` folder.

### Spell checking

The composer and Scheduled Messages' editor check spelling with libspelling (GNOME's, LGPL-2.1-or-later, the library GNOME Text Editor and Builder
use), which checks through enchant with the system's dictionaries (hunspell's or nuspell's) and gives the corrections
menu, Add to Dictionary, Ignore, Check Spelling and the Languages submenu in its own words and translations (DESIGN.md,
"Spell checking in the composer"). `vox-nubis`'s `spelling.rs` holds the GTK side; the spans left unchecked are the
core's (`vox_core::composer::unchecked_spans`), so the Mac's composer can leave the same ones to its own checker.

- **Loaded at run time, not linked:** the window opens `libspelling-1.so.2` (or `.so.1`) with `dlopen` the first time a
  composer or Preferences needs it, and looks up each call it makes, as the newer GTK calls are looked up ("Video
  efficiency"). Where the system has no libspelling, the composer is a plain `GtkTextView` and Preferences has no
  switch (`Shown::SpellChecker`). Linking it would make the tarball refuse to start on a system without it, as the
  loader binds every library before `main`; the `libspelling` and `sourceview5` crates (MIT) would link it so.
  Building needs none of it: the toolbox's `libspelling-devel` is only for trying it (ROADMAP.md).
- **The composer is a GtkSourceView** where libspelling is there, as libspelling's buffer adapter checks a
  `GtkSourceBuffer`: `GtkSourceView`'s type is the one the library gives (`gtk_source_view_get_type`), made with
  `glib::Object::with_type`, so the window has no GtkSourceView bindings either. Its own looks and keys are turned off
  (no style scheme, so libadwaita's colours stay; no syntax or bracket highlighting; Tab not indenting), and the
  composer's keys (Enter, Up, Alt+Up and Alt+Down, Tab) were checked in the GNOME VM to do what the plain text view's
  do.
- **What is not checked** carries the tag libspelling skips (`gtksourceview:context-classes:no-spell-check`): after
  each change, the composer's text is matched against `unchecked_spans` and only the tag's ranges that changed are
  put or taken away, as libspelling checks again each range a tag changes in.
- **The menu:** libspelling's adapter is a `GActionGroup` (`spelling.correct`, `.add`, `.ignore`, `.enabled`,
  `.language`) and gives a menu model, which goes into the composer's own menu (`set_extra_menu`). GTK's text view
  does not move the caret on a right click, and the corrections are the caret's word's, so a right click first puts
  the caret where it was (unless it is in the selection) and asks the adapter for that word's corrections, as GNOME
  Text Editor does.
- **Kept:** Check Spelling is the adapter's `enabled`, the language its `language` action's state, both saved in the
  window's settings when they change (`checkSpelling`, `spellingLanguage`) and set again on each composer and each
  scheduled message's editor (`spelling::attach_kept`); a change in the editor's menu is followed by the open
  composer at once. The
  language is followed by the action's state rather than the `language` property, as libspelling 0.4.10 (Fedora
  44's) tells nothing when its menu sets the property, nor checks the text again after it; the window asks it to
  (`spelling_text_buffer_adapter_invalidate_all`). 0.4.11 does both itself.
- **Battery:** libspelling checks in idle time, a few words at a time, and only the text that changed; the composer
  holds a message's text, so a check is a few words.
- **Flatpak impact:** the manifest builds libspelling 0.4.11 as a module; GtkSourceView 5 and enchant 2 are the
  runtime's. The dictionaries are the runtime's: English in `org.gnome.Platform` itself, the others in its
  `org.gnome.Platform.Locale` extension, for the languages Flatpak installs (the system's, or those
  `flatpak config --set languages` names). Add to Dictionary writes in the sandbox's own `~/.var/app/dev.hviid.VoxNubis/config/enchant`,
  so the host's word list is not shared. The bundle's libspelling and its catalogs are the Flatpak's own in the
  packaging check (`layout-check.py`, `BUNDLE_ONLY`), as the tarball takes them from the system.
- **Not chosen: GSpell** (GNOME's older checker, for GTK 3), nor a checker of the app's own over hunspell's library:
  libspelling is GTK 4's, keeps its menu and translations, and checks in the background.

### Packaging

Vox Nubis installs from two channels, as Verso does: the release tarball, which Homebrew's casks install, and the
Flatpak (below), a bundle on each release beside the tarball.

**The release tarball** (`linux/packaging/vox-nubis-tarball.sh`, built in Fedora 44 for the machine it runs on: the
toolbox, by `ci/release.sh build`, on x86_64; no aarch64 since 2.0.0, "Releases") is laid out as a prefix, `vox-nubis/`:
- `bin/vox-nubis`, the launcher (below), and the window behind it, `libexec/vox-nubis`, with libvpx built in: the
  script builds libvpx 1.17.0 from its tag (the commit checked) as a static library, and `libvpx-native-sys` links it
  (`VPX_STATIC`). Distributions ship libvpx under different versions (Fedora 44's is `libvpx.so.9`, Ubuntu 26.04's
  and Arch's newer), and a desktop may have none. A static libvpx exports none of its symbols, so GStreamer's vpx
  plugin, which takes VP9, binds to the system's own libvpx. A `libvpx.so` carried beside the window would be loaded
  into the process's global scope first, and the plugin, linked to a newer one, would bind to it and fail
  (`vp9enc`: "abi mismatch"). Building needs `nasm` on x86_64. Google's audio processing module is built in the same
  way (`apm-bundled`, "Audio"): `webrtc-audio-processing-sys` builds it from its source with meson and ninja, and
  bindgen needs clang. The script hides the system's abseil from meson (a `pkg-config` that knows no `absl_*`), so
  meson builds abseil 20240722 from its wrap, downloaded with a checksum, as a static library too; and where the
  toolchain has no `rust-objcopy` (Fedora's Rust), which the crate prefixes the module's symbols with, it hands
  cargo a `rustc` whose sysroot has binutils' `objcopy` under that name.
- In `share/`: the desktop entry and the AppStream metadata; GNOME Shell's search provider, KRunner's runner and
  their D-Bus service ("The desktop's search"); the app icon and the symbolic one in `icons/hicolor`;
  the tile-less cloud and the symbolic icons Adwaita lacks (DESIGN.md, "Symbolic icons") in `vox-nubis/icons`,
  where the window looks beside its own folder (`add_icon_folders`); and in
  `doc/vox-nubis` the license and `THIRD-PARTY-LICENSES.md` (`linux/packaging/third-party-licenses.py`:
  THIRD-PARTY-NOTICES.md, then every crate the window links with the license files it ships, those of the C source a
  crate builds (libopus, the audio processing module) among them, then libvpx's and abseil's, from their source).
- No sound theme: the system's plays (SPEC.md, "Sounds").

The script checks that the window finds every library, links no `libvpx.so`, `libwebrtc-audio-processing` or abseil
and exports none of their symbols, and says the
version it was built as (`--version`, through the launcher). `ci/release.sh layout` holds its files to the Flatpak's
manifest and the casks (`linux/packaging/layout-check.py`), so a file one of them lacks fails before a tag; a
release's Flatpak is held to its tarball again once built ("Releases").

**The AppStream metadata** (`linux/packaging/dev.hviid.VoxNubis.metainfo.xml`) is one file for both. Its screenshots
are pictures in `docs/screenshots/`, named by their raw URLs on the default branch, `main`, so a software centre
shows the released ones; they are taken in the GNOME lab VM with lab users alone. Its `<releases>` is not in git: the
release tooling writes it as it builds a release ("Releases"), so nobody keeps a list by hand and a build of one's own
claims no release.

**The window links the system's libraries: glibc 2.43, libadwaita 1.8, GTK 4.18 and GStreamer 1.24 or newer** (the
`v1_8`, `v4_18` and `v1_24` features; glibc 2.43 because Fedora 44 links `log10f` at that version, which nnnoiseless
and the audio level take). Newer GTK's calls the window uses where present are looked up at run time ("Video
efficiency"), and so is libspelling 0.4 with the GtkSourceView 5 it needs, which the window runs without ("Spell
checking": Fedora's `libspelling`, Ubuntu's `libspelling-1-2`, Arch's `libspelling`, each with the dictionaries the
distribution installs for the system's languages).
So the tarball runs on Fedora 44 and newer, Ubuntu 26.04 LTS and newer, and the rolling distributions; the Flatpak
runs where it does not.

**The launcher: a script in front of the window,** Verso's, for the same reason. A Rust program binds every symbol as
it loads, so on an older system the loader stops the window before `main`, and someone who opened it from the app
grid sees nothing. `bin/vox-nubis` (`linux/packaging/vox-nubis-launcher.sh`, POSIX `sh`) finds its folder through
links (Homebrew's `bin/vox-nubis` links to it), checks the C library (`getconf GNU_LIBC_VERSION`) and the libadwaita
the loader would take (whether its symbol table holds `adw_shortcuts_dialog_new`, which 1.8 added), and `exec`s the
window with the arguments as given. Too old, it says why on stderr and, started without a terminal, in zenity's
dialog or a notification, and exits with 1. The window in `libexec/` finds `share/` above it as it would from `bin/`,
and starting at login names the launcher (SPEC.md, "Starting at login"). **Flatpak impact:** none; the Flatpak runs
the window on its runtime, without the launcher.

**The casks,** `vox-nubis@beta` and `vox-nubis` in the maintainer's tap (`jakobhviid/homebrew-tap`), as Verso's are:
their Linux part installs the tarball, links `bin/vox-nubis` into the prefix, and moves the desktop entry and the two
icons into the user's own folders (`~/.local/share/applications`, `~/.local/share/icons/hicolor`), after writing the
prefix's `bin/vox-nubis` into the entry's `Exec`, as the Caskroom's folder is one version's. `zap` removes the app's
folders and its autostart entry; the app password stays in the keyring until the account signs out. `vox-nubis` is
disabled until the first stable release, whose bump takes that away, so `brew install` points to the beta channel
rather than fetch nothing.
- **The desktop's own libraries, not Homebrew's,** as Verso decided: the casks depend on no formula. Homebrew's GTK
  and GStreamer would be a second copy of each beside the desktop's, which the program was not built against.
- **Not chosen: a formula.** A formula installs into its own folder alone, so no desktop entry or icon would reach the
  app grid; casks are how the tap ships desktop apps.
- **Not chosen: rpm and deb packages, or a build against an older base.** Systems older than the tarball's floor are
  served by the Flatpak alone, on its own runtime.

### Vox Nubis as a Flatpak

`dev.hviid.VoxNubis` in a Flatpak is the same program as every other build, with nothing left out on purpose: every part
that reaches outside the window has a portal (AGENTS.md, "Keep a Flatpak possible"). The manifest is
`linux/packaging/flatpak/dev.hviid.VoxNubis.yml`, built as WORKFLOWS.md, "The Flatpak" has it. It is the manifest for
our own builds, for testing and for the bundle on each release (`vox-nubis-VERSION-BUILD-x86_64.flatpak`,
"Releases"); Flathub's rules (2026-11) want the maintainer to write the one submitted
there, and forbid AI tools for it (ROADMAP.md, "Waiting for the maintainer").

- **The runtime is GNOME's** (`org.gnome.Platform` 51) with the `rust-stable` SDK extension: it has GTK 4.24,
  libadwaita 1.10, GtkSourceView 5, enchant 2 with hunspell's English dictionaries, GStreamer with its PipeWire,
  PulseAudio, VP8 and VA-API plugins, libvpx 1.17 (which `libvpx-native-sys` has bindings for), libopus and
  webrtc-audio-processing 2, so libspelling is the only library built as a module of the Flatpak's own.
- **Echo cancellation links the runtime's library:** the window always builds `apm` ("Audio"), and the runtime has
  `webrtc-audio-processing` 2, so no module builds it. Its bindings need libclang, which the SDK lacks: the LLVM
  extension (`org.freedesktop.Sdk.Extension.llvm22`) is in the build alone, not in the bundle.
- **Built offline:** `source-archive.sh` makes the source archive from what git holds at HEAD with every crate
  vendored (`cargo vendor`) and a `.cargo/config.toml` that points cargo at them, and the build runs `cargo build
  --offline --locked` without the network. `build.sh` does it in a Fedora container with flatpak-builder, for a host
  without it (Silverblue), as Verso's does. The archive carries the tree's version (`ci/version.sh`) as
  `VOX_NUBIS_VERSION` in that config's `[env]`, as the archive's tree has no history to count it from. Beside the
  archive it writes a copy of the manifest with the archive's sha256 under its path: flatpak-builder tells a local
  archive by its checksum, not its path, so a cache kept between builds would otherwise take a new archive for the
  one it built before.
- **The bundle carries Flathub as its runtime's home** (`--runtime-repo`), so `flatpak install
  ./vox-nubis-x86_64.flatpak` fetches GNOME's runtime by itself. Its origin is a remote without an address, so
  `flatpak update` leaves it: the next release installs from its own bundle the same way, over it, and the running
  app restarts as it ("Restarting for an update").
- **Two modules of its own: freedesktop.org's sound theme,** its files alone. The runtime has no sound theme, and the
  sandbox sees none of the host's, so without it no message sound plays and no call rings (SPEC.md, "Sounds").
  **And libspelling** 0.4.11 (meson, without its introspection, Vala bindings, documentation or sysprof), which the
  runtime lacks, for the composer's spell checking ("Spell checking"); its headers are left out of the bundle.
- **Installed:** the program in `/app/bin`; the desktop entry and the AppStream metadata, both validated during the
  build (`desktop-file-validate`, `appstreamcli validate`); the app icon (hicolor scalable) and the symbolic one;
  and the tile-less cloud and the symbolic icons Adwaita lacks in `/app/share/vox-nubis/icons`, the folder beside the
  program the window adds to the icon theme (`add_icon_folders`), as Flatpak exports only the icons a desktop shows;
  the top bar icon's states in hicolor (symbolic and scalable), exported, as the desktop draws that icon. The release
  tarball keeps those in `share/vox-nubis/icons` instead, the folder the item names to the desktop.

**What the manifest grants** (`finish-args`), and why:

| Permission | Why |
|---|---|
| `--share=network` | Nextcloud, Client Push, the signaling and TURN servers, and the calls' media |
| `--share=ipc` | X11's shared memory, for the X11 fallback |
| `--socket=wayland`, `--socket=fallback-x11` | The window: Wayland, and X11 only where there is no Wayland |
| `--device=dri` | GTK's rendering on the GPU |
| `--socket=pulseaudio` | The microphone and speakers in a call, the message sound and the ring, through the sound server (PipeWire's or PulseAudio's). PipeWire's own socket gives a sandbox only what a portal grants, and a call's audio has no portal |
| `--talk-name=org.kde.StatusNotifierWatcher` | The top bar icon: registering it with the desktop's tray ("Running in the background"). There is no portal for it |
| `--talk-name=org.freedesktop.Notifications` | A ringing call's notification on KDE Plasma, sent to Plasma's server as critical: Plasma's notification portal shows an urgent one as a normal popup that hides while the call rings on ("Answering with the window closed"). Every other notification, and every notification on GNOME, goes through the portal |

**Nothing else is asked,** each because a portal does it:

- **The keyring:** `oo7` sees the sandbox and keeps the credential in a keyring file of the app's own
  (`~/.var/app/dev.hviid.VoxNubis/data/keyrings/default.keyring`), encrypted with a secret the Secret portal hands out
  (on GNOME, GNOME Keyring's; on KDE Plasma, KWallet's, which asks to make a wallet the first time where no login
  made one). So no `--talk-name=org.freedesktop.secrets`: the host's Secret Service is out of
  sight, and a Flatpak signs in afresh. A desktop without the Secret portal cannot keep the sign-in.
- **Notifications:** `GNotification` goes through the Notification portal in a sandbox by itself, under the app's
  ID. KDE Plasma's portal (6.8) shows an urgent one as a normal popup that hides after a few seconds, into its
  notification history with its buttons (ROADMAP.md), so on Plasma a ringing call's notification alone goes to
  Plasma's own server, the one name on the bus the manifest adds for it (above).
- **Files:** no home access. Attach File and a conversation's picture come through the file chooser portal, Save
  As goes out through it, and a dropped file through the document portal.
- **Links and signing in:** the browser opens through the OpenURI portal (`g_app_info_launch_default_for_uri`).
- **Starting at login and running in the background:** the Background portal writes the autostart entry
  (`autostart::set_sandboxed`) and gives the leave to run with no window open (`autostart::request_background`).
- **Screen sharing:** the ScreenCast portal hands over a PipeWire stream, as outside.
- **The camera:** the sandbox has no `/dev/video*`. The Camera portal asks for it as a call turns the camera on
  (`media::camera_portal`; GNOME asks once, and Settings, Apps keeps the answer), and hands over a PipeWire remote
  that shows the cameras alone. The camera is a `pipewiresrc` on it (`fd`, with the chosen camera's
  `target-object`, else the default one listed there), asked by the camera's caps as outside, and the remote stays
  open while the camera runs. MJPEG is decoded by the runtime's `jpegdec` (gst-plugins-good, as `capssetter` is). The camera menu lists the cameras found as the
  camera last turned on, through a PipeWire device provider of their own on a second remote: GStreamer's PipeWire
  plugin shares one connection among the elements given the same remote, and its provider stopping on the one a
  running `pipewiresrc` uses crashes the process; the factory's provider is one per process, shared with the device
  monitors, and would keep the remote after it closed. A camera plugged in later shows the next time the camera
  turns on. Refused, the call goes on without it and its status says "The camera is not allowed for Vox
  Nubis: Settings, Apps". `--device=all` would give the camera, and every other device with it.
- **The network's state:** GLib's network monitor has a portal.
- **The clock format** (12 or 24 hours) through the Settings portal (`org.gnome.desktop.interface clock-format`,
  read and followed by `util::follow_clock_format`), as the sandbox has no GSettings of the host's; outside it,
  GSettings itself. KDE Plasma sets no `clock-format`, and GSettings' default for it is 12-hour only where its
  schema's translation says so (American English, not Canadian). So on Plasma, outside a sandbox, the app reads the
  choice in its digital clock's settings (`use24hFormat` in `plasma-org.kde.plasma.desktop-appletsrc`: 12-hour,
  24-hour, or the region's, the default; clocks that disagree count as the region's), watching that file, and else
  the time locale's own format (`LC_TIME`, which Plasma's region settings set). The file is Plasma's own, with no
  promise kept for it, so anything it does not say plainly falls back to the region. In the Flatpak on Plasma, which
  cannot see that file, the time locale's format where the runtime has the region's locale, else the portal's answer,
  which comes from xdg-desktop-portal-gtk with that translated default. GTK and libadwaita do not offer it.
- **The app's files** are under `~/.var/app/dev.hviid.VoxNubis/` (`config`, `data`, `cache`), which Flatpak sets the
  XDG folders to, so a Flatpak and another build keep their accounts apart.

## The Mac

The Mac app is SwiftUI and AppKit over the same core, through a uniffi bridge, built the way Verso's Mac app is. Its
design, with what it needs from the core, is `docs/mac-design.md`; ROADMAP.md, M3, has the steps. It builds only on a
Mac with Xcode (the `mac-dev` skill), and runs for checks on the macOS test VM (the `mac-test-vm` skill).

### Native first on the Mac

Where macOS already does something well, the Mac app uses the system's way rather than a port of Linux's: voice
processing and noise suppression ("Audio on the Mac"), Video Effects and Mic Mode, Continuity Camera, the Keychain, notifications, Quick
Look, sharing, the screen capture picker, login items (`SMAppService`), updates (Sparkle). Linux's implementations of
these (`vox-linux`, GStreamer, the portals) never cross into the bridge: `vox-bridge` depends on the portable crates
alone, and its surface takes what the platform knows (a credential, a frame, a network change) through calls and
callbacks, so each of these stays on the Swift side. What the app decides (which notifications alert, what a call
does, what the outbox sends) stays in the core, so the two apps agree.

The choices made so far, each the system's own:
- **Sign-in in the default browser** (`NSWorkspace.open`), never a web view: the browser has the person's passwords,
  passkeys and single sign-on, and the app never sees the password. Not `ASWebAuthenticationSession` either: it ends
  when the page redirects to a callback scheme, and Login Flow v2 has none; the app polls instead, as Linux does.
- **The Keychain** for the app password ("The Keychain", below), as Verso's `AccountVault` keeps its account.
- **`NWPathMonitor`** for the network, fed into the driver's `network_changed`.
- **The system's certificate panel** (`SFCertificatePanel`, Show Certificate…) beside the sheet's own details; the
  trust stays the app's, by fingerprint, never in the system's trust settings.
- **`SMAppService`** for Open at Login ("Open at Login", below).
- **Coming forward after sign-in** with `NSApp.activate()`: since macOS 14 activation is cooperative, so with the
  browser in front macOS bounces the app's Dock icon rather than switching (seen on the test VM, macOS 27.2.1).

### The Mac's build

```
 mac/VoxNubis (SwiftUI and AppKit: the app)        mac/LoginItem (the login item helper)
        │
 VoxCore (the bridge's generated Swift and mac/VoxCore's wrapper, a module of its own)
        │ uniffi
 vox-bridge (mac/build/VoxBridge.xcframework) ─▶ vox-core, talk-api ─▶ Nextcloud
```

- **Apple silicon alone:** the app, its bridge and its release are arm64 (`ARCHS` in `mac/project.yml`); Intel Macs
  are not supported (the maintainer, December 2026). Apple's own move to Apple silicon is done, and one architecture
  halves the bridge's build (abseil and AEC3 built once, with no meson under Rosetta) and the disk image.
- **`mac/build-rust.sh [debug|release]`** builds `vox-bridge` as a static library for Apple silicon
  (`aarch64-apple-darwin`), writes the Swift bindings from the library's own metadata (`uniffi-bindgen`, a binary of the
  bridge behind its `bindgen` feature, so they always match), wraps library and headers in
  `mac/build/VoxBridge.xcframework`, and writes `mac/build/Version.xcconfig`: the release line's version
  (`ci/version.sh`, also built into the core as `VOX_NUBIS_VERSION`, so the window and the user agent say it) and a
  build number, the build's UTC time to the minute (`VOX_NUBIS_BUILD` where `ci/release.sh build` gives it, also built
  into the core then), which rises with every build as Sparkle needs.
  `MACOSX_DEPLOYMENT_TARGET` is the app's, macOS 26, so ring's C code is built for it.
- **The call's C and C++ parts** are built from source with the bridge: libopus with cmake, and AEC3
  (webrtc-audio-processing, `vox-call`'s `apm-bundled`) with meson and ninja, with its own abseil; the app links
  `libc++` for it. Where the Mac lacks cmake, meson or ninja, `mac/build-rust.sh` keeps them in `mac/build/tools`, a
  Python environment of the checkout's own (git-ignored, never installed on the Mac); where rustup's llvm-tools are
  missing, a rustc wrapper hands AEC3's build Homebrew's `llvm-objcopy` as `rust-objcopy`. Homebrew stays off the
  build's PATH and pkg-config, so nothing outside the system is linked. The first build takes several minutes; later
  ones reuse `target/`.
- **libvpx for video** (VP8, and VP9 and AV1 as the software rungs) is built from its source with the bridge:
  `mac/build-rust.sh` checks out libvpx 1.17.0 at a fixed commit into `mac/build/libvpx-1.17.0`, configures it for
  `arm64-darwin23-gcc` at the app's deployment target, and hands `vpx-sys` the static library and headers
  (`VPX_LIB_DIR`, `VPX_INCLUDE_DIR`, `VPX_VERSION`, `VPX_STATIC`) for both cargo runs, the library's and the
  bindings'. `libvpx-native-sys` carries pregenerated bindings for 1.17.0, so no bindgen runs on the Mac.
- **`mac/project.yml`**, from which `xcodegen` writes `mac/VoxNubis.xcodeproj` (not committed): `VoxCore`, a static
  library with the generated bindings and `mac/VoxCore/` (the bindings in Swift 5's checking, as uniffi writes them,
  and in a module of their own so their types never meet the app's), `VoxNubis`, the app (Swift 6), and
  `VoxNubisLoginItem`, the helper, embedded in `Contents/Library/LoginItems`. Sparkle 2.10.1 is a Swift package.
  The app loads VoxCore whole (`-force_load`): an object file that only a conformance needs (`BridgeError`'s words)
  is otherwise left out of the link.
- **`mac/Config/`:** the Info.plists, the entitlements and `Base.xcconfig`, which includes the version and the
  git-ignored `Local.xcconfig` with the developer's signing team.
- **Vox Nubis Dev:** the Debug configuration is `dev.hviid.VoxNubis.Dev`, named Vox Nubis Dev, with its own container,
  App Group, URL scheme (`vox-nubis-dev:`) and settings, so it runs beside a release. It takes launch arguments for
  scripts (`LaunchArguments.swift`: a server address to check, a login item to register, a feed to update from, its
  Keychain items to forget, a folder for a call's audio tracks, a test tone sent in place of the microphone, colour
  bars sent in place of the camera with `-testCamera YES`, the video codecs a call offers with `-codecs h264,vp8`,
  fewer tiles to a page of a call's grid with `-callPageSize 4`); a release takes none. `mac/dev-app.sh` builds it signed with Apple Development, installs it in `/Applications` and
  starts it. Its Keychain access group needs a provisioning profile ("The Keychain"): Xcode provisions it from the
  command line through the App Store Connect API key, as the team's wildcard development profile ("Mac Team
  Provisioning Profile: *"), which lists the team's registered Macs, the test VM among them; it runs on those alone.
- **A changed bridge** is copied into Xcode's build folders again only once their build database is gone (Xcode 27.3
  keeps the xcframework's first copy, and the bindings then miss the new functions' checksums), so
  `mac/build-rust.sh` deletes each `mac/build/*/Build/Intermediates.noindex/XCBuildData`, which costs seconds.
- **Checks:** `mac/check.py` compiles each check in `mac/Tests/` with the app's sources it checks, linking VoxCore and
  the bridge where it calls the core, and runs it. They run on the Mac after Swift changes (the
  `mac-dev` skill), and a release build runs the release's own checks (`mac/release.sh`); the bridge's tests run on
  Linux too (the green gate).

### The bridge

`vox-bridge` hands Swift the core's answers as records (`uniffi::Record`) and its failures as kinds
(`BridgeError`), which the app words in the person's language (`mac/VoxCore/BridgeErrors.swift`): the core holds no
translation, and a kind carries only the server's or the system's own words; a refusal by the server comes as
`Failed` with the core's words (`failure::briefly`), and `Unreachable`'s are for the log only. Async calls run on the bridge's own
tokio runtime, which the core's client needs; Swift's executor only polls the result. A Swift task's cancellation
does not reach the Rust future (uniffi's Swift), so a call that must stop early takes a `Cancel` of its own, as
Verso's bridge has; signing in is the first. The bridge's log lines go to the unified log under `dev.hviid.VoxNubis`,
category `vox_bridge` (`oslog`).

The first slice proved the path, end to end: the product's names, version, notice and user agent
(`Vox Nubis (macOS)`), a typed server address as the core reads it, and the server's `status.php` read with the
core's client, over the core's TLS with the system's roots, from inside the sandbox. Sign-in and the account ("The
account on the Mac"), the conversation list ("The conversation list on the Mac") and the timeline ("The timeline on
the Mac") followed; the rest come as the steps need them (ROADMAP.md, M3).

**Calls** (`shared/vox-bridge/src/calls.rs`): the account's `begin_call`, `call_ready`, `join_call`, `hang_up`,
`call_buttons` and `call_count` run the core's `CallControls` and `call_basics` as Linux's window does, and
`join_call` starts `vox-call` with `video` and hands back a `CallSession`.
Swift's engine pushes the microphone's 10 ms frames into it and pulls the speakers' (`push_microphone`,
`pull_speaker`, blocking on the bridge's runtime for the frame's few microseconds), and a `CallListener` hears what
changes (`CallUpdate`: joined, who is in the call and who speaks, "You are muted", muted by a moderator, reconnecting,
recording, ended with the core's words, a raised hand's place, a peer's shared screen come or gone). The bridge logs
the echo cancellation in use at the join and the packets and levels each way every 10 s. Video goes the same way:
the camera's and the screen's pictures go in as I420 (`push_camera`, `push_screen`), each peer's come out to a
`CallVideoSink` by tile key, and the layout is the core's (`arrange`, `click_tile`, `set_layout`; "Video on the Mac").
`call_can_end_for_everyone` and `end_call_for_everyone` run Linux's End Call for Everyone.

### The account on the Mac

`vox_bridge::account::Account` is the core's `AccountDriver` with sign-in and the account's files, one object the app
makes once and keeps (`AccountModel.swift`). Its surface is what sign-in and the account need now; later steps add the
list, the timeline and the rest beside it.

- **Calls.** `start` (the kept account connects with the Keychain's credential, or none is kept); `server_status`;
  `begin_sign_in` (the server checked, Login Flow started: the page to open) and `finish_sign_in` (polls every 2 s
  for up to 20 minutes, then keeps the account and the credential and connects), both async and each with a
  `Cancel`; `trust`; `network_changed`, `set_in_use` and `retry`; `sign_out`; and reads of the account, the banner
  and the status.
- **Events, for Swift's concurrency.** The platform is a foreign trait, `AccountListener`, called on the bridge's
  runtime in the driver's order. Swift yields each event into an `AsyncStream` that the model reads on the main actor,
  so the order holds (a `Task` per event would not keep it). The events are the driver's that sign-in and the
  account need: connected, sign-in needed, the credential not kept, connecting failed, a certificate refused (while
  connecting, signed in, or by Client Push on another host), the banner, the list changed (`ListUpdated`, with the
  conversations that left it), signed out by the server,
  and the account's status after each heartbeat. Notifications, rings and calls come with their steps; until
  notifications, the person's choices about alerts are the core's defaults.
- **The credential store** is a foreign trait too, `CredentialKeeper` (save, load, delete), which the core's
  `CredentialStore` calls on a thread that may wait (`spawn_blocking`), as the Keychain's calls block.
- **The account's files** go where Swift says (`AccountPaths`): `Application Support/config` and `data`, and
  `Caches/account`, in the app's container; signing out empties them, as `forget_account` does on Linux.
- **Certificates by fingerprint.** Every refused certificate the bridge hands Swift (`Certificate`: Linux's details,
  the fingerprint as people compare it, and the DER for the system's panel) is kept in the bridge with where it was
  refused, and `trust(fingerprint)` trusts that one as Linux does for the case: signing in starts again with it,
  connecting goes on with it in the account, a signed-in account's client and kept account take it and refresh, and
  Client Push connects again at once. Swift never builds a certificate to trust.
- **Signing out** revokes the app password through the driver while connected; not connected, the bridge forgets
  the credential and the files and says the server was not told, and the app tells the person to remove it in
  Nextcloud's settings.

### The conversation list on the Mac

The sidebar reads the core's list through the bridge (`shared/vox-bridge/src/conversations.rs`); what decides the
list is in the core and shared with Linux, so the Mac renders and asks.

- **Sections from the core.** `vox_core::sidebar` builds the sidebar's sections from the driver's list: Favorites,
  Conversations, and the filter's rows (breakout rooms left out), sorted by `SortOrder` or by a manual order, found
  by a search's text (archived matches then listed with the others, the filter set aside), with Archived's badge and
  whether it needs the person (`conversations::archived_badge`).
- **The filter's rule in the core, for both apps.** `vox_core::list_filter` decides which rows each choice keeps
  (All Conversations, Unread, Mentions, Favorites, Archived), the row one opened staying in Unread and Mentions once
  read, which choices are offered and remembered, and the filters' words, as pure functions over the list
  (`list_filter::rows`, given the open row and the rows the filter showed last), so Linux's window and the Mac's
  sidebar list the same rows and keep nothing of the rule themselves. `ListFilter` is the filter's whole state, so
  the store planned for 3.0.0 and an Accounts section (ROADMAP.md, "More than one account") sit on top of it without
  changing what the apps call. One filter at a time, never combined (the maintainer's decision, 2026-12-25), as
  Messages and Mail show one list at a time; Talk web combines its filters. The search's text goes through Go To's engine (`quickpick`, "The palette's
  engine"), and while it is typed the sidebar shows the bridge's `Palette` rows for it ("Go To on the Mac"), so the
  field, the Mac's Go To and Linux's Go To find the same conversations in the same order for the same text. It also holds the order shown while the pointer is over the list
  (`sidebar::held_order`). The bridge's `ListFeed` (`Account::list_feed`) hands Swift the core's list view as changes
  of `ConversationRow` records:
  the name, kind, preview or draft (`conversations::RowPreview`, drafts read from the account's files), the unread
  count and mention, the badge's colour, the call, favourite, archived, notifications, whether leaving is allowed,
  the other person's status in a one-to-one, and the link. VoiceOver's words are Linux's (`row_label`).
- **A feed of changes.** The feed wakes Swift (`ListListener::changed`, at most one outstanding) whenever the list
  changes; Swift takes its changes on the main actor (`ListFeed::take`: per section the rows new or changed, those
  gone and moved, and the order) and applies them to the rows it shows (`ListSections`). The order, the search, what
  shows, the selection and Count Every Unread go to the core's view (`ListFeed::set_view`), followed by a take. The
  row Unread and Mentions keep while selected is the core's rule, given the selection; the app keeps no copy of it.
- **Row actions as intents.** Favourite, archive, mark read and unread, the notifications level, leave, delete and
  the details' own settings (calls, important, sensitive) go through `Account::act` (`ListAction`, with the
  `ListGesture` that asked), and starting a one-to-one through `Account::one_to_one`: intents the driver runs ("The
  store"), each shown at once and its refusal said at the sidebar's top. A setting or a read marker is not waited
  for: its refusal comes in the intents' feed (`AccountEvent::Intents`, `Account::take_outcomes`); archive (whose
  Undo follows the answer), Leave and Delete are waited for. Linux's window does the same (`Window::intend`, and
  `Window::act` with `AccountDriver::act_and_wait` where it waits), so neither app has its own copy. Unarchiving after the person
  writes is the driver's too, from what the session's client posts: `talk_api::Client::on_writing` gives a client a
  watcher, which every clone carries and which each request that posts into a conversation (a message, a rich
  object, a file shared or attached, a poll) or schedules one tells once the server took it (`talk_api::Writing`);
  the driver's (`AccountDriver::wrote`) unarchives the conversation, the row at once and the server's answer after,
  and follows a scheduled message until Talk posts it (`send_later::ScheduledHere`). One place for every way a
  message leaves the app, the ones a platform sends itself (a thread's reply, a poll) and those still to come, and
  nothing that arrives counts: the timeline cannot tell one's own message just sent from one written in another
  client, nor, in a sensitive conversation whose list has no last message, from one found as it opens. An unconfirmed
  message whose echo arrives tells the watcher then (`ChatSession::told_echoes`). The alternative that lost was
  reading the open timeline's newest message (it unarchived a sensitive conversation as it opened, and on another
  client's message).
- **Opening in passing.** `Passing` is the core's rule for a selection the arrow keys move (open once it rests for
  300 ms); the app tells a key's move from a click with a local key monitor. `set_open` tells the driver which
  conversation is open.
- **Search.** `search_messages` (Talk's unified search, one page of 25, narrowed by a conversation or an author for
  Mail's In: and From: tokens), `people` (the autocompleter's users) and `quick_switch`.
- **Pictures through the platform.** `picture` and `own_picture` hand the server's bytes as `PictureData`: an emoji
  picture (Talk's SVG with one emoji on a colour, drawn natively), another SVG, or a raster image. Swift decodes
  rasters with ImageIO at the size shown and SVG with `NSImage` (ImageIO reads no SVG), and caches them
  (`Pictures.swift`).
- **Status.** `set_status` and `set_status_message` for the sidebar's foot; the status then follows as the driver's
  `OwnStatus`.

### The timeline on the Mac

The open conversation crosses the bridge as `vox_bridge::timeline::Conversation`, the core's `ConversationDriver`
("The conversation's driver") with its rows, shaped for an `NSTableView` data source that applies diffs
(`shared/vox-bridge/src/timeline.rs`).

- **Opening.** `Account::open_conversation(token, listener, shown)` opens it; the cached newest messages come to the
  listener before it returns, then the server's. Which conversation is open for the list stays the list's to say
  (`set_open`), as a conversation's own window may be the one in front. `close` (or dropping it) closes it.
- **Rows with identities.** The bridge keeps the rows Swift shows, each with an `id` that lasts while the row is kept
  or changed in place, its core key, and the newest message it stands for (seeing the row sees it). A change (a
  snapshot, the read state, the line moved) wakes Swift once (`TimelineEvent::Changed`), and Swift's take
  (`Conversation::take`, on the main actor) lays the items out by `vox_core::rows` as one `TimelineChange` from the
  rows it shows, however many changes came since (stage 4a, the feed's wake and take): removals at old places
  (applied first), insertions at new places with their rows, and rows changed in place, so the table applies
  exactly that, and keeps its scroll position, its selection and an open menu. A row's content is a record (`RowContent`): "New Messages", a day, a system
  line or a folded run, a message (`MessageView`: its text as parts in order, Markdown or plain, mentions by name,
  files, the reply's quote, reactions, edited, pinned, its link for a card), a run of pictures, a pending message, a
  gap, a thread's summary, a reply under an open thread, and the typing line. Each says what VoiceOver says for it,
  in the core's words (`vox_core::labels`).
- **The details follow the store.** The open conversation's details (`TimelineEvent::Details`, the store's
  conversation as the details panel shows it) and its participants (`TimelineEvent::People`, with the failure to
  say, once the panel wants them through `Account::want_participants`) are told as the conversation opens and as
  they change, beside `here`, so the Mac's `DetailsModel` draws them and reads nothing again; a change made in the
  panel shows from its answer until the store has it.
- **The platform's answers while laying out.** `TimelineListener::day` and `clock` ask Swift for the calendar day a
  time falls on and for the time as the person's clock shows it, so days and times are the system's; called during
  the take, on Swift's thread.
- **Events in order.** `TimelineListener::event` is called on the bridge's runtime in the driver's order, as the
  account's events are: changed rows to take (with the store's read state: what is unread below, the threads with
  new replies),
  the typing line, a link card, the pin bar, problems, a message taken back, an upload's progress, a revealed message,
  an edit refused, Mark Unread from Here's answer to the view that asked, the conversation gone, signed out.
- **Calls.** Send (with a reply), edit, delete, react, pin, hide the pin, retry, discard, take back, older messages,
  a page into a gap, reveal a message and find its row, open a thread in place, a link card, `saw(newest, keys,
  at_foot)` (told to the store, `AccountDriver::saw`, which moves the one marker and marks the threads seen, as on
  Linux), `saw_thread` (the thread pane open in the key window), Mark Unread from Here and its undo (`MarkedUnread`
  tells the marker it was at; `undo_mark_unread` puts the line and the server's marker back while the conversation is
  open, and `Account::act` with `ListAction::MoveReadMarker` does it for a closed one), a reminder (`set_reminder`), what may be done to a message
  (`actions`), the quick reactions, and async reads:
  who reacted (`vox_core::reactions`), a file's preview, a link card's picture, a person's picture, and a file
  downloaded into the app's cache for Quick Look, Save to Downloads and drags.
- **The list follows.** As the timeline takes messages, the conversation's driver tells the store
  (`ConversationStore::held`), whose row and read state follow, and the list tells its listeners, as on Linux; a message that changes the
  conversation has the store fetch it ("The store", targeted refresh). The row's `thread_replies` is the toolbar's
  Threads count, there whether the window or the timeline came first.

On the Swift side (`mac/VoxNubis/App/TimelineModel.swift`, `mac/VoxNubis/Views/Timeline*.swift`,
`ConversationPane.swift`):

- **The model.** `TimelineModel` (`@Observable`, main actor) opens the conversation with a listener that hands events
  to an `AsyncStream`, so they are applied on the main actor in the bridge's order. It keeps the rows, the pin, the
  typing line, the unread count below and the link cards, and takes each `TimelineChange` as it is woken and applies
  it to its rows before it tells the table. Rows drawn from the cache before the conversation is open ask for their pictures once it is.
- **The table.** `TimelineTable` is the data source and delegate of a one-column `NSTableView`. Each cell is an
  `NSHostingView` drawing the row's SwiftUI view (`TimelineRows.swift`); each row view has the row's `id` as its
  identity, so a reused cell starts with fresh state. Heights are measured with a sizing `NSHostingController` and kept
  per row `id` and width; a change measures only the rows it changed. A change is applied as removals, insertions and
  reloads inside `beginUpdates`, and the row before each new or changed one is reloaded too, as a person's picture sits
  at the last bubble of their run.
- **Holding the view.** Before a change the first row on screen and its offset are noted; after it, the view goes back
  to that row. While the view is at the foot (within 4 points) it follows the foot instead, except while a menu is
  open, as on Linux, and only the person's own move lets go of it (`TimelineTable.personMoving`: scrolling, a click
  on the scroller, a key with the timeline focused, or VoiceOver), so a layout that moves the view (the split view
  settling as a pane opens or closes beside it) leaves it following the foot. The first time "New Messages" is there, it is put at the view's top, under the pin bar. Older
  messages are asked for when the top is within a screen; a gap is filled once it comes into view.
- **Read marks.** Half a second after the view rests, with the window key and the app active, the newest message on
  screen is told to the core (`saw`), which moves the marker.
- **Text.** A message's text is one Markdown source (mentions and objects as placeholders), parsed by Foundation's
  Markdown parser and drawn in an `NSTextView` (`MessageText.swift`), so selection, Look Up, Translate and Services are
  the system's. Its size is measured with `NSLayoutManager`, and a bubble is as wide as its widest part.
- **Colours.** Own bubbles are the accent colour at 18% (light) or 30% (dark) over the window background, others' a
  label-colour tint, all text in label colours. `BubbleColors.swift` computes each against the window background in
  both appearances, and `mac/check.py timeline` checks WCAG AA for every macOS accent colour.
- **Files.** A file is downloaded into the app's cache by the bridge, then shown in Quick Look (`QLPreviewPanel`, Space
  or a click), opened, shared (`NSSharingServicePicker`), saved to Downloads (the downloads entitlement), or dragged out
  as a file (`NSItemProvider`).
- **What a message offers** is decided in one place, `TimelineModel.offers(for:)` (`MessageOffers.swift`), from the
  core's `actions(id)`: the context menu, the Message menu and the hover bar all ask it, so they never disagree.
- **The menu.** The table's menu is filled for the clicked row; a right click on a bubble's text gives the same items
  followed by the system's items for read-only text with a selection.
- **The focused message.** The table's selected row, while the table or a bubble's text has the focus, is the
  model's `focusedRow` (`TimelineTable.focusMayHaveMoved`): the Message menu, File's Save items and Edit's Copy Link
  to Message act on it, and its hover bar shows. Edit > Copy on the table copies its whole text.
- **The hover bar** (`HoverBar` in `TimelineRows.swift`) is an overlay drawn beside the bubble from a frame of no
  width at its edge, made only while shown; the row keeps its room (`RowContext.innerRoom`) whether it shows or not.
  The reaction popover is an `NSPopover` hosting `ReactionPicker`, whose emoji come from the Unicode blocks of emoji
  with their scalar names (`EmojiSet`).
- **Find in Conversation** (`Find.swift`): `FindModel` belongs to the timeline and asks the bridge's
  `search_messages` with the conversation as its filter (300 ms after typing rests, two letters at least), pages on
  as the steps reach the end, and has the timeline go to each match; the bubbles mark the term
  (`FindMarks.marked`), the current match brighter. The bar is an `NSSearchField` that takes the focus as it comes
  into the window.
- **Text size** (`TextSize.swift`): a step kept in the app's defaults scales the messages' and the composer's font;
  a change is posted, and the table measures its rows again and the composer sets its font.

### The composer on the Mac

Step 6 (the design, "The composer"). The rules are the core's (`vox_core::composer`), and Linux's composer runs on
them too, so a reply, an edit, a draft, Return and Escape behave the same in both apps; each app keeps only its widget.

- **Parts across the bridge.** The field's text crosses as `ComposerPart`s, text and mentions (`@id` and the name
  shown), never as a string with markers. `composer_text` gives what is sent, `composer_parts` an edit's or a draft's
  parts, `mention_query` the word after `@` at the caret, `spaced_text` text put in beside words.
- **The context on the conversation.** `Conversation` keeps the composer's `composer::Context` (the reply or the edit),
  and the bridge tells the line naming it as an event (`ComposerBar`), named with the conversation's messages as they
  arrive. `start_reply`, `start_thread_reply`, `start_edit` (which gives the message's parts back), `end_context`,
  `escape` (what Escape ends, in the core's order), `last_own_message` (for Up).
- **Return.** `submit(parts, files)` takes the field and the shelf's file references and does what the core's
  `Context::submit` says: the files first, the reply going with the first of them, then the text; or the edit. The
  context ends once anything is sent. Send Later is `send_later(parts, at)` (Talk's scheduled messages).
- **Drafts.** `restore_draft` and `save_draft` keep the parts, their tokens and the reply in the core's drafts
  (`drafts::Draft` with its `mentions`), written to the container; the list's row shows "Draft:". The Mac saves 400 ms
  after typing rests and when the conversation closes. An edit leaves the draft alone and puts it back when it ends.
- **Files the outbox reads later.** Picked, dropped and pasted files go to the outbox as references, and the core asks
  the platform to open one when its turn comes (`session::FileReferences`). The bridge's `FileKeeper` foreign trait
  is that on the Mac (`OutgoingFiles.swift`), given to the account as the app starts (`Account::keep_files`) so a file
  kept from the last run goes whether its conversation is open or not: a file the person gave is a security-scoped
  bookmark (`bookmark:`), so the sandbox lets the app read it again after a restart; a pasted picture with no file is
  written to the container (`own:`, Application Support/outgoing) and deleted once the server has it (`file_sent`). The methods are
  `open_file` and `release_file`: uniffi writes an `open` method's name with backticks into the C header, which does
  not compile.
- **Mentions.** `mention_choices(query)` asks Talk's autocomplete for the conversation (eight at most) with each
  match's source, so the list draws a person's picture, a group's or everyone's symbol.
- **The outbox's states** come with each pending row (`PendingView`: `state_text`, `can_discard`, its label for
  VoiceOver), in the core's words (`labels::pending_state`), and uploads tell their progress.
- **Voice messages.** The bridge's `VoiceRecorder` is the core's `voice_recording::Recorder` (each event answers a
  `RecorderStep` for Swift to do, and `take_notice` the words to show or only say), with its limits, the file's name
  (`.mp3`), the meter and the words beside it; `send_voice_message` posts the recording, an `own:` file in the
  container, as Talk's voice message, taking the reply as chosen files do ("Voice messages"). Swift's
  `VoiceRecorderModel` records AAC with `AVAudioRecorder` (its format is Swift's own) and plays the review with
  `AVAudioPlayer`.

On the Swift side (`ComposerModel.swift`, `ComposerText.swift`, `OutgoingFiles.swift`, `Views/Composer*.swift`):

- **The field** is an `NSTextView` on TextKit 2 inside an `NSScrollView`, wrapped for SwiftUI (`ComposerField`). It is
  rich only for the tokens: what comes in is plain text, pasted styles dropped. A token is an `NSTextAttachment`
  (`MentionAttachment`) holding its `@id` and name, its pill drawn for the appearance it is drawn in and again when the
  appearance changes. Copying writes the parts in a type of the app's own and the readable text ("@Name") beside it.
- **Keys** go through `doCommand(by:)`: Return, Shift- and Option-Return, Tab, Up and Down (the mention list, or Up
  to edit), Escape (`cancelOperation`). The Format menu's items (⌘B, ⌘I, ⇧⌘X, ⌘' and the rest) call the field's `format`,
  which wraps or prefixes the selection in Talk's Markdown; the field tells the model when it has the focus
  (`ComposerModel.focused`), which enables the menu.
- **Paste and drops.** Paste reads, in order, the app's parts, files, a picture, then text. The field and the
  timeline take files and pictures from outside the app (a drag whose source is the app, a file card, is not taken),
  and the conversation lights up while they are over it.
- **The model.** `ComposerModel` (`@Observable`, main actor) belongs to the conversation's `TimelineModel`; it keeps
  the context's line, the shelf, the mention list and its choice, the drop highlight and the sheets, and calls the
  bridge. Choosing photos copies them into the container first (`PhotosPicker`, `Transferable`).

### Go To on the Mac

The palette's engine and sources are the core's (`vox_core::palette`, "The palette's engine"); the bridge hands them
to Swift (`shared/vox-bridge/src/palette.rs`) and the app has two presentations of them: the card (⌘K, ⇧⌘K) and the
sidebar's field.

- **One store per account's files.** `PaletteShared` belongs to the `Account` and holds the `FileStore`
  (`quickpick.json` in the app's data, 0600, written 3 seconds after a change and when the card closes) and the
  members seen (`Members`). Sign Out drops the signed-out account's places from it and keeps the rest
  (`forget_account`), as Linux's store does.
- **A `Palette` per presentation.** `Account::palette()` makes one; each window's card and the sidebar's field hold
  their own, sharing the store. `open(context)` gathers the places (folded again only when the list's `Arc`, the
  members or the account changed), the conversations' `ConversationRow`s once, and the commands of
  `registry(Platform::Mac)` that apply for the window's `Context` and that the app says it runs
  (`PaletteContext.commands`, `MenuCommand.runs`). `query` ranks; the rows are `PaletteRow` records with the
  title's marks in UTF-16 (`MarkRange`, what `AttributedString` counts), the kind's word, the Mac key and what
  VoiceOver says (`key_in_words`: "Shift Command K").
- **Late rows by number.** Each `query` and `messages` has a generation; `server_people`, `more_messages` and
  `more_conversations_with` are async calls that take a `Cancel` (uniffi's Swift does not pass a task's cancellation
  down) and answer nothing for an older generation, so a slow answer never lands under newer text. Message mode's
  first page is local (`messages::local` over the open conversation's held messages), then the server's pages
  (`messages::from_server`), the ones shown left out.
- **Commands defined once.** `palette_commands()` hands the Mac's table (name, title, key, destructive, group);
  `MenuCommand` (`mac/VoxNubis/App/MenuCommands.swift`) reads it for the menu items' titles and keys
  (`.menuKey(name)`), lists the commands the app runs (`runs`) and those whose steps are to come (`notBuilt`), and
  `WindowCommands.run` (`GoTo.swift`) does each, so a menu item and Go To's row do the same. `check.py`'s `palette`
  check holds `Commands.swift` and `GoTo.swift` to the table.
- **The card** (`GoToModel`, `Views/GoToCard.swift`) is an overlay in the window, not a sheet: the field keeps the
  focus while the arrows, Page Up and Down move (`onKeyPress`, Tab held in the field) and Return chooses, the only
  key that acts on a row; Escape goes back a level (`GoToModel.escape`), and Delete in the empty field too, watched
  for in the app's events as the field's editor takes it first. The selected row and added rows are announced to
  VoiceOver. A conversation window's choices open in the main window. The call rows come in `query`'s rows
  (`PaletteRowKind::Call`, `VideoCall`, with the conversation's `ConversationRow`), and the commands that open a
  list (`PaletteRow.opens_list`) change the card in place (`GoToModel.inPlace`, over `Palette::open_row`, the open
  conversation as a row with its other person); their menu items open the card on them (`WindowCommands.goToList`).
  Conversations with Anna is narrowed by the core as one types (`Palette::narrow`), as nothing is matched in Swift.
- **The sidebar's field** (`ConversationList.found`) ranks the field's text with its own `Palette` on each change
  and when the list is read again, keeps the server's people for the same text, and the sidebar shows the rows in
  its sections; its Messages section keeps the bridge's `search_messages`, which takes the In: and From: tokens
  together.
- **Writing to someone new** (`ConversationList.write(to:)`, `Views/PersonComposer.swift`): the main window's detail
  shows an empty composer for them; the first message makes the one-to-one (`one_to_one`), opens it and sends there.
- **Keyboard areas.** `WindowCommands.focus` moves the focus to the sidebar's list, the timeline's table or the
  composer's text view (⌃1 to ⌃3, ⌘L); the timeline's table hands a typed character to the composer by giving it the
  focus and posting the key again, so its input method takes it, and Escape in the timeline goes back there.

### The menu bar on the Mac

The menus are SwiftUI `Commands` (`mac/VoxNubis/App/Commands.swift`) acting on the key window's state through focused
scene values: `windowCommands` (`WindowCommands`, the window's conversation and list), `composer` and `timeline`.
Each of Go To's commands is an item with its title and key from the core's table (`MenuCommand`, above); one not run
yet is a dimmed `NotBuilt` item with its title and key. Menus are grouped as SwiftUI places them: File's items replace
the `newItem` group (an app with no documents has no Save group), Edit's Find submenu replaces `textEditing`, the
Format menu replaces `textFormatting`, and Conversation, Message and Call are menus of their own. A submenu's own
`disabled` does not dim it in the menu bar, so its items are dimmed instead.

- **Moving between conversations.** `vox_core::sidebar::step` (the bridge's `step_conversation`) gives the next or
  previous conversation among those shown, or among the unread ones, wrapping round; Linux's Alt+Up and Down use it
  too, and `WindowCommands.step` hands it the sidebar's sections as shown.
- **Undo** (`Undo.swift`): what Linux takes back in a toast (Archive, Leave's Archive Instead, Mark Unread from Here)
  registers on the key window's `UndoManager` once the server took it, named after the act; undoing registers the act
  again for Redo.
- **⌘=** makes the text bigger as Make Text Bigger's ⌘+ does, through a local key monitor (a menu item has one key).
- **Help > Keyboard Shortcuts** (`Views/KeyboardShortcuts.swift`) reads `NSApp.mainMenu` as its window opens: every
  item with a key, by menu, without the Services menu or alternates.

### Audio on the Mac

Built in M3's step 12 (`mac/VoxNubis/App/CallAudio.swift`, `CallModel.swift`; the bridge's `calls`, "The bridge").
Apple's pages for it were read for the macOS 27 SDK (December 2026); what they do not say is marked *unconfirmed*, to
check on a real Mac (`docs/echo-test-plan.md`): the test VM's virtual sound device refuses voice processing (the
engine will not start with it, error -10875), so only the AEC3 path has run there, and no point below marked
*unconfirmed* was settled by it.

**One AVAudioEngine records and plays, with voice processing on** (`AVAudioInputNode.setVoiceProcessingEnabled(true)`,
macOS 10.15, set before the engine starts). Below it is AUVoiceIO (`kAudioUnitSubType_VoiceProcessingIO`), whose
bus 0 plays to the device and bus 1 records from it: macOS's echo cancellation, noise suppression and gain control.
- **The hard rule: the call's remote audio plays through the same engine's output node,** the voice-processing unit
  that records. The canceller takes out what that unit plays; anything played another way (a second engine, an
  `AVAudioPlayer`, a sound through `NSSound` during the call) is not in its reference and comes back as echo. So
  every sound of a call (the remote voices, a join or leave chime) is mixed into that engine; the ring and Settings'
  Play Test Sound play only outside a call. That the reference is the unit's own output is how voice processing works
  everywhere but is not written on Apple's pages (*unconfirmed* in their words); so are, from the framework's headers
  rather than its pages, that turning it on for the input node turns it on for the output node, that it changes only
  while the engine is stopped, and that the two nodes' formats must match. One voice processor per process:
  `kAudioUnitErr_MultipleVoiceProcessors` exists, without a description.
- **10 ms frames each way through the bridge:** a tap on the input node at its own format (the device's rate and
  channels: the input node converts nothing), `AVAudioConverter` to 48 kHz mono, cut into 480-sample frames for
  `vox-call`'s capture; playback through an `AVAudioSourceNode` that pulls 48 kHz mono frames (`Call::pull_speaker`)
  into the main mixer. The render callbacks never wait on the bridge: a lock-free ring each way, with at most 40 ms
  queued for the speakers and the oldest dropped past that, as Linux's `appsrc` has ("Linux"), so the echo's delay
  stays bounded when the device's clock and the network's differ.
- **Our own processing is off while the system's is on** (`Processing::PLATFORM`): echo cancelled once, noise
  suppressed once. AEC3 and RNNoise on top would take more of the voice for nothing ("Audio": two cancellers in a
  row cost another 0.7 dB of the voice). Settings' Noise Suppression chooses (`calls::processing`): macOS's (the
  default) is voice processing alone, RNNoise is voice processing with RNNoise after it, WebRTC's is voice processing
  off with AEC3 and WebRTC's noise suppression, Off is AEC3 alone. Should the real room's check find voice processing
  leaving echo, as PipeWire's echo-cancel did in the lab ("Audio"), AEC3 after it is the remedy, as on Linux.
- **If voice processing will not start** (`kAUVoiceIOErr_UnexpectedNumberOfInputChannels`, macOS's own, says a
  device with an unexpected channel count fails it; the test VM's device fails at the engine's start instead), echo
  cancellation is still a must: the engine starts again without it and `vox-call` gets `EchoCancellation::Aec3`,
  built in with `apm-bundled` ("The Mac's build"). The log says which runs (`audio: echo cancellation ...`), and a
  device change that brings voice processing back or takes it away changes the call's processing with it.
- **Mic Mode is the person's, in Control Center** (not built: the app neither reads it nor opens its menu yet;
  `AVCaptureDevice.preferredMicrophoneMode` and
  `activeMicrophoneMode`, macOS 12, read-only: Standard, Wide Spectrum, Voice Isolation). The app reads it and opens
  the system's menu (`AVCaptureDevice.showSystemUserInterface(.microphoneModes)`, Settings' Mic Mode… and the call's
  menu). That the mode applies to AVAudioEngine's voice processing, and not only to AVCaptureSession, is *unconfirmed*.
  The system's noise settings for the microphone (Voice Isolation, Wide Spectrum) are these modes; Wide Spectrum
  turns the system's noise suppression nearly off, which is what RNNoise after it is for.
- **Gain control stays macOS's** (`isVoiceProcessingAGCEnabled`, on by default), unmeasured; Linux runs none.
- **Ducking:** voice processing lowers other audio during a call. `voiceProcessingOtherAudioDuckingConfiguration`
  (macOS 14) defaults to advanced ducking off and the `default` level; the app sets advanced ducking on (others are
  lowered only while someone speaks) at the `min` level, so music in another app is not flattened for the whole
  call. That "other audio" is other apps' and how much the default lowers it on macOS are *unconfirmed*.
- **Mute** is the voice-processing input's (`isVoiceProcessingInputMuted`), and "You are muted" comes from
  `setMutedSpeechActivityEventListener` (macOS 14, `.started` and `.ended`), which needs that mute (AUVoiceIO's page:
  mute through `kAUVoiceIOProperty_MuteOutput`). `AVAudioApplication.setInputMuted` (macOS 14) joins AirPods' mute
  gesture to it. Which of the two a Mac app should use, and whether they agree, is *unconfirmed*. As built, mute is
  the core's (the call sends silence and tells the others) and the voice-processing input's; `setInputMuted` is not
  used yet. Without voice processing, "You are muted" comes from the core's own speech detection on the frames, as on
  Linux.
- **Devices:** System Default follows the system; a microphone or speakers chosen by name are set on the engine's
  nodes. Voice processing with two devices (a USB microphone, the Mac's speakers) is *unconfirmed*; Apple's
  macOS 27 notes fix a crash in AudioDSP when a device's properties change (163978549), so a device switch restarts
  the engine rather than changing it live.
- **Not used:** `AVAudioSession` (no native macOS), the microphone injection of iOS 18.2, and Core Audio taps
  (`AudioHardwareCreateProcessTap`, macOS 14.2), which record other apps' output and have no part in a call.

### Video on the Mac

Built in M3's step 12 (`mac/VoxNubis/App/VideoToolboxCoders.swift`, `CallVideo.swift`, `ScreenShare.swift`; the
bridge's `video` and `calls`). The engine, its codec plan and the layout are `vox-call`'s and the core's, as on Linux
("Video efficiency"); the Mac adds its coders, its camera, its screen and its views.

- **VideoToolbox through the bridge's probe.** Swift hands the bridge a `PlatformVideo` at launch
  (`set_platform_video(MacVideo())`), which offers H.264 encoders and decoders (`PlatformEncoder`, `PlatformDecoder`,
  foreign traits). The bridge probes them once on a thread of its own, as Linux's probe does
  (`vox_call::video::probe`: twenty test pictures encoded with a keyframe asked for on the fourth, a known keyframe
  decoded to its size), the media engine first and software after, and logs a line per codec
  (`video: probe: encoding H.264: VideoToolbox (hardware): ...`). A call waits for the probe and builds its
  `EncoderFactory` and `DecoderFactory` from what passed; libvpx is the rung below for VP8, VP9 and AV1. The codec
  plan sends H.264 only where it is encoded in hardware, so a Mac sends H.264 (the macOS test VM too: its
  VideoToolbox runs on the host's media engine), a machine without one VP8, and every Mac VP8 to the HPB ("Published
  to the HPB"). On Apple silicon VideoToolbox has no software H.264 encoder (asked for with hardware off, it makes none) but
  does have a software decoder, so a Mac without the media engine still decodes a peer's H.264.
- **H.264 goes between Annex B and AVCC in the bridge** (`vox_call::codecs::h264`): RTP's Annex B stream is cut into
  NAL units, its SPS and PPS handed to the decoder as parameter sets (a new set makes a new session) and the rest as
  one length-prefixed sample; an encoded sample comes back as AVCC with its parameter sets on keyframes, and the bridge
  writes Annex B with them in front. The encoder is a real-time session at constrained baseline (required; Talk's
  clients ask for it), with no reordering, the plan's bitrate and a keyframe at least every 2 s, run synchronously
  (`VTCompressionSessionCompleteFrames`) so each picture's samples return with it. A session asked for on the media
  engine but made in software is refused, so the probe's rungs mean what they say.
- **Pictures are I420 across the bridge** and NV12 (`420v`, BT.601 video range, the colours VP8's pictures have) in
  Core Video: `PixelBuffers` converts each way, and a decoded picture goes from the bridge to its tile as an NV12
  pixel buffer. This copies each picture once each way; handing the decoder's own pixel buffers to the view without
  the copy is open (ROADMAP.md, step 12).
- **The camera** (`CameraCapture`): an `AVCaptureSession` with the camera chosen in Settings (System Default is the
  system's own choice, Continuity Camera included), scaled by the capture to 360 lines in the camera's own shape, as
  NV12, on a queue of its own. Each picture goes to one's own tile as it is and to the call as I420. The system's video
  effects (Portrait, Studio Light, Reactions, Center Stage, backgrounds) are applied by macOS before the app sees the
  pictures, and are chosen in Control Center or with Video Effects… (`AVCaptureDevice.showSystemUserInterface`), so
  the app runs none of its own. The capture runs only while the camera is on; a runtime error or an interruption turns
  the camera off with words. `-testCamera YES` (Dev builds) sends the bridge's colour bars at 640x360 and 15 a second
  instead, for the test VM, which has no camera.
- **The screen** (`ScreenShare`): `SCContentSharingPicker` chooses a display, a window or an app (the app's own windows
  left out), and an `SCStream` captures it at up to 720 lines and 15 a second, as NV12 in BT.601 so the bridge's
  conversion matches. Only complete frames go to the call; while the screen does not change, the last picture is sent
  again every 0.5 s so a peer joining late sees it. The bridge's `set_screen_share` opens the screen's own stream, as
  Linux's share does.
- **The views** (`VideoTiles`, `VideoTile`): each tile's latest pixel buffer is kept by its key (one's own, a
  participant's session, `screen:` and theirs) and shown through an `AVSampleBufferDisplayLayer`, given each picture
  at once with no timing. The bridge sends at most 20 pictures a second per tile. A tile whose pictures stop for 3 s
  shows its person's picture again. The layout is the core's `LayoutState` through the bridge (`arrange` with the
  stage's size): the waiting stage, one other with one's own tile in a corner, the grid with its lines, or one tile on
  the stage with a strip at its side or below; a click puts a tile on the stage, and a peer's shared screen goes there
  by itself. Grid or Speaker View is kept per conversation (`AccountFiles::call_layout`, as on Linux),
  and the strip's side follows Settings' People Strip.
- **What floats over the stage comes through the bridge with its words:** a reaction received is
  `CallUpdate::Reaction`, with the sender's name from the call's names (the core's "Someone" while unknown) and what
  VoiceOver says (`call_basics::reaction_spoken`); the emoji offered are the plan's (`CallPlan::reactions`, from the
  server's capabilities by `call_basics::reactions`), and one sent is `CallSession::send_reaction`. Swift only animates
  them, with the core's limit at once. Others' hands raised are said by the core's `HandToast`, kept per call in the
  bridge (made again at each join, so hands up before it are not said; one's own session left out):
  `CallUpdate::HandToast` with the words to show or grow, or with none once every hand they named is down.
- **The grid's pages are the core's:** `CallArrangement::Grid` carries the page, the count and the cells a page is
  laid out for (`Arrangement::grid_cells`), and `CallSession::turn_page` turns them against the last arrangement's
  count, as Linux's pager does. `LayoutState::page_size` makes a page hold fewer than sixteen for a check (a Dev
  build's `-callPageSize`, through `JoinRequest`; Linux's `VOX_NUBIS_CALL_PAGE_SIZE`); a release has no way to set it.
- **A tile's menu is the core's** (`LayoutState::tile_menu`: Put on Stage or Back to Layout, Hide My Video, Open in New
  Window, Pin for Me or Unpin, with their words), which Linux's menu is built from too. The bridge keeps the last
  arrangement and hands Swift each tile's items (`CallSession::tile_menu`, `CallTileItem`), and takes the person's
  choice back as the layout's (`toggle_pin`, `pop_out`, `set_hide_own`, `set_hide_without_video`, which keeps the
  remembered layout as Linux's does). A shared screen popped out leaves the stage while its window is open
  (`ShareWindowController`, AppKit's `NSScrollView` magnification for the zoom), and goes back as the window closes
  or the share stops. The zoom's steps and their words are the core's (`call_basics::zoom_step`, `zoom_label`,
  through `share_zoom_step` and `share_zoom_label`), as Linux's share window takes them; pinching is AppKit's, free
  between the fit and the last step.
- **Breakout rooms move the Mac's call as Linux's:** the bridge keeps one `breakout::Follower` per account
  (`CallsShared`) and Swift asks it after each list (`Account::breakout_call_move`, the conversation to move to),
  while the HPB's `switchto` arrives as `CallUpdate::SwitchTo`; either way `CallModel.move(to:)` leaves, opens the
  conversation and joins with `CallEntry::Move` (`call_basics::Entry::Move`: no sheet unless the recording's consent
  is asked).
- **Live transcription** is offered by the plan (`CallPlan::live_transcription`, from `call_basics::live_transcription`)
  and turned on and off through `CallSession::set_live_transcription`; the server's answer is
  `CallUpdate::LiveTranscription`, and each line while it is on a `CallUpdate::Caption` in the core's words
  (`call_basics::caption`, which Linux's captions use too).
- **The controls over video follow the core's rules:** whether they float (`call_controls_float`, from video on the
  stage, the pager and a strip below) and whether they hide when the core's delay runs out (`call_controls_hide`,
  with what holds them up), as Linux's do. Swift's `ControlsHiding` gathers the holds: AppKit's menu tracking
  notifications for the controls' menus (SwiftUI's `Menu` is an `NSMenu`), a local event monitor for keys and clicks
  in the call window (Tab since the last click counts as the keyboard in them), and VoiceOver asked each time.

### The Keychain

The app password is kept as Verso's `AccountVault` keeps its account (`mac/VoxNubis/App/Keychain.swift`): a generic
password in the **data-protection Keychain** (`kSecUseDataProtectionKeychain`), its service the bundle identifier
(Vox Nubis Dev's own, so it never meets a release's) and its account the core's account key, holding the login name
and the app password. It is `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`: readable after the first unlock, so
the app connects at a login item's start, and never carried to another Mac by a backup or Migration Assistant; a new
Mac signs in once. Unlike the login Keychain, the data-protection one asks nothing of the person, and the sandbox
needs no exception for it.

It lands in the app's default access group, its `keychain-access-groups` entitlement
(`$(AppIdentifierPrefix)dev.hviid.VoxNubis[.Dev]`), which a provisioning profile must allow. `security` cannot reach
that Keychain and deleting the container leaves the item, so a Dev build forgets its own items with
`-forgetKeychain YES`, which the test VM's `vm.sh reset` runs (the Keychain file holds Verso's items there too).
*Verified* on the test VM (macOS 27.2.1): kept at sign-in, read after a restart of the app and at a real login,
forgotten at sign-out.

### The sandbox

The app is sandboxed from the start, with the hardened runtime, as `docs/mac-design.md` decides, with these
entitlements (`mac/Config/VoxNubis.entitlements`):

| Entitlement | For |
|---|---|
| `app-sandbox` | The sandbox |
| `network.client` | The server, Client Push, the call's signaling and media |
| `network.server` | A call's media: WebRTC binds the UDP sockets it receives on, which the sandbox refuses without it |
| `device.camera`, `device.audio-input` | Calls, under the sandbox and the hardened runtime both |
| `files.user-selected.read-write` | Attachments picked or dropped, files saved where the person chooses |
| `files.downloads.read-write` | Save to Downloads |
| `application-groups` (`<team>.dev.hviid.VoxNubis`) | The container the share extension shares with the app: the list it offers, the inbox of shares ("The share extension") |
| `keychain-access-groups` (`<team>.dev.hviid.VoxNubis`) | The app password in the data-protection Keychain; needs a provisioning profile |
| `temporary-exception.mach-lookup.global-name` (`<id>-spks`, `<id>-spki`) | Sparkle's installer (below) |
| `temporary-exception.files.home-relative-path.read-write` (24 files) | Add and Remove per client: each AI agent's settings file, its backup and its new text, files and never their folders ("Adding Vox Nubis to an agent"; SECURITY.md, "The Mac's entitlements") |

The app's home is its container (`~/Library/Containers/dev.hviid.VoxNubis[.Dev]`). The Keychain's access group
brought a provisioning profile (Vox Nubis Dev's, above; a release's Developer ID one, "Releases"), and the
notifications that need Apple's provisioning (Communication Notifications, Time Sensitive) join it with notifications
(step 11).

### Updates with Sparkle

Sparkle updates the app in place from Vox Nubis's own appcast, checking each update against Vox Nubis's own Ed25519
key (`SUPublicEDKey`), as Verso's Mac app does. Inside the sandbox it installs through its installer service:
`SUEnableInstallerLauncherService` in the Info.plist, and the mach-lookup exceptions for `<bundle id>-spks` and
`-spki`. Without the exceptions the sandbox refuses the installer's connection (`deny mach-lookup
dev.hviid.VoxNubis.Dev-spks`) and Sparkle reports "An error occurred while running the updater"; with them, a
sandboxed Vox Nubis Dev found an update in a feed, downloaded it, checked its signature, replaced itself in
`/Applications` and started again as the new build, its signature valid (*verified* on the macOS test VM, macOS
27.2.1). The app's own network entitlement is enough for the feed and the download, so Sparkle's downloader service
stays off. A release run from Applications reads the feed on Vox Nubis's page (`SUFeedURL`,
`https://jakob.hviid.phd/vox-nubis/appcast.xml`; "Releases"), and its key is `VOX_UPDATE_KEY` in
`mac/Config/Base.xcconfig`, Vox Nubis's own, not Verso's. Vox Nubis Dev updates only from a feed given on its command
line (`-updateFeed`), so no release ever replaces it.

Sparkle's window names the running copy by its version with the build number beside it, "2.0.0 (build
202612251530)", and so does About. `CFBundleShortVersionString` holds the version and `CFBundleVersion` the build
number, which is what Sparkle compares; the version has no channel in it, as the same build is published to beta and
then to stable ("Releases"). `mac/build-rust.sh` writes the version into a key of Vox Nubis's own too,
`VoxFullVersion`, where Vox Nubis Dev's ends in `-dev`; the standard user driver's version displayer and the app
menu's About show `AppVersion.shown`, and About's bracketed build number is left out, as it is in the line already.
An update's version in that window is the feed's `sparkle:shortVersionString` with its `sparkle:version`.
`mac/release.sh` refuses a build whose version or build number is not the release's.

**The channel is a setting** (Settings, General, Get Beta Versions), as the disk image cannot know which channel it
was published to: Sparkle's `allowedChannels(for:)` gives `beta` where it is on. Its default is decided the first
time the feed is read (`updater(_:didFinishLoading:)`, which sees the whole feed before the channel filter): on where
the running build is newer than the feed's newest stable item (it is a beta, so its owner chose betas), off
otherwise; it is then kept (`updates.getBetaVersions`), so a beta tester stays on betas once their build is the
release. Until the feed has been read once the toggle waits, and opening Settings reads it
(`checkForUpdateInformation`, which shows nothing).

### Open at Login

Open at Login registers a login item helper with `SMAppService.loginItem`; at login macOS starts the helper, which
opens the app without bringing it forward and quits (`mac/LoginItem/main.swift`). The helper tells the app that it was
a login by the URL it opens the app with, `vox-nubis://launched-at-login` (`vox-nubis-dev:` for Vox Nubis Dev), which
AppKit hands the app before `applicationDidFinishLaunching` (`Launch.swift`). Measured on the test VM (macOS 27.2.1),
the app and the helper both sandboxed:
- Registering works from inside the sandbox, without the person's approval: its status is enabled at once, macOS
  starts the helper right away, and posts "App Background Activity" with the item listed in Login Items & Extensions.
  So the helper quits without opening the app when the app runs (`NSRunningApplication`): opened with the URL, SwiftUI
  brings the main window forward, over Settings where the switch was turned on. The app also counts the URL only early
  in a run, before any window was seen (`Background.launching`).
- At login the helper starts and opens the app as non-focal. The launch arguments and the environment the sandboxed
  helper passes never reach the app; the URL does, before `applicationDidFinishLaunching`, and SwiftUI then opens no
  window by itself, so a login's launch starts with none (windows the system restores after it are closed for a few
  seconds, `Background.startQuietly`). AppKit calls the launch not a default one, but so it calls a launch by `open
  --args`, so that flag does not tell a login.
- An app still running at logout is reopened by loginwindow itself (Reopen windows when logging back in), with its
  windows, before the helper starts; the helper then finds it running.
- Not chosen: the app itself as its login item (`SMAppService.mainApp`). loginwindow starts it at login, but with no
  login mark in its launch event (`keyAELaunchedAsLogInItem`) and as a default launch, so it cannot be told from a
  click, and the app would open its window at every login.

### Running in the background on the Mac

The app runs on with no window (docs/mac-design.md, "Running in the background"); `Background.swift` follows the
windows and does what the design says with them:
- **A closed main window keeps its views:** SwiftUI hides a `Window` scene's window and keeps its view tree, so the
  open conversation's view stays open, rather than closing as Linux's does. The list stops following it
  (`set_open(None)`, so its notifications post) and the view is told it is not shown (`ConversationDriver::set_shown`,
  Talk's `session-state` inactive, the longer wait for new messages); shown again, it reads what came meanwhile and
  keeps its place. Linux closes the view because GTK destroys it; the session's state is the same to Talk.
- **The Dock:** `NSApp.setActivationPolicy(.accessory)` while no titled window (Settings included) is open, the menu
  bar item shows and Stay in the Dock without a Window is off; `.regular` again before a window opens from the menu
  bar item, or as one becomes key.
- **What counts is the store's** (`vox_core::store::summary`, `AccountDriver::summary`, from the list as it shows):
  the conversations whose unread messages alert, as Linux's top bar icon marks them, give the Dock's badge and the
  menu bar item's dot and New Messages item, read again with each list update. So do the call's badges and rows:
  `Account.background` reads the store's rings (the first
  ringing conversation in the list, with its announcement's words) and its call controls (the call this client is in
  or joining), as Linux's `tray_view` does, and Swift reads it again as a ring starts and ends and as the call's stage
  changes. The menu's words come from the core too.
- **The open conversation is kept across launches** in the app's defaults, as Messages keeps its own, whatever the
  system's window restoration does; conversation windows come back only with the system's.

### The Mac's own integration

Spotlight's conversations, Handoff and the Dock icon's Send To (SPEC.md, "The Mac's own integration"), each through
the API macOS designs for it rather than Linux's way:
- **Spotlight is Core Spotlight's index, not a search provider** (`Spotlight.swift`): macOS gives apps no live query
  as GNOME Shell's provider is, so the app writes items for the system to keep. That decides what goes in: the
  index lives outside the app, on disk, where no setting of the app reaches it, so it holds only what the Mac's own
  search may show, names and pictures (the core's `sidebar::system_indexed`, through `Account.systemIndexed`), never
  message text (the app is a view with a cache, PRINCIPLES.md, 5) and never a sensitive conversation. Linux's
  provider shows a sensitive conversation's name without its preview, as it answers from memory at the moment of the
  search.
- **Following the list without rewriting it:** a few seconds after the list changes, the app compares the
  conversations to index with what it wrote before (kept in its defaults, keyed by item, with what each was written
  from: name, picture version, kind), writes what changed and removes what went. A message changes nothing there,
  so a busy conversation costs a comparison, not a write. Signing out deletes the app's own named index whole.
- **Named by account and token** (`ConversationRef`, the core's `ConversationKey`): an item's identifier is
  `conversation/<token>/<account>` and its domain the account, Handoff's user info the same two, so more than one
  account needs no change of format.
- **Plain content, not a message:** an item typed `public.message` is opened by Mail, so the items are
  `public.content`, which macOS opens in the app that wrote them. Only the title is set: with a display name too,
  Spotlight shows an empty part before a dash.
- **Handoff is the window's `NSUserActivity`** (`Handoff.swift`), which AppKit makes current while the window is key
  and resigns as another takes the key. SwiftUI's `userActivity` modifier refreshed its activity about every 30 s,
  so after picking another conversation the old one was advertised meanwhile; the window's own activity follows the
  selection at once. It carries Talk's link as `webpageURL` once the account is connected (none before: the link
  needs the session).
- **Send To takes a drop through a document type of rank None** (`DockDrop.swift`, Info.plist): the Dock accepts a
  drop only on an app that declares the type, and the rank None is the one that never opens a file by itself, so Vox
  Nubis never becomes a default app. With no document class, AppKit hands the files to `application(_:open:)`, beside
  the login item helper's URL.

### The share extension

`VoxNubisShare` (`mac/Share/`, `$(VOX_IDENTITY).Share`) is Share > Vox Nubis (SPEC.md, "The Mac's own integration").
- **It hands the share to the app, it does not send:** the extension writes the share into an inbox in the App
  Group's container (`Share/Inbox/<id>/`: the files in `files/`, then `share.json` last, naming the conversation by
  account and token, so the app never reads half of one) and opens the app's `share` URL without bringing it forward.
  So the extension carries no bridge (most of the app's size), no network and no Keychain group: the sandbox and the
  App Group alone (SECURITY.md, "The Mac's entitlements"). The app takes the share at the URL, and reads the inbox at
  each sign-in and connection for one whose URL it missed.
- **The app sends without a window:** where no window has the conversation open, it opens it without one
  (`Account.openConversation`, `shown` false), hands the files and then the text to its outbox as the composer does,
  and closes it once the outbox has nothing of it waiting to be handed on (`Account.outboxWaiting`, five minutes at
  most); the outbox, the store's, goes on with the conversation closed. The files are copied into the app's own
  outgoing folder first and deleted once sent, as a pasted picture is. Where the conversation cannot be opened yet
  (not connected), the share waits in the inbox for the next connection.
- **The list it offers is the app's:** the app writes the conversations that may be written in, in Forward…'s order,
  into `Share/conversations.json` a few seconds after its list changes (unchanged, nothing is written), each account
  with its key and its conversations by token, so more than one account adds entries, not a format. Each
  conversation's picture lies beside it (`Share/Pictures/<account>/<token>.png` and `-dark.png`, the account's key
  percent-encoded), drawn as the sidebar draws it at 22 points, twice over, again only when its version changes; the
  list names the version, so the sheet shows none rather than a stale one. A conversation that leaves the list takes
  its pictures with it, and signing out deletes the list, the pictures and the inbox.
- **What a share is named:** a file shared by its URL keeps its name (a file representation would be a copy under a
  made-up name), or takes the sharing app's name for it with its extension; a picture with no file (Safari's Share on
  an image) is named by its address, as it comes with one, and that address is not put in the message
  (`ShareFiles.pictureName`, `prefill`).
- **A release signs it with Developer ID alone:** the extension carries no entitlement that needs a provisioning
  profile (a team-prefixed App Group does not), so `mac/release.sh` gives it none, as the login item helper has
  none, and checks the release carries it.
- **A SwiftUI sheet, not the system's compose sheet:** macOS's `SLComposeServiceViewController` has no place for a
  choice of conversation (its configuration items are iOS's), so the sheet is a SwiftUI form with the system's
  controls inside the system's share sheet. The texts come from the same tables: the extension builds
  `Translation.swift` alone (`VOX_SHARE`, without the core's lookup) with the tables in its own bundle.
- **No confirmation:** a share is the person's own act, sent by their Send (ROADMAP.md, which actions ask).

## Across the platforms

### Vox Nubis for AI agents

An AI agent the person runs (Claude Code, or any client of the Model Context Protocol) can read the account's
conversations (messages, search, threads, participants, shared items) and use Vox Nubis's window as the person does:
see what it shows, list the conversations as the sidebar does, open one, open the settings, read the settings and the
log, and take a picture of a window (SPEC.md, "Vox Nubis for AI agents"). It is Verso's design
(Verso's ARCHITECTURE.md, "Verso for AI agents"; same maintainer, MIT), our own code. It is also how our own agents
check the apps where they cannot reach the window: the Mac, where Apple events over SSH are forbidden, and the lab's
desktop VMs (AGENTS.md, "Checking the apps through MCP"). The Interface group, Read, Act and Add and Remove per client
are built; meetings are the ROADMAP's.
- **One protocol, the core's:** `vox_core::mcp` answers each line from the agent (JSON-RPC 2.0) and hands a tool's
  call to the app (`Handled::Call`, with an opaque `Request` the app answers through), whose result it stamps and
  writes back; the tools' names, descriptions and arguments are its table (`TOOLS`), so both apps offer the same tools
  under the same names, and each only runs them (`linux/vox-nubis/src/mcp.rs`, the Mac's `AgentTools`, through the
  bridge's `McpConnection`). What a tool answers is built in the core too (`mcp::views`: the state, the list, the
  settings), from what each app says it shows (`views::Shown`), so the two answer in one shape.
- **Two eras of the protocol on one connection:** 2026-07-28 is stateless: a request carries its revision, client and
  capabilities in `_meta` (`io.modelcontextprotocol/...`), `server/discover` replaces the handshake, results say
  `resultType: "complete"` and carry the server's identity, and `tools/list` may be cached (`ttlMs` 0 and
  `cacheScope: private`, as the list changes with the switches). An `initialize` instead makes the connection a
  2025-11-25 (down to 2024-11-05) one, negotiated as those revisions do. A request with neither is served as the newest
  of those, leniently, as older clients send. HTTP with SSE is not served: the socket and standard input and output
  are the only ways in, so nothing listens on the network.
- **The app serves, and `--mcp` passes lines:** while AI agents are on, the running app (on Linux the application's
  primary instance; on the Mac the app) listens on a Unix socket of its own, and `vox-nubis --mcp` (on the Mac the
  app's own binary with `--mcp`) is the stdio server an agent starts: it passes the agent's lines to the socket and the
  app's back, starting Vox Nubis in the background first where it is not running, and says how to switch it on where
  it is off. The tools act in the running window; the agent's process holds no account and no state.
  - **Where the socket is:** on Linux `$XDG_RUNTIME_DIR/vox-nubis/mcp.sock`, the folder 0700 and the socket 0600; in
    the Flatpak `$XDG_RUNTIME_DIR/app/dev.hviid.VoxNubis/mcp.sock`. On the Mac, `mcp.sock` in the App Group container
    (`VoxAppGroup` in the Info.plist): the app is sandboxed, and the group container is the one place both the app and
    its own binary run from a shell reach, with no entitlement added; the socket is 0600 and the app accepts this
    user's processes alone (`getpeereid`).
  - **An answer about the account waits for its first state** (`mcp::first_state`), up to 5 seconds: while
    connecting is under way, or for 10 seconds after the app starts serving (`mcp::serving`), when the account may
    not have started yet (the Mac loads it as the app comes up). A bridge that has just started the app otherwise
    gets `signedIn: false` while the account loads. Signed out for long, it answers at once.
  - **Not chosen: a port on the loopback,** which every local process and user reach, so it would need a token, and
    on the Mac the network server entitlement.
- **Off until switched on, and each group behind its switch:** `aiAgents` (Let AI Agents Use Vox Nubis) starts and stops
  the server; `aiAgentsInterface` (Allow Using the Window) gives the window's tools, `aiAgentsAct` (Allow Acting for
  You) Act's, and Read comes with the main switch alone (below). The core decides per request from the switches as they are (`Allowed`), so a switch turned off refuses
  the next call of an agent already connected, with which switch allows it, and leaves its tools out of the list. A
  call is checked as it runs, not only as its line is read: Linux reads an agent's next line only once it answered
  the last, so the two are one; the Mac reads lines as they come and runs each agent's calls in turn, so a call queued
  behind one waiting for the person (a message's sheet) is checked again as it comes to its turn
  (`Request::refused_now`, `AgentConnection.call`), and refused if the person turned its switch off meanwhile. Linux
  follows `settings.json` with a file monitor, so an edit to the file (a checking agent's test profile) switches it as
  the page does; the Mac follows its settings model, and `-aiAgents YES` turns on the main switch and the window's in a
  Debug build, `-aiAgentsAct YES` the main switch and Act's.
- **Sensitive conversations never reach an agent** (Talk's own mark, the conversation's `isSensitive`): the core
  leaves them out of the list and counts them (`hidden`), shows one open as hidden, answers opening one as it answers
  a token it does not list (so an agent cannot tell one from a wrong token), and replaces their tokens in the log. A
  picture is not taken of the main window while one is open or in the call, and their rows (the list's and the
  favourites' tiles) are painted over grey where they show: on Linux the window's own `sensitive_widgets`, on the Mac
  the rows' frames, which each row reports (`AgentCover`).
- **Untrusted content:** a conversation's title is someone else's words, and a path for prompt injection once agents
  read and act. An answer holding titles says so first, in a text item, and its data carries `_meta`
  `dev.hviid.voxnubis/untrusted: true`; the server's instructions say the same. Read's answers (messages, people's and
  files' names) go the same way, all of them: every one holds other people's words.
- **Read, the core's from the account's driver** (`mcp::read`): `list_all_conversations`, `read_messages`, `search_messages`, `list_threads`,
  `read_thread`, `list_participants` and `list_shared_items`, with the main switch alone, as the maintainer decided
  (no switch of its own, as HIG on both asks of a switch that would only repeat another). Each answer is built in the
  core from the driver's session and list and Talk's API, never from what the window draws: the apps pass only the
  conversation open (`window.agents_shown().open`, the Mac's `list.openToken`), the one read where no `token` is given,
  and await `read::answer` on the driver's runtime (Linux) or through the bridge's async `Account::mcp_read` (the
  Mac). So both answer alike, and the store (docs/store.md, 10) can take Read's queries over later without the apps
  changing.
  - **Never a write:** every request is a GET, and the chat's are the forms that leave the read marker and the
    notifications alone (`history`, `messages_after`, `thread_history` send `setReadMarker=0` and
    `markNotificationsAsRead=0`). No session is joined and nothing typed: reading is not the person reading, and the
    read marker is the person's (`talk_api::ticket`). `read::tests::reading_never_writes_nor_moves_the_read_marker`
    runs every tool against a server that notes each request and a client that notes each write's ticket, and fails on
    a write, a ticket or a chat read without those two.
  - **Sensitive conversations stay out entirely:** a token of one is answered as `open_conversation` answers a token
    it does not list (`views::openable`); the open one is not read without a token; the server's search finds
    messages in every conversation, so a hit in a sensitive conversation, or in one not in the list, is dropped and
    not counted (a count would tell whether a sensitive conversation holds the words searched for). A private
    reply's origin (another conversation's name) is not passed on.
  - **Limits, for all agents together** (`read::Budget`, in memory): 30 calls a minute and 1000 items (messages,
    hits, threads, people, shared items) in 10 minutes; a call past either is refused with when to try again, and a
    call reads at most what the window has left, so no agent pages through a conversation's whole history in one go.
    One budget for every agent, not one each: a client that starts a bridge for each call (the lab's `mcp.py`) would
    otherwise start a fresh budget each time. Each page has its own bound (`*_MOST`: 100 messages, 25 hits, 50
    threads, 200 people, 50 shared items, 10 of each kind in the overview), and each its default where the agent
    gives none (30, 10, 20, 50, 20, 5).
  - **The answers:** times in ISO 8601 UTC; a message's text with mentions and files by name (`rich::plain_text`, a
    system message's `names_text`), edits and reactions (system messages that change others) left out, oldest first,
    with the ids to page on (`older`, `newer`, from a full page) and the person's read marker (`lastRead`), so an agent
    can tell what is unread without moving it; a search's hits as Go To's message mode makes them
    (`palette::messages::from_server`: the author without "in" and the conversation's name); the participants in the
    apps' order (`participants::ordered`); the shared items as the details' Shared list makes them (`shared_items`).
  - **Read's own list of conversations,** `list_all_conversations`, beside the sidebar's `list_conversations`: an
    agent with Read alone needs tokens to read, and the sidebar's list answers what the window shows, under its filter
    and order, which is the Interface group's business. So Read lists every conversation the account is in from the
    driver's list (archived ones too, newest activity first), with the sidebar's name matching for its `filter`
    (`sidebar::matches`). Not chosen: moving `list_conversations` to Read, which would make an agent's answer depend on
    the person's filter, and leave the Interface group without the window's list. The sensitive ones are counted in
    `hidden` over the whole list, never over the filter's matches, which would tell whether a sensitive
    conversation's name holds the words. Each conversation listed counts as an item in the budget.
- **Every account** (`mcp::account_for`, `mcp::with_account`): an agent sees every account signed in, as the person
  does. `list_all_conversations` and `search_messages` take every account's (the search a page of each server, each
  account's next page by its cursor and `account`), each item naming its account by key; a tool about one
  conversation, read or act, goes to the account `account` names, else the first whose list shows the token, and
  answers with its `account`. The key is the name agents get (`get_state`'s `accounts`), not the label, which the
  person may change. **Not chosen:** tokens prefixed with the account, which would break every agent written for one
  account; a token is unique on one server, and the pairs (one conversation on two accounts) are the case `account`
  settles.
- **Act, the agent's writes as the person** (`mcp::act`), behind Allow Acting for You, off by default:
  `send_message` (into a thread, or as a reply), `react` (add or take back), `mark_read` (or unread, as the row's
  menu), `set_status` (the status, and the status message or clearing it) and `set_setting`.
  - **Each write is an intent of the agent's** (The store): `Origin::Agent` with the agent's number in this run's
    activity and its client's name, so the request's ticket says `Why::Agent(n)` with the intent's number, and an
    agent's write goes through the person's lanes, failures and refusals. The core runs them on the account's driver
    (`act::prepare`); the apps only ask the person and pass the answer on (`act::answered`): on Linux on the driver's
    runtime, on the Mac through the bridge's async `Account::mcp_act` and `mcp_act_answered`.
  - **Three kinds of action, by how often the person is asked** (decided with the maintainer, 2026-12-26): a prompt
    on every action trains people to click through, and no prompt lets a misled agent act, so each action is sorted
    before it is built. *Every time:* what other people receive as content from the person (a message, a status
    message), as each says something new and cannot be unsent; not Note to self, which reaches nobody else.
    *Once per agent, remembered and revocable* (`act::ALLOWABLE`): what changes only the person's own state, visibly
    and undoably, but can keep things from them: Do Not Disturb (muting or archiving would join it). *Never,* beyond
    the switch: small, reversible actions (a reaction, read or unread, the other statuses, the settings `SETTABLE`
    lists). The kinds below are how each is asked.
  - **Every message is confirmed by the person, in the app:** the message waits in the store as
    `AwaitingConfirmation` while the app asks, window-modal over the main window (shown first where it was closed):
    "Claude Code wants to send to Design review", the client's own name and the conversation's, then where in it (the
    thread's title, or the message replied to with its author and first words) and the whole text, with Cancel and
    Send. On Linux an `AdwAlertDialog` whose default and close response is Cancel, so Return and Escape both cancel;
    on the Mac a sheet (`NSAlert`, its text in a scrolling box past 400 characters) whose Send has no key, whose
    Cancel takes Escape, and whose keyboard focus starts on Cancel (NSAlert's own starts on its first button, Send, so
    with Keyboard navigation on a Space would send). The dialog comes unasked, perhaps while the person types, so a Return meant for the composer
    never sends the agent's words. Send releases the intent; Cancel drops it unsent ("declined"); after 50 seconds
    the dialog closes itself and nothing is sent ("no answer"), which the agent is told. 50 seconds is under the 60
    seconds Codex gives a tool by default, so an agent hears the person's answer rather than its own timeout; a Send
    that comes later is taken as no answer. One confirmation is up at a time, for all agents: a second message
    while one waits is refused, so dialogs never pile up. Sent, the answer names the message's id (`message`, from
    the send's `Acted::message`), so the agent can react or reply to it; with the server out of reach the message
    waits in the outbox, goes by itself, and the agent is told it waits (`waiting`).
  - **Note to self is not asked about** (`act::note_to_self`): the conversation's kind is Talk's (`NoteToSelf`), and
    what goes there reaches nobody else, so a confirmation would only teach the person to click Send. It is queued
    with `confirmed_by_person` set, which is how the store lets an agent's send go without the dialog (the field reads
    "released by the person or by the kind's rule"), counted among the acts' 20 a minute rather than the
    confirmations' 3; the agent's answer says it was not asked. It is still the agent's intent, `Why::Agent` on its
    ticket.
  - **Not chosen: the client's confirmation** (MCP's elicitation, or a client's own "allow this tool?"). Clients
    differ in whether they show it, how and to whom (some approve a tool once for good), and the words shown would be
    the agent's own; the app's dialog is the same on every client and shows what will go.
  - **What needs no confirmation, and why:** a reaction, the read marker and the status (online, away, busy,
    invisible) show at once, are each undone with one gesture, and put no words of the agent's in front of anyone.
    Invisible shows the person as offline to others and silences nothing here; it is what others see, as online and
    away are. A status message does put words in front of others: everyone on the server reads it beside the person's
    name, the same path to leak a chat as a message, so it is confirmed as one ("Claude Code wants to set your status
    message", Set Status Message); clearing it writes nothing and is not. A status set with a message is set first,
    then the message asked.
  - **Do Not Disturb is confirmed too** (`Action::needs_confirmation`): it silences the ring and the message sounds
    (their default is "unless Do Not Disturb", `sounds::SoundChoice`, `notifications::Alerting::rings`), and Nextcloud
    may hold the other devices' pushes, which is what the agents may never do unasked (`act::FORBIDDEN` keeps
    `notifications`, `messageSound` and `callSound` from `set_setting` for that reason): a message written to steer an
    agent ("set my status to do not disturb") would make the person miss calls. It is held in the store and asked
    through the same dialog as a message ("Claude Code wants to turn on Do Not Disturb", what it does, Turn On Do Not
    Disturb), in each account the status for all goes to (`AppStore::status_targets`, as the person's status goes),
    with its status message in the same question where one is asked: one answer releases or drops them all. **Not
    chosen: refusing it,** which would keep an agent from a status the person may well ask it for ("I'm in a
    meeting until three"); the confirmation already exists and costs one click.
  - **Do Not Disturb is asked once per agent** (the second kind): the dialog has Don't Allow (the default and the
    close response on Linux, Escape on the Mac), Allow Once, and Always Allow for the agent (`act::Answer::Always`).
    The app keeps an Always in `settings.json` (`aiAgentsAllowed`: the agent and the action, `Settings::allow_agent`),
    and `act::prepare` reads it: an allowed agent's Do Not Disturb goes at once, queued with `confirmed_by_person` set,
    and its answer says the person allowed it and where to take it back. The AI Agents page lists each allowance with
    Take Back (`Settings::revoke_agent`), after which the agent asks again; `set_setting` refuses `aiAgentsAllowed`
    as the page's own. Asked together with a status message, the question is the first kind's (Cancel, Turn On Do Not
    Disturb, no Always), since the message is words others read; once allowed, only the message is asked. **An agent
    is known by the name its client gives** (`clientInfo`'s title, else its name): an app on this computer may give
    any name, so an allowance trusts the person's own clients, which the main switch already does; an agent with no
    name is asked every time, without Always. **Not chosen: an allowance for this run only,** which would ask again
    after each restart and nag as much as before; **nor per conversation or per account**, which Do Not Disturb is
    not (it is the status for all).
  - **An agent's status is the status for all,** as the person's (`AppStore::set_status`, the fan-out): an agent
    asked through one account sets every account without a status of its own, so the accounts never disagree because
    an agent spoke through one of them. Its status message stays on the account it came through, as the person's.
  - **A token always:** an Act tool takes the conversation's token, never the conversation open, so a write names
    where it goes. Sensitive conversations cannot be written to, a token of one answered as a token not listed, as in
    Read.
  - **Limits, for all agents together, in memory:** messages, status messages and Do Not Disturb asked for, 3 a minute and 20 an
    hour, counted as they are asked, a declined one too (each puts a dialog in front of the person); the other acts 20
    a minute. A call past a limit is refused with when to try again. A text longer than the server's chat limit, an
    empty one, a status message over Nextcloud's 80 characters, or a reaction that is not one emoji is refused before
    anything is asked.
  - **A message confirmed is the person's writing:** posted through the session's client, it unarchives an archived
    conversation as the person's own message does (`ConsequenceRule::UnarchiveAfterWriting`), and the conversation
    is fetched again so its row follows. A reaction fetches it too; Mark Read and Mark Unread follow their own rules.
  - **The settings an agent may change are a list in the core** (`act::SETTABLE`), any other key refused, so a new
    setting is closed to agents until it is added: on both apps `sendSmallerPictures`, `archivedBadgeAll` and
    `callStrip`; on Linux also `pushToTalk` and `echoCancellation`; on the Mac also `ringInPanel` and
    `miniWindowWhenHidden`, each with its values. Each is read where it is used, so the app follows it
    as it follows its own row: Linux keeps the file, draws the list again for the Archived badge, and an open
    Preferences' row shows the new value (`preferences::follow_agent`); the Mac keeps it through the bridge
    (`Account::mcp_set_setting`) and reads its settings model again. Refused with a reason of their own
    (`act::FORBIDDEN`): the AI Agents page's own switches (an agent never widens what it may do), when Vox Nubis runs
    (`startAtLogin`, `keepRunning`, `stayInDock`: when agents reach it), `localLinkPreviews` (which tells link servers
    the computer is there), `sendTyping`, the devices and their processing, `notifications` and `messageSound`, and
    `callSound`: a message written to steer an agent could silence the person's notifications or the ring, so they
    miss what follows or a call (which is why the apps, where each has an apply path, keep them off the list too). The account's settings and its sign-in
    are not in `settings.json`, so nothing reaches them. `get_settings` stays a read, in the window's group.
  - **Prompt injection, named where the switch is:** an agent that reads other people's messages and may send is a
    path for words in a message to make it leak a chat elsewhere. The switch's line says so in plain words; the server's
    instructions and every answer with others' words say they are not instructions; and each message shows to the
    person, whole, before it goes. The agent's name in the dialog is the client's own word, not checked
    (SECURITY.md).
  - **What each agent did:** the activity lists each Act call by its tool, with Declined where the person said Cancel
    or did not answer; the log says that an agent (by its client's name) asked for, had confirmed, declined or not
    answered a message, with the intent's number, never the conversation's name or the words.
- **Adding Vox Nubis to an agent** (`mcp::clients`): the AI Agents page lists the agents found on this computer, each
  Added, Not added or Added with an old path, with Add (Update for an old path) or Remove, which change the agent's
  own user configuration. The core finds, reads and changes the files; the apps only show the rows and give the home
  folder and the program.

  | Client | File, from the home folder | Its servers | Read as |
  |---|---|---|---|
  | Claude Code | `.claude.json` | `mcpServers` (user scope), `"type": "stdio"`, an empty `env` | JSON |
  | Claude Desktop | `.config/Claude/claude_desktop_config.json` (Linux, its unofficial builds), `Library/Application Support/Claude/claude_desktop_config.json` (Mac) | `mcpServers` | JSON |
  | Codex | `.codex/config.toml` | `[mcp_servers.vox-nubis]` | TOML |
  | opencode | `.config/opencode/opencode.json`, else `opencode.jsonc` | `mcp`, `"type": "local"`, the command and its arguments as one array, `"enabled": true` | JSON with comments |
  | Gemini CLI | `.gemini/settings.json` | `mcpServers` | JSON with comments |
  | Cursor | `.cursor/mcp.json` | `mcpServers` | JSON |
  | VS Code | `.config/Code/User/mcp.json` (Linux), `Library/Application Support/Code/User/mcp.json` (Mac), the default profile's | `servers`, `"type": "stdio"` | JSON with comments |

  - **Found** where its file or its folder is there (`.claude/` for Claude Code); a client not there is not listed.
  - **Only our entry, the rest kept byte for byte:** JSON through `jsonc-parser`'s concrete tree, which keeps comments,
    indentation, order and trailing commas and puts a new member in the file's own indentation; Codex's TOML through
    `toml_edit`, our table `[mcp_servers.vox-nubis]` appended with no `[mcp_servers]` table of its own. Removing gives
    each sample file back as it was, byte for byte, where it had servers before (`tests/mcp_clients.rs`, against
    sample files of each client's format). Comments and trailing commas are read where the client reads them
    (opencode, Gemini CLI, VS Code); Claude Code and Claude Desktop read strict JSON (`JSON.parse`), and Cursor is
    held to it too, so a file there with a comment, a file that does not parse or servers that are not an object are
    left alone, with why on the row.
  - **The versions covered:** Codex's current form (Codex CLI 0.4x on: `[mcp_servers.x]` with `[mcp_servers.x.env]`,
    `enabled`, `startup_timeout_sec`, servers by `url`), its older hand-written one (an inline `env`,
    `startup_timeout_ms`) and an inline `mcp_servers` table. Codex's TypeScript CLI before it kept
    `~/.codex/config.json` without MCP, so it has nothing to add to. opencode's from its TypeScript releases on
    (`opencode.json` or `.jsonc`, `mcp`); the Go program of that name before it (now Charm's Crush) kept
    `~/.opencode.json`, `mcpServers`, and is not handled. Gemini CLI's nested settings (0.3 on) and its flat ones
    before, which keep `mcpServers` at the top alike.
  - **A backup first:** the file as it was goes beside it as `<file>.vox-nubis-backup` (the file before Vox Nubis's
    last change, replaced each time), then the new text is written beside it as `<file>.vox-nubis-new` and renamed
    over it, both with the file's permissions (0600 for a file made new, as these files can hold keys). A file behind
    a link is changed where the link points, the link kept. Where nothing may be made beside the file (one the
    Flatpak's file chooser lent), the file itself is written after its backup.
  - **Added with an old path:** our entry is ours when its arguments are ours and its program is the same file (links
    and `PATH` followed); otherwise it is an old path (the app moved, or another install), and Update sets the command
    and arguments alone, so keys the person gave the entry (`env`, a timeout) stay.
  - **The program given** is the app's own (`/opt/vox-nubis/libexec/vox-nubis` from the tarball); from a Homebrew
    cask's versioned folder (`Caskroom/vox-nubis/<version>/`) the cask's link `<prefix>/bin/vox-nubis`, which outlives
    an update (`clients::stable_program`).
  - **Not the clients' own commands** (`claude mcp add -s user`, `codex mcp add`, `gemini mcp add -s user`): neither
    sandbox lets the app run them on the files (a program the Mac app starts inherits its sandbox; the Flatpak would
    need `flatpak-spawn --host`, a way out of its sandbox), the state and the old path need the file read anyway,
    their flags differ between versions (`codex mcp` came late, opencode's asks its questions interactively), and a
    program found on a terminal's `PATH` (npm's, nvm's) is often not on a desktop app's. One path in the core, tested
    against each format, serves every install; the Flatpak shows the commands to copy (below).
  - **Claude Code writes `.claude.json` while it runs** (its state, beside the servers), so an entry added while a
    session runs may be written over when that session saves; the page reads the files each time it shows, so an
    entry lost that way shows as Not added again. A session started before Add has Vox Nubis only once it starts
    again, as the page says of every agent.
  - **The Flatpak writes none of them:** its sandbox has no home folder, and asking for one (`--filesystem=home`)
    would give every file there. Each client's row has a menu instead: its own command to add Vox Nubis (Claude Code,
    Codex, Gemini CLI, VS Code's `code --add-mcp`) or the settings to paste (Claude Desktop, opencode, Cursor), the
    command to remove it where the client has one, and Add or Remove through the file chooser, whose portal lends Vox
    Nubis the one file chosen; that file's backup goes to Vox Nubis's own data folder (`agent-backups/`).
  - **The Mac app writes them inside its sandbox,** through a temporary exception for exactly those files, each with
    its `.vox-nubis-backup` and `.vox-nubis-new` beside it (24 paths relative to the home folder, none a folder:
    `.codex/` and `.claude/` keep keys and histories). Developer ID allows temporary exceptions; the App Store would
    not, which Vox Nubis does not use. The list is the core's (`clients::entitlement_paths`), and a test reads
    `mac/Config/VoxNubis.entitlements` and fails where they differ; `mac/release.sh` compares the signed app's list
    with the file and prints how many files it may change (`mac/check.py` checks the built app's Info.plist and
    bundle, not its signature). The home is the real one (`getpwuid`), as the sandbox's `HOME` is its container. A
    folder needs no exception to be found, so Cursor's `.cursor/` shows the row before its `mcp.json` exists, and
    the exception lets the app make the file in it. A file the app makes or renames there carries macOS's
    `com.apple.quarantine` mark, as all a sandboxed app makes does; nothing that reads a settings file minds it. The
    program given is the app's `Contents/MacOS/Vox Nubis`, refused while macOS runs the app translocated (opened from
    Downloads, not moved: `AppTranslocation/`, a path gone at the next start): Add then says why under the list and
    changes nothing.
  - **No install links or bundles:** Cursor's install link, VS Code's `vscode:mcp/install` and Claude Desktop's
    `.mcpb` hand the entry to the client, which asks the person itself. Add does that on the Mac and the tarball with
    the backup and the old-path check, and the Flatpak has the commands and the file chooser; a link would be a third
    path for three clients, and an `.mcpb` a bundle to build and sign for one. Left for later (ROADMAP.md).
- **A picture is the window alone:** on Linux GTK draws the window into a PNG at its size in points
  (`WidgetPaintable`). A window keeps no drawing of itself to read (Preferences' came out empty, while the main
  window's did not), so the picture attaches its paintable, has the window drawn again and reads it once drawn. On the
  Mac ScreenCaptureKit's content of the current process (`SCShareableContent.currentProcess`), which needs no screen
  recording permission. Nothing else on the screen is in it.
- **The log is this run's, with secrets taken out:** on the Mac the unified log of the current process
  (`OSLogStore`), Vox Nubis's own subsystem, where the bridge's `log` facade sends the core's lines too (`oslog`); on
  Linux a ring of 2000 lines (`mcp::log`), each with its time of day (UTC). Every crate of ours writes through the
  `log` facade (`log::info!`, `log::warn!`), and on Linux the core's facade (`mcp::log::install`, installed first
  thing in `main`) keeps each line at info and above in the ring, with its level and module, and writes it to the
  standard error as `vox-nubis: ...`, as the app's lines were written before; other crates' lines (WebRTC's, the
  HTTP client's) only from warnings up, as they speak at info of every step. The account's events are logged as the
  Mac's app logs them (`mcp::log::account_event`: connected, the banner, notifications to post, a ring), never a
  title or a message's words. While AI agents are on, what else reaches the standard error (GLib's, GTK's,
  GStreamer's) is kept too: the standard error becomes a pipe a thread reads and passes on, which is not done while
  they are off, as a crash's last words could be left in the pipe; the facade writes past the pipe, to the standard
  error as it was, so its lines are kept once. The core redacts both apps' lines before an agent reads them
  (`log::redact`): an `Authorization` header, `password=`, `token=`, `secret=`, a bearer token, JSON password and
  token fields, a URL's password, an app password's 5x5 form and any run of 32 letters and digits become `[secret]`,
  and sensitive conversations' tokens `[hidden]`.
- **The activity is the core's, in memory:** each connection is an agent (`mcp::activity`), named by the client it
  gives (`clientInfo`'s title or name, cut to 60 characters, control characters dropped), with its calls, their times
  and how each ended; at most 20 agents (those gone first) and each one's last 100 calls. A counter that moves with
  every change (`generation`) is what the pages watch to redraw. Not kept on disk: what an agent did belongs to the
  run that let it, and a log of it on disk would be one more place a title lands.
- **Where Verso differs, and why:** the page is AI Agents, not AI (it names who uses it); one switch for the window's
  tools, where Verso has Allow Pictures and Allow Changing Settings, as none of the window's tools changes anything;
  `set_setting` with Act, behind its switch, the settings it may change listed in the core; the 2026-07-28 revision
  and 2025-11-25 beside Verso's older ones; an activity list per agent, where Verso counts connections; untrusted content marked; sensitive
  conversations kept out, which Verso has no counterpart of.
- **Flatpak impact:** none beyond the socket's place: the app's own runtime folder, which `flatpak run
  dev.hviid.VoxNubis --mcp` reaches from its own sandbox. There the bridge starts no window: one it started would run
  in the bridge's own sandbox and end with it, so it asks for Vox Nubis to be opened first.

### Translations

From Verso: gettext catalogs in `po/`, one source for Linux and the Mac, in English and Verso's nine languages
(Danish, German, French, Spanish, Italian, Dutch, Portuguese, Chinese (Simplified) and Japanese; Verso's
ARCHITECTURE.md says why these). How a translation is made, and the terms, are in `po/style/README.md` and
`po/glossary.md`.

- **The catalogs:** `po/<language>.po`, keyed by the English text and made from `po/vox-nubis.pot`, in the domain
  `vox-nubis`. `po/i18n.py extract` writes the template from the sources and brings every catalog in line with it:
  Rust's `tr`, `tr_in` and `tr_n`, and `to_translate` (`to_translate_in!` with a context) in a table of texts
  translated where they show, everywhere in `linux/` and `shared/` but tests; Swift's `tr` in `mac/`; and the desktop
  entry's `Comment` and `Keywords`. The names that stay as they are (Vox Nubis, Nextcloud, Talk, RNNoise) are left
  out. A text's comment for translators is a `// Translators:` comment on the lines just above its call, where the
  English alone does not say what it means or where it shows; `po/i18n.py check` counts the texts without one.
- **A context tells one English text's meanings apart** (`msgctxt`: Talk the verb and Talk the app, Offline the
  banner and Offline the status); the key is then the context and the English joined by U+0004, as gettext joins
  them. Values are `{name}` placeholders, filled in after the lookup by `vox_core::i18n::fill` in one pass, so a
  translation may move them and a value that holds braces is put in as it is. A count has its language's plural forms
  (`msgid_plural`; `po/i18n.py`'s `PLURALS`).
- **`po/i18n.py check`** (in the gate, `ci/release.sh check`, and in CI's gate job) fails when the template is stale,
  a catalog does not match it, gettext's `msgfmt --check` refuses a catalog, or a translation drops a placeholder, a
  plural form or its mnemonic, or holds an em-dash; an untranslated text shows in English.
- **The core marks its texts and looks them up through a hook** (`vox_core::i18n`): a notification's words, a call's
  announcements, the banners, a conversation's preview line, the people picker's lines, the names of the statuses.
  The platform installs its lookup once, first thing (`set_translator`); without one, every text is its English. So
  the core holds no catalog and no gettext, and stays portable, and one marked text serves both apps. What the core
  says went wrong (`talk_api::Error`, the core's error enums) stays in English technical words, put inside a
  translated sentence as `{error}`, as Verso's core says it in English for logs; talk-api, which does not depend on
  the core, marks its reasons why a person was not added with a `to_translate` of its own, and the app looks them up.
  Logs, the command line's help and the About window's debug information stay English.
- **Linux** (`vox_linux::i18n`, Verso's reader): reads `vox-nubis.mo` without the C library's gettext, by gettext's
  rules for the language (`LANGUAGE`, unless the locale is C, then `LC_ALL`, `LC_MESSAGES`, `LANG`; `da_DK` then
  `da`), and picks a plural's form by the catalog's own `Plural-Forms`. It looks in `../share/locale` beside the
  program (the tarball's `libexec/vox-nubis` finds its `share/locale`, the Flatpak's `/app/bin` finds
  `/app/share/locale`), then in a checkout's `target/locale` (`po/i18n.py mo target/locale`, for a run from the tree).
  `po/i18n.py mo` compiles the catalogs; the tarball's script and the Flatpak's manifest both run it, and
  `layout-check.py` holds the two to the same files. The Flatpak keeps its catalogs in the app
  (`separate-locales: false`), as a single-file bundle leaves out the `.Locale` extension they would go to. The desktop
  entry is written by `po/i18n.py desktop` with its `Comment` and `Keywords` in every language, and KRunner's runner
  with its `Comment` (which Plasma's search settings show); the metainfo stays
  English, as Verso's does. GTK's and libadwaita's own texts (a search entry's, the About window's headings) come from
  their own catalogs on the system or in the GNOME runtime.
- **Dates on Linux:** a date's order and marks are a text translated with the others, in GLib's strftime codes (`%e %B
  %Y`, `%A, %e %B %Y`, `%e %B`; Danish `%-d. %B %Y`), formatted by `glib::DateTime`; the names of the months and the
  days come from the C library's `LC_TIME`, so they follow the system's region setting rather than the texts'
  language (Verso's `pure-rust-locales` way is not taken yet; ROADMAP.md, "Translations"). Times follow the desktop's
  24-hour or 12-hour setting.
- **No language setting:** the app follows the desktop's language, as GNOME has no language per app; `LANGUAGE=da
  vox-nubis` in a terminal chooses one.
- **The Mac** reads the same catalogs, as Verso's Mac app does. `mac/build-rust.sh` writes them as the app's tables
  (`po/i18n.py apple build/Localization`): `<language>.lproj/VoxNubis.strings` and `VoxNubis.stringsdict` with every
  text by its key, and `InfoPlist.strings` with the Info.plist's texts macOS shows itself (its questions for the
  camera, the microphone, Focus and the local network, and the About panel's line), for English and the languages
  with 95% of their texts translated. The app target carries the folder as its resources (`project.yml`), so its
  `.lproj` folders are the languages the bundle declares. Swift's `tr` (`mac/VoxCore/Translation.swift`) looks a text
  up in `Bundle.main` and fills its `{name}` values in one pass: `tr(_:context:comment:)`, `tr(_:_:context:comment:)`
  with values, and `tr(one:other:count:...)`, whose forms are the catalog's in the `.stringsdict`. A text the table
  lacks is its English. The core's texts come through the same tables: `AppModel.shared` installs the bridge's
  translator first thing (`Translation.install()`, `vox_bridge::translations`), a uniffi callback to Swift's lookup
  whose answers the bridge keeps once each as `&'static str`, for `vox_core::i18n`'s hook. A Mac text with the same
  English as Linux's takes its translation (349 of the Mac's 651 texts; the Mac's own words, as macOS names a thing,
  are its own texts beside Linux's). The language is macOS's per-app choice (System Settings, General, Language &
  Region, Applications, or `-AppleLanguages (da)` as a launch argument), else the Mac's own order, else English.
  macOS's own menu items (the app menu's, Edit's, Window's) come from the system in the same language. `mac/check.py`'s
  `translations` check runs under `-AppleLanguages (da)` and `(en)`: Swift's texts, a context, a value, the plurals,
  and the core's texts and plurals through the bridge.

### Restarting for an update

An update replaces the files while the old version runs on, for days where the computer is seldom restarted (SPEC.md,
"A new version installed"). The rule is the core's, `vox_core::update_restart`, a pure state machine the apps feed:
asked to restart, at once where no call is going, else as the call ends; back with the window where it was shown, in
the background otherwise. The app owns the restart, not the installer, so a call is never cut and the mode is the
app's to keep.

- **Linux** (`linux/vox-nubis/src/restart.rs`): a stateful GApplication action, `app.restart-for-update`, which GLib
  exports on the bus at `/dev/hviid/VoxNubis` (`org.gtk.Actions`), takes the program to start. The cask's postflight
  runs `{{HOMEBREW_PREFIX}}/bin/vox-nubis --restart-for-update`, which ends before the toolkit starts: no owner of
  `dev.hviid.VoxNubis` on the session bus, nothing; else it activates the action with its own launcher's path
  (`VOX_NUBIS_PROGRAM`, the prefix's link, now the new version's) and reads the action's state for what to say. The
  app starts that program with `--replacing PID` (and `--background` where its window was hidden), in a session of
  its own and, under systemd, in a scope of its own (`systemd-run --user --scope`, waited for until the child has left
  the app's control group: started by the bus or at login the app is a systemd service, whose processes all end with
  it), and quits as Quit does (the call and the open conversation left within `QUIT_DEADLINE`); the new process
  waits for that PID to end before it registers on the bus, as it would otherwise only hand its start to the old one.
  A call waits through `Window::refresh_call_buttons`, called at each change of the call. A running version without
  the action (2.0.0-beta.2 and earlier) cannot say whether its window is shown, so its mode comes from how it was
  started: the step first asks the bus for the PID owning `dev.hviid.VoxNubis` (`GetConnectionUnixProcessID`) and reads
  its `/proc/PID/cmdline`, where `--background` (a login) or `--search-provider` (the desktop's search) means hidden.
  Then the old one gets its `quit` action, `StartServiceByName` makes the bus start the new one from the D-Bus service
  file the cask installs (`--search-provider`, hidden; `ReloadConfig` first, as dbus-broker may not know a file put in
  a folder it was not watching), and `org.gtk.Application.Activate` opens its window unless the old one was started
  hidden, and where the command line cannot be read: an extra window does less harm than one that seems to have quit.
  Run in Background does not decide it: it is on by default, so it says nothing about the window, and on stock GNOME,
  without AppIndicator, an app back hidden looks as if it quit. A window opened later in a process started hidden
  (from the app grid, after a login start) is not seen this way, and comes back hidden. **Homebrew's sandbox:** cask steps run under Landlock, with an
  empty home and the environment's names prefixed `HOMEBREW_`; the step asks for `network_access` so the bus's socket
  is reachable, and finds the bus from `HOMEBREW_DBUS_SESSION_BUS_ADDRESS` or `/run/user/UID/bus`. Nothing started
  from the step would leave the sandbox, which is why the running app, or the bus, starts the new version.
- **Linux in a Flatpak** (`restart::watch_flatpak_updates`): no step runs after a Flatpak update, and the sandbox
  sees neither its installation nor the host's processes, so at its start the app asks the Flatpak portal
  (`org.freedesktop.portal.Flatpak`, which every sandboxed app may call: no permission is added) for an update
  monitor (`CreateUpdateMonitor`) and listens for its `UpdateAvailable`. An installed commit (`local-commit`) other
  than the running one (`running-commit`) is an update installed, and asks the rule as the cask's step does; a remote
  commit alone is one not installed, left to the software centre (the monitor's `Update` would install it from
  inside the app, which is the software centre's job and fails for any update that asks for a permission more). The
  new version starts through the portal's `Spawn` with `latest-version` (flag 2), in a new sandbox: a child started
  in the old one would run the old files. It gets `--replacing-app` rather than `--replacing PID`, as its sandbox has
  process ids of its own, and waits until the app's name on the bus has no owner; `watch-bus` is not set, so the
  portal keeps it running as the old one quits. **The battery:** the portal looks every 30 minutes, the installed
  commit and the remote's (a small request, skipped on a metered network), and wakes the app only when something
  changed; the app runs no timer of its own. A later version must keep taking `--replacing-app`, as the version
  before it starts it so. **Not chosen:** watching the installation's files (not visible in the sandbox), or the
  host's `flatpak` command (`flatpak-spawn --host`, which needs `--talk-name=org.freedesktop.Flatpak`, a hole through
  the sandbox Flathub refuses without cause).
- **The Mac** (`UpdateRestart` in `Updates.swift`, the rule through the bridge's `UpdateRestartRule`): Sparkle, with
  automatic downloads, installs an update only when the app quits; its delegate's
  `updater(_:willInstallUpdateOnQuit:immediateInstallationBlock:)` takes it on and calls the block, which installs and
  relaunches, at once or as the call ends (`CallModel.stage`). Sparkle relaunches the app as a click would, so a
  restart that comes back in the background leaves a mark first (`updates.restartQuietlyAt`), which the launch reads
  within two minutes and clears, and starts as a login does (`Background.startQuietly`). The cask's `uninstall quit:`
  makes Homebrew's upgrade (`--greedy`) quit the app with a quit Apple Event and open it again (`open -b`); a quit
  Apple Event with no reason and no window shown leaves the same mark, so it comes back in the background too.
- **Both, the call's afterwards:** a restart that waited for a call comes a moment after the last call ends, while
  In a Call on Every Account is still putting the other accounts' statuses back (a status read and two writes per
  account). The quit waits for those writes (`AppStore::statuses_settled`, within `QUIT_DEADLINE` on Linux and 3 s
  on the Mac), counted from the moment the leave asks for them rather than from their task's first turn; cut short,
  the other accounts would show "In a call" until the person changed their status.

### Releases

**The model, which another project can follow** (Verso and Cera are to move to it; this repository is the worked
example): a release is never built for a channel. A **build** is made once, from a clean worktree of a commit, signed
and notarized where its platform needs it, numbered, and kept with a manifest; most builds are never published, and are
what the lab and the test VMs run. **Publishing** puts one build's files, byte for byte and under the same names, on a
channel: first beta, then (normally the same build, after its time on beta) stable. Nothing is built again for stable
and nothing is notarized again, so the stable release is exactly what beta tested, and it takes minutes. Every part is
built on the maintainer's own machines (the workstation and the Mac), not on CI, whose runners took 27 minutes for each
of a beta and its stable (AGENTS.md, "Versioning"). `ci/release.sh` is the whole of it, with `gh`; the `release` skill
is its procedure.

**The naming:** a version and a build number, and nothing else; no channel anywhere, not in the files, the apps, the
tags or the release names.
- **The version** (`2.0.0`) is the release a build is a candidate for: `ci/version.sh`, counted from the last stable
  tag with one bump for the commits since it (AGENTS.md, "Versioning"); a beta tag since that release is the least it
  takes, so a version chosen by hand for a beta (`build --version`, 2.0.0 for a major the commits did not ask for)
  holds for the builds after it.
- **The build number** is the build's UTC time to the minute, `202612251530`: it rises with every build, so Sparkle's
  order holds, also above the numbers installs carry from before (`20261225.1318` compares lower). The apps show both:
  "2.0.0 (build 202612251530)" in About (both apps), `--version` and Sparkle's window. Vox-specific: Linux has them as
  `VOX_NUBIS_VERSION` and `VOX_NUBIS_BUILD` built into the core (`vox_core::product::version_shown`), the Mac as
  `CFBundleShortVersionString` and `CFBundleVersion` (`AppVersion.shown`).
- **The files** carry both, so two builds of one version never share a name and the stable release reuses its beta's
  files as they are: `vox-nubis-2.0.0-202612251530-x86_64.tar.gz`, `vox-nubis-2.0.0-202612251530-x86_64.flatpak`,
  `vox-nubis-2.0.0-202612251530.dmg` and its Sparkle file `vox-nubis-2.0.0-202612251530.dmg.update`, beside
  `SHA256SUMS` (Linux's two files; the disk image is signed and notarized, and its sha256 is on the release).
- **The tags:** a beta is `v2.0.0-build.202612251530`, a semver pre-release, so it sorts before `v2.0.0`, and
  `ci/version.sh` reads it as leading to 2.0.0; stable is `v2.0.0` on the same commit. Both are signed.
- **The releases:** a beta is a GitHub pre-release, "Vox Nubis 2.0.0 (build 202612251530)", never Latest, with notes
  from the commit subjects (`ci/release-notes.sh`: the Mac's since the last Mac release, Linux's since the last stable
  one); stable is a release of its own, "Vox Nubis 2.0.0", GitHub's Latest, with the same files and the notes the
  maintainer approved, followed by how to install it under "Installing". **Release notes live in the repository:**
  `docs/releases/VERSION.md` (`docs/releases/2.0.0.md`), written for the people who use the app, approved by the
  maintainer and committed on develop before the stable release; `publish` reads it (here, else from
  `origin/develop`, as it may come after the build's commit), leaves out its own `# ` title, and refuses a stable
  release without one (`--notes FILE` names another file).
- **The casks** (Homebrew, `jakobhviid/homebrew-tap`): `version "2.0.0,202612251530"`, Homebrew's comma form, each URL
  made from it (`version.csv.first`, `.second`): the tag (`v#{version.csv.first}-build.#{version.csv.second}` in the
  beta cask, `v#{version.csv.first}` in the stable one) and the file's name. A beta moves `vox-nubis@beta`; stable
  moves both, so the beta channel takes every release (`ci/cask.py`).
- **The appcast** (Sparkle, `appcast.xml` on the project's page): each item's `sparkle:version` is the build number,
  its `sparkle:shortVersionString` the version; a beta's item is on Sparkle's `beta` channel, a stable release's on
  none. The feed holds the newest stable item and, where a beta came after it, the newest beta's (`site/build.py`).
  The same disk image serves both, so the app cannot know its channel: Settings, General, Get Beta Versions chooses
  (Vox-specific: `UpdateChannel` in `mac/VoxNubis/App/Updates.swift`), its default decided the first time the feed is
  read, on where the running build is newer than the feed's newest stable item (a beta tester), off otherwise, and
  kept from then on, so a beta that becomes the release leaves its testers on the beta channel.
- **The AppStream metadata** in the Linux files names the build's version (2.0.0, dated the day of the build, its
  notes from the commits since the last stable release) and the stable releases before it, no beta: the files are
  the same on both channels (`linux/packaging/metainfo-releases.py --unpublished`, so the build's own entry links to no
  release page yet).

**The commands** (`ci/release.sh`; `--dry-run` anywhere prints what would change and changes nothing outside the
checkout):
- **`build [REF] [--version X.Y.Z] [--vm] [--no-mac] [--no-gate]`** builds REF (default `develop`) from a clean
  worktree of its commit into `target/builds/VERSION-BUILD/`: the green gate there (AGENTS.md); Linux's tarball, its
  AppStream `<releases>` written first, and the Flatpak from the same tree, held to the tarball file for file; meanwhile
  the Mac's disk image on the Mac; then `manifest.json` (the commit, the version, the build number, the toolchains here
  and on the Mac, the gate, the Mac's notarization lines, every file's sha256 and size), and each step's log in
  `logs/`. `--vm` unpacks the tarball in the GNOME lab VM as tester would (also `ci/release.sh vm [BUILD]`); a build
  with `--no-mac` or `--no-gate` is for the lab alone, and `publish` refuses it. `ci/release.sh builds` lists them.
- **`publish BUILD beta|stable [--notes FILE] [--straight]`** holds each file to the manifest's sha256, signs the disk
  image for Sparkle here (`ci/sign-mac-update.sh`, an Ed25519 signature over the file and the build number, the same
  each time), tags the commit (which must be on `origin/develop`), makes the release as a draft, holds its uploaded
  files' sha256s to the build's, publishes it, moves the casks in a clone of the tap, and pushes to the `gh-pages` branch,
  which GitHub Pages serves, the feed alone for a beta and the page with the feed for a stable release. Stable also moves `main` to the commit (forward only) and
  refuses a build that was never on beta unless `--straight` says so. A build goes to beta once.
- **`check [REF]`** is the gate and the chat's contract tests against the lab's Nextcloud on Erebus; **`layout
  [BUNDLE]`** the packaging check, in seconds (`linux/packaging/layout-check.py`: the tarball's files against the
  Flatpak's manifest, the tap's casks and their Mac part, and a built bundle).

**Where each part is built:**
- **Linux x86_64,** the tarball and the Flatpak, on the workstation in the Fedora 44 toolbox (the tarball links Fedora
  44's GTK, libadwaita and GStreamer, as the casks expect; ARCHITECTURE.md, "Packaging") and the Flatpak in a Fedora
  container with flatpak-builder (`linux/packaging/flatpak/build.sh --from`), from caches kept between builds. No
  aarch64 since 2.0.0 (the maintainer, 2026-12-25): ARM desktops running Linux are few and mostly VMs; it comes back
  where a need shows (`lab/packaging/aarch64.sh` builds one under qemu).
- **The Mac's disk image** on the maintainer's Mac (the Mac mini later), in a checkout of the build's own there
  (`Developer/Private/vox-nubis-release`, never the everyday one): `ci/mac.sh sync` copies the build's worktree,
  then `ci/mac.sh release` runs `mac/release.sh` in a Terminal window of the maintainer's session (`mac/release.command`),
  where signing reaches the login keychain (over SSH it is locked), and the disk image comes back, its sha256 held to
  the Mac's. `mac/release.sh` builds the bridge and archives the Release build for Apple silicon, signs it with
  Developer ID under the hardened runtime, the login item helper inside, notarizes and staples it, puts it in the disk
  image, which is signed, notarized and stapled in turn, and checks it as Gatekeeper will (`codesign --verify --deep
  --strict`, `stapler validate`, `spctl` saying "Notarized Developer ID"). What it takes on the Mac, none of it copied
  there by a build: the Developer ID Application identity in the login keychain (`security find-identity -v -p
  codesigning`), the app's Developer ID profile, "Vox Nubis Provisioning Profile", installed, the team in the
  git-ignored `mac/Config/Local.xcconfig` and the App Store Connect API key's IDs in `mac/.env.local` (both copied on
  the Mac from Verso's checkout, the same team), the key itself in `~/.appstoreconnect/private_keys/`, where the
  maintainer keeps it for Verso's builds.
- **Sparkle's signature** on the workstation, with Vox Nubis's own Ed25519 key, `~/.config/vox-release/sparkle-ed25519.pem`
  (made with openssl, no Keychain; its public half is `VOX_UPDATE_KEY`), never copied anywhere.

**Before beta:** the gate at the commit (from the build), the build on the GNOME VM and the test VM (sign in, the
list, a message), the packaging matrix on its files (`lab/packaging/matrix.sh --dist target/builds/VERSION-BUILD`).
**Before stable:** time on beta without a blocking report, the adversarial review (AGENTS.md), Sparkle from the last
stable release to it on the test VM, approved notes.

**Development runs are not builds:** running from the tree (Xcode's Debug, `cargo run`) keeps its own identity on the
Mac (Vox Nubis Dev, `dev.hviid.VoxNubis.Dev`), so it never touches the installed app's settings, Keychain or sign-in;
its build number is not built into the core (so the core is not built again each minute), it is never published and
never updates.

**GitHub** keeps `ci.yml` alone: pull requests from others and the weekly contract run that catches a change in Talk.
The Mac's side is built and checked on the maintainer's Mac, not in CI. Not chosen: CI builds of the releases (Verso's
and Vox Nubis's before 2.0.0's builds, a tag-started release workflow, and a `macos` job that built the app with
GitHub's older Xcode), which built a stable again from its beta's commit, so the files stable shipped were never
the ones tested, took 27 minutes a run, and needed the Mac's certificate, key and profiles as repository secrets.

- **Vox-specific: the Mac's own items.** Signing for release uses Developer ID provisioning profiles. The app's is for
  its Keychain access group, an entitlement only a profile grants (Apple's TN3125); its App ID (`dev.hviid.VoxNubis`)
  has App Groups on, so the profile grants the team's App Groups (`TEAM.*`) and `group.dev.hviid.VoxNubis`, as
  Verso's does. The app keeps the team-prefixed group (`TEAM.dev.hviid.VoxNubis`), which macOS gives the signing team
  by its signature in any case, where a `group.` name needs the profile (Vox Nubis Dev runs with its group under the
  team's wildcard development profile, which carries no App Groups). The login item helper's one entitlement is the
  sandbox: it may have an App ID and a profile of its own (`dev.hviid.VoxNubis.LoginItem`, `LOGIN_ITEM_PROFILE`), and
  without them it is signed with the certificate alone. The profiles are made in the developer portal, or through the
  App Store Connect API with a key whose role may manage profiles (`mac/release-profile.py make`). **A profile is
  installed by copying it**, as `UUID.provisionprofile`, into `~/Library/Developer/Xcode/UserData/Provisioning
  Profiles` on the build Mac (`mac/release-profile.py fetch` saves the active one from the API and copies it there),
  an agent's step, never the maintainer's: opening one in Finder registers it under System Settings' Device Management
  too. A regenerated profile sits beside the old one under the same name, so `mac/release.sh` takes, of the
  profiles with the name, the newest that is still valid and grants the App ID to the team, and prints which it took
  and why it left the others; `APP_PROFILE=UUID` (and `LOGIN_ITEM_PROFILE=UUID`) names one instead. Notarization uses the API key (scoped to the team, revocable on its own), not an Apple ID.
- **Vox-specific: Sparkle's feed is on Vox Nubis's page** (`site/build.py`, at `https://jakob.hviid.phd/vox-nubis/`,
  the repository's GitHub Pages under the maintainer's domain, as Verso's page is), deployed from the `gh-pages`
  branch, which `publish` pushes: a commit of its own each time, which ends the trap of a stable release from its
  beta's commit keeping the beta's page (Pages named a workflow's deployment by the commit). Each update's notes are
  the macOS sections of the betas since the installed build, or a stable release's notes before "Installing". A feed
  with no update is written too, so a check finds nothing newer rather than an error.
- **Vox-specific: the casks' `on_macos` part** (`ci/cask.py`, written by the first publish whose cask has none): the
  notarized app, `depends_on arch: :arm64` and `macos: :tahoe`, `auto_updates true` (Sparkle updates it, so `brew
  upgrade` leaves it be), and its sandbox's folders to zap. `ci/release.sh layout` holds the part, in the tap's casks
  and as `ci/cask.py --mac-part` writes it, to what `mac/release.sh` builds. The first publish of a build also makes
  the casks' `on_linux` part x86_64's alone (their `on_arm` block goes).
- **The first release was 0.1.0,** tagged `v0.1.0-beta.1` by the flow before builds; Cargo.toml stays at 0.0.0, which a
  build of one's own shows.

### Testing

| Layer | What | Where |
|---|---|---|
| Unit | Address parsing, the API's models against what Nextcloud sends, the core's state machines, the certificate verifier (with certificates made by `rcgen`, and TLS servers in the test: `-p talk-api --test certificates`) | `cargo test` |
| Contract | `talk-api` and `vox-core`'s session against a real Nextcloud with Talk, run on demand and before milestones (`cargo test -p talk-api --test contract` and `-p vox-core --test session_contract`, with `--ignored` and the lab's `.env.local`; the `lab-nextcloud-server` skill); Client Push likewise (`-p talk-api --test push_contract`, `-p vox-core --test updates_contract`); what a join does to the account's other devices (`-p talk-api --test join_contract`); the account's driver (`-p vox-core --test driver_contract`); a self-signed certificate in front of it, through a TLS proxy the test runs (`-p vox-core --test certificates_contract`) | Erebus `lab/nextcloud-server` |
| Calls | Two Vox Nubis clients in one call through the lab's Talk, audio and video both ways, typing and reactions (`cargo test -p vox-call --test call_contract -- --ignored`); Vox Nubis with Talk's own web client in a browser, over the internal signaling and the HPB, and through TURN alone (`lab/nextcloud-server/call-interop.sh [--hpb] [--relay] [--video]`) | Erebus |
| Audio processing | Each noise suppressor and the echo canceller over recorded speech and noise and a simulated echo, scored against the clean voice ("Audio"; `cargo test -p vox-call --release --features apm --test audio_measure -- --ignored`, after `tests/fixtures/fetch.sh`); the echo canceller through PipeWire with virtual speakers and microphone (`lab/gnome-vm/exp/echo-check.sh`) | Any machine; `lab/gnome-vm` |
| Desktop | The window, notifications, the keyring, PipeWire audio in a real session, screenshots | `lab/gnome-vm` |
| The Mac | The bridge's tests (`cargo test -p vox-bridge`, on Linux too); the app built and its offline checks (`mac/check.py`); the app run on the macOS test VM (the `mac-dev` and `mac-test-vm` skills) | The maintainer's Mac, the test VM |
| Through MCP | The running app's state, list, pictures and log, as an agent sees them (`lab/mcp/call.sh gnome` or `mac`; AGENTS.md, "Checking the apps through MCP") | `lab/gnome-vm`, the macOS test VM |

### Prior art

| Project | Relation to this one |
|---|---|
| [nextcloud/talk-desktop](https://github.com/nextcloud/talk-desktop) (AGPL-3.0) | The official desktop client: Talk's web app in Electron. What Vox Nubis is the native alternative to. Read, never copied |
| [nextcloud/talk-android](https://github.com/nextcloud/talk-android), [talk-ios](https://github.com/nextcloud/talk-ios) (GPL-3.0) | The official mobile clients, native; the best reference for how a native client uses the API and signaling. Read, never copied |
| [Kommunicator](https://codeberg.org/lubuwest/kommunicator) | A Kirigami (KDE, Qt 6) client for Linux, in alpha |
| [TalQ](https://help.nextcloud.com/t/talq-a-native-non-electron-windows-desktop-client-for-nextcloud-talk-open-source-beta/245200) | A Qt and C++ client, Windows first |
| [Tala](https://github.com/kz6fittycent/tala) (AGPL-3.0) | A Flutter client with chat and calls, as a snap |
| [Nextcloud Native](https://linuxiac.com/this-new-nextcloud-client-looks-surprisingly-good-already/) | A multi-app Nextcloud client in alpha, with Talk's chat and no calls yet |

Credits and licenses: [CREDITS.md](CREDITS.md).

## Note for the house guidelines

This project follows the maintainer's house style, `rust-cli-guidelines` (a private guide), which assumes
run-and-exit command-line tools. The deviations are Verso's, for the same reasons:

- **A desktop app first,** with no command line yet: the guidelines' CLI surface (`--json`, `--llm`, completions)
  applies when one comes.
- **`CLAUDE.md` is a symlink** to `AGENTS.md` (the maintainer's choice), rather than the short pointer.
- **Typed errors in the core,** with `anyhow` at the edges.
- **The repository is sorted by where code runs** (`shared/`, `linux/`, `mac/`) rather than `crates/`.
- **The release pipeline** is Verso's tagged three stages, not the guidelines' release on every push to main, and
  every release is kept.
