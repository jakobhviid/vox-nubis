# AGENTS.md

Instructions for any AI coding agent (Claude Code, opencode, and others) and for humans. Read this first.
`CLAUDE.md` is a symlink to this file, so there is exactly one copy of the rules. Edit `AGENTS.md`, never the link.

This repository is Vox Nubis's: Vox Nubis for Nextcloud Talk, a native client for Nextcloud Talk's chat and calls on
Linux (GNOME) and the Mac, on one core in Rust. It is built the way [Verso](https://github.com/jakobhviid/verso) is,
and its rules, docs and lab come from there. It follows the maintainer's house style for Rust tools,
`rust-cli-guidelines` (a private guide: governance, code style, CLI patterns, release). Where those guidelines assume
a pure CLI, the adaptation is written down in ARCHITECTURE.md, "Note for the house guidelines".

## Hard rules

- **Never add AI attribution** to commits or pull requests: no `Co-Authored-By` trailer for an assistant, no
  "Generated with" line. Author every commit as the repository owner. AI use is disclosed once, in the README's
  "AI disclosure" section.
- **No em-dashes** in anything written here: docs, code comments, commit messages. Use a hyphen, comma, colon or
  parentheses, or rewrite the sentence.
- **Do not commit or push unless the maintainer asks.** Use Conventional Commit prefixes when you do (see
  Versioning).
- **Never copy from Nextcloud's own clients.** Talk's web app and desktop app ([spreed](https://github.com/nextcloud/spreed),
  [talk-desktop](https://github.com/nextcloud/talk-desktop)) are AGPL-3.0, and its Android and iOS apps
  ([talk-android](https://github.com/nextcloud/talk-android), [talk-ios](https://github.com/nextcloud/talk-ios)) are
  GPL-3.0. Vox Nubis is MIT, so they are read to learn how the API and signaling behave, never copied, translated
  line by line or pasted from. The documented API and observed server behaviour are what the code is written from.
- **Keep the credit.**
  - Every project we take ideas or code from is credited in the README's credits section and in
    [CREDITS.md](CREDITS.md), the way open-source projects usually credit: a line on what it is and what it gave
    us, not an inventory. No per-file headers.
  - MIT-licensed code may be copied and adapted freely; keep its notice once, in `THIRD-PARTY-NOTICES.md`.
  - Code, text or graphics without a license, or under a license that is not compatible with MIT, are never copied,
    only learned from.
  - Never remove or dilute the credit.
- **Say that we are unofficial.** The non-affiliation notice (SPEC.md) appears in the README, the About window on
  every platform, and every AppStream file and package description. Nextcloud's and Talk's logos are never our icon
  or branding: our icons may take Nextcloud's blue as a colour, never its shapes (DESIGN.md).
- **Keep the core portable.** No GTK, D-Bus, PipeWire or other OS-specific code in `talk-api` or `vox-core`
  (`shared/`). Platform specifics go in adapters, behind traits. The call media stack sits behind a trait of its own,
  so its engine can change without touching the apps (ARCHITECTURE.md, "Calls").
- **Keep a Flatpak possible.** Unlike Verso, Vox Nubis needs nothing outside a sandbox: the network, the keyring, the
  camera, the microphone, screen sharing and notifications all have portals. Every design change states its Flatpak
  impact, and nothing is built that only works unsandboxed.
- **Mind the battery** (PRINCIPLES.md, 14). Vox Nubis mostly runs on laptops, open all day. In every change, take
  the savings that present themselves (the GPU where the machine has one, with a fallback; push over polling; few,
  coalesced timers; no work for what nobody sees; background work at low priority), never at the cost of a feature or
  the person's experience.
- **Go To's rules bind every list on its engine** ([docs/palette.md](docs/palette.md), "The rules every list on the
  engine follows"): the palette and the pickers that match with `shared/quickpick` (`vox-core`'s `palette`; Linux's
  `palette.rs`, `people_picker.rs`, `new_conversation.rs`, `person_composer.rs`, `forward_dialog.rs`; the Mac's
  `GoTo.swift`, `GoToCard.swift`, `NewConversation.swift`, `PersonComposer.swift`, `ForwardSheet.swift`). A brief,
  design line or review that asks for a checkbox, an Apply button, a modifier on Enter or a key not shown on the
  screen in one of them is wrong: raise it with the maintainer, never build it. Review a picker against the rules'
  test, not only against its brief. Cera has the same rules (its DESIGN.md), so a change to them is agreed with the
  maintainer and carried to Cera too, to keep the family one design.

## The docs, and which one to change

The docs are load-bearing: a behaviour change ships with its doc change in the same commit. When code and docs
disagree, the code wins and the doc is the bug.

| File | Holds | Change it when |
|---|---|---|
| [README.md](README.md) | The landing page: what Vox Nubis is, install, credits, AI disclosure | The pitch, the install story or the credits change |
| [WORKFLOWS.md](WORKFLOWS.md) | What you run: build, sign in, use, troubleshoot | A command, a flag, an output or a recipe changes |
| [SPEC.md](SPEC.md) | The contract, what Vox Nubis does: vocabulary, names, sign-in, what it stores, settings, errors | Observable behaviour changes |
| [ARCHITECTURE.md](ARCHITECTURE.md) | The model and every design decision with its reason, plus the alternatives that lost where a question tends to recur | A design decision is made or changed |
| [PRINCIPLES.md](PRINCIPLES.md) | The invariants, and what earned them | Rarely: only after discussing it with the maintainer |
| [DESIGN.md](DESIGN.md) | The look: the icon, the colours, type and words, and the apps' interfaces | An icon or the apps' look changes |
| [ROADMAP.md](ROADMAP.md) | Only what is left: to build (by area), to check (by what the check needs), to watch for, waiting for the maintainer, parked on purpose. Finished work leaves it (git's history keeps it) | Plans change, a question opens or closes, something is deferred, or an item is done (it goes) |
| [docs/parity.md](docs/parity.md) | Every user-facing feature of the Linux and Mac apps, each one's state, and why they differ | A user-facing feature is built or changed on either app; read against both apps before each release |
| [CREDITS.md](CREDITS.md) | Who we learned from or copied from, with licenses | We take anything from another project |
| [SECURITY.md](SECURITY.md) | How to report a vulnerability, and what Vox Nubis holds and sends | What it keeps or where it connects changes |
| `.claude/skills/` | Procedures for agents: the lab environments, how to drive them, their traps | A lab procedure or trap changes |

Decisions live inline in ARCHITECTURE.md (or SPEC.md, for behaviour), never in separate decision-record files. Open
questions live in ROADMAP.md.

**Describe the current state, not the change.** A doc that says what *used to* be true misleads the next reader.
Before committing, grep your own doc diff for: "now", "no longer", "used to", "previously", "was changed",
"reopened", "superseded", "instead of the old". The before and after belong in the commit message.

**The docs are not a log.** They hold what Vox Nubis is and does, each decision with its reason, and what is not
built yet. How something was found, tried, checked or measured goes in the commit message. A check's result stays in
a doc only where it supports a decision or a documented claim, and then as the fact it shows ("the poll endpoint
answers 404 until the flow is done"), not as the run that showed it.

## Branches

- **`develop` is where work goes:** every commit lands there, and it is pushed there.
- **`main` holds what is released.** It only ever moves forward to develop's commits, so both have every tag.
- **GitHub's default branch is main,** so a visitor reads the released code and README.

## Versioning

**A release is a build published to a channel; nothing is built for a channel** (ARCHITECTURE.md, "Releases", which
another project can follow; Verso and Cera are to move to it). A **build** is made once, on the maintainer's machines,
from a clean worktree of a commit: `ci/release.sh build` (Linux here in the toolbox, the Mac's signed and notarized
disk image on the Mac), with a manifest of the commit, the version, the build number and every file's sha256. Most
builds are never published; they are what the lab and the test VMs run. **Publishing** puts one build's files, byte
for byte, on beta (`ci/release.sh publish BUILD beta`) and later, usually the same build, on stable (`publish BUILD
stable`), so stable is exactly what beta tested (PRINCIPLES.md, "Stable is what beta tested"). One command each, the
`release` skill; no CI builds a release. A beta's notes are made from the commit subjects; a stable release's are the
story the maintainer approved, committed as `docs/releases/VERSION.md` on develop before it is published.

**A build has a version and a build number, nothing else:** "2.0.0 (build 202612251530)" in About, `--version`,
Sparkle's window and the files' names (`vox-nubis-2.0.0-202612251530-x86_64.tar.gz`). No channel, no "beta.N"
anywhere. The build number is the build's UTC time to the minute, so it always rises. A beta's tag is
`v2.0.0-build.202612251530` (a pre-release, "Vox Nubis 2.0.0 (build 202612251530)"), stable's `v2.0.0` on the same
commit ("Vox Nubis 2.0.0"); the casks carry `version "2.0.0,202612251530"`, the appcast the build number as
`sparkle:version` and the version as `shortVersionString`.

`ci/version.sh` numbers any tree from the tags: the last stable tag (`v1.2.0`) with one bump, by the largest kind
among the commit subjects since it; at a stable tag, its version. A pre-release tag since that release (a beta's) is
the least it gives, so a version chosen by hand for a beta (`build --version 2.0.0`) holds for the builds after it.
Nobody edits `version` by hand: Cargo.toml stays at 0.0.0, which a build of one's own shows.

| Subjects since the last stable tag | Bump |
|---|---|
| any `type!: ...` (breaking) | major; the minor while the major is 0 |
| else any `feat: ...` | minor |
| else anything (`fix:`, `docs:`, `chore:`, ...) | patch |
| none | none: the tag's own version |

Subjects stay Conventional Commits, because they make the release notes (`ci/release-notes.sh`: `feat` under New,
`fix` under Fixed), so a `feat` or `fix` is something a person using Vox Nubis notices; building, releasing and the
lab are `ci:` or `chore:`. A `feat` or `fix` names the platforms it is for in its scope, `linux` or `mac`
(`fix(linux): ...`), and has none when it is for every platform. A version number says nothing about maturity.
Tags before 2.0.0's builds keep their old form (`v2.0.0-beta.2`, `v1.2.0`); the first release was 0.1.0.

## The green gate

Before every push, run in the toolbox:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p talk-api -p vox-core --no-default-features --target aarch64-apple-darwin   # the core stays portable
python3 -I po/i18n.py check                                                                # the translations
python3 -I ci/docs-check.py                                                                # the docs' references
```

The third line needs `rustup`, which Fedora's Rust lacks; a build runs it in a `rust:1` container (`ci/release.sh
build`), and so does CI (`.github/workflows/ci.yml`). CI runs on pull
requests, weekly and by hand (`gh workflow run ci.yml`): the gate on Ubuntu with `--exclude vox-nubis`, the window in
a `fedora:44` container (GTK 4.18, libadwaita 1.8), the portability check, and the chat's contract tests against the
lab's Nextcloud in Docker (`lab/nextcloud-server/ci.sh`). A push runs nothing on GitHub.

There is deliberately no `cargo fmt` gate. Readability is a review concern; readable names are required (no
single-letter bindings), per the house style.

Before a milestone closes, and before every release, an independent agent runs an adversarial review covering
safety, correctness, and docs against behaviour.

## Texts a person sees

Every text a person sees or hears (a label, a tooltip, a toast, a notification, what a screen reader says) is marked
for translation where it is written, in `linux/` and `shared/` alike (ARCHITECTURE.md, "Translations"):

```rust
use vox_core::i18n::{fill, tr, tr_in, tr_n, to_translate};

// Translators: the button that sends a typed message.
button.set_label(tr("Send"));
// Translators: {name} is the conversation's name.
fill(tr("Call in {name}"), &[("name", &name)])
fill(tr_n("{count} person", "{count} people", count as u64), &[("count", &count)])
tr_in("verb", "Pin")                  // one English text with two meanings
const LEVELS: [&str; 2] = [to_translate("All Messages"), to_translate("Off")];   // then tr(label) where it shows
```

- **One sentence is one text,** its values `{name}` placeholders filled in by `fill`, never pieces joined with
  `format!`, so a translation may reorder them. A count is `tr_n`, even where English says the same in both forms.
- **A `// Translators:` comment** on the lines just above, where the words alone do not say what the text means,
  where it shows or what a placeholder holds. It covers every call on the line below it.
- **Not marked:** logs, the command line's help, the About window's debug information, names (Vox Nubis, Nextcloud,
  Talk), and the core's errors, which stay English inside a translated sentence (`{error}`).
- **Then run `python3 -I po/i18n.py extract`** and commit the template and the catalogs with the code; `check` (in
  the gate) fails when they are stale.

## Reference material

- **Verso** (`../verso`, MIT, the maintainer's): where this repository's rules, docs, lab and build come from, and
  where to look first for how something is done (the bridge to Swift, packaging, releases, the Mac's build).
- **The Talk API:** documented at <https://nextcloud-talk.readthedocs.io/> (source: `docs/` in
  [nextcloud/spreed](https://github.com/nextcloud/spreed)). Capabilities decide what a server supports; read them
  rather than guess from the version.
- **Nextcloud's OCS and login:** Login Flow v2 and the OCS API in the
  [developer manual](https://docs.nextcloud.com/server/latest/developer_manual/client_apis/).
- **The High Performance Backend's signaling:** [strukturag/nextcloud-spreed-signaling](https://github.com/strukturag/nextcloud-spreed-signaling)
  (AGPL-3.0: its protocol docs are read, its code never copied).
- **Talk's official clients:** read-only references, never copied (Hard rules).
- **WebRTC in Rust:** [webrtc-rs](https://github.com/webrtc-rs/webrtc) (MIT/Apache-2.0), the engine calls start on;
  LiveKit's [Rust SDKs](https://github.com/livekit/rust-sdks) (Apache-2.0), whose `libwebrtc` bindings are where
  echo cancellation and noise suppression would come from (ARCHITECTURE.md, "Calls").

## Development environment

The repository is sorted by where the code runs: `shared/` (`talk-api`, `vox-core`, `vox-call`, and `vox-bridge`,
the Mac's bridge), `linux/` (the window, `vox-nubis`) and `mac/` (the Mac app: `project.yml`, the app's sources in
`mac/VoxNubis/`, the bridge's Swift wrapper in `mac/VoxCore/`, the login item helper in `mac/LoginItem/`, the checks
in `mac/Tests/`).

Build on Fedora 44, or in a Fedora 44 toolbox (the easy way on an immutable host such as Silverblue or Bazzite:
`toolbox create -r 44 vox-nubis`).
- **Packages:** `gcc`, `gcc-c++`, `cmake`, `cargo`, `rust`, `clippy` and `rustfmt`. Calls need `libvpx-devel` (VP8;
  libopus is built from source with `cmake`), and echo cancellation (`apm`, always in the window)
  `webrtc-audio-processing-devel` and `clang` for its bindings. The release tarball also needs `meson`, `ninja-build`
  and `nasm` (`linux/packaging/vox-nubis-tarball.sh`). The window also
  needs `gtk4-devel` and `libadwaita-devel`. The hardware video paths are exercised only with GStreamer's `va` plugin
  and a VA-API driver (`gstreamer1-plugins-bad-free`, `libva-intel-media-driver`); without them, their tests check
  the fallbacks.
- **A global cargo linker the toolbox lacks** (zig through `cargo-zigbuild`, say) is overridden with the environment,
  rather than by editing the global config:

  ```sh
  toolbox run -c vox-nubis bash -c 'export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc \
    CC_x86_64_unknown_linux_gnu=cc CXX_x86_64_unknown_linux_gnu=c++ AR_x86_64_unknown_linux_gnu=ar; \
    cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace'
  ```

- **Anything that needs a desktop session** (the window, notifications, the keyring, audio and video in a call) is
  tested in a VM (below).
- **The Mac** builds only on a Mac with Xcode and XcodeGen, as Verso's does (ARCHITECTURE.md, "The Mac's build"):
  `mac/build-rust.sh debug` builds the bridge into `mac/build/`, `xcodegen` in `mac/` writes the project, `xcodebuild`
  builds it, and `python3 mac/check.py` runs the offline checks. The bridge itself builds and is tested on Linux with
  the rest of the workspace. The maintainer's Mac is reached from Linux (`ci/mac.sh`, the `mac-dev` skill), and a
  build runs for checks on the macOS test VM (`lab/mac-vm/vm.sh`, the `mac-test-vm` skill). A build of one's own is
  Vox Nubis Dev (`dev.hviid.VoxNubis.Dev`), with its own container and settings, beside a release.

## Testing on Erebus

**Erebus** is the maintainer's Incus host, for disposable VMs and containers. Its setup lives in a private
repository, `erebus`, checked out next to this one; `EREBUS_DIR` points elsewhere. On another Incus host, give
`EREBUS_DIR` a directory with what the `lab/` scripts use from it:
- `bin/incus`: the `incus` client, already pointed at the host
- `lib/erebus.sh`, sourced from bash, defining `inc` (runs `bin/incus`), `step` (prints a timed progress line), `die`
  (prints and exits 1), `state <project> <instance>` (the instance's status), `wait_for <project> <instance> <what>
  <command...>` (waits until the command succeeds in the instance) and `wait_cloud_init <project> <instance>`

On Erebus itself:
- Read the `erebus` repository's `AGENTS.md` and `docs/traps.md` before the first call.
- Always use its `bin/incus` wrapper, and give calls that should not read stdin `</dev/null`.
- Check access with `$EREBUS_DIR/bin/incus info </dev/null | grep auth:`; it should print `auth: trusted`.

The procedures are skills in `.claude/skills/`; agents that do not load skills read the `SKILL.md` directly.

| Environment | What it gives you | Skill |
|---|---|---|
| `lab/gnome-vm/` | A Fedora 44 VM with a headless GNOME 50 session, PipeWire, the portals and the keyring, that you can drive and screenshot; or Ubuntu 26.04's or Arch's (`GNOME_DISTRO`) | `lab-desktop-vm` |
| `lab/packaging/` | The release tarball installed as README.md says on Fedora 44, Ubuntu 26.04 and Arch, refused on Ubuntu 24.04, and the Flatpak there, in throwaway containers (a build's files with `--dist`); an aarch64 tarball under qemu, should one be needed | `lab-packaging-matrix` |
| `lab/kde-vm/` | A Fedora Kinoite VM with a headless KDE Plasma 6 session, its notifications and system tray, the portals with KDE's backend, Homebrew and Flathub, that you can drive and screenshot | `lab-kde-vm` |
| `lab/nextcloud-server/` | A disposable Nextcloud with Talk, Postgres, Redis and coturn, seeded users, conversations and messages, with internal signaling or (`--hpb`) the High Performance Backend, a headless browser peer for calls, reached from this host through a tunnel | `lab-nextcloud-server` |
| `lab/mcp/` | Calls to the running app's MCP server in the GNOME VM or on the macOS test VM, as an agent makes them: its state, the list, pictures of its windows, its log | below |

Rules:
- **Lab instances are disposable, and stay warm for days.** An instance stays up between checks and between
  sessions, and is reused rather than built again. Any `ind-` instance found at the start of a session may be
  destroyed and created again at will, unless it is kept (`user.keep=true`) or another agent is using it. Warm is
  not dirty: snapshot an instance once it is set up, and restore that snapshot before each check (`lab/warm.sh`).
  Give each instance `user.expires`; a session starts by deleting the expired ones. Never run the Erebus teardown
  script with `--delete`: other projects' instances run there too.
- **Slots: agents working in parallel each take a slot** (`lab/slot.sh`): a lasting worktree beside this checkout
  (`vox-nubis-slot-<letter>`) whose target folder stays, a Mac checkout of the same name whose `mac/build` and
  `target` stay, and the slot's own lab users, kept between rounds. `slot.sh start <slot> <branch>` begins a round on
  a new branch from `origin/develop` in seconds and `slot.sh end <slot>` closes it; nothing is built again from cold,
  and nothing warm is deleted at a round's end. A slot is retired (`slot.sh retire`, its users dropped) only when it
  is no longer wanted. **Why:** a fresh worktree and Mac checkout per round cost a cold build on both machines each
  time, for nothing.
- **The pool: test machines are leased, not owned** (`lab/pool.sh`): GNOME on Fedora (four), Ubuntu, Arch, Plasma, and
  the macOS test VM through the Mac's lock. `pool.sh lease <kind> <holder> [why]` restores a free machine to its
  `fresh` snapshot and starts it (13 s warm; about two minutes the first time, when it is built), and `pool.sh return`
  stops it. While it holds a machine, an agent may change anything on it to get its work done (install a package, fix
  the session); the next lease starts clean. A fix every holder needs goes into the machine's recipe (`up.sh`) in a
  commit, never into one machine alone. A holder takes what its work needs, up to `POOL_CAP` machines besides the Mac
  (2 unless its brief says more), and asks the coordinator for more. `pool.sh status` says who holds what and why.
  **Why:** work needs different machines at different times (two GNOME machines for two people, Ubuntu for a
  packaging question), and machines tied to an agent sit idle or are built again.
- **The Mac: building needs no lease, the test VM does.** The build Mac has room for several builds at once, so the
  bridge, an unsigned `xcodebuild` and `mac/check.py` run in the slot's own Mac checkout whenever they are wanted.
  The test VM has one screen and one session: lease it (`pool.sh lease mac`) for the time it is used, together with
  the signed Dev build that goes onto it (that build installs `/Applications/Vox Nubis Dev.app` on the build Mac,
  one path for everyone), and return it as soon as the rows on it are done. Do the Linux rows while waiting for it.
- **Prefix instance names with `ind-`,** and work in the `lab` project. Verso's lab shares the host and the prefix:
  Vox Nubis's instances carry `vox` in their names (`ind-vox-gnome-1`, `ind-vox-nc-1`), and leave Verso's alone.
  Agents that run at the same time use a name suffix of their own.
- **Test credentials are throwaway,** generated per deployment into a gitignored `.env.local`. Never sign a lab
  client in to a real account.
- **Wait on conditions, never on bare sleeps,** with `wait_for` and `wait_cloud_init` from `lib/erebus.sh`. Incus
  reports `RUNNING` even when a VM is stuck in boot. Source the helpers from **bash**, not zsh.
- **No lab notes in git.** A check that settles a claim changes the doc where the claim lives, as the fact it shows;
  the run itself goes in the commit message. Logs and screenshots of a run stay out of git (`lab/**/evidence/` and
  `lab/**/screenshots/` are ignored).
- **New traps:** Incus ones go into the Erebus repository's `docs/traps.md`, lab ones into the skill that covers
  the environment.

### Checking the apps through MCP

The apps' own MCP server (SPEC.md, "Vox Nubis for AI agents") lets a checking agent see what the window shows without
a screenshot of the whole screen or a click: `lab/mcp/call.sh gnome|mac COMMAND [JSON]` copies `lab/mcp/mcp.py` into
the GNOME VM (`GNOME_VM`) or onto the macOS test VM and makes the call there through the app's `--mcp`, printing the
answer and fetching any picture to `$MCP_SHOTS` (default `~/.cache/vox-mcp`). `discover` and `tools` show the server;
calls joined by `+` go over one connection, as an agent's do (`get_state + list_conversations + screenshot`).
- **A test profile with AI agents on:** on the Mac, `lab/mac-vm/vm.sh start -- -aiAgents YES` (Debug builds), which
  turns on Let AI Agents Use Vox Nubis and Allow Using the Window as the switches would, and `-aiAgentsAct YES` Allow
  Acting for You. On Linux, the switches on Preferences' AI Agents page, or `"aiAgents": true,
  "aiAgentsInterface": true, "aiAgentsAct": true` in the VM's `~/.config/vox-nubis/settings.json`, which the running
  app follows. A `send_message` waits for its confirmation: run `call.sh` in the background, take the screenshot,
  then answer the dialog or sheet.
- **Start the app first** on GNOME (`run-in-session.sh -d`): a bridge that starts it would start it inside the call's
  `incus exec`, which ends with the call.
- **What it does not replace:** a person's view. Motion, focus, hover and how a page reads still take screenshots
  (`shot.sh`, `vm.sh shot`), right after each action, as the skills say. A tool's answer is the app's own account of
  itself; a check of what the app shows compares the two.
- **Its own lab users:** the server's users and conversations are shared; give a check users of its own
  (`browser-peer.sh users <name>...`) and mark a conversation sensitive for them where the check needs one, then drop
  them.
