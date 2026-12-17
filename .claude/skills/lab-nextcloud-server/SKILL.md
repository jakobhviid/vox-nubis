---
name: lab-nextcloud-server
description: Use when a test needs a real Nextcloud with Talk - talk-api's contract tests, Vox Nubis's window against real conversations (on this host or in the GNOME VM), checking how the API behaves, or a version-floor check. Builds a disposable, seeded Nextcloud 35 with Talk on the Incus lab host with lab/nextcloud-server/, and explains what is in it, how to reach it and the API facts it showed.
---

# A disposable Nextcloud with Talk

Read AGENTS.md, "Testing on Erebus", first: its rules (the `ind-` prefix with `vox` in the name, the `lab` project,
warm instances, throwaway credentials) apply to everything here.

What you get: a Debian 13 system container (`ind-vox-nc-1`) with Docker nested, and in Docker the official
`nextcloud` image (Apache), Postgres 17, Redis, a cron container for background jobs, and nginx serving a page with
OpenGraph tags for link previews. Talk (`spreed`) comes from the app store, the newest release for that Nextcloud. No
High Performance Backend and no TURN server yet (ROADMAP.md, M1): signaling is Talk's internal one.

## The loop

```sh
lab/nextcloud-server/up.sh        # warm: about 7 s; built: about 105 s
lab/nextcloud-server/seed.sh      # after a build only: about 50 s, then the warm snapshot
set -a; . lab/nextcloud-server/.env.local; set +a
curl -u "alice:$NC_ALICE_APP_PASSWORD" -H 'OCS-APIRequest: true' -H 'Accept: application/json' \
  "$NEXTCLOUD_URL/ocs/v2.php/apps/spreed/api/v4/room"
lab/nextcloud-server/down.sh      # only when it is stale or its resources are wanted
```

- **Warm:** `seed.sh` ends with the `fresh` snapshot of the seeded server, taken stopped (`lab/warm.sh`), and every
  later `up.sh` restores it, so each check starts from the same seed and `seed.sh` has nothing to do. Run `up.sh`
  before every check. `--fresh` builds it again, with new credentials.
- **Another version:** `NEXTCLOUD_VERSION` is the image tag (default `35`); `NC_INSTANCE=ind-vox-nc-34
  NC_PORT=8281 NEXTCLOUD_VERSION=34` for a second server beside the first, then `seed.sh` with the same variables.
  Its credentials go to `.env.<instance>.local`. `down.sh` refuses names that are not `ind-vox-nc-*`.
- **In CI:** `lab/nextcloud-server/ci.sh <tag>` runs the same stack and seed in a runner's own Docker and writes
  `.env.local` with `http://127.0.0.1:8280`. The scripts share `docker-compose.yml` and `seed-container.sh`, whose
  phases (`prepare`, `ready`, `configure`, `seed`, `env`, `summary`) do the work wherever Docker runs.

## Reach it

The instance is on NAT (`incusbr0`), which this host has no route to, and the lab project forbids proxy devices. So
`up.sh` opens `tunnel.sh`'s tunnel: `http://127.0.0.1:8280` here (`NC_PORT`), through `incus exec` and `socat` on
both ends, to port 8280 in the instance. It runs detached, survives restores of the instance, and costs about 0.1 s
per new connection. `tunnel.sh open|check|status|close`; `down.sh` closes it. After a reboot of this host, `up.sh`
or `tunnel.sh open` opens it again.

| From | Address |
|---|---|
| this host (and its toolbox) | `NEXTCLOUD_URL`, `http://127.0.0.1:8280` |
| another lab instance, such as the GNOME VM | `http://ind-vox-nc-1.incus:8280` |
| a container in the stack | `http://app` (Nextcloud), `http://preview.vox-lab.test/` (the page) |

Trusted domains are `localhost`, `127.0.0.1`, `<instance>.incus` and the instance's address at build; any other Host
gets 400. `overwrite.cli.url` is the tunnel's URL; nothing else is overwritten, so the URLs Nextcloud makes (a file's
`link`, a preview's `thumb`) follow the Host a request came with.

## The env file

`lab/nextcloud-server/.env.local` (git-ignored, mode 600), one `KEY=value` per line, no comments: `NEXTCLOUD_URL`,
`NEXTCLOUD_VERSION` (`35.0.4`), `TALK_VERSION` (`25.0.10`), `NC_ADMIN_USER` (`admin`) and `NC_ADMIN_PASSWORD`,
`NC_<USER>_USER`, `_PASSWORD` and `_APP_PASSWORD` for `ALICE`, `BOB` and `CAROL`, the tokens `NC_ROOM_GROUP`,
`NC_ROOM_ONE_TO_ONE`, `NC_ROOM_PUBLIC`, `NC_ROOM_NOTE`, and `NC_PREVIEW_URL` (`http://preview.vox-lab.test/`, as
Nextcloud reaches it; nothing outside the stack resolves it). The URL is the tunnel's, so a restore leaves the file
valid. The instance keeps the same values in `/opt/nc/seed/state.env` and the admin password in `/opt/nc/.env`.

## What is in it

Tests assert these numbers, so a change to the seed changes them:
- **Users:** `admin`; `alice`, `bob` and `carol` (display names Alice, Bob, Carol), random passwords, and an app
  password each from `GET /ocs/v2.php/core/getapppassword`, as a client gets one.
- **Alice's 6 conversations:** "Lab group" (type 2, alice owner, bob and carol members), the one-to-one with bob
  (type 1, `name` `bob`, `displayName` Bob), "Lab public" (type 3), her note to self (type 6), and Talk's own "Talk
  updates ✅" (type 4) and "Let's get started!" (type 2). Bob has 5 (no "Lab public"), carol 4.
- **"Lab group" history, 69 entries:** 65 `comment` messages (the welcome message; "Paging message 1 of 60." to 60,
  posted by bob, carol and alice in turn; a message with `NC_PREVIEW_URL`; carol's mention of bob; bob's reply to the
  welcome message; the shared file, last) and 4 `system` ones (`conversation_created`, two `user_added`, `reaction`).
  Bob's 👍 is on the welcome message.
- **One or two messages** in each of the other three seeded conversations.

## API facts it showed (Nextcloud 35.0.4, Talk 25.0.10)

- **Endpoints:** conversations at `/ocs/v2.php/apps/spreed/api/v4/room` (v3 answers 404), chat at
  `/api/v1/chat/{token}`, reactions at `/api/v1/reaction/{token}/{messageId}`, the note to self at
  `GET /api/v4/room/note-to-self` (made on first call), link previews at `GET /ocs/v2.php/references/resolve?reference=`.
- **Headers:** `OCS-APIRequest: true` on every OCS call, or 412. Without `Accept: application/json` the answer is
  XML. Basic auth with the app password works for OCS and WebDAV; a wrong one is 401.
- **Paging:** `X-Chat-Last-Given` is the next page's `lastKnownMessageId`; asking for history older than the first
  message gives 304 with an empty body.
- **A mention** sent as `@bob` comes back as `{mention-user1}` with `messageParameters.mention-user1` (`type` user,
  `id`, `name`, `mention-id`).
- **A reply** carries the whole `parent` message, its `reactions` included.
- **A reaction** shows twice: as `reactions: {"👍": 1}` on the message, and as a `system` message `reaction` (its
  `message` the emoji, its `parent` the message) in the history.
- **A file shared into a conversation** (WebDAV upload, then `POST /ocs/v2.php/apps/files_sharing/api/v1/shares`
  with `shareType=10` and `shareWith=<token>`) is a `comment` whose `message` is `{file}`, with
  `messageParameters.file`: `id`, `name`, `path`, `link` (`<host>/f/<id>`), `mimetype`, `etag`, `permissions`,
  `preview-available`, and `size`, `width` and `height` as strings.
- **The reference API** answers `references[<url>]` with `richObjectType` `open-graph`, `richObject` and
  `openGraphObject` alike (`id`, `name` the og:title, `description`, `thumb` a Nextcloud URL
  `/core/references/preview/<md5>` serving the og:image, `link`), and `accessible: true`.
- **Capabilities:** `spreed.features` has 109 entries; `features-local` lists those that are not federated.
  `config.signaling.mode` is `internal`; `config.chat.max-length` is 32000.

## Traps

- Source `$EREBUS_DIR/lib/erebus.sh` from bash, never zsh (it needs `BASH_SOURCE`).
- **NAT addresses do not answer from this host:** use the tunnel, not the instance's `10.190.144.x` address.
- **A user's first conversation list makes Talk's own conversations** ("Talk updates ✅", "Note to self", "Let's get
  started!"). `seed.sh` lists once for each user, so the snapshot has them and a test sees the same list each time.
- **The reference API refuses private addresses** unless `allow_local_remote_servers` is true (`up.sh` sets it), and
  rate-limits link previews to 10 per user in 120 s; an over-limit resolve returns the URL with no title.
- **The link-preview page needs a name Nextcloud can resolve:** it is a Docker network alias,
  `preview.vox-lab.test`, which only containers of the stack resolve.
- **Talk is not pinned:** a build takes the app store's newest Talk for that Nextcloud, so `TALK_VERSION` can change
  between builds. Read the capabilities, not the version.
