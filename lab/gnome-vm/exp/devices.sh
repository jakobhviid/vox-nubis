#!/bin/sh
# In the session, as tester (run-in-session.sh): stand-ins for a headset and a camera, for a call in a VM that has
# none, through the sound server and PipeWire as real ones are (the lab-desktop-vm skill, "Audio for calls").
#
#   devices.sh setup          a microphone (lab_mic, fed by the sink mic_feed) and speakers (lab_speakers), made the
#                             defaults
#   devices.sh tone [HZ]      a sine tone into the microphone (default 660), until stopped; start it detached
#                             (run-in-session.sh -d /opt/exp/devices.sh tone)
#   devices.sh camera [mjpeg] a camera (Video/Source, media.role Camera) with GStreamer's test picture, until stopped;
#                             detached too. With mjpeg it offers MJPEG alone, 1280x720 at 30 a second, as a webcam with
#                             no raw format does (lab-mjpeg-camera)
#   devices.sh heard [SECONDS]  what the speakers played: the strongest frequency, from 3 s (or SECONDS) of them
set -eu
case ${1:-} in
setup)
  pactl list short sinks | grep -q mic_feed || pactl load-module module-null-sink sink_name=mic_feed >/dev/null
  pactl list short sources | grep -q lab_mic ||
    pactl load-module module-remap-source master=mic_feed.monitor source_name=lab_mic >/dev/null
  pactl list short sinks | grep -q lab_speakers || pactl load-module module-null-sink sink_name=lab_speakers >/dev/null
  # After both sinks: the first became the default sink, which would loop the call into the microphone.
  pactl set-default-source lab_mic
  pactl set-default-sink lab_speakers
  ;;
tone) exec gst-launch-1.0 -q audiotestsrc freq="${2:-660}" volume=0.3 is-live=true ! pulsesink device=mic_feed ;;
camera)
  if [ "${2:-}" = mjpeg ]; then
    # 4:2:2, as a UVC camera's MJPEG is; the node offers only what reaches the sink, so image/jpeg alone.
    exec gst-launch-1.0 -q videotestsrc is-live=true pattern=ball ! \
      video/x-raw,format=Y42B,width=1280,height=720,framerate=30/1,pixel-aspect-ratio=1/1 ! jpegenc quality=80 ! \
      image/jpeg,width=1280,height=720,framerate=30/1 ! \
      pipewiresink mode=provide client-name=lab-mjpeg-camera \
      stream-properties="props,media.class=Video/Source,media.role=Camera,node.description=lab-mjpeg-camera"
  fi
  exec gst-launch-1.0 -q videotestsrc is-live=true ! video/x-raw,width=640,height=480,framerate=30/1,pixel-aspect-ratio=1/1 ! \
    pipewiresink mode=provide client-name=lab-camera \
    stream-properties="props,media.class=Video/Source,media.role=Camera,node.description=lab-camera"
  ;;
heard)
  # The rate of zero crossings of 16-bit mono at 8 kHz is twice a sine's frequency.
  timeout "${2:-3}" parec --latency-msec=50 --raw --format=s16le --rate=8000 --channels=1 -d lab_speakers.monitor 2>/dev/null |
    od -An -v -td2 -w2 | awk '{ if (NR > 1 && ($1 >= 0) != (last >= 0)) crossings++; last = $1; if ($1 > peak) peak = $1 }
      END { seconds = NR / 8000; if (seconds == 0) { print "nothing played"; exit 1 }
            printf "%.0f Hz, peak %d, over %.1f s\n", crossings / 2 / seconds, peak, seconds }'
  ;;
*) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0"; exit 2 ;;
esac
