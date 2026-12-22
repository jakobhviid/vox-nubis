# PRINCIPLES

The invariants Vox Nubis upholds, and where known, what earned them. A change that would break one is discussed
first, and ARCHITECTURE.md is updated with the reason. Several come from Verso, where they were earned; they are
marked so.

1. **Never lose a message.** A message the person sent is either confirmed by the server or shown as not sent, with a
   way to send it again. Nothing typed is dropped on a lost connection, a closed window or a crash: a draft survives
   all three.

2. **Honest state.** What the app shows is what the server said: sent, delivered and read marks, who is in a call,
   whether the connection is up. An outcome that cannot be confirmed is shown as uncertain and checked, never
   replayed blindly (from Verso).

3. **Never hang the desktop.** Nothing waits on the network without a deadline, and the interface never waits on the
   network at all: it shows what it has and says what it is waiting for (from Verso, where a stuck call froze Files).

4. **The call is sacred.** Once a call is up, nothing the app does on the side (fetching history, previews, a
   reconnect of the chat) may make it stutter. Audio comes before video, and video before everything else.

5. **Nextcloud is the source of truth.** The app is a view with a cache, not a second store. Conversations,
   participants and permissions are what the server says; the cache never decides anything the server would.

6. **Least privilege.** The credential is an app password from Login Flow v2, never the person's own password, and
   it can be revoked from the server's Devices and sessions. The microphone, the camera and the screen are used only
   while the person has asked for them, and the app shows when they are.

7. **Native on every platform** (from Verso). Each edition looks, reads and behaves like a first-party app of its
   platform, and integrates through the platform's own mechanisms. On GNOME:
   - the GNOME HIG and libadwaita
   - the keyring, notifications, and the system browser for sign-in
   - the portals for the camera, screen sharing and files, PipeWire for audio

   The Mac follows Apple's guidelines the same way. Platform conventions win over consistency between editions.
   There is no cross-platform UI toolkit, no web view for the interface and no custom theming.

8. **Measure, don't guess** (from Verso). Behaviour that depends on the Talk server, the signaling server, GNOME or
   macOS is verified on real machines (Erebus) before a design rests on it. Unverified claims are marked as such.

9. **Nextcloud comes first.** This is a client for Nextcloud Talk, not a brand of its own over it. It never pretends
   to be official: the non-affiliation notice is always shown.

10. **Credit where credit is due** (from Verso). The README's credits section and CREDITS.md stay true. Nextcloud's
    own clients are read, never copied (AGENTS.md, "Hard rules").

11. **Compatibility before size** (from Verso). A package installs and runs the same on every distribution and
    version it is offered for. It declares what it needs rather than counting on what a desktop happens to ship.

12. **No platform left behind** (from Verso). A feature added to one app is built for the other in the same piece of
    work, or gets a line in ROADMAP.md saying why not yet and when. Every `feat:` commit says which apps it reached.

13. **Stable is what beta tested** (from Verso). Three stages, one version line: internal testing, a beta from
    `develop`, and stable from `main`. A stable release promotes what its beta tested, the same commit and, where a
    store allows it, the same build.

14. **Kind to the battery.** Vox Nubis mostly runs on laptops, open all day, where battery is a real cost. Every
    piece of work keeps that in mind and takes the savings where they present themselves: the hardware the machine
    has (video decoding, encoding and drawing on the GPU) with a fallback that works everywhere, waiting on the
    server's push rather than polling, timers few and coalesced so the processor can sleep, nothing done for a window
    nobody sees, background work at low priority. It never costs the person a feature or a worse experience: battery
    is a consideration in how something is built, not a reason to build less. Where a saving is claimed, it is
    measured (principle 8; ARCHITECTURE.md, "Video efficiency").
