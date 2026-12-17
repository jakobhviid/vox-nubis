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
  is kept in the keyring (the Secret Service), on the Mac in the Keychain. It never appears in logs.
- **A cache** of conversations and messages, for a fast start and reading offline, in the user's cache folder. It
  is only ever a copy of what the server has.

## Where it connects

Only to the Nextcloud server you sign in to, and the signaling and TURN servers that server names for calls. No
analytics, no crash reporting, no other servers.
