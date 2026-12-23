//! A call's recording from a real room (`VOX_NUBIS_AUDIO_DUMP`, docs/echo-test-plan.md): the far end as handed to the
//! canceller, the microphone as it came and what was sent, three WAV files on one timeline in the folder
//! `VOX_AUDIO_RECORDING`. With no clean voice to score against, what it reads is what the far end explains:
//!
//! - **the echo's delay,** from the far end to the microphone, every four seconds where the far end plays: a delay
//!   that steps or drifts is what a canceller has to follow;
//! - **the echo at the microphone and in what was sent,** every two seconds: the part of each that is coherent with
//!   the far end (moved by that delay), in dBFS, and the difference, which is what the canceller took off. Coherence
//!   counts only what is linear in the far end, so an echo that the suppressor broke up counts less than it is;
//!   listening to `sent.wav` stays the judge.

use crate::dsp::{db, power};
use std::path::PathBuf;
use vox_call::audio::SAMPLE_RATE;

fn folder() -> PathBuf {
    PathBuf::from(std::env::var("VOX_AUDIO_RECORDING").expect("VOX_AUDIO_RECORDING: the folder with far.wav, microphone.wav and sent.wav"))
}

/// A mono 16-bit WAV file as `CapturePipeline::record_to` writes it.
pub fn read_wav(folder: &std::path::Path, name: &str) -> Vec<f32> {
    let path = folder.join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert!(bytes.len() >= 44 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE", "{} is not a WAV file", path.display());
    bytes[44..].as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair) as f32 / 32768.0).collect()
}

const FFT: usize = 1024;

/// The magnitude-squared coherence of `far` and `other` per bin, 200 Hz to 4 kHz, from overlapping frames: how much
/// of `other` is a linear function of `far` there, 0 to 1. Returns each bin's coherence and `other`'s power.
fn coherence(far: &[f32], other: &[f32]) -> Vec<(f64, f64)> {
    use rustfft::num_complex::Complex32;
    let fft = rustfft::FftPlanner::<f32>::new().plan_fft_forward(FFT);
    let window: Vec<f32> = (0..FFT).map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / FFT as f32).cos()).collect();
    let (low, high) = (200 * FFT / SAMPLE_RATE as usize, 4000 * FFT / SAMPLE_RATE as usize);
    let bins = high - low + 1;
    let (mut cross, mut far_power, mut other_power) = (vec![Complex32::new(0.0, 0.0); bins], vec![0.0f64; bins], vec![0.0f64; bins]);
    let spectrum = |samples: &[f32]| {
        let mut buffer: Vec<Complex32> = samples.iter().zip(&window).map(|(sample, weight)| Complex32::new(sample * weight, 0.0)).collect();
        fft.process(&mut buffer);
        buffer
    };
    let length = far.len().min(other.len());
    for start in (0..length.saturating_sub(FFT)).step_by(FFT / 2) {
        let (far_spectrum, other_spectrum) = (spectrum(&far[start..start + FFT]), spectrum(&other[start..start + FFT]));
        for bin in 0..bins {
            let (left, right) = (far_spectrum[low + bin], other_spectrum[low + bin]);
            cross[bin] += left.conj() * right;
            far_power[bin] += left.norm_sqr() as f64;
            other_power[bin] += right.norm_sqr() as f64;
        }
    }
    (0..bins).map(|bin| ((cross[bin].norm_sqr() as f64 / (far_power[bin] * other_power[bin]).max(1e-30)).min(1.0), other_power[bin])).collect()
}

/// The level of the part of `other` coherent with `far`, in dBFS (speech band), and of all of `other`.
fn coherent_level(far: &[f32], other: &[f32]) -> f64 {
    let bins = coherence(far, other);
    let (coherent, total): (f64, f64) = bins.iter().fold((0.0, 0.0), |(coherent, total), (share, power)| (coherent + share * power, total + power));
    db(power(other) * coherent / total.max(1e-30))
}

/// `signal` moved later by `delay` samples, the same length.
fn delayed(signal: &[f32], delay: usize) -> Vec<f32> {
    let mut out = vec![0.0; delay.min(signal.len())];
    out.extend_from_slice(&signal[..signal.len() - out.len()]);
    out
}

pub fn analyse() {
    let (far, microphone, sent) = (read_wav(&folder(), "far.wav"), read_wav(&folder(), "microphone.wav"), read_wav(&folder(), "sent.wav"));
    let rate = SAMPLE_RATE as usize;
    let length = far.len().min(microphone.len()).min(sent.len());
    println!("\n{:.1} s recorded in {}.", length as f64 / rate as f64, folder().display());
    // The delay, every four seconds where the far end plays (above -50 dBFS), up to a second.
    let mut delays = Vec::new();
    for window in 0..length / (4 * rate) {
        let range = window * 4 * rate..(window + 1) * 4 * rate;
        if db(power(&far[range.clone()])) < -50.0 {
            delays.push((window * 4, None));
            continue;
        }
        delays.push((window * 4, Some(crate::pipewire::speech_band_delay(&far[range.clone()], &microphone[range], rate))));
    }
    let shown: Vec<String> = delays.iter().map(|(at, delay)| format!("{at} s: {}", delay.map_or("-".to_string(), |delay| format!("{:.0} ms", delay as f64 * 1000.0 / rate as f64)))).collect();
    println!("The echo's delay, far end to microphone, every 4 s where the far end plays:\n{}\n", shown.join(", "));
    // The most common delay, to move the far end by.
    let mut found: Vec<usize> = delays.iter().filter_map(|(_, delay)| *delay).collect();
    found.sort_unstable();
    let delay = found.get(found.len() / 2).copied().unwrap_or(0);
    let far_then = delayed(&far, delay);
    println!("Every 2 s, moved by the median delay ({:.0} ms): the far end's level; the microphone's, and of it the echo; what was sent, and of it the echo; and what the canceller took off the echo.\n", delay as f64 * 1000.0 / rate as f64);
    println!("| From | Far end, dBFS | Microphone, dBFS | Its echo, dBFS | Sent, dBFS | Its echo, dBFS | Echo taken off, dB |\n|---:|---:|---:|---:|---:|---:|---:|");
    for window in 0..(length - rate / 40) / (2 * rate) {
        let range = window * 2 * rate..(window + 1) * 2 * rate;
        let far_level = db(power(&far[range.clone()]));
        if far_level < -60.0 {
            println!("| {} s | {far_level:.1} | {:.1} | - | {:.1} | - | - |", window * 2, db(power(&microphone[range.clone()])), db(power(&sent[range])));
            continue;
        }
        let echo_in = coherent_level(&far_then[range.clone()], &microphone[range.clone()]);
        // What was sent is later still by the chain's own delay (AEC3's block, RNNoise's frame): the most echo found
        // within 25 ms of the microphone's timing.
        let echo_out = (0..=5).map(|step| coherent_level(&far_then[range.clone()], &sent[range.start + step * rate / 200..range.end + step * rate / 200])).fold(f64::MIN, f64::max);
        println!(
            "| {} s | {far_level:.1} | {:.1} | {echo_in:.1} | {:.1} | {echo_out:.1} | {:.1} |",
            window * 2,
            db(power(&microphone[range.clone()])),
            db(power(&sent[range])),
            echo_in - echo_out
        );
    }
}
