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

## Chat (the shared core)

What every app does with a conversation, as `vox-core` decides it. The apps' own interfaces are to come
(ROADMAP.md, M2 and M3).

### Messages shown

- Messages in id order, then the outbox's pending messages in the order they were written.
- Changes to earlier messages (edits, deletions, reactions, poll votes) are applied to the message and not shown on
  their own. "History cleared" is shown, and removes every message before it.
- A message whose conversation expires messages disappears at its expiration time, without a note.
- One's own message counts as read by everyone once the conversation's last common read message reaches it; this is
  shown only where the person shares their own read status (`config => chat => read-privacy` is 0).

### Sending

| State | Means | Leaves it when |
|---|---|---|
| Queued | Waiting its turn | It is sent |
| Sending | The request is on its way | The server answers, or the connection fails |
| Unconfirmed | The connection failed after the request left; the server may have it | Its reference id is found among the newest 100 messages (it was delivered), or is not (a text is queued again; a file waits for its echo) |
| Failed | The server refused it, with the reason shown | The person retries or discards it |

- Messages go one at a time, in the order they were written; an unconfirmed one holds back those after it.
- A text longer than the server's `chat => max-length` is not sent: it fails with that reason.
- A silent message is sent silent only where the server has `silent-send`.
- Sent messages carry a random 64-character reference id; a message arrives once however often its send was tried.

### Attachments

- Only where the server allows them for the account (`config => attachments => allowed`).
- With `conversation-subfolders`: uploaded into the conversation's Draft folder under the reference id, then posted
  with Talk's attachment endpoint. Otherwise: uploaded into the attachments folder (`/Talk` unless the account chose
  another), never over an existing file (`name (1).ext`, `name (2).ext` up to 50), then shared into the
  conversation.
- A caption travels with the file where the server has `media-caption`; a reply and silence travel with it always.

### Link previews

- Only where the server has its reference API. The server resolves the link; the app never fetches the page.
- The first `http` or `https` link of a person's message gets a card: title, description and picture as the server
  gives them. Trailing punctuation is not part of a link, nor a closing bracket the link did not open.
- Pictures on the server are fetched with the account's credentials; the credentials are never sent to another host.

### The read marker

History and waiting never move the read marker or mark notifications read. The app moves the marker to the newest
message when the person has seen the conversation; Talk puts it on the newest shown message at or before that, as
hidden system messages (edits, reactions, deletions) do not count.
