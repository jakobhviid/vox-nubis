//! The recordings (tests/fixtures/sources.tsv, fetched by tests/fixtures/fetch.sh into tests/fixtures/cache/):
//! decoded, made mono, resampled to 48 kHz, cut to a clip and set to a level.

use crate::dsp::{active_power, db, power, resample};
use std::path::PathBuf;
use vox_call::audio::{FRAME, SAMPLE_RATE};

/// A clip of a recording: where it starts and how long it is, in seconds.
#[derive(Clone, Copy)]
pub struct Clip {
    pub name: &'static str,
    pub start: f32,
    pub seconds: f32,
}

/// The three voices (median pitch 210, 181 and 119 Hz), after each LibriVox reading's spoken introduction.
pub const VOICES: [Clip; 3] = [
    Clip { name: "speech-a", start: 30.0, seconds: 12.0 },
    Clip { name: "speech-b", start: 30.0, seconds: 12.0 },
    Clip { name: "speech-c", start: 30.0, seconds: 12.0 },
];

/// The echo's two sides: the far end, played by the speakers, and the person speaking over it (two other voices, a
/// lower one and a higher one, each measured).
pub const FAR: Clip = Clip { name: "speech-a", start: 25.0, seconds: 20.0 };
pub const NEAR: [Clip; 2] = [Clip { name: "speech-c", start: 30.0, seconds: 10.0 }, Clip { name: "speech-b", start: 30.0, seconds: 10.0 }];

/// The noises, each long enough for the longest voice clip.
pub const NOISES: [Clip; 4] = [
    Clip { name: "fan", start: 5.0, seconds: 20.0 },
    Clip { name: "keyboard", start: 2.0, seconds: 20.0 },
    Clip { name: "cafe", start: 5.0, seconds: 20.0 },
    Clip { name: "street", start: 2.0, seconds: 20.0 },
];

fn cache() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cache")
}

/// The recording, decoded to mono at its own rate. A file cut short (the first bytes of a long one) ends at its last
/// whole packet.
fn decode(name: &str) -> (Vec<f32>, u32) {
    let path = cache().join(format!("{name}.ogg"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}; run shared/vox-call/tests/fixtures/fetch.sh", path.display()));
    let mut reader = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(vorbis_pages(&bytes))).expect("an Ogg Vorbis file");
    let channels = reader.ident_hdr.audio_channels as usize;
    let rate = reader.ident_hdr.audio_sample_rate;
    let mut mono = Vec::new();
    while let Ok(Some(packet)) = reader.read_dec_packet_itl() {
        for frame in packet.chunks(channels) {
            mono.push(frame.iter().map(|sample| *sample as f32 / 32768.0).sum::<f32>() / channels as f32);
        }
    }
    (mono, rate)
}

/// The pages of the file's Vorbis stream alone: Wikimedia's files carry a Skeleton stream beside it, which the decoder
/// does not skip. A page cut short at the end is left out.
fn vorbis_pages(bytes: &[u8]) -> Vec<u8> {
    let mut pages = Vec::new();
    let mut vorbis = None;
    let mut at = 0;
    while at + 27 <= bytes.len() && &bytes[at..at + 4] == b"OggS" {
        let serial = u32::from_le_bytes(bytes[at + 14..at + 18].try_into().unwrap());
        let segments = bytes[at + 26] as usize;
        if at + 27 + segments > bytes.len() {
            break;
        }
        let body = bytes[at + 27..at + 27 + segments].iter().map(|length| *length as usize).sum::<usize>();
        let end = at + 27 + segments + body;
        if end > bytes.len() {
            break;
        }
        if vorbis.is_none() && bytes[at + 27 + segments..end].starts_with(b"\x01vorbis") {
            vorbis = Some(serial);
        }
        if vorbis == Some(serial) {
            pages.extend_from_slice(&bytes[at..end]);
        }
        at = end;
    }
    pages
}

/// The clip at 48 kHz, its active speech (or its noise) set to `level_dbfs`.
pub fn load(clip: Clip, level_dbfs: f64) -> Vec<f32> {
    let (samples, rate) = decode(clip.name);
    let start = (clip.start * rate as f32) as usize;
    let end = start + (clip.seconds * rate as f32) as usize;
    assert!(end <= samples.len(), "{} is {:.1} s long, shorter than its clip", clip.name, samples.len() as f32 / rate as f32);
    // A little more on each side, so the resampler's edges fall outside the clip.
    let margin = rate as usize / 10;
    let resampled = resample(&samples[start.saturating_sub(margin)..(end + margin).min(samples.len())], rate, SAMPLE_RATE);
    let skip = (margin as f64 * SAMPLE_RATE as f64 / rate as f64) as usize;
    let mut clip_samples = resampled[skip..skip + (clip.seconds * SAMPLE_RATE as f32) as usize].to_vec();
    // Whole 10 ms frames.
    clip_samples.truncate(clip_samples.len() / FRAME * FRAME);
    set_level(&mut clip_samples, level_dbfs);
    clip_samples
}

/// Scales so that the frames with sound (within 40 dB of the loudest) are at `level_dbfs`.
pub fn set_level(samples: &mut [f32], level_dbfs: f64) {
    let gain = 10f64.powf((level_dbfs - db(active_power(samples, FRAME))) / 20.0) as f32;
    samples.iter_mut().for_each(|sample| *sample *= gain);
}

/// The voice with the noise added at `snr_db`, the speech's active level against the noise's average power.
pub fn mix(voice: &[f32], noise: &[f32], snr_db: f64) -> Vec<f32> {
    let scale = (active_power(voice, FRAME) / power(&noise[..voice.len()]) / 10f64.powf(snr_db / 10.0)).sqrt() as f32;
    voice.iter().zip(noise).map(|(voice, noise)| voice + noise * scale).collect()
}

/// What a recording is like: its length, the level of its speech and of its quietest stretches, and (for a voice)
/// its median pitch.
pub fn describe(name: &str) -> String {
    let (samples, rate) = decode(name);
    let frame = rate as usize / 100;
    let mut levels: Vec<f64> = samples.chunks(frame).map(|chunk| db(power(chunk))).collect();
    levels.sort_by(f64::total_cmp);
    let percentile = |fraction: f64| levels[((levels.len() - 1) as f64 * fraction) as usize];
    format!(
        "{name}: {:.1} s at {rate} Hz, loud (95th percentile) {:.1} dBFS, quiet (5th percentile) {:.1} dBFS, median pitch {:.0} Hz",
        samples.len() as f64 / rate as f64,
        percentile(0.95),
        percentile(0.05),
        median_pitch(&samples, rate)
    )
}

/// The median fundamental frequency over voiced 40 ms frames (autocorrelation, 70 to 400 Hz).
fn median_pitch(samples: &[f32], rate: u32) -> f64 {
    let frame = rate as usize * 4 / 100;
    let (shortest, longest) = (rate as usize / 400, rate as usize / 70);
    let mut pitches = Vec::new();
    for chunk in samples.chunks(frame) {
        if chunk.len() < frame || db(power(chunk)) < -40.0 {
            continue;
        }
        let energy: f64 = chunk.iter().map(|value| (*value as f64).powi(2)).sum();
        let (mut best, mut best_lag) = (0.0, 0);
        for lag in shortest..longest {
            let sum: f64 = (0..frame - lag).map(|index| chunk[index] as f64 * chunk[index + lag] as f64).sum();
            if sum > best {
                (best, best_lag) = (sum, lag);
            }
        }
        if best > 0.5 * energy && best_lag > 0 {
            pitches.push(rate as f64 / best_lag as f64);
        }
    }
    pitches.sort_by(f64::total_cmp);
    pitches.get(pitches.len() / 2).copied().unwrap_or(0.0)
}
