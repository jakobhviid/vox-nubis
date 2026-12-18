# Security

## Reporting a vulnerability

Please report security problems privately, not in a public issue: use **Report a vulnerability** on the
repository's Security tab, or email jakob@hviid.phd. Say what you found, how to reproduce it, and which version you
ran. Reports are answered as soon as possible, fixed in a new release, and credited in it if you want.

Only the latest release gets fixes.

Problems in Nextcloud or Talk themselves belong to Nextcloud: [its security policy](https://nextcloud.com/security/).

## What Vox Nubis holds

- **The credential** for your server: an app password from Login Flow v2, never your own password. It can be revoked
  from Nextcloud's Settings, Security, Devices and sessions, where it shows as `Vox Nubis (<platform>)`. On Linux it
  is kept in the keyring (the Secret Service), on the Mac in the Keychain. Where a Linux session has no keyring and
  `VOX_NUBIS_CREDENTIAL_FILE` is set, it is that file, mode 0600, refused when anyone else can read it. It never
  appears in logs. Signing out revokes it on the server.
- **The account** (server address, login name, user id, display name) in `$XDG_CONFIG_HOME/vox-nubis/account.json`.
- **Drafts and unsent messages** per conversation in `$XDG_DATA_HOME/vox-nubis/`, and **a cache** of each
  conversation's newest 100 messages in `$XDG_CACHE_HOME/vox-nubis/`, for a fast start and reading offline (only ever
  a copy of what the server has). All of these are files readable only by you (0600, in folders 0700), and signing
  out deletes them.

## Where it connects

Only to the Nextcloud server you sign in to, the Client Push server it names (Nextcloud's `notify_push`, when it
has it), and the signaling and TURN servers it names for calls. No analytics, no crash reporting, no other servers.
The app password goes to the push server only where the server offers no single-use token, and then only to a push
server on the server's own host.
