//! Echo cancellation over a simulated echo path: the far end's voice played by the speakers, through a room, into
//! the microphone some time later, first alone and then with the person speaking over it (double talk).
//!
//! The room is synthetic: a direct path and an exponentially decaying tail of noise with the given reverberation
//! time (RT60), the usual model of a room's impulse response. The delay is the time between the far end's frame
//! reaching the processor and its sound reaching the microphone: the output's and the input's buffers.

use crate::dsp::{active_power, convolve, db, power, Random};
use crate::{aligned, candidates, fixtures, lag, metrics, run};
use vox_call::audio::{FRAME, SAMPLE_RATE};

/// The far end's level as played, and the person's at the microphone.
pub const FAR_DBFS: f64 = -26.0;
pub const NEAR_DBFS: f64 = -26.0;
/// The microphone's own noise.
const NOISE_DBFS: f64 = -65.0;
/// The far end alone until here, then the person speaks over it.
const DOUBLE_TALK_FROM: f64 = 10.0;

struct EchoPath {
    name: &'static str,
    /// The echo's level at the microphone: -30 dBFS is a laptop's speakers turned up, nearly as loud there as the
    /// person; -40 dBFS a moderate volume; none, headphones.
    echo_dbfs: Option<f64>,
    delay_ms: f64,
    rt60: f64,
    /// Small speakers driven hard: a soft clip before the room, which no linear filter can model.
    distorting: bool,
}

const PATHS: [EchoPath; 6] = [
    EchoPath { name: "Loud echo: office, 40 ms", echo_dbfs: Some(-30.0), delay_ms: 40.0, rt60: 0.25, distorting: false },
    EchoPath { name: "Moderate echo: office, 40 ms", echo_dbfs: Some(-40.0), delay_ms: 40.0, rt60: 0.25, distorting: false },
    EchoPath { name: "Loud echo: office, 150 ms", echo_dbfs: Some(-30.0), delay_ms: 150.0, rt60: 0.25, distorting: false },
    EchoPath { name: "Loud echo: reverberant room (RT60 0.6 s), 40 ms", echo_dbfs: Some(-30.0), delay_ms: 40.0, rt60: 0.6, distorting: false },
    EchoPath { name: "No echo: headphones", echo_dbfs: None, delay_ms: 40.0, rt60: 0.25, distorting: false },
    EchoPath { name: "Loud echo: distorting speakers, 40 ms", echo_dbfs: Some(-30.0), delay_ms: 40.0, rt60: 0.25, distorting: true },
];

/// A room's impulse response: the direct path after 0.5 ms, then a decaying tail from 2 ms.
pub fn room(rt60: f64, seed: u64) -> Vec<f32> {
    let rate = SAMPLE_RATE as f64;
    let length = (rt60 * rate) as usize;
    let mut random = Random::new(seed);
    let mut response = vec![0.0f32; length];
    response[(0.0005 * rate) as usize] = 1.0;
    for (index, value) in response.iter_mut().enumerate().skip((0.002 * rate) as usize) {
        let time = index as f64 / rate;
        // -60 dB at rt60: e^(-6.91 t / rt60) in amplitude.
        *value = random.uniform() * 0.4 * (-6.91 * time / rt60).exp() as f32;
    }
    response
}

fn scaled_to(signal: &mut [f32], level_dbfs: f64) {
    let gain = 10f64.powf((level_dbfs - db(active_power(signal, FRAME))) / 20.0) as f32;
    signal.iter_mut().for_each(|sample| *sample *= gain);
}

pub fn measure() {
    let far = fixtures::load(fixtures::FAR, FAR_DBFS);
    let near_voice = fixtures::load(fixtures::NEAR, NEAR_DBFS);
    let candidates = candidates();
    let rate = SAMPLE_RATE as usize;
    let near_start = (DOUBLE_TALK_FROM * rate as f64) as usize;
    let mut near = vec![0.0f32; far.len()];
    near[near_start..near_start + near_voice.len()].copy_from_slice(&near_voice);
    let mut random = Random::new(17);
    let mut noise: Vec<f32> = (0..far.len()).map(|_| random.uniform()).collect();
    let noise_gain = 10f64.powf((NOISE_DBFS - db(power(&noise))) / 20.0) as f32;
    noise.iter_mut().for_each(|sample| *sample *= noise_gain);
    println!("\nThe far end at {FAR_DBFS} dBFS, the person {NEAR_DBFS} dBFS, the microphone's noise {NOISE_DBFS} dBFS.");
    println!("ERLE: how much the echo dropped, the far end alone (0 to 2 s: converging; 3 to 10 s: converged).");
    println!("Double talk (10 to 20 s): the person's voice against what is sent: STOI, SI-SDR dB, and the gain on their voice in dB.\n");
    for (path_index, path) in PATHS.iter().enumerate() {
        let played: Vec<f32> = if path.distorting { far.iter().map(|sample| (sample * 8.0).tanh() / 8.0).collect() } else { far.clone() };
        let mut echo = convolve(&played, &room(path.rt60, 100 + path_index as u64));
        match path.echo_dbfs {
            Some(level) => scaled_to(&mut echo, level),
            None => echo.iter_mut().for_each(|sample| *sample = 0.0),
        }
        let path_delay = (path.delay_ms / 1000.0 * rate as f64) as usize;
        let microphone: Vec<f32> = (0..far.len()).map(|index| if index >= path_delay { echo[index - path_delay] } else { 0.0 } + near[index] + noise[index]).collect();
        println!("{}\n\n| Chain | ERLE 0-2 s, dB | ERLE 3-10 s, dB | Double talk STOI | SI-SDR, dB | Voice gain, dB |\n|---|---:|---:|---:|---:|---:|", path.name);
        for candidate in &candidates {
            let (out, _) = run((candidate.make)().as_mut(), &microphone, Some(&far));
            let erle = |from: f64, to: f64| {
                let range = (from * rate as f64) as usize..(to * rate as f64) as usize;
                db(power(&microphone[range.clone()]) / power(&out[range]).max(1e-20))
            };
            // The echo canceller adds a block (4 ms) of delay while it has a far end, so the voice is found in what
            // was sent rather than assumed where the chain puts a voice alone.
            let sent = &out[near_start..];
            let sent = aligned(sent, lag(&near_voice, sent));
            let sent = &sent[..];
            let gain = {
                let dot: f64 = near_voice.iter().zip(sent).map(|(voice, sent)| *voice as f64 * *sent as f64).sum();
                let energy: f64 = near_voice.iter().map(|voice| (*voice as f64).powi(2)).sum();
                20.0 * (dot / energy).abs().max(1e-10).log10()
            };
            // Without an echo there is nothing to cancel: the column would show the microphone's hiss removed.
            let (converging, converged) = match path.echo_dbfs {
                Some(_) => (format!("{:.1}", erle(0.0, 2.0)), format!("{:.1}", erle(3.0, DOUBLE_TALK_FROM))),
                None => ("-".into(), "-".into()),
            };
            println!(
                "| {} | {converging} | {converged} | {:.3} | {:.1} | {:.1} |",
                candidate.name,
                metrics::stoi(&near_voice, sent, SAMPLE_RATE),
                metrics::si_sdr(&near_voice, sent),
                gain
            );
        }
        println!();
    }
}
