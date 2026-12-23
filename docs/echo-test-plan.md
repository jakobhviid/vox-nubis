# Echo cancellation in a real room: the test plan

The echo canceller was measured on simulated rooms and through PipeWire with virtual devices (ARCHITECTURE.md,
"Audio"). The lab has no speakers or microphones, so this check is the maintainer's, on real hardware. It takes about
an hour for Linux; the Mac's part waits for M3's step 12 ("Audio on the Mac").

## The setup

- **Two people:** A on the machine under test, B on another device in another room with headphones (B hears the
  echo; A never does). B is the judge of everything below. A browser with Talk's web client is fine for B.
- **A recording of each run** on A's side, for analysis:

  ```sh
  mkdir -p /tmp/vox-room/1-laptop-loud
  VOX_NUBIS_AUDIO_DUMP=/tmp/vox-room/1-laptop-loud G_MESSAGES_DEBUG=vox-nubis vox-nubis 2>&1 | tee /tmp/vox-room/1-laptop-loud/log.txt
  ```

  The Flatpak: `flatpak run --env=VOX_NUBIS_AUDIO_DUMP=$HOME/.var/app/dev.hviid.VoxNubis/cache/1-laptop-loud
  --env=G_MESSAGES_DEBUG=vox-nubis dev.hviid.VoxNubis` (make the folder first). A new folder for each run: a
  recording starts with the call and ends when it hangs up.
- **The journal lines to note** (`vox-nubis` domain): `audio: echo cancellation AEC3` (or `AEC3 after PipeWire's
  echo-cancel`) at the start and after each device switch, and every 30 s `audio: AEC3 delay …, echo return loss …, ERLE …`.
- **A script for B to read** while A is silent (ten seconds of steady speech, such as counting slowly or reading a
  paragraph), then both speaking at once for ten seconds, then A alone.

## The runs

Each run: join, B speaks alone for 30 s, then 20 s of both speaking, then A alone for 10 s, then hang up. B writes
down what they heard against the clock.

1. **Laptop speakers and microphone, loud.** The laptop's own speakers at 80 % or more, its built-in microphone, A at
   arm's length. The hardest case and the one that matters most.
2. **Laptop, moderate volume,** 50 %: the everyday case.
3. **Laptop with a delay change:** in the middle of B's speech, switch A's speakers to another device and back (the
   call window's device menu), or plug in and pull out a USB headset.
4. **Headphones** (wired, then Bluetooth): no echo should reach B, and A's voice should sound the same as without the
   canceller.
5. **A USB speakerphone** (Jabra Speak, Poly Sync or similar), which cancels echo itself: no echo, and A's voice not
   cut in double talk more than in run 1.
6. **Two sound cards with drifting clocks:** a USB microphone (or a USB headset's microphone alone) with the laptop's
   own speakers, loud. Make this run long, 10 minutes, with B speaking now and then throughout: two clocks drift
   apart slowly, and a fault may show only after minutes.
7. **PipeWire's echo-cancel,** where A uses it (`pactl load-module module-echo-cancel aec_method=webrtc`, then pick
   "Echo-Cancel Source" and "Echo-Cancel Sink" as the defaults): the journal says `AEC3 after PipeWire's
   echo-cancel`. Run it right after run 1 with the same volume, and compare the two recordings: in the lab the
   module left more echo than AEC3 alone (ROADMAP.md, M5).
8. **A reverberant room** (a bathroom, a stairwell, an empty room) with the laptop's speakers loud: some echo is
   expected here (ARCHITECTURE.md, "Audio": 23 dB taken off, against 46 in an office).

## What B listens for

- **Echo:** their own voice coming back, and how long after joining it stops (the canceller needs one to three
  seconds). Any echo after the first five seconds is a fault, except in run 8; note when and for how long.
- **Echo coming back** after a device switch (run 3) or after minutes (run 6): note the minute.
- **Double talk:** while both speak, A's voice should stay clear and continuous. Words of A's cut off, A's voice
  pumping (loud, quiet, loud) or sounding underwater are the canceller's suppressor; a little quieter is expected
  (2 to 4.5 dB in the measurement).
- **A's voice alone:** natural, not metallic, no gaps at the start of words.
- **On A's side:** B's voice plays without gaps or growing delay for the whole call (run 6 especially: the speakers
  must not go silent).

## Analysing a recording

Each run's folder holds `far.wav` (what A's speakers were given), `microphone.wav` (A's microphone, before
processing) and `sent.wav` (what was sent, after the canceller and RNNoise), 48 kHz mono, on one timeline. From the
repository, with the recordings fetched once (WORKFLOWS.md, "Measure the audio processing"):

```sh
VOX_AUDIO_RECORDING=/tmp/vox-room/1-laptop-loud \
  cargo test -p vox-call --release --features apm --test audio_measure recording -- --ignored --nocapture --exact
```

It prints the echo's delay every 4 s (it should hold, or move in small steps; a delay growing or shrinking for
minutes is two clocks drifting, run 6) and every 2 s how loud the echo is in the microphone and in what was sent,
and the difference: how much the canceller took off. Over 30 dB with B alone is good; under 15 dB is audible.
Listening to `sent.wav` beside `microphone.wav` shows what B heard. Keep the folders of runs that went wrong, with
the log and B's notes, and attach them to an issue: they are the evidence for any change.

## What to write down afterwards

ROADMAP.md, M5, "A real room": for each run, the hardware, what B heard, and the `recording` numbers (delay, echo
taken off with B alone and in double talk). A fault found becomes its own item there.
