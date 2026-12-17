# Vox Nubis for Nextcloud Talk

**A native client for [Nextcloud Talk](https://nextcloud.com/talk/): your conversations, chat and calls, made for
GNOME with GTK 4 and libadwaita, and for the Mac with SwiftUI, on one core in Rust.**

> Vox Nubis is an independent, unofficial project. It is not affiliated with, endorsed by, or sponsored by Nextcloud
> GmbH. "Nextcloud" and "Nextcloud Talk" are used only to describe the server this software works with, and remain
> the marks of their owner.

*Vox nubis* is Latin for "the voice of the cloud".

## Status

Early. The foundation is laid: the repository, its rules and lab, and a core that can reach a Nextcloud server and
sign in through the browser. Chat on GNOME comes first, then the Mac, then calls. [ROADMAP.md](ROADMAP.md) has the
plan.

## Why

Talk's official desktop app is its web app in Electron, on Linux and the Mac alike. Vox Nubis is one app made
natively for each platform it runs on, the way [Verso](https://github.com/jakobhviid/verso) is for Immich: each
edition looks and behaves like its platform's own apps, and underneath they share one core in Rust, so they behave
alike.

## Building from source

**Linux,** on Fedora 44, or in a Fedora 44 toolbox (`toolbox create -r 44 vox-nubis`):

```sh
sudo dnf install gcc cargo rust gtk4-devel libadwaita-devel
cargo run -p vox-nubis
```

[AGENTS.md](AGENTS.md), "Development environment" and "The green gate", has the rest.

## How it is built

The repository is sorted by where the code runs:
- `shared/`: what every platform uses: `talk-api`, the client for Nextcloud and Talk, and `vox-core`, the portable
  core.
- `linux/`: the GNOME window.
- `mac/`: the Mac app, when it starts.

Read on:
- [ARCHITECTURE.md](ARCHITECTURE.md): how the parts fit, and each design decision with its reason.
- [SPEC.md](SPEC.md): what Vox Nubis does, exactly.
- [PRINCIPLES.md](PRINCIPLES.md): what it never gives up.
- [ROADMAP.md](ROADMAP.md): what is not built yet.

## Credits

- **[Nextcloud Talk](https://github.com/nextcloud/spreed)**, the server all of this talks to, and its documented API.
- **[Verso](https://github.com/jakobhviid/verso)**, the same author's native Immich app, where this project's
  architecture, rules and lab come from.

More: [CREDITS.md](CREDITS.md).

## AI disclosure

Parts of this project were written with the assistance of AI coding agents. All changes are reviewed by the maintainer.
This is the single place that fact is disclosed; it is deliberately kept out of the commit history.

## License

[MIT](LICENSE). Code adapted from other MIT projects keeps its notice in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
