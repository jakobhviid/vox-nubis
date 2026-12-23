//! The audio measurement (ARCHITECTURE.md, "Audio"): each processing chain over recorded speech and noise, scored
//! against the clean voice, and the echo canceller over a simulated echo path. The recordings are fetched, not kept
//! in git (tests/fixtures/sources.tsv has each one's source and license):
//!
//! ```sh
//! shared/vox-call/tests/fixtures/fetch.sh
//! cargo test -p vox-call --release --features apm --test audio_measure -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Without `apm` only the chains without Google's module run. The metrics' own tests run in every `cargo test`.

mod dsp;
mod echo;
mod fixtures;
mod metrics;
mod pipewire;
mod recording;

use dsp::db;
use std::time::{Duration, Instant};
use vox_call::audio::{CaptureProcessor, Passthrough, RnNoise, FRAME, SAMPLE_RATE};

/// A chain to measure: its name in the tables, and how to make a fresh one.
pub struct Candidate {
    pub name: &'static str,
    pub make: fn() -> Box<dyn CaptureProcessor>,
}

#[cfg(feature = "apm")]
fn apm(echo_cancellation: bool, noise: Option<vox_call::audio::ApmNoiseLevel>, gain_control: bool) -> Box<dyn CaptureProcessor> {
    use vox_call::audio::{ApmSettings, WebRtcProcessing};
    Box::new(WebRtcProcessing::with_settings(ApmSettings { echo_cancellation, noise_suppression: noise, gain_control }).unwrap())
}

/// Every chain: none, RNNoise, the module's echo canceller alone and with its noise suppression at each level, the
/// module with its gain controller, and the module's echo canceller followed by RNNoise, with and without the
/// module's own noise suppression.
pub fn candidates() -> Vec<Candidate> {
    #[allow(unused_mut)]
    let mut list = vec![Candidate { name: "none", make: || Box::new(Passthrough) }, Candidate { name: "RNNoise", make: || Box::new(RnNoise::default()) }];
    #[cfg(feature = "apm")]
    {
        use vox_call::audio::ApmNoiseLevel::{High, Low, Moderate, VeryHigh};
        list.extend([
            Candidate { name: "APM AEC, no NS", make: || apm(true, None, false) },
            Candidate { name: "APM NS low", make: || apm(true, Some(Low), false) },
            Candidate { name: "APM NS moderate", make: || apm(true, Some(Moderate), false) },
            Candidate { name: "APM NS high", make: || apm(true, Some(High), false) },
            Candidate { name: "APM NS very high", make: || apm(true, Some(VeryHigh), false) },
            Candidate { name: "APM NS high + AGC", make: || apm(true, Some(High), true) },
            // What `Processing::WebRtc` makes: the default where the module is built in.
            Candidate { name: "APM AEC + RNNoise", make: || vox_call::audio::processor_for(vox_call::audio::Processing::default()) },
            Candidate { name: "APM NS moderate + RNNoise", make: || Box::new(vox_call::audio::Chain(vec![apm(true, Some(Moderate), false), Box::new(RnNoise::default())])) },
        ]);
    }
    list
}

/// The chains the echo measurement compares: none, RNNoise, the module's echo canceller alone and the default (it,
/// then RNNoise), and with AEC3's own configuration (feature `aec3-config`) its variants.
pub fn echo_candidates() -> Vec<Candidate> {
    #[allow(unused_mut)]
    let mut list = vec![Candidate { name: "none", make: || Box::new(Passthrough) }, Candidate { name: "RNNoise", make: || Box::new(RnNoise::default()) }];
    #[cfg(feature = "apm")]
    list.extend([
        Candidate { name: "APM AEC", make: || apm(true, None, false) },
        Candidate { name: "APM AEC + RNNoise", make: || vox_call::audio::processor_for(vox_call::audio::Processing::default()) },
        // PipeWire's echo-cancel (AEC3 too) below the app, and the app's own on top: what skipping ours avoids.
        Candidate {
            name: "AEC twice + RNNoise",
            make: || Box::new(vox_call::audio::Chain(vec![apm(true, None, false), vox_call::audio::processor_for(vox_call::audio::Processing::default())])),
        },
    ]);
    #[cfg(feature = "aec3-config")]
    list.extend(tuning::candidates());
    list
}

#[cfg(feature = "aec3-config")]
mod tuning;

/// Runs a chain over the microphone's frames (and the far end's, if any, each given just before its frame), and
/// returns what it made and the time it took.
pub fn run(processor: &mut dyn CaptureProcessor, microphone: &[f32], far: Option<&[f32]>) -> (Vec<f32>, Duration) {
    let mut out = microphone.to_vec();
    let started = Instant::now();
    for (index, frame) in out.chunks_mut(FRAME).enumerate() {
        if let Some(far) = far {
            processor.process_render(&far[index * FRAME..(index + 1) * FRAME]);
        }
        processor.process_capture(frame);
    }
    (out, started.elapsed())
}

/// The chain's delay in samples, from a clean voice through it.
pub fn chain_delay(candidate: &Candidate, voice: &[f32]) -> usize {
    let (out, _) = run((candidate.make)().as_mut(), voice, None);
    lag(voice, &out)
}

/// How far `processed` lags `reference`, up to 30 ms: GCC-PHAT's peak, then the lag near it where the output best
/// matches the voice (the peak can be a sample off).
pub fn lag(reference: &[f32], processed: &[f32]) -> usize {
    let coarse = dsp::delay(reference, processed, 3 * FRAME);
    (coarse.saturating_sub(8)..=coarse + 8).max_by(|left, right| metrics::si_sdr(reference, &aligned(processed, *left)).total_cmp(&metrics::si_sdr(reference, &aligned(processed, *right)))).unwrap()
}

/// `processed` moved earlier by `delay` samples, the same length.
pub fn aligned(processed: &[f32], delay: usize) -> Vec<f32> {
    let mut out = processed[delay.min(processed.len())..].to_vec();
    out.resize(processed.len(), 0.0);
    out
}

/// The speech's level: the voice at -26 dBFS (ITU-T P.56's usual test level), the noise mixed against it.
const VOICE_DBFS: f64 = -26.0;
/// The SNRs measured; `None` is the clean voice alone.
const SNRS: [Option<f64>; 5] = [Some(0.0), Some(5.0), Some(10.0), Some(20.0), None];
/// Noise alone before the voice starts, so adaptive suppressors have learned it, as in a call.
const LEAD_IN_SECONDS: usize = 2;

#[derive(Default, Clone, Copy)]
struct Scores {
    stoi: f64,
    si_sdr: f64,
    lsd: f64,
    pause: f64,
    count: f64,
}

impl Scores {
    fn add(&mut self, other: Scores) {
        self.stoi += other.stoi;
        self.si_sdr += other.si_sdr;
        self.lsd += other.lsd;
        self.pause += other.pause;
        self.count += 1.0;
    }

    fn mean(&self) -> Scores {
        let count = self.count.max(1.0);
        Scores { stoi: self.stoi / count, si_sdr: self.si_sdr / count, lsd: self.lsd / count, pause: self.pause / count, count: self.count }
    }
}

fn snr_label(snr: Option<f64>) -> String {
    snr.map_or("clean".into(), |snr| format!("{snr} dB"))
}

#[test]
#[ignore = "needs the fetched recordings (tests/fixtures/fetch.sh); run with --release"]
fn noise_suppression() {
    let candidates = candidates();
    let voices: Vec<Vec<f32>> = fixtures::VOICES.iter().map(|clip| fixtures::load(*clip, VOICE_DBFS)).collect();
    let noises: Vec<Vec<f32>> = fixtures::NOISES.iter().map(|clip| fixtures::load(*clip, -30.0)).collect();
    let delays: Vec<usize> = candidates.iter().map(|candidate| chain_delay(candidate, &voices[0])).collect();
    let lead = LEAD_IN_SECONDS * SAMPLE_RATE as usize;
    // Per chain: the mean over voices and noises per SNR, and per noise at 5 dB; and the time spent.
    let mut by_snr = vec![vec![Scores::default(); SNRS.len()]; candidates.len()];
    let mut by_noise = vec![vec![Scores::default(); noises.len()]; candidates.len()];
    let mut time = vec![(Duration::ZERO, 0usize); candidates.len()];
    for voice in &voices {
        for (noise_index, noise) in noises.iter().enumerate() {
            for (snr_index, snr) in SNRS.iter().enumerate() {
                // The noise runs through the lead-in and the voice; the voice starts after the lead-in.
                let mut padded = vec![0.0; lead];
                padded.extend_from_slice(voice);
                let microphone = match snr {
                    Some(snr) => {
                        let scale = (dsp::active_power(voice, FRAME) / dsp::power(&noise[..padded.len()]) / 10f64.powf(snr / 10.0)).sqrt() as f32;
                        padded.iter().zip(noise).map(|(voice, noise)| voice + noise * scale).collect::<Vec<f32>>()
                    }
                    None => padded.clone(),
                };
                let noisy = &microphone[lead..];
                for (index, candidate) in candidates.iter().enumerate() {
                    let (out, spent) = run((candidate.make)().as_mut(), &microphone, None);
                    time[index].0 += spent;
                    time[index].1 += microphone.len() / FRAME;
                    let out = aligned(&out[lead..], delays[index]);
                    let scores = Scores {
                        stoi: metrics::stoi(voice, &out, SAMPLE_RATE),
                        si_sdr: metrics::si_sdr(voice, &out),
                        lsd: metrics::lsd(voice, &out, SAMPLE_RATE),
                        pause: if snr.is_some() { metrics::pause_suppression(voice, noisy, &out, FRAME) } else { 0.0 },
                        count: 1.0,
                    };
                    by_snr[index][snr_index].add(scores);
                    if *snr == Some(5.0) {
                        by_noise[index][noise_index].add(scores);
                    }
                }
            }
        }
    }
    println!("\n{} voices x {} noises; the voice at {VOICE_DBFS} dBFS; means.\n", voices.len(), noises.len());
    let header: Vec<String> = SNRS.iter().map(|snr| snr_label(*snr)).collect();
    let table = |title: &str, pick: &dyn Fn(&Scores) -> f64, precision: usize| {
        println!("{title}\n\n| Chain | {} |\n|---|{}", header.join(" | "), "---:|".repeat(header.len()));
        for (index, candidate) in candidates.iter().enumerate() {
            let cells: Vec<String> = by_snr[index].iter().map(|scores| format!("{:.*}", precision, pick(&scores.mean()))).collect();
            println!("| {} | {} |", candidate.name, cells.join(" | "));
        }
        println!();
    };
    table("STOI (0 to 1, higher is better)", &|scores| scores.stoi, 3);
    table("SI-SDR, dB (higher is better)", &|scores| scores.si_sdr, 1);
    table("Log-spectral distance, dB (lower is better)", &|scores| scores.lsd, 2);
    table("Pause suppression, dB (higher removes more noise)", &|scores| scores.pause, 1);
    let names: Vec<&str> = fixtures::NOISES.iter().map(|clip| clip.name).collect();
    println!("At 5 dB, by noise: STOI / SI-SDR dB / pause suppression dB\n\n| Chain | {} |\n|---|{}", names.join(" | "), "---:|".repeat(names.len()));
    for (index, candidate) in candidates.iter().enumerate() {
        let cells: Vec<String> = by_noise[index].iter().map(|scores| scores.mean()).map(|mean| format!("{:.3} / {:.1} / {:.1}", mean.stoi, mean.si_sdr, mean.pause)).collect();
        println!("| {} | {} |", candidate.name, cells.join(" | "));
    }
    println!("\nCPU per 10 ms frame, capture only (one core of this machine)\n\n| Chain | Delay, ms | Time per frame, µs | Share of real time |\n|---|---:|---:|---:|");
    for (index, candidate) in candidates.iter().enumerate() {
        let per_frame = time[index].0.as_secs_f64() * 1e6 / time[index].1 as f64;
        println!("| {} | {:.0} | {:.0} | {:.2} % |", candidate.name, delays[index] as f64 * 1000.0 / SAMPLE_RATE as f64, per_frame, per_frame / 100.0);
    }
}

/// The gain controller: a quiet microphone, a normal one and a loud one, with a fan 20 dB below the voice; the
/// speech's level out, after the first four seconds.
#[test]
#[ignore = "needs the fetched recordings (tests/fixtures/fetch.sh); run with --release"]
fn gain_control() {
    let candidates = candidates();
    let noise = fixtures::load(fixtures::NOISES[0], -30.0);
    println!("\nSpeech level out, dBFS (the fan 20 dB below the voice)\n\n| Chain | Voice at -40 dBFS | Voice at -26 dBFS | Voice at -16 dBFS |\n|---|---:|---:|---:|");
    let settle = 4 * SAMPLE_RATE as usize;
    for candidate in &candidates {
        let mut cells = Vec::new();
        for level in [-40.0, -26.0, -16.0] {
            let mut sum = 0.0;
            for clip in fixtures::VOICES {
                let voice = fixtures::load(clip, level);
                let microphone = fixtures::mix(&voice, &noise, 20.0);
                let (out, _) = run((candidate.make)().as_mut(), &microphone, None);
                sum += db(dsp::power_where_active(&voice[settle..], &out[settle..], FRAME));
            }
            cells.push(format!("{:.1}", sum / fixtures::VOICES.len() as f64));
        }
        println!("| {} | {} |", candidate.name, cells.join(" | "));
    }
}

#[test]
#[ignore = "needs the fetched recordings (tests/fixtures/fetch.sh); run with --release"]
fn echo_cancellation() {
    echo::measure();
}

/// The inputs for the check through PipeWire (`lab/gnome-vm/exp/echo-check.sh`).
#[test]
#[ignore = "needs the fetched recordings (tests/fixtures/fetch.sh)"]
fn pipewire_inputs() {
    pipewire::write_inputs();
}

/// The score of what the check through PipeWire recorded.
#[test]
#[ignore = "needs a recording from lab/gnome-vm/exp/echo-check.sh; run with --release"]
fn pipewire_recording() {
    pipewire::score();
}

/// What a call's recording from a real room shows (`VOX_NUBIS_AUDIO_DUMP`, docs/echo-test-plan.md).
#[test]
#[ignore = "needs a call's recording in VOX_AUDIO_RECORDING; run with --release"]
fn recording() {
    recording::analyse();
}

#[test]
#[ignore = "needs the fetched recordings (tests/fixtures/fetch.sh)"]
fn survey() {
    let mut names: Vec<String> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cache"))
        .unwrap()
        .filter_map(|entry| entry.ok()?.path().file_stem()?.to_str().map(String::from))
        .collect();
    names.sort();
    for name in names {
        println!("{}", fixtures::describe(&name));
    }
}

