# SPEC

What Vox Nubis does, exactly: the contract. [ARCHITECTURE.md](ARCHITECTURE.md) says why. Only what is built is
here; what is planned is in [ROADMAP.md](ROADMAP.md).

## Vocabulary

| Term | Means |
|---|---|
| Server | A Nextcloud server with the Talk app (`spreed`) |
| Account | One person signed in to one server, with one app password |
| Conversation | Talk's "room": one-to-one, a group, a public conversation, or a note to self |
| Call | A conversation's audio and video call |
| HPB | Talk's High Performance Backend: the external signaling server with Janus |

## Names

| What | Name |
|---|---|
| The app | Vox Nubis |
| Its full name, in stores and package descriptions | Vox Nubis for Nextcloud Talk |
| App identifier (desktop entry, D-Bus, icon, Mac bundle) | `dev.hviid.VoxNubis` |
| The Linux program | `vox-nubis` |
| User agent, and so the app password's name on the server | `Vox Nubis (<platform>)`, such as `Vox Nubis (Linux)` |

They live in `vox-core`'s `product` module, for every platform.

## The non-affiliation notice

Word for word, in the README, the About window on every platform, and every AppStream file and package description:

> Vox Nubis is an independent, unofficial project. It is not affiliated with, endorsed by, or sponsored by Nextcloud
> GmbH. "Nextcloud" and "Nextcloud Talk" are used only to describe the server this software works with, and remain
> the marks of their owner.

## The server's address

An address as typed is made into the server's base: `https://` is assumed without a scheme, only `http` and `https`
are taken, a query and fragment are dropped, and a path is kept (`example.com/nextcloud` is
`https://example.com/nextcloud/`). Every request goes under that base.

## The window (Linux)

So far a placeholder: a window with Vox Nubis's name and a menu with About Vox Nubis, which shows the version, the
license, the links and the notice.
