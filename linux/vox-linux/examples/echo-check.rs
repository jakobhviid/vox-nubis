//! Echo cancellation through PipeWire (ROADMAP.md, M5): a far end's voice played to the speakers and the microphone
//! read through this crate's media, as a call does, paced by the microphone, with each far-end frame handed to the
//! processor as it goes to the speakers. In the lab the speakers and the microphone are virtual, joined by a filter,
//! a room and a delay (`lab/gnome-vm/exp/echo-check.sh`). It writes what the microphone heard (`heard.f32`) and
//! what would be sent (`sent.f32`), 48 kHz mono `f32`, for vox-call's audio measurement to score
//! (`pipewire_recording`).
//!
//! ```sh
//! cargo build --release -p vox-linux --features vox-call/apm --example echo-check
//! echo-check <far.f32> <out-dir> [speakers' sink element] [microphone's source element]
//! ```

use std::time::Duration;
use vox_call::audio::{processor_for, Processing, APM_BUILT_IN, FRAME};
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
    let mut processor = processor_for(Processing::WebRtc);
    // The far end, then two seconds of silence for its echo to die away.
    let total = far.len() / FRAME + 200;
    let (mut heard, mut sent) = (Vec::with_capacity(total * FRAME), Vec::with_capacity(total * FRAME));
    let silence = vec![0.0; FRAME];
    for index in 0..total {
        let microphone = frames.recv_timeout(Duration::from_secs(2))?;
        let played = far.get(index * FRAME..(index + 1) * FRAME).unwrap_or(&silence);
        speakers.push(played)?;
        processor.process_render(played);
        let mut frame = microphone.clone();
        processor.process_capture(&mut frame);
        heard.extend_from_slice(&microphone);
        sent.extend_from_slice(&frame);
    }
    let write = |name: &str, samples: &[f32]| std::fs::write(std::path::Path::new(out).join(name), samples.iter().flat_map(|sample| sample.to_le_bytes()).collect::<Vec<u8>>());
    write("heard.f32", &heard)?;
    write("sent.f32", &sent)?;
    println!("{} s through {}", heard.len() / FRAME / 100, processor.name());
    Ok(())
}
