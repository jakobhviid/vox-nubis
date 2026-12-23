//! Echo cancellation over a simulated echo path: the far end's voice played by the speakers, through a room, into
//! the microphone some time later, first alone and then with the person speaking over it (double talk).
//!
//! The room is synthetic: a direct path and an exponentially decaying tail of noise with the given reverberation
//! time (RT60), the usual model of a room's impulse response. The delay is the time between the far end's frame
//! reaching the processor and its sound reaching the microphone: the output's and the input's buffers. A path can
//! also change its delay at once (the sound server moving a stream), or drift (speakers and a microphone on two sound
//! cards, whose clocks differ by some parts per million, so the delay keeps growing).

use crate::dsp::{active_frames, active_power, convolve, db, power, Random};
use crate::{aligned, echo_candidates, fixtures, lag, metrics, run};
use vox_call::audio::{FRAME, SAMPLE_RATE};

/// The far end's level as played, and the person's at the microphone.
pub const FAR_DBFS: f64 = -26.0;
pub const NEAR_DBFS: f64 = -26.0;
/// The microphone's own noise.
const NOISE_DBFS: f64 = -65.0;
/// The rooms each path is measured in (the seeds of their tails): one room's tail can suit AEC3 better than another's,
/// by a few dB.
const ROOMS: [u64; 4] = [100, 101, 102, 103];
/// The far end alone until here, then the person speaks over it.
const DOUBLE_TALK_FROM: f64 = 10.0;

pub struct EchoPath {
    pub name: &'static str,
    /// The echo's level at the microphone: -30 dBFS is a laptop's speakers turned up, nearly as loud there as the
    /// person; -40 dBFS a moderate volume; none, headphones.
    pub echo_dbfs: Option<f64>,
    pub delay_ms: f64,
    pub rt60: f64,
    /// Small speakers driven hard: a soft clip before the room, which no linear filter can model.
    pub distorting: bool,
    /// The delay changes at once to the second value at the first, in seconds.
    pub delay_step: Option<(f64, f64)>,
    /// The speakers' clock runs this many parts per million faster than the microphone's.
    pub drift_ppm: f64,
}

const OFFICE: EchoPath = EchoPath { name: "", echo_dbfs: Some(-30.0), delay_ms: 40.0, rt60: 0.25, distorting: false, delay_step: None, drift_ppm: 0.0 };

pub const PATHS: [EchoPath; 13] = [
    EchoPath { name: "Loud echo: office, 40 ms", ..OFFICE },
    EchoPath { name: "Moderate echo: office, 40 ms", echo_dbfs: Some(-40.0), ..OFFICE },
    EchoPath { name: "Loud echo: office, 150 ms", delay_ms: 150.0, ..OFFICE },
    EchoPath { name: "Loud echo: office, 300 ms", delay_ms: 300.0, ..OFFICE },
    EchoPath { name: "Loud echo: office, 500 ms", delay_ms: 500.0, ..OFFICE },
    EchoPath { name: "Loud echo: reverberant room (RT60 0.6 s), 40 ms", rt60: 0.6, ..OFFICE },
    EchoPath { name: "No echo: headphones", echo_dbfs: None, ..OFFICE },
    EchoPath { name: "Loud echo: distorting speakers, 40 ms", distorting: true, ..OFFICE },
    EchoPath { name: "Loud echo: the delay steps from 40 to 50 ms at 6 s", delay_step: Some((6.0, 50.0)), ..OFFICE },
    EchoPath { name: "Loud echo: the delay steps from 40 to 80 ms at 6 s", delay_step: Some((6.0, 80.0)), ..OFFICE },
    EchoPath { name: "Loud echo: two sound cards, 100 ppm apart", drift_ppm: 100.0, ..OFFICE },
    EchoPath { name: "Loud echo: two sound cards, 300 ppm apart", drift_ppm: 300.0, ..OFFICE },
    EchoPath { name: "Loud echo: two sound cards, 1000 ppm apart", drift_ppm: 1000.0, ..OFFICE },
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

/// The echo as the microphone hears it: the room's echo of what was played, `path`'s delay later, read at the
/// microphone's clock (linear interpolation between samples, for a drift).
pub fn at_microphone(echo: &[f32], path: &EchoPath, length: usize) -> Vec<f32> {
    let rate = SAMPLE_RATE as f64;
    (0..length)
        .map(|index| {
            let time = index as f64 / rate;
            let delay_ms = match path.delay_step {
                Some((at, after)) if time >= at => after,
                _ => path.delay_ms,
            };
            let position = index as f64 * (1.0 + path.drift_ppm * 1e-6) - delay_ms / 1000.0 * rate;
            if position < 0.0 {
                return 0.0;
            }
            let (whole, part) = (position.floor() as usize, (position - position.floor()) as f32);
            match (echo.get(whole), echo.get(whole + 1)) {
                (Some(first), Some(second)) => first + (second - first) * part,
                _ => 0.0,
            }
        })
        .collect()
}

/// How much of the echo is left in what was sent while the person speaks over it, in dB below the echo at the
/// microphone: the output's power spectrum fitted as a sum of the voice's and the echo's (least squares over the
/// frames where either is loud, 200 Hz to 4 kHz), whose echo weight is what got through.
fn echo_left(voice: &[f32], echo: &[f32], sent: &[f32]) -> f64 {
    use rustfft::num_complex::Complex32;
    const SIZE: usize = 1024;
    let fft = rustfft::FftPlanner::<f32>::new().plan_fft_forward(SIZE);
    let (lowest, highest) = (200 * SIZE / SAMPLE_RATE as usize, 4000 * SIZE / SAMPLE_RATE as usize);
    let window: Vec<f32> = (0..SIZE).map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / SIZE as f32).cos()).collect();
    let spectrum = |samples: &[f32]| -> Vec<f64> {
        let mut buffer: Vec<Complex32> = samples.iter().zip(&window).map(|(sample, weight)| Complex32::new(sample * weight, 0.0)).collect();
        fft.process(&mut buffer);
        buffer[lowest..=highest].iter().map(|value| value.norm_sqr() as f64).collect()
    };
    let length = voice.len().min(echo.len()).min(sent.len());
    let (voice_active, echo_active) = (active_frames(&voice[..length], SIZE), active_frames(&echo[..length], SIZE));
    // The normal equations of out = a voice + b echo.
    let (mut vv, mut ve, mut ee, mut vo, mut eo) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for index in 0..length / SIZE {
        if !(voice_active[index] || echo_active[index]) {
            continue;
        }
        let range = index * SIZE..(index + 1) * SIZE;
        let (voice, echo, out) = (spectrum(&voice[range.clone()]), spectrum(&echo[range.clone()]), spectrum(&sent[range]));
        for bin in 0..voice.len() {
            vv += voice[bin] * voice[bin];
            ve += voice[bin] * echo[bin];
            ee += echo[bin] * echo[bin];
            vo += voice[bin] * out[bin];
            eo += echo[bin] * out[bin];
        }
    }
    let determinant = vv * ee - ve * ve;
    let echo_weight = (vv * eo - ve * vo) / determinant.max(1e-30);
    -db(echo_weight.max(1e-6))
}

/// One path's scores for one chain.
pub struct Scores {
    pub converging: f64,
    pub converged: f64,
    /// The worst second's ERLE, 3 to 10 s: a delay step or a drift shows here.
    pub worst_second: f64,
    pub stoi: f64,
    pub voice_level: f64,
    pub echo_left: f64,
    /// Capture and far end together, per 10 ms frame, in µs.
    pub microseconds: f64,
}

/// The far end, the people speaking over it, and the microphone's noise, shared by every path.
pub struct Scene {
    far: Vec<f32>,
    near_voices: Vec<Vec<f32>>,
    noise: Vec<f32>,
}

impl Scene {
    pub fn new() -> Self {
        let far = fixtures::load(fixtures::FAR, FAR_DBFS);
        let near_voices = fixtures::NEAR.iter().map(|clip| fixtures::load(*clip, NEAR_DBFS)).collect();
        let mut random = Random::new(17);
        let mut noise: Vec<f32> = (0..far.len()).map(|_| random.uniform()).collect();
        let noise_gain = 10f64.powf((NOISE_DBFS - db(power(&noise))) / 20.0) as f32;
        noise.iter_mut().for_each(|sample| *sample *= noise_gain);
        Self { far, near_voices, noise }
    }

    /// The echo at the microphone of the far end as played.
    fn echo(&self, path: &EchoPath, seed: u64) -> Vec<f32> {
        let played: Vec<f32> = if path.distorting { self.far.iter().map(|sample| (sample * 8.0).tanh() / 8.0).collect() } else { self.far.clone() };
        let mut echo = convolve(&played, &room(path.rt60, seed));
        match path.echo_dbfs {
            Some(level) => scaled_to(&mut echo, level),
            None => echo.iter_mut().for_each(|sample| *sample = 0.0),
        }
        at_microphone(&echo, path, self.far.len())
    }

    /// Runs a chain over a path, in each of the rooms and with each near voice, and averages the scores.
    pub fn score(&self, path: &EchoPath, make: &dyn Fn() -> Box<dyn vox_call::audio::CaptureProcessor>) -> Scores {
        let rate = SAMPLE_RATE as usize;
        let near_start = (DOUBLE_TALK_FROM * rate as f64) as usize;
        let mut totals = Scores { converging: 0.0, converged: 0.0, worst_second: 0.0, stoi: 0.0, voice_level: 0.0, echo_left: 0.0, microseconds: 0.0 };
        let count = (self.near_voices.len() * ROOMS.len()) as f64;
        for (room_seed, near_voice) in ROOMS.iter().flat_map(|seed| self.near_voices.iter().map(move |voice| (*seed, voice))) {
            let echo = self.echo(path, room_seed);
            let mut near = vec![0.0f32; self.far.len()];
            near[near_start..near_start + near_voice.len()].copy_from_slice(near_voice);
            let microphone: Vec<f32> = (0..self.far.len()).map(|index| echo[index] + near[index] + self.noise[index]).collect();
            let (out, spent) = run(make().as_mut(), &microphone, Some(&self.far));
            totals.microseconds += spent.as_secs_f64() * 1e6 / (microphone.len() / FRAME) as f64 / count;
            let erle = |from: f64, to: f64| {
                let range = (from * rate as f64) as usize..(to * rate as f64) as usize;
                db(power(&microphone[range.clone()]) / power(&out[range]).max(1e-20))
            };
            // The echo canceller adds a block (4 ms) of delay while it has a far end, so the voice is found in what
            // was sent rather than assumed where the chain puts a voice alone.
            let sent = &out[near_start..];
            let shift = lag(near_voice, sent);
            let sent = aligned(sent, shift);
            if path.echo_dbfs.is_some() {
                totals.converging += erle(0.0, 2.0) / count;
                totals.converged += erle(3.0, DOUBLE_TALK_FROM) / count;
                totals.worst_second += (3..DOUBLE_TALK_FROM as usize).map(|second| erle(second as f64, second as f64 + 1.0)).fold(f64::MAX, f64::min) / count;
                // The echo as it was at the microphone, moved as the voice was, against what was sent.
                totals.echo_left += echo_left(near_voice, &echo[near_start..], &sent) / count;
            }
            totals.stoi += metrics::stoi(near_voice, &sent, SAMPLE_RATE) / count;
            totals.voice_level += metrics::voice_level(near_voice, &sent, SAMPLE_RATE) / count;
        }
        totals
    }
}

pub fn measure() {
    let scene = Scene::new();
    let candidates = echo_candidates();
    println!("\nThe far end at {FAR_DBFS} dBFS, the person {NEAR_DBFS} dBFS (two voices, in four rooms, averaged), the microphone's noise {NOISE_DBFS} dBFS.");
    println!("ERLE: how much the echo dropped, the far end alone (0 to 2 s: converging; 3 to 10 s: converged; and the worst second of those).");
    println!("Double talk (10 to 20 s): the person's voice in what is sent (STOI, and its level by spectrum), and how far the echo was taken down meanwhile (60: all of it).\n");
    let mut time = vec![0.0; candidates.len()];
    for path in &PATHS {
        println!("{}\n\n| Chain | ERLE 0-2 s, dB | ERLE 3-10 s, dB | Worst second, dB | Double talk STOI | Voice level, dB | Echo down in double talk, dB |\n|---|---:|---:|---:|---:|---:|---:|", path.name);
        for (index, candidate) in candidates.iter().enumerate() {
            let scores = scene.score(path, &candidate.make);
            time[index] += scores.microseconds / PATHS.len() as f64;
            // Without an echo there is nothing to cancel: the columns would show the microphone's hiss removed.
            let cell = |value: f64| if path.echo_dbfs.is_some() { format!("{value:.1}") } else { "-".into() };
            println!(
                "| {} | {} | {} | {} | {:.3} | {:.1} | {} |",
                candidate.name,
                cell(scores.converging),
                cell(scores.converged),
                cell(scores.worst_second),
                scores.stoi,
                scores.voice_level,
                cell(scores.echo_left)
            );
        }
        println!();
    }
    println!("CPU per 10 ms frame, the far end and the microphone (one core of this machine)\n\n| Chain | µs |\n|---|---:|");
    for (candidate, microseconds) in candidates.iter().zip(time) {
        println!("| {} | {microseconds:.0} |", candidate.name);
    }
}
