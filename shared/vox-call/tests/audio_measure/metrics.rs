//! The scores, each against the clean voice, written from their papers (no reference code was copied):
//!
//! - **STOI**, short-time objective intelligibility (Taal, Hendriks, Heusdens and Jensen, "An Algorithm for
//!   Intelligibility Prediction of Time-Frequency Weighted Noisy Speech", IEEE TASLP 19(7), 2011): 0 to 1, higher is
//!   more intelligible. It ignores level, so a gain controller does not move it.
//! - **SI-SDR**, scale-invariant signal-to-distortion ratio (Le Roux, Wisdom, Erdogan and Hershey, "SDR: half-baked or
//!   well done?", ICASSP 2019), in dB: noise and distortion together, against the voice; higher is better.
//! - **LSD**, the log-spectral distance between the two, in dB, over the frames with speech and 100 Hz to 8 kHz,
//!   after matching their levels: how much the voice's spectrum changed; lower is better.
//! - **Pause suppression**, in dB: how much quieter the pauses between words became relative to the speech, against
//!   the input. What a person hears as "the noise went away".
//!
//! PESQ (ITU-T P.862) and POLQA are the usual references, but their code and use are licensed by the ITU and its
//! patent holders, so they are not used.

use crate::dsp::{active_frames, active_power, db, power, resample};
use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;

const STOI_RATE: u32 = 10_000;
const STOI_FRAME: usize = 256;
const STOI_FFT: usize = 512;
const STOI_BANDS: usize = 15;
const STOI_LOWEST: f64 = 150.0;
const STOI_SEGMENT: usize = 30;
const STOI_BETA_DB: f64 = -15.0;
const STOI_RANGE_DB: f64 = 40.0;

fn hann(length: usize) -> Vec<f32> {
    // The periodic-free form used by STOI's frames: the window's end points are not zero.
    (0..length).map(|index| (0.5 - 0.5 * (std::f64::consts::TAU * (index + 1) as f64 / (length + 1) as f64).cos()) as f32).collect()
}

/// STOI of `processed` against `clean`, both at `rate` and aligned.
pub fn stoi(clean: &[f32], processed: &[f32], rate: u32) -> f64 {
    let length = clean.len().min(processed.len());
    let clean = resample(&clean[..length], rate, STOI_RATE);
    let processed = resample(&processed[..length], rate, STOI_RATE);
    let (clean, processed) = without_silence(&clean, &processed);
    let clean_bands = third_octaves(&clean);
    let processed_bands = third_octaves(&processed);
    let frames = clean_bands.len().min(processed_bands.len());
    if frames < STOI_SEGMENT {
        return f64::NAN;
    }
    let clip = 10f64.powf(-STOI_BETA_DB / 20.0);
    let (mut total, mut count) = (0.0, 0usize);
    for end in STOI_SEGMENT..=frames {
        for band in 0..STOI_BANDS {
            let clean_segment: Vec<f64> = (end - STOI_SEGMENT..end).map(|frame| clean_bands[frame][band]).collect();
            let processed_segment: Vec<f64> = (end - STOI_SEGMENT..end).map(|frame| processed_bands[frame][band]).collect();
            let norm = |values: &[f64]| values.iter().map(|value| value * value).sum::<f64>().sqrt();
            let scale = norm(&clean_segment) / (norm(&processed_segment) + 1e-12);
            let clipped: Vec<f64> = processed_segment.iter().zip(&clean_segment).map(|(value, reference)| (value * scale).min(reference * (1.0 + clip))).collect();
            total += correlation(&clean_segment, &clipped);
            count += 1;
        }
    }
    total / count as f64
}

fn correlation(left: &[f64], right: &[f64]) -> f64 {
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    let (left_mean, right_mean) = (mean(left), mean(right));
    let (mut product, mut left_square, mut right_square) = (0.0, 0.0, 0.0);
    for (left, right) in left.iter().zip(right) {
        let (left, right) = (left - left_mean, right - right_mean);
        product += left * right;
        left_square += left * left;
        right_square += right * right;
    }
    product / (left_square.sqrt() * right_square.sqrt() + 1e-12)
}

/// Drops the frames where the clean voice is more than 40 dB below its loudest, from both, and puts the rest back
/// together by overlap-add (STOI's first step).
fn without_silence(clean: &[f32], processed: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let window = hann(STOI_FRAME);
    let hop = STOI_FRAME / 2;
    let starts: Vec<usize> = (0..clean.len().saturating_sub(STOI_FRAME)).step_by(hop).collect();
    let frame = |signal: &[f32], start: usize| -> Vec<f32> { signal[start..start + STOI_FRAME].iter().zip(&window).map(|(sample, weight)| sample * weight).collect() };
    let energies: Vec<f64> = starts.iter().map(|start| 20.0 * (frame(clean, *start).iter().map(|value| (*value as f64).powi(2)).sum::<f64>().sqrt() + 1e-12).log10()).collect();
    let loudest = energies.iter().cloned().fold(f64::MIN, f64::max);
    let kept: Vec<usize> = starts.iter().zip(&energies).filter(|(_, energy)| **energy > loudest - STOI_RANGE_DB).map(|(start, _)| *start).collect();
    let rebuild = |signal: &[f32]| -> Vec<f32> {
        let mut out = vec![0.0; (kept.len() + 1) * hop];
        for (index, start) in kept.iter().enumerate() {
            for (offset, value) in frame(signal, *start).into_iter().enumerate() {
                out[index * hop + offset] += value;
            }
        }
        out
    };
    (rebuild(clean), rebuild(processed))
}

/// Each frame's 15 third-octave band magnitudes, from 150 Hz.
fn third_octaves(signal: &[f32]) -> Vec<[f64; STOI_BANDS]> {
    let window = hann(STOI_FRAME);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(STOI_FFT);
    let bins: Vec<f64> = (0..=STOI_FFT / 2).map(|bin| bin as f64 * STOI_RATE as f64 / STOI_FFT as f64).collect();
    let nearest = |frequency: f64| -> usize { (0..bins.len()).min_by(|left, right| (bins[*left] - frequency).abs().total_cmp(&(bins[*right] - frequency).abs())).unwrap() };
    let bands: Vec<(usize, usize)> = (0..STOI_BANDS)
        .map(|band| {
            let low = STOI_LOWEST * 2f64.powf((2.0 * band as f64 - 1.0) / 6.0);
            let high = STOI_LOWEST * 2f64.powf((2.0 * band as f64 + 1.0) / 6.0);
            (nearest(low), nearest(high))
        })
        .collect();
    let mut out = Vec::new();
    let mut buffer = vec![Complex32::new(0.0, 0.0); STOI_FFT];
    for start in (0..signal.len().saturating_sub(STOI_FRAME)).step_by(STOI_FRAME / 2) {
        buffer.iter_mut().for_each(|value| *value = Complex32::new(0.0, 0.0));
        for (index, value) in signal[start..start + STOI_FRAME].iter().enumerate() {
            buffer[index] = Complex32::new(value * window[index], 0.0);
        }
        fft.process(&mut buffer);
        let mut magnitudes = [0.0; STOI_BANDS];
        for (band, (low, high)) in bands.iter().enumerate() {
            magnitudes[band] = buffer[*low..*high].iter().map(|value| value.norm_sqr() as f64).sum::<f64>().sqrt();
        }
        out.push(magnitudes);
    }
    out
}

/// SI-SDR in dB: the processed signal split into a scaled copy of the clean one and the rest.
pub fn si_sdr(clean: &[f32], processed: &[f32]) -> f64 {
    let length = clean.len().min(processed.len());
    let (clean, processed) = (&clean[..length], &processed[..length]);
    let dot: f64 = clean.iter().zip(processed).map(|(left, right)| *left as f64 * *right as f64).sum();
    let energy: f64 = clean.iter().map(|value| (*value as f64).powi(2)).sum();
    let scale = dot / energy.max(1e-20);
    let (mut target, mut rest) = (0.0, 0.0);
    for (clean, processed) in clean.iter().zip(processed) {
        let part = scale * *clean as f64;
        target += part * part;
        rest += (*processed as f64 - part).powi(2);
    }
    db(target / rest.max(1e-20))
}

/// How loud the voice came through, in dB against the clean voice: the magnitude spectra of the frames with speech,
/// 200 Hz to 4 kHz, the processed one projected on the clean one. Unlike a projection of the waveforms it ignores
/// phase, so a high-pass filter's or a band split's phase shift (which is not heard) does not count as a loss; what
/// is left of an echo or of noise counts a little in its favour.
pub fn voice_level(clean: &[f32], processed: &[f32], rate: u32) -> f64 {
    let length = clean.len().min(processed.len());
    let active = active_frames(&clean[..length], LSD_FRAME);
    let window = hann(LSD_FRAME);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(LSD_FRAME);
    let (lowest, highest) = (200 * LSD_FRAME / rate as usize, 4000 * LSD_FRAME / rate as usize);
    let magnitudes = |samples: &[f32]| -> Vec<f64> {
        let mut buffer: Vec<Complex32> = samples.iter().zip(&window).map(|(sample, weight)| Complex32::new(sample * weight, 0.0)).collect();
        fft.process(&mut buffer);
        buffer[lowest..=highest].iter().map(|value| value.norm() as f64).collect()
    };
    let (mut cross, mut energy) = (0.0, 0.0);
    for (index, on) in active.iter().enumerate() {
        let start = index * LSD_FRAME;
        if !on || start + LSD_FRAME > length {
            continue;
        }
        let (reference, test) = (magnitudes(&clean[start..start + LSD_FRAME]), magnitudes(&processed[start..start + LSD_FRAME]));
        cross += reference.iter().zip(&test).map(|(left, right)| left * right).sum::<f64>();
        energy += reference.iter().map(|value| value * value).sum::<f64>();
    }
    20.0 * (cross / energy.max(1e-20)).max(1e-10).log10()
}

const LSD_FRAME: usize = 1024;

/// The log-spectral distance in dB over the frames with speech, 100 Hz to 8 kHz, after matching levels.
pub fn lsd(clean: &[f32], processed: &[f32], rate: u32) -> f64 {
    let length = clean.len().min(processed.len());
    let (clean, processed) = (&clean[..length], &processed[..length]);
    let gain = (active_power(clean, LSD_FRAME) / active_power(processed, LSD_FRAME).max(1e-20)).sqrt() as f32;
    let processed: Vec<f32> = processed.iter().map(|value| value * gain).collect();
    let active = active_frames(clean, LSD_FRAME);
    let window = hann(LSD_FRAME);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(LSD_FRAME);
    let (lowest, highest) = (100 * LSD_FRAME / rate as usize, 8000 * LSD_FRAME / rate as usize);
    let spectrum = |samples: &[f32]| -> Vec<f64> {
        let mut buffer: Vec<Complex32> = samples.iter().zip(&window).map(|(sample, weight)| Complex32::new(sample * weight, 0.0)).collect();
        fft.process(&mut buffer);
        buffer[lowest..=highest].iter().map(|value| value.norm_sqr() as f64 + 1e-9).collect()
    };
    let (mut total, mut count) = (0.0, 0usize);
    for (index, on) in active.iter().enumerate() {
        let start = index * LSD_FRAME;
        if !on || start + LSD_FRAME > length {
            continue;
        }
        let (reference, test) = (spectrum(&clean[start..start + LSD_FRAME]), spectrum(&processed[start..start + LSD_FRAME]));
        let mean_square = reference.iter().zip(&test).map(|(left, right)| (10.0 * (left / right).log10()).powi(2)).sum::<f64>() / reference.len() as f64;
        total += mean_square.sqrt();
        count += 1;
    }
    total / count.max(1) as f64
}

/// How much the pauses (10 ms frames of the clean voice more than 40 dB below its loudest) dropped relative to the
/// speech, from `noisy` to `processed`, in dB.
pub fn pause_suppression(clean: &[f32], noisy: &[f32], processed: &[f32], frame: usize) -> f64 {
    let active = active_frames(clean, frame);
    let ratio = |signal: &[f32]| -> f64 {
        let (mut speech, mut pause) = (Vec::new(), Vec::new());
        for (chunk, on) in signal.chunks(frame).zip(&active) {
            if *on { speech.extend_from_slice(chunk) } else { pause.extend_from_slice(chunk) }
        }
        db(power(&speech) / power(&pause).max(1e-20))
    };
    ratio(processed) - ratio(noisy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Random;

    /// A voice-like test signal: noise bursts shaped by a slow envelope, with pauses.
    fn babble(seconds: f32) -> Vec<f32> {
        let mut random = Random::new(11);
        (0..(48_000.0 * seconds) as usize)
            .map(|index| {
                let time = index as f32 / 48_000.0;
                let envelope = ((time * 3.0 * std::f32::consts::TAU).sin().max(0.0)).powi(2);
                random.uniform() * 0.2 * envelope
            })
            .collect()
    }

    #[test]
    fn a_signal_against_itself_scores_perfectly() {
        let voice = babble(4.0);
        assert!((stoi(&voice, &voice, 48_000) - 1.0).abs() < 1e-3);
        assert!(si_sdr(&voice, &voice) > 100.0);
        assert!(lsd(&voice, &voice, 48_000) < 1e-3);
        let louder: Vec<f32> = voice.iter().map(|sample| sample * 2.0).collect();
        assert!((stoi(&voice, &louder, 48_000) - 1.0).abs() < 1e-3, "STOI ignores level");
        assert!(si_sdr(&voice, &louder) > 100.0, "so does SI-SDR");
        assert!(voice_level(&voice, &voice, 48_000).abs() < 1e-6);
        assert!((voice_level(&voice, &louder, 48_000) - 6.02).abs() < 0.01, "the level counts");
        let inverted: Vec<f32> = voice.iter().map(|sample| -sample).collect();
        assert!(voice_level(&voice, &inverted, 48_000).abs() < 1e-6, "the phase does not");
    }

    #[test]
    fn noise_lowers_the_scores_in_order() {
        let voice = babble(4.0);
        let mut random = Random::new(5);
        let noise: Vec<f32> = (0..voice.len()).map(|_| random.uniform()).collect();
        let speech = active_power(&voice, 480);
        let mixed = |snr: f64| -> Vec<f32> {
            let scale = (speech / power(&noise) / 10f64.powf(snr / 10.0)).sqrt() as f32;
            voice.iter().zip(&noise).map(|(voice, noise)| voice + noise * scale).collect()
        };
        let (clean_ish, noisy) = (mixed(20.0), mixed(0.0));
        assert!(stoi(&voice, &clean_ish, 48_000) > stoi(&voice, &noisy, 48_000));
        let sdr = si_sdr(&voice, &clean_ish);
        assert!((14.0..21.0).contains(&sdr), "SI-SDR is near the SNR (which counts only the speech) for white noise: {sdr}");
        assert!(lsd(&voice, &clean_ish, 48_000) < lsd(&voice, &noisy, 48_000));
    }
}
