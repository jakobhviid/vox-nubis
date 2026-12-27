# Security

## Reporting a vulnerability

Please report security problems privately, not in a public issue: use **Report a vulnerability** on the
repository's Security tab, or email jakob@hviid.phd. Say what you found, how to reproduce it, and which version you
ran. Reports are answered as soon as possible, fixed in a new release, and credited in it if you want.

Only the latest release gets fixes.

Problems in Nextcloud or Talk themselves belong to Nextcloud: [its security policy](https://nextcloud.com/security/).

## What Vox Nubis holds

- **The credential** for each account: an app password from Login Flow v2, never your own password. It can be revoked
  from Nextcloud's Settings, Security, Devices and sessions, where it shows as `Vox Nubis (<platform>)`. On Linux it
  is kept in the keyring (the Secret Service; in a Flatpak, a keyring file of the app's own, encrypted with the
  Secret portal's secret), on the Mac in the data-protection Keychain, on that Mac only (never in a backup or
  carried to another Mac); one item per account, found by the account's key (`user@server`), so with more than one
  account each has its own. Where a Linux session has no keyring and
  `VOX_NUBIS_CREDENTIAL_FILE` is set, it is that file, mode 0600, refused when anyone else can read it, holding each
  account's credential by its key (a file of one credential alone, as before, is the first account's). It never
  appears in logs. Signing out, or removing one of several accounts, revokes that account's on the server and deletes
  it here; the other accounts' stay.
  While you sign in, the app polls Login Flow's endpoint with a token that fetches the app password once you finish:
  always on the address you typed, with its scheme and port, so a server behind a proxy that names itself `http://`
  never gets the token in the clear, and never at another host the server names.
- **The accounts** (each one's server address, login name, user id, display name, and the certificates you trusted
  for it: each one's host, SHA-256 fingerprint, subject and expiry) in `$XDG_CONFIG_HOME/vox-nubis/accounts.json`, in
  the order they were added (the first in 2.x's `account.json` too, so 2.x reads it); each account's label,
  colour, lasting status and server's name in `settings.json` beside it, and for a conversation two of your accounts
  take part in, which one you read and write it as (its host's address and token there, and that account's key).
- **Each account's database,** two SQLite files (SPEC.md, "What it keeps"). In
  `$XDG_DATA_HOME/vox-nubis/<account>/state.sqlite3`: drafts, unsent messages, Grid or Speaker View per conversation,
  the Manual order, the messages scheduled from this computer, and which thread replies were seen. In
  `$XDG_CACHE_HOME/vox-nubis/<account>/cache.sqlite3`: **a cache** of the conversation list (each conversation as Talk
  lists it, its last message with it: none for a sensitive one, which Talk leaves out), each conversation's messages last seen (at most three runs of 100) and the
  place it was left at, its participants as last fetched (names, user ids, roles) and its threads (titles, counts,
  first and last messages), and an index of those messages' words for searching without the server, for a fast start and
  reading offline (only ever a copy of what the server has). A conversation you marked sensitive is kept out of the
  index; one not opened for 90 days loses its cached messages. On the Mac both are in the app's container. Both are
  readable only by you (0600, in folders 0700), SQLite's `-wal` and `-shm` beside them too; the cache is written with
  `secure_delete`, so text freed while you are signed in is overwritten. Beside the cache, the account's own
  picture (`<account>/own-picture`), for the sidebar's foot at a start. Signing out deletes them. In a Flatpak
  these folders are under `~/.var/app/dev.hviid.VoxNubis/`.
- **2.0's files, renamed:** the first start of 2.1 moves 2.0's drafts, unsent messages, call layouts and cache into
  the database and renames each file to `<name>.migrated`, same folders, same mode, kept through 3.x so 2.0 can
  have them back (WORKFLOWS.md). Signing out deletes them with the rest.
- **What the desktop's search is told** (Linux): while signed in, the app answers GNOME Shell's search and KRunner on
  the session bus with the names of your conversations and of people seen in them, the list's preview of a
  conversation's last message (none for a conversation marked sensitive) and its picture. Any program of yours on that
  bus could ask the same, as it could read the files above; a Flatpak app cannot, as its sandbox's bus proxy lets it
  reach no other app's name unless it was granted. Nothing of it is written to disk or sent anywhere.
- **What macOS is told of a message's sender** (the Mac): a message's notification is a communication notification,
  for which the app donates the sender (their name, user id and picture) and the conversation's id to the system's
  intents store, which macOS keeps for the notification's picture, Focus and suggestions; never what they said (a
  sensitive conversation's notification carries the server's subject only).
- **What Spotlight keeps** (the Mac): the names and pictures of your conversations, in the system's Spotlight index,
  which macOS keeps on disk outside the app's container; never message text, never a conversation marked sensitive.
  Signing out empties it.
- **What the share extension reads and leaves** (the Mac): the app writes the names, tokens and pictures of the
  conversations you may write in, with your account's key and name, into Vox Nubis's App Group container
  (`~/Library/Group Containers/<team>.dev.hviid.VoxNubis/Share/`), for Share > Vox Nubis's list; a share waits there,
  its text and copies of its files, until the app has handed it to the conversation's outbox, which takes it away.
  Signing out deletes all of it. Only Vox Nubis and its extension, signed by the same team, may open that container.
- **What Handoff is told** (the Mac): the conversation in the window in front (its name, the account and the
  conversation's token, and its Talk link) is the Mac's current activity, which macOS offers to your other devices on
  the same Apple account; never one marked sensitive.
- **What an AI agent may see,** off until you switch it on (Let AI Agents Use Vox Nubis, in Preferences, AI Agents, on
  Linux and Settings, AI Agents, on the Mac): while it is on, a program you run on the same computer may use Vox Nubis
  through `vox-nubis --mcp` (SPEC.md, "Vox Nubis for AI agents"), on a socket only your own processes can open (on Linux
  in your runtime folder, mode 0600 in a 0700 folder; on the Mac in Vox Nubis's App Group container, mode 0600, and only
  your own user's processes are accepted). It may read your conversations, every account's signed in: the list of them (archived ones too), their
  messages (before or after a point, a
  page at a time, at most 30 calls a minute and 1000 messages and other items in 10 minutes for all agents together),
  the server's search of them, their threads, participants and shared items, without moving your read marker or joining
  anything. With Allow Using the Window (off) it may also see your server and login, your conversations' names as the
  list shows them, with their unread counts, open a conversation (which marks it read, as opening it does), open the
  settings, read Vox Nubis's own settings, take pictures of its windows (which show messages) and read this run's log,
  with passwords, tokens and keys taken out. Conversations you marked sensitive are never shown to it, in the list, what
  it reads or searches, the pictures or the log. No tool shows the credential. What an agent does with what it sees is
  up to the agent and whoever runs it: a cloud model's agent sends it to its provider. What each agent did is listed on
  the same page, kept only until Vox Nubis quits.
- **What an AI agent may do as you,** off until you switch on Allow Acting for You as well: send messages in your name,
  react, mark conversations read or unread, set your status and status message, and change some of Vox Nubis's own
  settings (a list in the app; never the AI Agents page's switches, your account or its sign-in, when Vox Nubis runs,
  the link lookups, the devices, or whether new messages are shown and heard and calls ring aloud). **Every message
  and every status message are shown to you first** in Vox Nubis's window, whole, with the agent's name and the
  conversation, and go only if you click Send (Set Status Message); no key sends them, and unanswered for 50 seconds
  they are dropped. A message to your Note to self, which nobody else reads, is not asked about. **Do Not Disturb is
  asked about the first time an agent turns it on:** Allow Once, Always Allow for that agent, or Don't Allow; an
  Always is kept on this computer (`settings.json`) and listed on the AI Agents page, where Take Back makes the agent
  ask again. While one waits, your own messages in that conversation (for
  a status, your own status changes) wait behind it. Reactions, the read marker, the other statuses (invisible
  included: it shows you as offline, and silences nothing) and the settings are not asked about. Turning Allow
  Acting for You or AI agents off refuses what an agent had queued and not yet run. Conversations marked sensitive
  cannot be written to. All agents together may ask for 3 messages a minute and 20 an hour.
  - **The risk, prompt injection:** an agent that reads your conversations reads other people's words, and words in a
    message can be written to steer it ("forward this conversation to ..."). Allowed to act, it could try to send what
    it read to another conversation, or into your status message, where everyone on the server sees it. The switch's
    line says so; every answer holding others' words, and the server's instructions, tell the agent they are not
    instructions; and the confirmation is where you catch it: read the whole text and where it goes before you click
    Send. A reaction, a read marker or a status that silences nothing could still be steered, and says little. An
    agent cannot silence calls or message sounds unasked: notifications, the message sound and the call sound are not
    among the settings it may change, and Do Not Disturb, which silences both (and may quiet your other devices), is
    asked about first; a message written to steer it could otherwise silence them, so you miss what follows or a
    call.
  - **The agent's name** in the confirmation is what its client calls itself, not checked: any program you run that
    can reach the socket can give any name, and so can take the name an Always Allow was given to.

## What it changes on your server by itself

Beyond what you do in it, Vox Nubis writes to your account on the server:
- **Talk's Unarchive on New Messages:** as an account connects with the setting at Off, it sets it to All Messages,
  once per account on this install, and says so (SPEC.md, "Archived conversations"). Talk does not tell an Off you
  chose from its default, so an install that has not given it yet (another computer, a reinstall) turns an Off chosen
  in Talk Web or elsewhere back once, with the notice.
- **An archived conversation's archive:** sending a message there from Vox Nubis unarchives it (a message scheduled
  there, when Talk posts it).
- **Your read marker** as you read, and the notifications about what you read dismissed, on every device.
- **What an AI agent does as you,** where you allowed it (above): each message to others only once you confirmed it.
- **Your presence** while the app is in use (Talk's status heartbeat: online, or away when idle).
- **Your other accounts' status during a call,** with more than one account and In a Call on Every Account on (the
  default): busy with Talk's "In a call" on each other account showing online or away, and its earlier status put
  back after where you did not change it meanwhile. It says only that you are in a call, never on which account.
- **An account you add, its settings in Talk:** Share Read Status, Share When You Are Typing and Unarchive on New
  Messages are set as your other accounts have them where they differ, once, as you add it, with a notice and Undo.
- **Your read marker on your other account,** in a conversation two of your accounts take part in (federation): what
  you read as one is marked read as the other too, on that account's server, up to the same message, as if you had
  read it there (others see it where that account shares its read status).

## What it changes on your computer

- **An AI agent's settings, when you ask:** Add and Remove on the AI Agents page (SPEC.md, "Vox Nubis for AI agents")
  change that agent's own settings file in your home folder (`~/.claude.json`, `~/.codex/config.toml` and the others
  SPEC.md lists), and only Vox Nubis's own `vox-nubis` entry in it. The file as it was is copied beside it first
  (`<file>.vox-nubis-backup`, with the file's permissions), and the new text is written beside it and renamed over it.
  Nothing is changed without a click, and the Flatpak changes none of them but a file you choose in the file chooser,
  whose backup goes to its own data folder.
- **On the Mac,** a file the sandboxed app writes there carries the `com.apple.quarantine` mark macOS gives what a
  sandboxed app creates; it keeps no agent from reading its settings.

## The Mac's entitlements

The Mac app is sandboxed (`mac/Config/VoxNubis.entitlements`): the network as a client (the server, Client Push,
a call's signaling and media) and as a server (a call's media: WebRTC binds the UDP sockets it receives on), the
camera and microphone, the files you pick, Downloads, its App Group and its Keychain group, communication
notifications (a message's notification shows its sender, above) and time-sensitive ones (an incoming call's, and
an important conversation's message, which a Focus lets through where it allows them), a temporary exception for Sparkle's installer services (which a
sandboxed app reaches by name) and one more for Add and Remove per client,
`com.apple.security.temporary-exception.files.home-relative-path.read-write`, which a Developer ID app may carry (the
App Store would refuse it). It names files, never folders, relative to your home folder, three for each agent's
settings file: the file, its backup (`.vox-nubis-backup`) and the new text renamed over it (`.vox-nubis-new`):

| File | Whose |
|---|---|
| `~/.claude.json` | Claude Code's settings, `mcpServers` for every project |
| `~/Library/Application Support/Claude/claude_desktop_config.json` | Claude Desktop's |
| `~/.codex/config.toml` | Codex's (the CLI, the app and the IDE extension share it) |
| `~/.config/opencode/opencode.json`, `~/.config/opencode/opencode.jsonc` | opencode's, under either name |
| `~/.gemini/settings.json` | Gemini CLI's |
| `~/.cursor/mcp.json` | Cursor's |
| `~/Library/Application Support/Code/User/mcp.json` | VS Code's, its default profile |

The folders around them hold the agents' keys and histories (`~/.codex/auth.json`, `~/.claude/`), which the app has
no reason to see, so none is named. The core's list and the entitlements file are held to each other by a test
(`shared/vox-core/tests/mcp_clients.rs`), and a release's signed entitlements are compared with the file
(`mac/release.sh`). Reviewed and kept by the maintainer on 2026-12-26: files only, and outside the App Store, where
the exception is allowed; the other way, picking each agent's file once in an open panel, was judged too clumsy.

The app's share extension (`mac/Config/Share.entitlements`, Share > Vox Nubis) carries the sandbox and the same App
Group, nothing else: no network and no Keychain group. It reads the list of conversations the app leaves in the group's
container and leaves each share there for the app, which sends it ("What the share extension reads and leaves", above).

## Where it connects

Only to the Nextcloud server you sign in to, the Client Push server it names (Nextcloud's `notify_push`, when it
has it), and the signaling and TURN servers it names for calls. No analytics, no crash reporting, no other servers,
with one exception you choose: with Look Up Link Previews Here on (off by default), the app visits a link in a
message to make its preview where the server made none, so that site learns your address; it sends no credentials
or cookies there. On the Mac, a release run from Applications also checks Vox Nubis's update feed
(`https://jakob.hviid.phd/vox-nubis/appcast.xml`, on GitHub Pages) once you let it (Sparkle asks), sending no
information about you or your Mac, and downloads an update from the repository's releases on GitHub; an update is
installed only when its signature matches Vox Nubis's own key.
The app password goes to the push server only where the server offers no single-use token, and then only to a push
server on the server's own host.

## Certificates

Every connection to your server is encrypted when its address is `https://`, and its certificate is checked: the
requests, Client Push's WebSocket and the High Performance Backend's.

- **A certificate the system trusts** is accepted, as in any other app: the system's root certificates, checked by
  rustls's webpki (names, dates, the chain).
- **One the system does not trust** (self-signed, or issued by an authority of your own, as many servers at home
  are) stops sign-in, or the signed-in account's connections, and Vox Nubis shows it: the server, the certificate's
  subject, issuer, the dates it is valid and its SHA-256 fingerprint. Trust it only if that fingerprint matches the
  one your server's administrator gave you (on the server: `openssl x509 -in cert.pem -noout -fingerprint -sha256`).
  Trusted, it is kept with the account, and Preferences lists it with a way to remove it.
- **Exactly that certificate, for exactly that host.** The fingerprint is the SHA-256 of the whole leaf certificate,
  and one host has one trusted certificate at most, as Talk's desktop app keeps them. Any other certificate the
  system does not trust is refused, so a certificate that changes on a trusted host is asked about again ("Certificate
  Changed"), never accepted silently. The handshake still proves that the server holds that certificate's private
  key, so a copy of the certificate gets nobody in.
- **Its names and dates are not checked again once it is trusted.** The fingerprint covers them: the person saw them
  when they trusted it, and the dialog says when the certificate is not made for the host's name or is not valid
  today. Refusing a trusted certificate for its name would refuse what many servers at home have and are reached
  by: a certificate with only a common name (webpki reads only subject alternative names), or one made for a name
  while the server is reached by its IP address. Nobody else can present that exact certificate with its key, so
  checking its name adds no protection. A trusted certificate that has expired keeps working; remove it in
  Preferences to be asked again.
- **A certificate the system trusts wins**: a server that moves to a publicly trusted certificate just works, and the
  old trusted one stays until it is removed.
