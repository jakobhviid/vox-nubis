# WORKFLOWS

What you run. Vox Nubis is not released yet, so everything here starts from the source.

## Build and run on Linux

On Fedora 44, or in a Fedora 44 toolbox (`toolbox create -r 44 vox-nubis`):

```sh
sudo dnf install gcc cargo rust clippy gtk4-devel libadwaita-devel
cargo run -p vox-nubis
```

## Check a change

The green gate (AGENTS.md):

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## The version

`ci/version.sh` prints the version the tree would have, from the tags; until the first tag it stops and says there
is none. `ci/release-notes.sh [PREVIOUS_TAG]` prints the notes since a tag.
