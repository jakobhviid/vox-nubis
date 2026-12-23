//! Echo cancellation through PipeWire (ROADMAP.md, M5): a far end's voice played to the speakers and the microphone
//! read through this crate's media, as a call does, paced by the microphone, with each far-end frame handed to the
//! capture pipeline as it goes to the speakers. In the lab the speakers and the microphone are virtual, joined by a
//! filter, a room and a delay (`lab/gnome-vm/exp/echo-check.sh`). It writes the call's own recording
//! (`CapturePipeline::record_to`: `far.wav`, `microphone.wav`, `sent.wav`), for vox-call's audio measurement to score
//! (`pipewire_recording`, and `recording` as for a real room's).
//!
//! ```sh
//! cargo build --release -p vox-linux --features vox-call/apm --example echo-check
//! echo-check <far.f32> <out-dir> [speakers' sink element] [microphone's source element]
//! ```

use std::time::Duration;
use vox_call::audio::{processor_for, CapturePipeline, Processing, APM_BUILT_IN, FRAME};
use vox_linux::media::{self, Speaker};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (Some(far_path), Some(out)) = (arguments.first(), arguments.get(1)) else {
        return Err("echo-check <far.f32> <out-dir> [sink] [source]".into());
    };
    let sink = arguments.get(2).map_or("pulsesink device=vox_speaker", String::as_str);
    let source = arguments.get(3).map_or("pulsesrc device=vox_room.monitor", String::as_str);
    if !APM_BUILT_IN {
        eprintln!("built without vox-call/apm: RNNoise alone, no echo cancellation");
    }
    let far: Vec<f32> = std::fs::read(far_path)?.as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)).collect();
    media::init()?;
    let (_microphone, frames) = media::microphone(Some(source))?;
    let mut speakers = Speaker::start(Some(sink))?;
    let mut capture = CapturePipeline::new(processor_for(Processing::default()))?;
    capture.record_to(std::path::Path::new(out))?;
    // The far end, then two seconds of silence for its echo to die away.
    let total = far.len() / FRAME + 200;
    let silence = vec![0.0; FRAME];
    for index in 0..total {
        let microphone = frames.recv_timeout(Duration::from_secs(2))?;
        let played = far.get(index * FRAME..(index + 1) * FRAME).unwrap_or(&silence);
        speakers.push(played)?;
        capture.far_end(played);
        capture.push(&microphone)?;
    }
    println!("{} s through {}", total / 100, capture.processor_name());
    Ok(())
}
