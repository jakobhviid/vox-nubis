#!/usr/bin/env bash
# Echo cancellation through PipeWire (ROADMAP.md, M5), run in the GNOME VM's session as tester. Two virtual devices,
# the speakers (vox_speaker) and the room (vox_room, whose monitor is the microphone), and a filter chain in a
# PipeWire of its own that plays the speakers into the room as a laptop's would: a high-pass and a low-pass filter,
# the room's impulse response, a gain (-4.4 dB) and a delay. Then vox-linux's echo-check example plays the far end and
# records the microphone, as a call does, and after ten seconds the person's voice is played into the room.
#
#   echo-check.sh <folder>    with echo-check, far.f32, near.wav and room.wav (vox-call's audio_measure,
#                             pipewire_inputs); far.wav, microphone.wav and sent.wav are written there
#   ECHO_DELAY=0.15           the filter chain's delay in seconds (0.04 by default); PipeWire's buffers add to it
#   ECHO_SINK='pulsesink …'   the speakers' GStreamer element, to try another (pulsesink device=vox_speaker)
set -euo pipefail
dir=$(cd "$1" && pwd)
delay=${ECHO_DELAY:-0.04}
conf=$(mktemp --suffix=.conf)
cat >"$conf" <<EOF
context.properties = { log.level = 0 }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }
context.modules = [
    { name = libpipewire-module-rt flags = [ ifexists nofail ] }
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-filter-chain
        args = {
            node.description = "Vox echo path"
            media.name = "Vox echo path"
            audio.channels = 1
            audio.position = [ MONO ]
            filter.graph = {
                nodes = [
                    { type = builtin name = highpass label = bq_highpass control = { "Freq" = 200.0 } }
                    { type = builtin name = lowpass label = bq_lowpass control = { "Freq" = 8000.0 } }
                    { type = builtin name = room label = convolver config = { filename = "$dir/room.wav" } }
                    { type = builtin name = level label = linear control = { "Mult" = 0.6 } }
                    { type = builtin name = delay label = delay config = { "max-delay" = 1.0 } control = { "Delay (s)" = $delay } }
                ]
                links = [
                    { output = "highpass:Out" input = "lowpass:In" }
                    { output = "lowpass:Out" input = "room:In" }
                    { output = "room:Out" input = "level:In" }
                    { output = "level:Out" input = "delay:In" }
                ]
            }
            capture.props = { node.name = "vox_echo_in" stream.capture.sink = true target.object = "vox_speaker" }
            playback.props = { node.name = "vox_echo_out" target.object = "vox_room" }
        }
    }
]
EOF
# The ids of the nodes with this name.
ids() { pw-cli ls Node | awk -v name="node.name = \"$1\"" '/^\tid /{id=$2} index($0, name){sub(",", "", id); print id}'; }
for device in vox_speaker vox_room; do
    pw-cli create-node adapter "{ factory.name = support.null-audio-sink node.name = $device media.class = Audio/Sink
        audio.position = [ MONO ] object.linger = true }" >/dev/null
done
pipewire -c "$conf" &
path=$!
trap 'kill $path 2>/dev/null; for id in $(ids vox_speaker) $(ids vox_room); do pw-cli destroy "$id"; done; rm -f "$conf"' EXIT
for _ in $(seq 50); do
    pw-cli ls Node 2>/dev/null | grep -q vox_echo_out && break
    sleep 0.2
done
pw-cli ls Node | grep -q vox_echo_out || { echo "the echo path did not start" >&2; exit 1; }
"$dir/echo-check" "$dir/far.f32" "$dir" ${ECHO_SINK:+"$ECHO_SINK"} &
check=$!
sleep 10
pw-play --target vox_room "$dir/near.wav"
wait $check
