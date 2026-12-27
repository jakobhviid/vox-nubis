---
name: lab-nextcloud-server
description: Use when a test needs a real Nextcloud with Talk - talk-api's contract tests, Client Push (notify_push), a call test (internal signaling or the High Performance Backend, TURN, a browser peer in the call), Vox Nubis's window against real conversations (on this host or in the GNOME VM), checking how the API behaves, or a version-floor check. Builds a disposable, seeded Nextcloud 35 with Talk, Client Push, coturn and optionally the HPB on the Incus lab host with lab/nextcloud-server/, and explains what is in it, how to reach it, how to drive a browser peer, and the API facts it showed.
---

# A disposable Nextcloud with Talk

Read AGENTS.md, "Testing on Erebus", first: its rules (the `ind-` prefix with `vox` in the name, the `lab` project,
warm instances, throwaway credentials) apply to everything here.

What you get: a Debian 13 system container with Docker nested, and in Docker the official `nextcloud` image (Apache),
Postgres 17, Redis, a cron container for background jobs, nginx serving a page with OpenGraph tags for link previews,
Client Push (the `notify_push` app and its push server, the binary the app ships), and coturn for STUN and TURN. Talk (`spreed`) comes from the app store, the newest release for that Nextcloud. There
are two servers, seeded alike:

| Instance | Signaling | Env file | Ports (Nextcloud, TURN, Client Push, signaling) |
|---|---|---|---|
| `ind-vox-nc-1` (`up.sh`) | Talk's internal one | `.env.local` | 8280, 3478, 8282 |
| `ind-vox-nc-hpb-1` (`up.sh --hpb`) | the High Performance Backend: nextcloud-spreed-signaling 2.2.1, Janus 1.4.1 (VideoRoom), NATS 2.15 | `.env.hpb.local` | 8290, 3488, 8292, 8291 |

For the previous Nextcloud major (SPEC.md, "Servers"), a third, built on demand: `ind-vox-nc-old-1`, Nextcloud 34
(34.0.7 with Talk 24.0.11 in December 2026), internal signaling, `.env.ind-vox-nc-old-1.local`, ports 8480, 3678,
8482. `NEXTCLOUD_VERSION=34 NC_INSTANCE=ind-vox-nc-old-1 NC_PORT=8480`, the same for `up.sh`, `seed.sh`,
`browser-peer.sh` and `down.sh`. When Nextcloud 36 comes out, it is 35's latest.

Each also has the browser peer's image (Chromium 156 and puppeteer-core 26) and `fedora:44` for `run-in-lab.sh`.

## The loop

```sh
lab/nextcloud-server/up.sh        # warm: about 10 s; built: about 210 s (HPB: about 250 s)
lab/nextcloud-server/seed.sh      # after a build only: about 50 s, then the warm snapshot
set -a; . lab/nextcloud-server/.env.local; set +a
curl -u "alice:$NC_ALICE_APP_PASSWORD" -H 'OCS-APIRequest: true' -H 'Accept: application/json' \
  "$NEXTCLOUD_URL/ocs/v2.php/apps/spreed/api/v4/room"
lab/nextcloud-server/down.sh      # only when it is stale or its resources are wanted
```

Every script takes `--hpb` for the HPB server (`up.sh --hpb`, `seed.sh --hpb`, `tunnel.sh --hpb open`, ...).

- **Warm:** `seed.sh` ends with the `fresh` snapshot of the seeded server, taken stopped (`lab/warm.sh`), and every
  later `up.sh` restores it, so each check starts from the same seed and `seed.sh` has nothing to do. Run `up.sh`
  before every check. `--fresh` builds it again, with new credentials.
- **The calls layer** (coturn, the HPB with `--hpb`, Talk configured for them, the browser peer's image) is part of a
  build. A warm snapshot taken before it gets it on the next `up.sh`, which then takes the snapshot again with the
  seed and credentials as they were (`CALLS_VERSION` in `seed-container.sh`; bump it when the layer changes). Its
  tunnel is closed meanwhile.
- **The Client Push layer** (`docker-compose.push.yml`, the `push` phase) works the same way, with `PUSH_VERSION`.
  The `push` phase can also run on a live instance without touching Nextcloud's container: it starts only the push
  services (`up -d --no-deps push push-bridge`).
- **Another version:** `NEXTCLOUD_VERSION` is the image tag (default `35`); `NC_INSTANCE=ind-vox-nc-34
  NC_PORT=8281 NEXTCLOUD_VERSION=34` for a second server beside the first, then `seed.sh` with the same variables.
  Its credentials go to `.env.<instance>.local`, its TURN port is `3478 + NC_PORT - 8280` and its signaling port
  `NC_PORT + 1` (`instance.sh`; `NC_TURN_PORT` and `NC_SIGNALING_PORT` override them). `down.sh` refuses names that
  are not `ind-vox-nc-*`.
- **In CI:** `lab/nextcloud-server/ci.sh <tag>` runs the same stack and seed in a runner's own Docker and writes
  `.env.local` with `http://127.0.0.1:8280`, without the calls layer or Client Push. The scripts share
  `docker-compose.yml` (`docker-compose.calls.yml` and `docker-compose.push.yml` beside it on the lab instances) and
  `seed-container.sh`, whose phases (`prepare`, `ready`, `configure`, `calls`, `calls-ready`, `push`, `push-ready`,
  `seed`, `env`, `summary`) do the work wherever Docker runs.

## Reach it

The instance is on NAT (`incusbr0`), which this host has no route to, and the lab project forbids proxy devices. So
`up.sh` opens `tunnel.sh`'s tunnel: for each of the instance's ports (Nextcloud's, coturn's, the push server's and,
with the HPB, the signaling server's), `127.0.0.1:<port>` here, through `incus exec` and `socat` on both ends, to the same port in the
instance. It runs detached, survives restores of the instance, and costs about 0.1 s per new connection.
`tunnel.sh [--hpb] open|check|status|close`; `down.sh` closes it. After a reboot of this host, `up.sh` or `tunnel.sh
open` opens it again. It carries TCP only: TURN goes through it over TCP. UDP from here has no route to the lab
(though the lab's UDP reaches this host through Erebus's NAT: "The browser peer").

**One address everywhere.** Nextcloud, coturn and the signaling server listen on the same port in the instance as the
tunnel does here, and coturn, Janus, NATS, the signaling server and the browser peer run on the instance's own
network. So `http://127.0.0.1:8290` is Nextcloud, `127.0.0.1:3488` coturn and `ws://127.0.0.1:8291/spreed` the
signaling server, alike for a client on this host, the browser peer, a binary run by `run-in-lab.sh`, and the signaling
server itself (which calls Talk back at the URL a client sends in its hello). Talk hands clients exactly these
addresses (TURN and STUN at `127.0.0.1`, the signaling server at `http://127.0.0.1:8291`), so a client needs no
override. Inside the app container a socat bridge (`signaling-bridge`, in its network namespace) makes
`127.0.0.1:8291` the signaling server too, for Talk's backend calls. Client Push is alike: the push server is
published on the instance at its port, Nextcloud names it `ws://127.0.0.1:8282/ws` (`:8292` with the HPB), and a
bridge (`push-bridge`) makes `127.0.0.1:8282` the push server inside the app container, where `occ
notify_push:setup` tests it. The push server calls Nextcloud as `http://app` (a trusted domain), and the stack's
network is a trusted proxy, as its self-test asks. And `http://127.0.0.1` is a secure context, so
the browser may use the camera and microphone.

| From | Address |
|---|---|
| this host (and its toolbox), a browser peer, `run-in-lab.sh` | `NEXTCLOUD_URL` and the env file's other URLs, all `127.0.0.1` |
| another lab instance, such as the GNOME VM | `http://ind-vox-nc-1.incus:8280` (`:8290` with the HPB), without Client Push; or `http://127.0.0.1:8280` through `lab/gnome-vm/exp/forward.sh`, with it; for calls it needs a forward of its own (Traps) |
| a container in the stack | `http://app` (Nextcloud), `http://preview.vox-lab.test/` (the page) |

Trusted domains are `localhost`, `127.0.0.1`, `<instance>.incus` and the instance's address at build; any other Host
gets 400. `overwrite.cli.url` is the tunnel's URL; nothing else is overwritten, so the URLs Nextcloud makes (a file's
`link`, a preview's `thumb`) follow the Host a request came with.

**HTTPS** is not in the lab: a test that needs it ends TLS itself, in front of the tunnel. `vox-core`'s
`certificates_contract` runs a TLS proxy on `localhost` (a trusted domain, whatever the port) with a self-signed
certificate it makes, to Nextcloud's and the push server's ports. Nextcloud sees plain HTTP from it, so the URLs it
makes say `http://localhost:<port>`: Login Flow v2's poll endpoint among them, so a full browser sign-in does not go
through such a proxy, while `status.php`, starting the flow and everything with an app password do.

## The env file

`lab/nextcloud-server/.env.local` (`.env.hpb.local` for the HPB server; git-ignored, mode 600), one `KEY=value` per
line, no comments, no quotes: `NEXTCLOUD_URL`, `NEXTCLOUD_VERSION` (`35.0.4`), `TALK_VERSION` (`25.0.10`),
`NC_ADMIN_USER` (`admin`) and `NC_ADMIN_PASSWORD`, `NC_<USER>_USER`, `_PASSWORD` and `_APP_PASSWORD` for `ALICE`,
`BOB` and `CAROL`, the tokens `NC_ROOM_GROUP`, `NC_ROOM_ONE_TO_ONE`, `NC_ROOM_PUBLIC`, `NC_ROOM_NOTE`, and
`NC_PREVIEW_URL` (`http://preview.vox-lab.test/`, as Nextcloud reaches it; nothing outside the stack resolves it),
and `NC_PUSH_WS_URL` (`ws://127.0.0.1:8282/ws`, the push server's WebSocket through the tunnel; the capabilities name
it by the instance's host, `ws://ind-vox-nc-1.incus:8282/ws`, with the same port and path).
For calls: `NC_SIGNALING_MODE` (`internal` or `external`), `NC_STUN_URL`, `NC_TURN_URL_UDP`, `NC_TURN_URL_TCP`
(`turn:127.0.0.1:3478?transport=tcp`), `NC_TURN_SECRET` (coturn's REST secret, which Talk also has), and with the
HPB `NC_SIGNALING_URL` (`http://127.0.0.1:8291`, as Talk serves it), `NC_SIGNALING_WS_URL`
(`ws://127.0.0.1:8291/spreed`) and `NC_SIGNALING_SECRET` (Talk's shared secret with it). The URLs are the tunnel's,
so a restore leaves the file valid. The instance keeps the same values in `/opt/nc/seed/state.env`, and the ports and
secrets in `/opt/nc/.env`.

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
- **Client Push** (notify_push 1.5.1): the capability `notify_push` has `type` (`files`, `activities`,
  `notifications`) and `endpoints`: `websocket`, `anon_pre_auth` and, for a signed-in request only, `pre_auth`
  (`http://127.0.0.1:8280/apps/notify_push/pre_auth`, a POST with basic auth answering a bare token). The push
  server answers `authenticated` to a pre-auth token or to the login name and app password. A mention arrives as
  `notify_notification` about a second after the message (the push server debounces it).
- **Breakout rooms** (`breakout-rooms-v1`, `config.call.breakout-rooms` true): `POST /api/v1/breakout-rooms/<token>`
  answers the rooms ("Room 1", "Room 2": type 2, `objectType` `room`, `objectId` the parent, lobby on) and the parent
  (`breakoutRoomMode` 1 to 3); configuring again is 400 `room` (the docs say `mode`). Each participant's room is in
  their conversation list from then on. A participant asking for the rooms while they are stopped gets 400 `status`;
  picking freely, they see every room, with `participantType` 4 in those they are not in. A conversation made with
  `objectType` `room` is refused, 400 `object-type`, although the docs describe adding a room that way. Asking for
  help sets the room's `breakoutRoomStatus` to 2.
- **Talk 24 (`ind-vox-nc-old-1`) answers opening a conversation with a password** (`POST /room/{token}/public`
  with `password`) with `hasPassword` false, though the password is set; Talk 25 answers `true`.
  `Client::set_public` reads it again then.
- **Capabilities:** `spreed.features` has 109 entries (Talk 24.0.11: 105); `features-local` lists those that are not federated.
  `config.signaling.mode` is `internal`; `config.chat.max-length` is 32000.

## Calls

**What a client is told.** `GET /ocs/v2.php/apps/spreed/api/v3/signaling/settings?token=<token>` answers, in
`ocs.data`: `signalingMode`, `userId`, `hideWarning`, `server`, `federation` (null), `stunservers`
(`[{"urls": ["stun:127.0.0.1:3478"]}]`), `turnservers` (`[{"urls": ["turn:127.0.0.1:3478?transport=udp",
"turn:127.0.0.1:3478?transport=tcp"], "username": "<expiry>:<random>", "credential": "<base64 HMAC>"}]`, coturn's
REST credentials), `sipDialinInfo` (empty), `ticket` and `helloAuthParams`. They differ by mode:

| | `ind-vox-nc-1` | `ind-vox-nc-hpb-1` |
|---|---|---|
| `signalingMode` | `internal` | `external` |
| `server` | `""` | `http://127.0.0.1:8291` (a client connects to `ws://127.0.0.1:8291/spreed`) |
| `helloAuthParams` | `{"1.0": {"ticket"}, "2.0": {"token"}}` | `{"1.0": {"userid", "ticket"}, "2.0": {"token"}}` |
| ports in the URLs | 3478 | 3488 |

Capabilities say the same: `config.signaling.mode`, and `config.signaling.hello-v2-token-key` (Talk's public key for
the v2 token, which the signaling server fetches from Talk).

**The signaling server** (`/api/v1/welcome`: `{"nextcloud-spreed-signaling": "Welcome", "version": "2.2.1~docker"}`)
accepts hello `2.0` with `auth.params.token` and `1.0` with `userid` and `ticket`, each with `auth.url` the backend,
`$NEXTCLOUD_URL/ocs/v2.php/apps/spreed/api/v3/signaling/backend`. Its hello answer has `sessionid`, `resumeid`,
`userid` and `server.features`: `audio-video-permissions`, `changed-users`, `chat-relay`, `dialout`, `federation`,
`hello-v2`, `incall-all`, `join-features`, `mcu`, `offer-codecs`, `recipient-call`, `serverinfo`, `simulcast`,
`switchto`, `transient-data`, `transient-sessiondata`, `update-sdp`, `welcome`. With the HPB, Talk's web client makes one
publishing connection to Janus and one subscriber connection per other participant. When breakout rooms start, the
non-moderators' sessions in the parent (in its room on the HPB, in the call or not) get `switchto` with their room's
token; when they stop, every session in a room gets the parent's. Talk's web client follows it into the other call.
The internal signaling carries nothing of the kind.

**Codecs through the HPB:** the signaling server has no codec setting; `offer-codecs` means a publisher's offer
message may carry `videocodec` (`"vp9,vp8"`), `audiocodec`, `vp9profile`, `h264profile` and `bitrate` beside
`type: offer`, and the stream's Janus room is created with them. Without them Janus's default is VP8 alone (Opus for
audio), what every real server gives Talk's web client, which sends none. Janus answers a publisher with one codec
and forwards it unchanged to every subscriber, and sends REMB, starting low and rising.

**Make a conversation of your own for a call test:** `browser-peer.sh [--hpb] room` prints the token of a new group
conversation of alice's with bob and carol. A call adds system messages ("You started a call") to the history, and
the seeded conversations' histories are what the chat's contract tests assert. `up.sh` puts everything back. A one-to-one made through the API
(`POST room` with `roomType=1` and `invite`) has the other person only once a message is posted in it; before that,
the other user's browser peer gets 404 for its signaling settings.

## Federation between two servers

For a federated conversation (`docs/store.md`, 9, the pairs of one conversation seen from two accounts): two servers,
`ind-vox-nc-1` and a second one, `NC_INSTANCE=ind-vox-nc-release-1 NC_PORT=8380` for `up.sh` and `seed.sh` (its env
file `.env.ind-vox-nc-release-1.local`). The lab leaves federation off: turn it on for the check and off after, on
both (`occ` in the app container: `incus exec --project lab <instance> --cwd /opt/nc -- docker compose exec -T -u
www-data app php occ ...`):

```sh
occ config:app:set spreed federation_enabled --value=yes
occ config:system:set ocm_signed_request_disabled --value=true --type=boolean   # two Nextcloud 35s over HTTP
# after the check:
occ config:app:delete spreed federation_enabled
occ config:system:delete ocm_signed_request_disabled
```

1. **Every request on either server goes to the instance's own name** (`Host: ind-vox-nc-1.incus:8280`, or
   `http://ind-vox-nc-1.incus:8280` from a VM): a server names itself, in cloud ids, invitations and notifications, by
   the host a request came in on. Through the tunnel, curl needs `-H "Host: <instance>.incus:<port>"`; this host
   resolves only the names in its `/etc/hosts` (`tunnel.sh open` warns about a missing one). A request on
   `127.0.0.1` makes the other side answer `RESOURCE_NOT_FOUND`, and the host then drops the federated participant.
2. **Invite** from the host: a group conversation of a user there (`POST /api/v4/room`), then `POST
   /api/v4/room/<token>/participants` with `newParticipant` the other server's user as a cloud id with its scheme
   (`ann@http://ind-vox-nc-release-1.incus:8380`; without one Talk puts `https://` before it) and `source`
   `federated_users`.
3. **Accept** on the invited server, as that user: `GET /api/v1/federation/invitation` lists it (`remoteServerUrl`,
   `remoteToken`, `localToken`), `POST /api/v1/federation/invitation/<id>` accepts it, and the conversation is in the
   user's list as a copy of its own (`remoteServer`, `remoteToken`).
4. **Post** to either copy through the instance's own name, as in 1. A mention of the invited user is
   `@"federated_user/ann@http://ind-vox-nc-release-1.incus:8380"`.

A client signed in to both servers as two accounts then sees the pair. Lab users made for it (`browser-peer.sh
users`, on each server) are dropped after, which ends their part in it.

## The browser peer

Headless Chromium in Talk's own web client, in a container in the instance (on its network), joining a call with
fake media: a sine tone as the microphone (`--use-file-for-fake-audio-capture`, `--tone`, default 440 Hz, or
`--audio file.wav`), Chromium's test pattern as the camera with `--video` (without it the camera is off), and a
canvas as the screen it shares. It logs in with the user's password, opens `/call/<token>`, presses Join call (or
Start call) and the device check dialog's button, and counts as joined when the page shows Leave call and the call
API lists the user. Its own API calls (the call's participants, every second) use the user's app password.

```sh
P=lab/nextcloud-server/browser-peer.sh
room=$($P --hpb room)
$P --hpb start "$room" --user alice --video --tone 440   # background; prints the document once in the call
$P --hpb join "$room" --user bob --video --tone 660 --seconds 15   # foreground; prints the document at the end
$P --hpb status --user alice                             # the document so far
$P --hpb stop --user alice                               # leaves, prints the final document
$P --hpb --here join "$room" --user bob --relay tcp      # the peer on this host (podman), through the tunnel
$P --hpb start "$room" --user bob --toggle-mute 6        # mutes and unmutes every 6 s (Talk's own button)
$P --hpb start "$room" --user bob --video --codecs vp9,vp8   # publishes VP9 through the HPB
$P --hpb start "$room" --user carol --share              # shares its screen once in the call
$P --hpb share --user alice                              # a started peer shares its screen (Talk's own button)
$P --hpb unshare --user alice                            # and stops (Talk's own button)
$P hand --user peer02                                    # a started peer raises its hand (Talk's own button)
$P lower --user peer02                                   # and lowers it
$P react 👍 --user peer02                                # a started peer sends a reaction (Talk's reactions menu)
$P --hpb users 16                                        # lab users peer01 to peer16, kept if they exist
$P users 64 60                                           # peer60 to peer64 alone (64 is the last, not a count)
$P users ls6-ann ls6-ben                                 # users by name, an agent's own (--user ls6-ann)
$P drop ls6-ann ls6-ben                                  # deleted on the server, their lines gone
room=$($P --hpb room --with 16)                          # alice, bob, carol and peer01 to peer16
```

`--codecs vp8,vp9,av1,h264` (any of them, in order) limits the page's video codecs: its connections' codec
preferences, and with the HPB the `videocodec` its publisher offer asks for (hooked into the page's WebSocket), with
only that connection limited so it still receives what others publish. Without it the page asks for nothing, as
Talk's web client does on a real server, so every stream through Janus is VP8. Debian's Chromium encodes and decodes
all four.

**Raised hands.** `hand` and `lower` work as `share` does (a command file, then the document once `hand`
changed). In Talk 25 Raise hand is the first item of the "Send a reaction" menu, not a button of its own. Raise
peers' hands one after another, each command waiting for the last, for a known order. A started peer runs the
script it started with: stop and start it again after changing `peer.mjs`.

**Reactions.** `react <emoji>` sends one of Talk's twelve from the same menu (a command file, then the document once
`reactionsSent` grew). `reactionsSeen` lists, in order, the reaction emoji that appeared in the page outside its
menus: those floating over its call, its own and others' (a client's reaction reaching the peer shows there). Talk's
toaster shows each as a GIF whose `alt` is the emoji, so the peer reads pictures' `alt` as well as text.

**Screen sharing.** `getDisplayMedia` answers a canvas's stream, 1280x720 at 15 frames a second: a dark background,
"carol's screen" in large letters, a clock (UTC, seconds) and a moving square, so a screenshot of a client receiving
it shows whose screen it is. `share` and `unshare` write a command file in the peer's out directory, which its
in-call loop reads every second; they print the document once `sharing` changed, and fail if it did not. Talk's
button is "Enable screensharing", or "Screensharing options" while someone else shares (a click starts sharing
there too); stopping is "Stop screensharing", a button or, while someone else shares, an entry in that menu. Talk's
web client refuses to share on a page loaded over plain HTTP (`HTTPS_REQUIRED`, the toast "Screensharing requires
the page to be loaded through HTTPS"), so the peer changes that one check of `window.location.protocol` in Talk's
scripts as they load (the DevTools protocol's Fetch domain). Two peers share at once: through the HPB each screen is
a stream of its own, and a third peer received both screens and a camera (`video.streams`: 1280x720 at 15, 640x360
at 15, 960x540 at 20). While a screen is shared, Talk's page shows it large with the participant bar collapsed, so a
1280x800 peer receives the screens and few or no cameras.

**Many peers.** `users <N>` makes `peer01` to `peerNN` (display names Peer 01 ...) with `occ` in the app container,
random passwords and an app password each (`getapppassword`), and keeps them in the instance's
`/opt/nc/seed/state.env` (`NC_PEER01_PASSWORD`, `NC_PEER01_APP_PASSWORD`), where `--user peer01` finds them, and in
`.env.hpb.peers.local` here (`.env.peers.local` without `--hpb`; git-ignored, mode 600: `NC_PEER01_USER`,
`_PASSWORD`, `_APP_PASSWORD`), for a Rust peer. That file is merged, not written anew: a run's users replace their
own lines and other users' stay. `<N>` is the last number, and a first above it is refused. Users by name
(`users ls6-ann ls6-ben`, display name the name) are for an agent's own, beside others' (one prefix per agent);
their lines are named by the name in capitals with `_` for anything else (`NC_LS6_ANN_PASSWORD`), as `--user ls6-ann`
looks them up. Re-running keeps a user the server has and its app password while the server takes it; a user the
server lacks is made again with a new password, and a refused app password is asked again, whatever `state.env` says
(16 new users take about 2 min, an existing set a few seconds). `drop <name>...` deletes users on the server, their
app passwords with them, and their lines from `state.env` and the file here. The snapshot has none of them: after
`up.sh` restores it, run `users` again. `room --with N` adds `peer01` to `peerNN` to the new conversation beside bob and carol. Three options make a
peer cheaper: `--window WxH` (default 1280x800; at 640x400 Talk shows the call without video tiles, so the peer
decodes almost no video), `--camera WxH@FPS` (the camera's size and frame rate) and `--no-camera` (the page has no
camera, so it captures and sends no video; Talk shows "Error while accessing camera"). The peer never loads Talk's
virtual background model and pictures. What it showed on the HPB instance: a peer at 1280x800 takes about 1 GB and,
with five cameras in the call, three quarters of a CPU, so the instance as built (4 CPUs, 6 GiB) carries five. 16
peers in one call (`--window 640x400`; five with `--video --camera 640x360@15`, eleven with `--no-camera`) took 0.7
to 0.8 GB each, 12.6 GB of the instance's memory in all, and every CPU of eight (load 40 to 58), with every peer in
the call, seeing the 15 others and hearing them without gaps; a seventeenth at 1280x800 still joined. That needs
the instance raised first, live: `$EREBUS_DIR/bin/incus config set --project lab ind-vox-nc-hpb-1 limits.cpu=8
limits.memory=14GiB </dev/null`. Start them one by one and watch `free -m` in the instance; stop each when done.

`--relay any|udp|tcp` forces TURN (`iceTransportPolicy: relay`; udp or tcp keeps only those TURN URLs). `--here` runs
the same image on this host with podman (built on first use, about 2 min), so it reaches the lab the way a client here
does, through the tunnel; its files go to `evidence/peer-<instance>/`. A screenshot of the end goes to
`evidence/<user>.png`. One peer per user at a time (`vox-peer-<user>`). Joining takes about 7 s.

The document (one line of JSON on stdout; progress on stderr; exit 1 unless it joined and finished):

| Key | Holds |
|---|---|
| `state` | `starting`, `logging-in`, `joining`, `in-call`, `done` or `failed` |
| `joined`, `joinedAfterSeconds`, `inCallSeconds` | |
| `signalingMode`, `signalingServer` | from the signaling settings |
| `callPeers`, `peersSeen` | the other users in the call at the end, and at any time |
| `iceServers` | the URLs the page gave its connections (after `--relay`) |
| `peerConnections[]` | `connectionState`, `selectedPair` (`local` and `remote`: type, protocol, address; `relay over tcp` for TURN over TCP), `receives`, `sends` |
| `audio` | `received` (packets and a level over 0.01), `packets`, `bytes`, `level` (0 to 1, the most ever), `recentLevel` (WebAudio's most over the last 3 s), `liveLevel` (getStats' level now, on connections still up), `energy`, `frequencyHz` (the strongest frequency of the remote audio, from WebAudio), `gaps` (each stretch of a second or more without an audio packet once audio came: `from`, `seconds`, `open` while it lasts; sampled every 250 ms) and `longestGapSeconds` |
| `video` | `received` (5 frames a second or more over 3 s), `packets`, `bytes`, `framesDecoded`, `maxFramesPerSecond`, `width`, `height`, `codecs` (the MIME types received, `video/AV1`) |
| `video.streams` | the video streams coming in now at 5 frames a second or more: `width`, `height`, `framesPerSecond` each |
| `sent` | `audio`, `video` and `screen` (a live, enabled track), packets and bytes, `videoCodecs` (the MIME types sent) |
| `muteToggles` | how often `--toggle-mute` pressed the button |
| `screenShares`, `sharing` | how many screen shares the page started, and whether one is live |
| `dataChannel` | `received`: every data channel message by `type` (the status channel's `audioOn`, `speaking`, ...) |
| `timeline` | each connection's ICE state changes and negotiation, timed (`t`, seconds since the peer started): `local offer (ufrag X)`, `remote answer (ufrag Y)`, `ICE restart offer` (Talk's own restart), `ICE disconnected`, ...; a new ufrag on a connection is an ICE restart |
| `remoteState` | per remote participant (by session id), what Talk's page shows, sampled every 200 ms: `now`, `seen` and `changes` of `muted` (the tile's "Muted" indicator), `speaking` (the name lit), `video` (the camera indicator) |
| `errors` | |

Counts are summed over the connections, and a connection that closed keeps what it had. What it showed, with both
modes, two peers in the lab and a peer on this host: audio and video flow both ways, each side hears the other's tone
(`frequencyHz` 441 for 440, 662 for 660) and decodes about 20 frames a second (960x540 through Janus); forced TURN
works over UDP in the lab and over TCP through the tunnel. Unforced, a peer on this host connects straight over UDP:
the lab side reaches this host's LAN address through Erebus's NAT, and the answer comes back as a peer-reflexive
candidate.

## Running a binary in the lab

`run-in-lab.sh [--hpb] [--host] <binary> [args]` pushes a binary built here to a directory of its own under
`/opt/nc/run` in the instance (so two run side by side) and runs it there with the env file in its environment, on
the instance's network: UDP to coturn, Janus and the browser peers works, and the env file's URLs mean the same. By
default it runs in `vox-lab-run-gst`, `fedora:44` (the userland it was built in) with libvpx and GStreamer's video
plugins (libvpx's, libaom, dav1d, OpenH264; no GPU, so software alone), built in the instance on its first use;
`--host` runs it on the instance's Debian 13 (a static or musl binary). `RUST_LOG`, `RUST_BACKTRACE`, the peer's
`VOX_SERVER`, `VOX_USER` and `VOX_APP_PASSWORD`, and `VOX_NUBIS_CODECS` and `VOX_NUBIS_VIDEO` pass through; the exit
code is the binary's. A test binary from `cargo test --no-run` works the same
way. A debug build of the peer is about 220 MB: strip a copy first (`call-interop.sh` does).

## Traps

- Source `$EREBUS_DIR/lib/erebus.sh` from bash, never zsh (it needs `BASH_SOURCE`).
- **`users` checks each app password it keeps with one request,** and one the server refuses counts as a failed
  login in Nextcloud's brute-force throttle for the lab host's address; a handful is harmless, a loop over many
  revoked ones slows every client's sign-in there.
- **Client Push by the instance's name** (PUSH_VERSION 2, 2026-12-24): the capabilities name the push server
  `ws://<instance>.incus:<PUSH_PORT>/ws`. The GNOME VMs resolve that name to the instance; this host resolves it to
  127.0.0.1, the tunnel, through a line in `/etc/hosts` (`127.0.0.1 ind-vox-nc-1.incus ind-vox-nc-hpb-1.incus`, added
  by the maintainer's leave; `tunnel.sh open` warns when it is missing). So a client signed in at
  `http://ind-vox-nc-1.incus:8280` in a VM, and one at `http://127.0.0.1:8280` here, both get Client Push: a message
  and a ring arrive within about two seconds. A snapshot seeded before PUSH_VERSION 2 names `ws://127.0.0.1`; `up.sh`
  sees the old layer, sets the name and snapshots again. `/opt/exp/forward.sh start` in a VM (signing in at
  `http://127.0.0.1:8280`) still works and is no longer needed.
- **NAT addresses do not answer from this host:** use the tunnel, not the instance's `10.190.144.x` address.
- **A user's first conversation list makes Talk's own conversations** ("Talk updates ✅", "Note to self", "Let's get
  started!"). `seed.sh` lists once for each user, so the snapshot has them and a test sees the same list each time.
- **The reference API refuses private addresses** unless `allow_local_remote_servers` is true (`up.sh` sets it), and
  rate-limits link previews to 10 per user in 120 s; an over-limit resolve returns the URL with no title.
- **The link-preview page needs a name Nextcloud can resolve:** it is a Docker network alias,
  `preview.vox-lab.test`, which only containers of the stack resolve.
- **Talk is not pinned:** a build takes the app store's newest Talk for that Nextcloud, so `TALK_VERSION` can change
  between builds. Read the capabilities, not the version.
- **A snapshot holds whatever the instance holds when it is taken.** A test that runs while `seed.sh` or a calls
  upgrade takes the snapshot writes its messages into every later restore. `seed.sh` writes the env file only after
  the snapshot, and the upgrade closes the tunnel, but a test that keeps credentials from an earlier env file can
  still get in: do not run tests against an instance while another agent rebuilds it.
- **`docker compose pull` would also pull Nextcloud's tag,** and a newer 35.x image would then upgrade the warm
  server on the next `up`. The calls phase pulls and starts only the calls services.
- **The first-run wizard** covers Talk's page at a user's first web login; the calls phase disables
  `firstrunwizard`.
- **Talk's buttons:** the local camera toggle is "Disable video (V)" (with its key); a remote participant's tile has
  a plain "Disable video", which stops receiving that participant's video. The device check dialog shows before some
  joins and not others. Headless Chromium says `HeadlessChrome`, for which Talk shows an unsupported-browser
  warning: the peer sends Chrome's user agent instead.
- **A camera turned off still sends black frames** (about one a second, a few hundred bytes), so `framesDecoded > 0`
  does not mean video: the peer's `video.received` asks for 5 frames a second.
- **A peer killed without leaving stays in the call** for Talk until its session times out, and the call API still
  lists that user: the peer's `joined` also asks for the page's Leave call button. `stop` (SIGTERM) leaves properly.
- **A client in another lab instance** (the GNOME VM) is handed `127.0.0.1` URLs for TURN and the signaling server,
  which are its own loopback. Forward them there, as the tunnel does here: `socat TCP-LISTEN:8291,fork,reuseaddr
  TCP:ind-vox-nc-hpb-1.incus:8291` (and 8290, and 3488 for TURN over TCP).
- **coturn's relay address** is the instance's eth0 address, read when the container starts; Janus uses only eth0
  (`ice_enforce_list`). A peer in the lab also offers Docker's bridge addresses, which only the instance reaches.
- **A wrong password slows everyone:** Nextcloud's brute-force protection counts a failed login against the address
  it comes from, and everything through the tunnel comes from the stack's gateway (`172.18.0.1`), so one wrong
  password delays every later request from this host (200 ms, doubling per attempt). Tests never send a wrong
  password; `occ security:bruteforce:attempts 172.18.0.1` shows the count and `occ security:bruteforce:reset
  172.18.0.1` clears it.
- **podman on this host** needs `--security-opt label=disable` to read a bind mount from the repository (SELinux);
  `--here` passes it.
- **Janus sends nothing on a subscriber's data channel** until the subscriber opens one of its own (Talk's web client
  does, and so does Vox Nubis); a subscriber that only waits for Janus's channel never gets a status message.
- **WebAudio hears a track silent** when it arrives after the browser's own signaling reconnected (a new HPB
  session): `audio.recentLevel` stays 0 although packets come; `audio.liveLevel` (getStats) shows the sound.
- **`docker restart` of the signaling server takes about 10 s** (its graceful stop) before the connections drop, and
  every session is lost: clients come back with new ones.
- **Talk's local mute button** is labelled "Mute audio" or "Unmute audio" (the "(M)" is only in its title).
- **Recording without a recording server:** `occ config:app:set spreed recording_servers --value='{"servers":[{"server":"http://127.0.0.1:9","verify":false}],"secret":"<s>"}'`,
  `call_recording` `yes` (and `recording_consent` `1` for consent) turn recording on in the capabilities; a stand-in
  that answers 200 (`php -S 127.0.0.1:9` in the app container with a one-line script) lets a moderator's `POST
  /api/v1/recording/<token>` through (status 3 or 4), and a `POST /api/v1/recording/backend` signed with
  `Talk-Recording-Random` and `Talk-Recording-Checksum` (HMAC-SHA256 of random and body with the secret) moves it to
  started or stopped, which the HPB tells the room as a `recording` message. A wrong backend request counts against
  the brute-force protection (reset it after). Delete the three values and stop the stand-in when done.
- **Blocking a call's UDP does not cut it:** webrtc-rs also gathers relays through TURN over TCP, and ICE moves to one
  within a few seconds. A network change has to drop those TCP connections too (`call-interop.sh --drop ice` does).
- **Offers and answers are slow over the internal signaling:** an answer comes about 2.5 seconds after its offer
  (each side's long poll), against under half a second through the HPB, so a renegotiation takes that much longer.
- **Chromium reports ICE disconnected 6 to 7.5 seconds after the last packet,** and Talk's web client restarts 5
  seconds after that, where it offered; webrtc-rs reports it after 5.
- **The browser and the peer on one instance pick any interface:** their pairs run over loopback, Docker's bridges
  or eth0, so a test that blocks traffic matches ports, not addresses.

## Vox Nubis against Talk's web client

`lab/nextcloud-server/call-interop.sh [--hpb] [--no-mcu] [--relay] [--video] [--status] [--drop tcp|silent|restart|ice]
[--codecs LIST] [--browser-codecs LIST] [--vox] [--lab] [--loss PERCENT]` makes a room, starts the browser peer in it
as bob, runs the `linux-peer` example (Vox Nubis's call stack with the video probe's encoders and decoders) on the
workstation as alice for 25 seconds, and checks both sides: each hears the other's tone, and with `--video` each
decodes the other's pictures, and it prints the codec each side sent and received and Vox Nubis's encoder and
decoder. Build the peer first in the `vox-nubis` toolbox (`cargo build -p vox-linux --example linux-peer`); `PEER`
points at another build, and `EREBUS_DIR` must be set from a worktree.
- `--codecs` is Vox Nubis's `VOX_NUBIS_CODECS`, `--browser-codecs` the browser peer's `--codecs`. On this host the
  peer has the GPU (AV1 and VP9 on the Arrow Lake) and reaches the lab through TURN over TCP.
- `--vox` puts a second `linux-peer` (bob) in the browser's place: both send colour bars, and each must receive every
  picture of the last 10 s with the bars' colours (`late_frames`), so a wrong colour or a garbled picture fails.
- `--lab` runs the peers in the lab instead (`run-in-lab.sh`: software alone, as on a machine without a GPU), and
  `--loss PERCENT` (implies `--lab`) drops that share of the UDP to their ports from 10 s on (nftables, `numgen
  random`), runs 40 s, and checks the pictures still come (with `--vox`, still with their colours). What it showed:
  with webrtc-rs's retransmissions every picture between two Vox Nubis kept its colours at 20 % loss in each codec;
  Chromium's AV1 arrived with gaps at 10 % (60 to 90 % of the pictures).
- `--status` mutes and unmutes both sides (the peer every 5 s, the browser every 6 s) and checks that the page shows
  Vox Nubis muted and speaking change (`remoteState`) and that Vox Nubis sees the browser's microphone change and
  hears it tell its speaking (the peer's `status_received`, `microphone_changes`, `speaking_changes`).
- `--drop` (with `--hpb`) runs the peer for 75 seconds and breaks its signaling connection after 20: `tcp` kills the
  tunnel's socat for that connection (the session is resumed), `silent` stops it for 45 seconds (noticed after
  about 30, then resumed), `restart` restarts the signaling server's container (a new session). It checks the peer
  reconnected and still hears the browser (`after_reconnect`), and that the browser heard it after the drop (packets
  since, and `liveLevel` 8 s before the end). `restart` disturbs every other client of that HPB for a moment.
- `--drop ice` (either server) is a network change on Vox Nubis's side: the peer runs in the lab instead
  (`run-in-lab.sh`, a stripped copy) for 75 seconds, and 20 seconds in every UDP port it has, and its TCP connections
  to TURN, are dropped for the rest of the call (an nftables table `voxdrop` in the instance, deleted after), so only
  sockets it opens afterwards carry media: an ICE restart's, or a new connection's. It prints the peer's
  `longest_silence_s`, the browser's `longestGapSeconds` and gaps, the peer's `ice_restarts`, `ice_restarts_answered`
  and `connections_remade`, and the browser's `timeline`, and checks each side hears the other at the end. The
  browser and the peer then share the instance's network, so either may offer (the larger session id): repeat a run
  to see both.
- `--no-mcu` (with `--hpb`) runs the call through the HPB without Janus, a mesh: the signaling server is recreated
  with `USE_JANUS` empty (an override, `docker-compose.nomcu.yml` in `/opt/nc`, removed after) for the run, and as
  before at its end. Every session on that HPB is lost twice.
- `NC_INSTANCE` runs it against another instance (its env file, `.env.<instance>.local`).

The peer's `--follow` follows `switchto`, for breakout rooms in a call: with a browser peer and the peer in a
parent's call on the HPB instance, opening the rooms (`POST /api/v1/breakout-rooms/<token>/rooms` as alice) moves
both into the room's call, where each hears the other, and closing them moves both back; the peer's line lists the
conversations it went to (`switched_to`). The browser peer's `callPeers` then reads empty, as it looks at the call it
joined first.

The peer's `--toggle-mute N` mutes and unmutes every N seconds, and `--consent` joins with recording consent (without
it, a server that asks answers 400 `consent`, which the peer prints as `{"joined":false,...}`). Its line also has
`status_received`, `microphone_changes`, `speaking_changes`, `reconnecting`, `resumed`, `fresh_sessions`,
`after_reconnect` and `recording` (each recording status it was told); it logs reconnections and recording changes
to stderr. For a network change it has `longest_silence_s` (the longest stretch it heard nothing, once it had heard
someone), `silent_at_end_s`, `ice_restarts`, `ice_restarts_answered` and `connections_remade`, and it logs each
connection lost and up and each time it hears again after a silence.
