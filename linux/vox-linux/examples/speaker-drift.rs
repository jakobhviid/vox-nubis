//! What the speakers do when the microphone's clock and theirs differ (two sound cards): the call pushes one 10 ms
//! frame to the speakers for each the microphone gives, so speakers running faster or slower than the microphone
//! drain or fill what is queued for them, and the delay from a frame handed to the speakers to its sound moves. Here
//! the microphone is the speakers' own monitor, so its clock is theirs, and the drift is made: every `1e6 / ppm`
//! frames one frame more is pushed (a microphone that runs fast) or one fewer (slow). A click goes out every half
//! second; the delay each click took to come back, and what was queued in the speakers' `appsrc`, are printed.
//!
//! ```sh
//! speaker-drift <ppm, + for a fast microphone> <seconds> [speakers' sink element] [their monitor's source element]
//! ```

use std::time::Duration;
use vox_call::audio::FRAME;
use vox_linux::media::{self, Speaker};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let ppm: f64 = arguments.first().ok_or("speaker-drift <ppm> <seconds> [sink] [source]")?.parse()?;
    let seconds: usize = arguments.get(1).map_or(Ok(60), |value| value.parse())?;
    let sink = arguments.get(2).map_or("pulsesink device=lab_speakers", String::as_str);
    let source = arguments.get(3).map_or("pulsesrc device=lab_speakers.monitor", String::as_str);
    media::init()?;
    let (_microphone, frames) = media::microphone(Some(source))?;
    let mut speakers = Speaker::start(Some(sink))?;
    let every = if ppm == 0.0 { usize::MAX } else { (1e6 / ppm.abs()) as usize };
    let click: Vec<f32> = (0..FRAME).map(|index| if index < 96 { if index % 2 == 0 { 0.5 } else { -0.5 } } else { 0.0 }).collect();
    let silence = vec![0.0; FRAME];
    // Frames pushed so far, and the frame each click went out in.
    let (mut pushed, mut clicks) = (0usize, Vec::new());
    let mut heard = Vec::with_capacity(seconds * 100 * FRAME);
    for index in 0..seconds * 100 {
        heard.extend(frames.recv_timeout(Duration::from_secs(2))?);
        let count = match (index > 0 && index % every == 0, ppm > 0.0) {
            (true, true) => 2,
            (true, false) => 0,
            _ => 1,
        };
        for _ in 0..count {
            let frame = if pushed % 50 == 0 { clicks.push((index, pushed)); &click } else { &silence };
            speakers.push(frame)?;
            pushed += 1;
        }
        if index % 1000 == 0 {
            println!("{:>3} s: {:.0} ms queued in the speakers' appsrc", index / 100, speakers.queued().as_secs_f64() * 1000.0);
        }
    }
    // Each click's return: the first sample above half its height after the microphone's frame it went out in.
    let mut delays = Vec::new();
    for (at, _) in &clicks {
        let start = at * FRAME;
        let found = heard[start.min(heard.len())..].iter().take(48_000).position(|sample| sample.abs() > 0.25);
        delays.push(found.map(|offset| offset as f64 / 48.0));
    }
    let shown: Vec<String> = delays.iter().step_by(4).map(|delay| delay.map_or("lost".into(), |delay| format!("{delay:.0}"))).collect();
    println!("delay of every other second's click, ms: {}", shown.join(" "));
    let lost = delays.iter().filter(|delay| delay.is_none()).count();
    println!("{} clicks, {lost} not heard; {ppm} ppm over {seconds} s is {:.0} ms", clicks.len(), ppm.abs() * seconds as f64 / 1000.0);
    Ok(())
}
