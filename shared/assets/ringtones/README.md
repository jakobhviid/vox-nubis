# Vox Nubis's own ringtones

The ringtones Vox Nubis carries, the same on Linux and the Mac. Each tone's origin and licence is in the table, file by
file: the tones [make.py](make.py) synthesizes are made from arithmetic alone (no recording, sample or other project's
sound went into them) and are part of Vox Nubis, under its licence, MIT ([LICENSE](../../../LICENSE)). A tone made
another way is listed with how it was made and its own licence, which must allow it in the app without conditions
(CC0, say).

| Identifier | Name | What it sounds like | Files | Made by | Licence |
|---|---|---|---|---|---|
| `driftwood` | Driftwood | A soft marimba arpeggio in D major, rising and turning back | `driftwood.oga`, `driftwood.m4a` | make.py | MIT (the project's) |
| `lantern` | Lantern | A small bell, a rising fourth (A to D), the second note struck again as the first fades | `lantern.oga`, `lantern.m4a` | make.py | MIT (the project's) |
| `meadow` | Meadow | A gentle rising chime in G major, its top note settling | `meadow.oga`, `meadow.m4a` | make.py | MIT (the project's) |
| `landline` | Landline | A classic telephone's double ring, softened: two bells under a clapper, 0.4 s, 0.2 s, 0.4 s | `landline.oga`, `landline.m4a` | make.py | MIT (the project's) |

Each is 3 to 4 seconds: the phrase, faded to silence, then about a second of rest, so a player looping the file rings
with a pause. Each is at about -16 LUFS, its peaks at least 1.5 dB under full scale. The identifiers are
`vox_core::ringtones::OwnTone`'s, the same on Linux and the Mac, and the names are translated with the app's texts.

- `<id>.oga`: Ogg Vorbis, which Linux's app carries in its binary and plays through GStreamer.
- `<id>.m4a`: AAC in MPEG-4, which the Mac's app carries in its bundle and plays through AVFoundation.

Make the synthesized ones again, in the Fedora toolbox (GStreamer encodes them):
`python3 -I shared/assets/ringtones/make.py`. The samples are the same on every run; the encoded files may differ in
their containers' serial numbers.

## Adding a tone

1. Its two files here, `<id>.oga` and `<id>.m4a`, 2 to 4 seconds with a rest at the end, at about -16 LUFS, and its
   row above with how it was made and its licence. A tone not made by make.py records what made it (for a model: its
   name and version, the prompt and the seed), so it can be made again.
2. A variant in `vox_core::ringtones::OwnTone` (its `ALL`, `id`, and `english`, which the translations take up), and
   its file in `OWN_TONES` in `linux/vox-linux/src/sounds.rs`. The Mac's bundle takes every `.m4a` here
   (`mac/project.yml`), and both pickers list `OwnTone::ALL`.
