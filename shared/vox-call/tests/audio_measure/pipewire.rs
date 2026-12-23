//! Echo cancellation through PipeWire: the inputs for vox-linux's `echo-check` example and the lab's virtual
//! speakers and microphone (`lab/gnome-vm/exp/echo-check.sh`), and the score of what it recorded. The folder is
//! `VOX_ECHO_CHECK`, `/tmp/vox-echo-check` by default.

use crate::dsp::{db, power};
use crate::{echo, fixtures, lag, metrics};
use std::path::PathBuf;
use vox_call::audio::SAMPLE_RATE;

fn folder() -> PathBuf {
    PathBuf::from(std::env::var("VOX_ECHO_CHECK").unwrap_or_else(|_| "/tmp/vox-echo-check".into()))
}

/// A mono 16-bit WAV file.
fn write_wav(name: &str, samples: &[f32]) {
    let data: Vec<u8> = samples.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut file = Vec::with_capacity(44 + data.len());
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    file.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&(data.len() as u32).to_le_bytes());
    file.extend_from_slice(&data);
    std::fs::write(folder().join(name), file).unwrap();
}

fn read_f32(name: &str) -> Vec<f32> {
    let path = folder().join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display())).as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)).collect()
}

/// The far end (`far.f32`), the person (`near.wav`) and the room (`room.wav`, the simulation's office).
pub fn write_inputs() {
    std::fs::create_dir_all(folder()).unwrap();
    let far = fixtures::load(fixtures::FAR, echo::FAR_DBFS);
    std::fs::write(folder().join("far.f32"), far.iter().flat_map(|sample| sample.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
    write_wav("near.wav", &fixtures::load(fixtures::NEAR, echo::NEAR_DBFS));
    // The room's response with an energy of one, so the echo's level is set by the filter chain's gain alone.
    let room = echo::room(0.25, 100);
    let energy = room.iter().map(|value| value * value).sum::<f32>().sqrt();
    write_wav("room.wav", &room.iter().map(|value| value / energy).collect::<Vec<f32>>());
    println!("wrote far.f32, near.wav and room.wav to {}", folder().display());
}

/// Where `part` starts in `whole`, searching up to `most` samples in.
fn position(part: &[f32], whole: &[f32], most: usize) -> usize {
    let mut padded = part.to_vec();
    padded.resize(whole.len(), 0.0);
    speech_band_delay(&padded, whole, most)
}

/// Scores `heard.f32` and `sent.f32`: the echo path's delay, ERLE with the far end alone, and the person's voice
/// when they speak over it.
pub fn score() {
    let (heard, sent) = (read_f32("heard.f32"), read_f32("sent.f32"));
    let far = fixtures::load(fixtures::FAR, echo::FAR_DBFS);
    let near = fixtures::load(fixtures::NEAR, echo::NEAR_DBFS);
    let rate = SAMPLE_RATE as usize;
    let echo_delay = position(&far, &heard, rate / 2);
    let near_at = position(&near, &heard, heard.len() - near.len());
    // The far end alone, after three seconds to converge, until half a second before the person speaks.
    let alone = 3 * rate..near_at.saturating_sub(rate / 2);
    let erle = db(power(&heard[alone.clone()]) / power(&sent[alone.clone()]).max(1e-20));
    let echo_level = db(power(&heard[alone.clone()]));
    let heard_voice = &heard[near_at..near_at + near.len()];
    let sent_from = near_at + lag(&near, &sent[near_at..]);
    let sent_voice = &sent[sent_from..(sent_from + near.len()).min(sent.len())];
    let gain = |signal: &[f32]| {
        let dot: f64 = near.iter().zip(signal).map(|(voice, sample)| *voice as f64 * *sample as f64).sum();
        20.0 * (dot / near.iter().map(|voice| (*voice as f64).powi(2)).sum::<f64>()).abs().max(1e-10).log10()
    };
    println!("\nThrough PipeWire: the echo {:.0} ms after the far end reached the speakers, at {echo_level:.1} dBFS at the microphone.", echo_delay as f64 * 1000.0 / rate as f64);
    // The echo's delay through the recording, two seconds at a time: a delay that moves is what a canceller cannot follow.
    let delays: Vec<String> = (0..heard.len() / (2 * rate))
        .filter_map(|window| {
            let range = window * 2 * rate..(window + 1) * 2 * rate;
            let far_part = far.get(range.clone())?;
            (power(far_part) > 1e-6).then(|| format!("{:.1}", speech_band_delay(far_part, &heard[range], rate / 2) as f64 * 1000.0 / rate as f64))
        })
        .collect();
    println!("The echo's delay, ms, every two seconds: {}", delays.join(", "));
    let per_second: Vec<String> = (0..near_at / rate).map(|second| format!("{:.1}", db(power(&heard[second * rate..(second + 1) * rate]) / power(&sent[second * rate..(second + 1) * rate]).max(1e-20)))).collect();
    println!("ERLE, dB, each second of the far end alone: {}", per_second.join(", "));
    println!("The far end alone from 3 to {:.1} s, the person from {:.1} s.\n", alone.end as f64 / rate as f64, near_at as f64 / rate as f64);
    println!("| | ERLE, dB | Speaking over it, STOI | Their voice, dB |\n|---|---:|---:|---:|");
    println!("| Heard | 0.0 | {:.3} | {:.1} |", metrics::stoi(&near, heard_voice, SAMPLE_RATE), gain(heard_voice));
    println!("| Sent | {erle:.1} | {:.3} | {:.1} |", metrics::stoi(&near, sent_voice, SAMPLE_RATE), gain(sent_voice));
}

/// GCC-PHAT over 200 Hz to 4 kHz only, where both the far end and its echo have sound: outside it, whitening
/// weighs bins that hold nothing.
fn speech_band_delay(reference: &[f32], processed: &[f32], most: usize) -> usize {
    use rustfft::num_complex::Complex32;
    let length = reference.len().min(processed.len());
    let size = (2 * length).next_power_of_two();
    let mut planner = rustfft::FftPlanner::<f32>::new();
    let (forward, inverse) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let spectrum = |samples: &[f32]| {
        let mut buffer: Vec<Complex32> = samples[..length].iter().map(|sample| Complex32::new(*sample, 0.0)).collect();
        buffer.resize(size, Complex32::new(0.0, 0.0));
        forward.process(&mut buffer);
        buffer
    };
    let (low, high) = (200 * size / SAMPLE_RATE as usize, 4000 * size / SAMPLE_RATE as usize);
    let mut cross: Vec<Complex32> = spectrum(reference)
        .iter()
        .zip(spectrum(processed))
        .enumerate()
        .map(|(bin, (reference, processed))| {
            let folded = bin.min(size - bin);
            if folded < low || folded > high {
                return Complex32::new(0.0, 0.0);
            }
            let product = reference.conj() * processed;
            product / (product.norm() + 1e-12)
        })
        .collect();
    inverse.process(&mut cross);
    (0..=most.min(size - 1)).max_by(|left, right| cross[*left].re.total_cmp(&cross[*right].re)).unwrap_or(0)
}
